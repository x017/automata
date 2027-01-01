//! Per-pass GPU timings, read back a few frames late.
//!
//! The CPU's stopwatch measures how long *recording* a pass took, not how
//! long the GPU spent drawing it; timestamp queries are the honest answer.
//! Recording one is free. Reading one is not: the results land in a buffer
//! that is mapped asynchronously, so a frame is timed now and known two or
//! three frames later — which is what a profiler's graph wants anyway.
//!
//! Three slots rotate (a query set, a resolve target and a mappable copy
//! each), so a frame never overwrites an answer that is still on its way. A
//! slot whose map has not come back is skipped rather than waited for:
//! waiting is the one thing this must never do. On the web a blocking wait
//! inside a frame never returns — the page's event loop is what completes the
//! map, and it has no turn until the frame ends (the same trap save pictures
//! fell into, see `automata-core`'s `picture`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Frames whose timings are in flight at once: one is written, one is being
/// read back, one just answered.
const SLOTS: usize = 3;

/// Bytes one timestamp takes: a `u64` of ticks.
const TIMESTAMP_BYTES: usize = std::mem::size_of::<u64>();

/// The passes a frame records, in the order it records them: the render
/// graph's order, filled in at compile time (see `crate::graph`). Each name
/// is the span between two marks, so a frame writes one more timestamp than
/// passes.
pub(crate) const PASSES: [&str; crate::graph::FRAME.len()] = pass_names();

/// [`PASSES`], read off the graph: the order is written down in one place, and
/// this is the copy the timestamps are labelled with.
const fn pass_names() -> [&'static str; crate::graph::FRAME.len()] {
    let mut names = [""; crate::graph::FRAME.len()];
    let mut i = 0;
    while i < crate::graph::FRAME.len() {
        names[i] = crate::graph::FRAME[i].name();
        i += 1;
    }
    names
}

/// How many timestamps a frame writes: one before the first pass, one after
/// each.
const MARKS: usize = PASSES.len() + 1;

/// One pass's cost on the GPU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PassTime {
    /// The pass, as the renderer labels it.
    pub name: &'static str,
    /// How long it took, in milliseconds.
    pub ms: f32,
}

/// One frame's cost per pass, on the GPU.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuPassTimes {
    /// The passes, in the order the frame recorded them.
    pub passes: Vec<PassTime>,
    /// The frame's whole GPU time, first mark to last, in milliseconds.
    pub total: f32,
}

impl GpuPassTimes {
    /// What the pass called `name` cost, if the frame recorded one.
    #[must_use]
    pub fn pass(&self, name: &str) -> Option<f32> {
        self.passes.iter().find(|p| p.name == name).map(|p| p.ms)
    }
}

/// Bytes `count` timestamps take, as the buffer calls want them.
fn timestamp_bytes(count: u32) -> u64 {
    u64::from(count) * TIMESTAMP_BYTES as u64
}

/// Turns a frame's raw timestamps into per-pass milliseconds.
///
/// `None` when the driver answered with nothing — every tick zero — which is
/// what a software rasterizer may do even where it advertises the feature.
fn decode(stamps: &[u64], period: f32, names: &[&'static str]) -> Option<GpuPassTimes> {
    if stamps.len() < 2 || stamps.iter().all(|&stamp| stamp == 0) {
        return None;
    }
    let ms = |ticks: u64| ticks as f32 * period / 1_000_000.0;
    let mut passes = Vec::with_capacity(names.len());
    for (index, &name) in names.iter().enumerate() {
        let Some(&start) = stamps.get(index) else {
            break;
        };
        let Some(&end) = stamps.get(index + 1) else {
            break;
        };
        passes.push(PassTime {
            name,
            ms: ms(end.saturating_sub(start)),
        });
    }
    Some(GpuPassTimes {
        passes,
        total: ms(stamps[stamps.len() - 1].saturating_sub(stamps[0])),
    })
}

/// One frame's worth of queries, and where its answer lands.
struct Slot {
    /// One timestamp per mark.
    queries: wgpu::QuerySet,
    /// The resolve target: a buffer the query results can be copied into
    /// (mapping one on every backend is not something to rely on).
    resolved: wgpu::Buffer,
    /// The mappable copy the CPU reads.
    staging: wgpu::Buffer,
    /// Whether a readback is on its way for this slot.
    pending: bool,
    /// Set by the map callback when `staging` can be read.
    ready: Arc<AtomicBool>,
    /// How many timestamps this slot's last frame wrote.
    count: u32,
}

impl Slot {
    fn new(device: &wgpu::Device, count: u32) -> Self {
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pass timings"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let size = timestamp_bytes(count);
        let buffer = |label: &str, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            queries,
            resolved: buffer(
                "pass timings (resolved)",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            staging: buffer(
                "pass timings (read)",
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ),
            pending: false,
            ready: Arc::new(AtomicBool::new(false)),
            count,
        }
    }
}

/// The frame's GPU timestamps: written between passes, read back later.
pub(crate) struct Timings {
    slots: Vec<Slot>,
    /// The slot this frame is writing, while it is writing one, and how many
    /// marks it has written.
    writing: Option<(usize, u32)>,
    /// The slot a readback was started for, between recording it and
    /// submitting the frame.
    reading: Option<(usize, u32)>,
    /// Where the next frame looks for a slot first.
    next: usize,
    /// Nanoseconds one tick is worth ([`wgpu::Queue::get_timestamp_period`]).
    period: f32,
    /// The last frame's answer, once its readback landed.
    last: Option<GpuPassTimes>,
    /// Whether frames are timed at all.
    on: bool,
}

impl Timings {
    /// Allocates the slots when `device` can time passes; a device without
    /// both timestamp features (or without a period to read the ticks with)
    /// gets an inert timer that costs a branch a frame.
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let period = queue.get_timestamp_period();
        let on = device
            .features()
            .contains(crate::context::timing_features())
            && period.is_finite()
            && period > 0.0;
        let marks = u32::try_from(MARKS).expect("a frame writes five marks, which fits a u32");
        let slots = if on {
            (0..SLOTS).map(|_| Slot::new(device, marks)).collect()
        } else {
            Vec::new()
        };
        Self {
            slots,
            writing: None,
            reading: None,
            next: 0,
            period,
            last: None,
            on,
        }
    }

    /// Whether frames are being timed.
    pub(crate) const fn on(&self) -> bool {
        self.on
    }

    /// Turns timing on or off. Off, frames record nothing; what the last one
    /// answered stays readable.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on && !self.slots.is_empty();
        self.writing = None;
    }

    /// The last frame's per-pass costs, once a readback landed. A copy: the
    /// answer is a handful of entries and a reader asks once a frame.
    pub(crate) fn last(&self) -> Option<GpuPassTimes> {
        self.last.clone()
    }

    /// Picks this frame's slot, harvesting one whose answer has landed. A
    /// frame with no free slot is not timed at all.
    pub(crate) fn frame_start(&mut self) {
        self.writing = None;
        if !self.on {
            return;
        }
        for step in 0..self.slots.len() {
            let index = (self.next + step) % self.slots.len();
            if self.slots[index].pending {
                if !self.slots[index].ready.load(Ordering::Acquire) {
                    continue; // still on its way; try the next slot
                }
                self.harvest(index);
            }
            self.next = (index + 1) % self.slots.len();
            self.writing = Some((index, 0));
            return;
        }
    }

    /// Writes a timestamp: the boundary between two passes.
    pub(crate) fn mark(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let Some((slot, written)) = self.writing else {
            return;
        };
        if written as usize >= MARKS {
            return;
        }
        encoder.write_timestamp(&self.slots[slot].queries, written);
        self.writing = Some((slot, written + 1));
    }

    /// Resolves the frame's timestamps and copies them where the CPU can map
    /// them: the last thing recorded into the frame's encoder.
    pub(crate) fn frame_end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let Some((slot, written)) = self.writing.take() else {
            return;
        };
        if written < 2 {
            return; // a single mark is no duration
        }
        let bytes = timestamp_bytes(written);
        encoder.resolve_query_set(
            &self.slots[slot].queries,
            0..written,
            &self.slots[slot].resolved,
            0,
        );
        encoder.copy_buffer_to_buffer(
            &self.slots[slot].resolved,
            0,
            &self.slots[slot].staging,
            0,
            bytes,
        );
        self.reading = Some((slot, written));
    }

    /// Starts the readback once the frame is submitted, and gives the device
    /// a turn so the map can complete. Nothing here waits for it.
    pub(crate) fn submitted(&mut self, device: &wgpu::Device) {
        let Some((slot, written)) = self.reading.take() else {
            return;
        };
        let slot = &mut self.slots[slot];
        slot.count = written;
        slot.pending = true;
        slot.ready.store(false, Ordering::Release);
        let ready = Arc::clone(&slot.ready);
        slot.staging.slice(0..timestamp_bytes(written)).map_async(
            wgpu::MapMode::Read,
            move |result| {
                if result.is_ok() {
                    ready.store(true, Ordering::Release);
                }
            },
        );
        let _ = device.poll(wgpu::PollType::Poll);
    }

    /// Reads a landed answer out of its slot and frees the slot for reuse.
    fn harvest(&mut self, slot: usize) {
        let count = self.slots[slot].count as usize;
        // A failed range (the device went away between the map and here) is
        // no answer; the buffer is not mapped either, so it is not unmapped.
        let stamps = self.slots[slot]
            .staging
            .slice(..)
            .get_mapped_range()
            .ok()
            .map(|view| {
                view.chunks_exact(TIMESTAMP_BYTES)
                    .take(count)
                    .map(|chunk| {
                        let mut bytes = [0u8; TIMESTAMP_BYTES];
                        bytes.copy_from_slice(chunk);
                        u64::from_ne_bytes(bytes)
                    })
                    .collect::<Vec<u64>>()
            });
        self.slots[slot].pending = false;
        let Some(stamps) = stamps else {
            return;
        };
        self.slots[slot].staging.unmap();
        if let Some(times) = decode(&stamps, self.period, &PASSES) {
            self.last = Some(times);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticks are nanoseconds when `period` is 1, which keeps the arithmetic in
    /// the assertions visible.
    #[test]
    fn the_marks_become_passes() {
        let stamps = [1_000_000, 1_300_000, 1_600_000, 2_000_000, 3_000_000];
        let times = decode(&stamps, 1.0, &["a", "b", "c", "d"]).expect("timestamps");
        let ms: Vec<f32> = times.passes.iter().map(|p| p.ms).collect();
        assert_eq!(ms, vec![0.3, 0.3, 0.4, 1.0]);
        assert!((times.total - 2.0).abs() < 1e-6);
        assert_eq!(times.pass("c"), Some(0.4));
        assert_eq!(times.pass("nope"), None);
    }

    #[test]
    fn a_period_scales_the_ticks() {
        // A tick of two nanoseconds doubles every figure.
        let stamps = [0, 5_000, 10_000];
        let times = decode(&stamps, 2.0, &["a"]).expect("timestamps");
        assert_eq!(times.passes[0].ms, 0.01);
        assert!((times.total - 0.02).abs() < 1e-6);
    }

    #[test]
    fn nothing_from_the_driver_is_no_answer() {
        assert!(decode(&[0, 0, 0], 1.0, &["a"]).is_none());
        assert!(decode(&[7], 1.0, &["a"]).is_none());
        assert!(decode(&[], 1.0, &["a"]).is_none());
    }

    #[test]
    fn a_pass_that_ends_before_it_starts_costs_nothing() {
        // Some drivers answer out of order under load; a negative span is not
        // worth a panic or a huge figure.
        let times = decode(&[10_000, 5_000], 1.0, &["a"]).expect("timestamps");
        assert_eq!(times.passes[0].ms, 0.0);
    }

    #[test]
    fn more_names_than_marks_stops_at_the_marks() {
        let times = decode(&[0, 1_000], 1.0, &["a", "b", "c"]).expect("timestamps");
        assert_eq!(times.passes.len(), 1);
    }
}
