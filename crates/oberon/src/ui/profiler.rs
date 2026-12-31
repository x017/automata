//! The Profiler tab of the bottom dock: where each frame's time goes
//! (scripts, physics, scene rendering, the editor's own interface), as a
//! rolling graph with current, average and worst figures, and a row for each
//! pass the GPU timed. Its Network view shows a network game's round trips,
//! bandwidth and snapshot sizes.

use std::collections::VecDeque;

use automata_renderer::GpuPassTimes;

use crate::canvas::Canvas;
use crate::net::NetSample;

use super::{color, layout, ButtonStyle, CursorHint, Rect, Ui};

/// Frames kept in the graph (about four seconds at 60 fps).
pub const HISTORY: usize = 240;

/// One frame's timings in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameSample {
    /// Python scripts (as the runner measured its last answered frame).
    pub scripts: f32,
    /// Physics and animation stepping (play mode).
    pub physics: f32,
    /// Rendering the scene (and previews), plus presenting.
    pub render: f32,
    /// Drawing the editor interface.
    pub ui: f32,
    /// The whole frame, start to start (includes waiting for the display).
    pub total: f32,
}

impl FrameSample {
    /// The measured parts, in graph order.
    #[must_use]
    pub fn parts(&self) -> [f32; 4] {
        [self.scripts, self.physics, self.render, self.ui]
    }
}

/// The names of [`FrameSample::parts`].
pub const PART_NAMES: [&str; 4] = ["Scripts", "Physics", "Render", "Editor UI"];

fn part_color(i: usize) -> tiny_skia::Color {
    match i {
        0 => color::warn(),
        1 => color::axis_y(),
        2 => color::axis_z(),
        _ => tiny_skia::Color::from_rgba8(178, 132, 226, 255),
    }
}

/// A Network view row: its name, figures and how to show them.
type Row = (&'static str, Summary, fn(f32) -> String);

/// What the Profiler shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProfilerView {
    /// Frame timings.
    #[default]
    Frames,
    /// A network game's figures.
    Network,
}

/// Rolling frame timings.
#[derive(Debug, Default)]
pub struct Profiler {
    samples: VecDeque<FrameSample>,
    /// Stop recording (the graph holds still for a closer look).
    pub paused: bool,
    /// Finer timings inside a frame (panels, editor work), by name.
    sections: Vec<Section>,
    /// The last answered frame's GPU passes, a row each, in the order the
    /// renderer records them; empty until the device answers.
    gpu: Vec<GpuPass>,
    /// Those frames' whole GPU time, smoothed like a section.
    gpu_total: Summary,
    /// Frame timings or network figures.
    pub view: ProfilerView,
    /// Network figures of the frames that had a network game.
    net: VecDeque<NetSample>,
}

/// One named slice of a frame, averaged as frames go by.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// What it times, as the Profiler lists it.
    pub name: &'static str,
    /// The latest frame's time (ms); 0 when it didn't run that frame.
    pub last: f32,
    /// A running average (ms) over roughly the last second.
    pub avg: f32,
    /// The worst frame (ms), slowly forgotten.
    pub max: f32,
    /// Time added this frame so far.
    pending: f32,
}

/// How fast section averages follow (per frame): about a second's worth.
const SECTION_SMOOTHING: f32 = 0.05;

/// One pass of a frame, as the GPU measured it: what
/// [`automata_renderer::Renderer::gpu_pass_times`] reports, averaged the way
/// [`Section`]s are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuPass {
    /// The pass, as the renderer labels it ("Shadows", "Scene", …).
    pub name: &'static str,
    /// What the last answered frame cost (ms).
    pub last: f32,
    /// A running average (ms) over the answered frames.
    pub avg: f32,
    /// The worst answered frame (ms), slowly forgotten.
    pub max: f32,
}

impl GpuPass {
    /// The row's now / average / worst, as the table draws them.
    #[must_use]
    pub fn summary(self) -> Summary {
        Summary {
            last: self.last,
            avg: self.avg,
            max: self.max,
        }
    }
}

/// Current, average and worst of one series.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Summary {
    /// The latest frame.
    pub last: f32,
    /// Mean over the history.
    pub avg: f32,
    /// Worst over the history.
    pub max: f32,
}

impl Profiler {
    /// Adds a frame (dropped while paused); keeps the last [`HISTORY`].
    pub fn record(&mut self, sample: FrameSample) {
        if self.paused {
            return;
        }
        if self.samples.len() == HISTORY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    /// The recorded frames, oldest first.
    pub fn samples(&self) -> impl Iterator<Item = &FrameSample> {
        self.samples.iter()
    }

    /// Number of recorded frames.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// No frames recorded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Forgets the history.
    pub fn clear(&mut self) {
        self.samples.clear();
        self.sections.clear();
        self.net.clear();
        self.gpu.clear();
        self.gpu_total = Summary::default();
    }

    /// Adds a frame's network figures (dropped while paused). The first
    /// network game of a session switches the Profiler to its Network
    /// view's data; nothing is recorded for frames without one.
    pub fn record_net(&mut self, sample: NetSample) {
        if self.paused {
            return;
        }
        if self.net.len() == HISTORY {
            self.net.pop_front();
        }
        self.net.push_back(sample);
    }

    /// The recorded network figures, oldest first.
    pub fn net_samples(&self) -> impl Iterator<Item = &NetSample> {
        self.net.iter()
    }

    /// The latest network figures, if a game has run.
    #[must_use]
    pub fn net_latest(&self) -> Option<&NetSample> {
        self.net.back()
    }

    /// Summary of one network series.
    pub fn net_summary(&self, pick: impl Fn(&NetSample) -> f32) -> Summary {
        let Some(last) = self.net.back() else {
            return Summary::default();
        };
        let (mut sum, mut max) = (0.0, 0.0_f32);
        for s in &self.net {
            let v = pick(s);
            sum += v;
            max = max.max(v);
        }
        #[allow(clippy::cast_precision_loss)]
        let avg = sum / self.net.len() as f32;
        Summary {
            last: pick(last),
            avg,
            max,
        }
    }

    /// Adds `ms` to this frame's time for `name` (a section may run more
    /// than once a frame). [`end_frame`](Self::end_frame) files it.
    pub fn add(&mut self, name: &'static str, ms: f32) {
        if self.paused {
            return;
        }
        match self.sections.iter_mut().find(|s| s.name == name) {
            Some(s) => s.pending += ms,
            None => self.sections.push(Section {
                name,
                last: 0.0,
                avg: 0.0,
                max: 0.0,
                pending: ms,
            }),
        }
    }

    /// Adds the time since `start` to `name` (see [`add`](Self::add)).
    pub fn since(&mut self, name: &'static str, start: std::time::Instant) {
        self.add(name, start.elapsed().as_secs_f32() * 1000.0);
    }

    /// Files this frame's section times into their averages.
    pub fn end_frame(&mut self) {
        if self.paused {
            return;
        }
        for s in &mut self.sections {
            s.last = std::mem::take(&mut s.pending);
            s.avg += (s.last - s.avg) * SECTION_SMOOTHING;
            s.max = (s.max * (1.0 - SECTION_SMOOTHING * 0.2)).max(s.last);
        }
    }

    /// The sections, busiest (by average) first.
    #[must_use]
    pub fn sections(&self) -> Vec<Section> {
        let mut out = self.sections.clone();
        out.sort_by(|a, b| b.avg.total_cmp(&a.avg));
        out
    }

    /// Records the last answered frame's per-pass GPU times.
    ///
    /// The figures land a few frames late — reading the timestamps back means
    /// mapping a buffer, which is asynchronous — so each answer is a sample,
    /// and the rows smooth it the way the sections do. `None`, which is what
    /// a device that cannot write timestamps answers (or one whose first map
    /// is still in flight), leaves the rows as they were rather than blanking
    /// them.
    pub fn record_gpu(&mut self, times: Option<GpuPassTimes>) {
        if self.paused {
            return;
        }
        let Some(times) = times else {
            return;
        };
        for pass in &times.passes {
            match self.gpu.iter_mut().find(|g| g.name == pass.name) {
                Some(row) => {
                    row.last = pass.ms;
                    row.avg += (pass.ms - row.avg) * SECTION_SMOOTHING;
                    row.max = (row.max * (1.0 - SECTION_SMOOTHING * 0.2)).max(pass.ms);
                }
                None => self.gpu.push(GpuPass {
                    name: pass.name,
                    last: pass.ms,
                    avg: pass.ms,
                    max: pass.ms,
                }),
            }
        }
        // A pass the renderer stops recording leaves with it.
        self.gpu
            .retain(|g| times.passes.iter().any(|pass| pass.name == g.name));
        let total = times.total;
        self.gpu_total.last = total;
        self.gpu_total.avg += (total - self.gpu_total.avg) * SECTION_SMOOTHING;
        self.gpu_total.max = (self.gpu_total.max * (1.0 - SECTION_SMOOTHING * 0.2)).max(total);
    }

    /// The GPU passes, in the order the renderer records them: empty while
    /// the device has answered with nothing.
    #[must_use]
    pub fn gpu_passes(&self) -> &[GpuPass] {
        &self.gpu
    }

    /// The whole GPU time of the frames that answered, in milliseconds.
    #[must_use]
    pub fn gpu_total(&self) -> Summary {
        self.gpu_total
    }

    /// A plain-text summary to paste into a bug report: the frame parts,
    /// every section and the GPU's passes, with now / average / worst in
    /// milliseconds.
    #[must_use]
    pub fn report(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::from("Oberon profiler (ms: now / avg / max)\n");
        let line = |out: &mut String, name: &str, s: Summary| {
            let _ = writeln!(
                out,
                "{name:<34} {:>8.2} {:>8.2} {:>8.2}",
                s.last, s.avg, s.max
            );
        };
        for (i, name) in PART_NAMES.iter().enumerate() {
            line(&mut out, name, self.summary(|s| s.parts()[i]));
        }
        let frame = self.summary(|s| s.total);
        line(&mut out, "Frame", frame);
        if frame.avg > 0.0 {
            let _ = writeln!(out, "{:.0} fps", 1000.0 / frame.avg);
        }
        if !self.net.is_empty() {
            out.push_str("-- network (now / avg / max) --\n");
            for (name, sum) in self.net_rows() {
                let _ = writeln!(out, "{name:<34} {:>8} {:>8} {:>8}", sum.0, sum.1, sum.2);
            }
            if let Some(s) = self.net_latest() {
                let _ = writeln!(out, "{}", net_status(s));
            }
        }
        out.push_str("-- inside the frame --\n");
        for s in self.sections() {
            line(
                &mut out,
                s.name,
                Summary {
                    last: s.last,
                    avg: s.avg,
                    max: s.max,
                },
            );
        }
        if !self.gpu.is_empty() {
            out.push_str("-- on the gpu --\n");
            for pass in &self.gpu {
                line(&mut out, pass.name, pass.summary());
            }
            line(&mut out, "GPU total", self.gpu_total);
        }
        out
    }

    /// The Network view's rows: a name and now / average / worst, as text.
    #[must_use]
    pub fn net_rows(&self) -> Vec<(&'static str, (String, String, String))> {
        let text = |s: Summary, f: fn(f32) -> String| (f(s.last), f(s.avg), f(s.max));
        #[allow(clippy::cast_precision_loss)]
        let rows: [Row; 5] = [
            ("Round trip", self.net_summary(|s| s.rtt_ms), |v| {
                format!("{v:.0} ms")
            }),
            ("Sent", self.net_summary(|s| s.sent), rate),
            ("Received", self.net_summary(|s| s.received), rate),
            (
                "Snapshot",
                self.net_summary(|s| s.snapshot_bytes as f32),
                bytes,
            ),
            (
                "Snapshots, all",
                self.net_summary(|s| s.snapshot_total as f32),
                bytes,
            ),
        ];
        rows.into_iter()
            .map(|(name, sum, f)| (name, text(sum, f)))
            .collect()
    }

    /// Summary of one series (`pick` reads it from a sample).
    pub fn summary(&self, pick: impl Fn(&FrameSample) -> f32) -> Summary {
        let Some(last) = self.samples.back() else {
            return Summary::default();
        };
        let mut sum = 0.0;
        let mut max = 0.0_f32;
        for s in &self.samples {
            let v = pick(s);
            sum += v;
            max = max.max(v);
        }
        #[allow(clippy::cast_precision_loss)]
        let avg = sum / self.samples.len() as f32;
        Summary {
            last: pick(last),
            avg,
            max,
        }
    }

    /// The graph's vertical range: the next of 16.7/33.3/66.7/… ms above
    /// the busiest frame, so budget lines stay put.
    #[must_use]
    pub fn scale_ms(&self) -> f32 {
        let peak = self
            .samples
            .iter()
            .map(|s| s.total.max(s.parts().iter().sum()))
            .fold(0.0_f32, f32::max);
        let mut top = 1000.0 / 60.0;
        while top < peak && top < 2000.0 {
            top *= 2.0;
        }
        top
    }
}

/// Bytes, compactly: `"840 B"`, `"1.2 KB"`.
#[must_use]
pub fn bytes(v: f32) -> String {
    if v < 1000.0 {
        format!("{v:.0} B")
    } else if v < 1_000_000.0 {
        format!("{:.1} KB", v / 1000.0)
    } else {
        format!("{:.2} MB", v / 1_000_000.0)
    }
}

/// Bytes per second, compactly.
#[must_use]
pub fn rate(v: f32) -> String {
    format!("{}/s", bytes(v))
}

/// One line about the game: who this is, how many play, the simulated
/// connection.
#[must_use]
pub fn net_status(s: &NetSample) -> String {
    use std::fmt::Write as _;
    let n = s.players.len();
    let mut out = match s.mode {
        "hosting" if s.code.is_some() => format!(
            "Hosting · join code {} · {n} player{}",
            s.code.as_deref().unwrap_or_default(),
            if n == 1 { "" } else { "s" }
        ),
        "hosting" => format!(
            "Hosting on port {} · {n} player{}",
            s.port.unwrap_or(0),
            if n == 1 { "" } else { "s" }
        ),
        "client" => format!("Joined · {n} players"),
        "connecting" => "Joining…".to_string(),
        _ => "Offline".to_string(),
    };
    if s.objects > 0 {
        let _ = write!(out, " · {} objects", s.objects);
    }
    let c = s.conditions;
    if c.latency > 0.0 || c.loss > 0.0 || c.jitter > 0.0 || c.duplicate > 0.0 {
        let _ = write!(
            out,
            " · simulating {:.0} ms each way, {:.0}% loss",
            c.latency * 1000.0,
            c.loss * 100.0
        );
    }
    out
}

impl Ui {
    /// The Profiler tab's toolbar (right side of the dock's tab strip).
    pub(super) fn profiler_toolbar(&mut self, canvas: &mut Canvas, strip: Rect) {
        let h = strip.h - 8.0;
        let y = strip.y + 4.0;
        let clear = Rect::new(strip.x + strip.w - 64.0, y, 56.0, h);
        if self.button(canvas, clear, "Clear", ButtonStyle::Ghost) {
            self.profiler.clear();
        }
        let label = if self.profiler.paused {
            "Resume"
        } else {
            "Pause"
        };
        let pause = Rect::new(clear.x - 72.0, y, 68.0, h);
        self.tip(pause, "Hold the graph still");
        let style = if self.profiler.paused {
            ButtonStyle::Active
        } else {
            ButtonStyle::Ghost
        };
        if self.button(canvas, pause, label, style) {
            self.profiler.paused = !self.profiler.paused;
        }
        let copy = Rect::new(pause.x - 64.0, y, 60.0, h);
        self.tip(copy, "Copy the timings as text (for a bug report)");
        if self.button(canvas, copy, "Copy", ButtonStyle::Ghost) {
            let report = self.profiler.report();
            self.code.clipboard.set(&report);
            self.log(super::LogLevel::Info, "Copied the Profiler's timings");
        }
        // Frames | Network.
        let net = Rect::new(copy.x - 12.0 - 76.0, y, 76.0, h);
        let frames = Rect::new(net.x - 68.0, y, 66.0, h);
        for (r, view, label, tip) in [
            (
                frames,
                ProfilerView::Frames,
                "Frames",
                "Where each frame's time goes",
            ),
            (
                net,
                ProfilerView::Network,
                "Network",
                "A network game's round trips, bandwidth and snapshot sizes",
            ),
        ] {
            self.tip(r, tip);
            let style = if self.profiler.view == view {
                ButtonStyle::Active
            } else {
                ButtonStyle::Ghost
            };
            if self.button(canvas, r, label, style) {
                self.profiler.view = view;
            }
        }
    }

    /// The Profiler's Network view: figures on the left, the players in
    /// the middle, bandwidth and round trips over time on the right.
    #[allow(clippy::too_many_lines)]
    fn profiler_net_body(&mut self, canvas: &mut Canvas, rect: Rect) {
        let pad = layout::PAD;
        let legend_w = 330.0_f32.min(rect.w * 0.5);
        let row_h = layout::ROW_H.min((rect.h - 2.0 * pad) / 7.0).max(14.0);
        let x = rect.x + pad;
        let mut y = rect.y + pad;
        let Some(latest) = self.profiler.net_latest().cloned() else {
            canvas.text(
                x,
                y,
                layout::SMALL_SIZE,
                "Network figures appear here while a game hosts or joins: Play with 2 to 4 \
                 players (the Players menu next to Play), or a script's ctx.net.",
                color::text_faint(),
            );
            return;
        };
        let cols = [x + 120.0, x + 190.0, x + 260.0];
        for (cx, head) in cols.iter().zip(["now", "avg", "max"]) {
            canvas.text(*cx, y, layout::SMALL_SIZE, head, color::text_faint());
        }
        y += row_h;
        let colors = [
            color::warn(),
            color::axis_z(),
            color::axis_y(),
            color::text_dim(),
            color::text_dim(),
        ];
        for (i, (name, (now, avg, max))) in self.profiler.net_rows().into_iter().enumerate() {
            if y + row_h > rect.y + rect.h {
                break;
            }
            if i < 3 {
                canvas.fill_rounded(x, y + 3.0, 9.0, 9.0, 2.0, colors[i]);
            }
            canvas.text(x + 16.0, y, layout::SMALL_SIZE, name, color::text_dim());
            for (cx, v) in cols.iter().zip([now, avg, max]) {
                canvas.text(*cx, y, layout::SMALL_SIZE, &v, color::text_dim());
            }
            y += row_h;
        }
        if y + row_h <= rect.y + rect.h {
            canvas.text_clipped(
                x + 16.0,
                y,
                layout::SMALL_SIZE,
                &net_status(&latest),
                color::text_faint(),
                legend_w - 16.0,
            );
        }

        // The players and their round trips.
        let mut left = legend_w + pad;
        if rect.w >= 900.0 {
            let px = rect.x + left;
            let mut py = rect.y + pad;
            canvas.text(px, py, layout::SMALL_SIZE, "Players", color::text_faint());
            canvas.text(
                px + 150.0,
                py,
                layout::SMALL_SIZE,
                "round trip",
                color::text_faint(),
            );
            py += row_h;
            let me_host = latest.mode == "hosting";
            for (id, name, rtt) in &latest.players {
                if py + row_h > rect.y + rect.h {
                    break;
                }
                let tag = if *id == automata_net::HOST_ID {
                    " (host)"
                } else {
                    ""
                };
                canvas.text_clipped(
                    px,
                    py,
                    layout::SMALL_SIZE,
                    &format!("{id}. {name}{tag}"),
                    color::text_dim(),
                    144.0,
                );
                let shown = if (me_host && *id != automata_net::HOST_ID)
                    || (!me_host && *id == automata_net::HOST_ID)
                {
                    format!("{rtt:.0} ms")
                } else {
                    "—".to_string()
                };
                canvas.text(
                    px + 150.0,
                    py,
                    layout::SMALL_SIZE,
                    &shown,
                    color::text_dim(),
                );
                py += row_h;
            }
            left += 230.0;
        }

        // Bandwidth (shared scale) and round trip (its own), over time.
        let g = Rect::new(
            rect.x + left,
            rect.y + pad,
            (rect.w - left - pad).max(0.0),
            (rect.h - 2.0 * pad).max(0.0),
        );
        if g.w < 40.0 || g.h < 20.0 {
            return;
        }
        canvas.fill_rounded(g.x, g.y, g.w, g.h, layout::RADIUS, color::field());
        let samples: Vec<NetSample> = self.profiler.net_samples().cloned().collect();
        let nice = |peak: f32, floor: f32| {
            let mut top = floor;
            while top < peak * 1.15 {
                top *= 2.0;
            }
            top
        };
        let top_rate = nice(
            samples
                .iter()
                .map(|s| s.sent.max(s.received))
                .fold(0.0, f32::max),
            1000.0,
        );
        let top_rtt = nice(samples.iter().map(|s| s.rtt_ms).fold(0.0, f32::max), 50.0);
        #[allow(clippy::cast_precision_loss)]
        let step = g.w / HISTORY as f32;
        let n = samples.len();
        let to_x = |i: usize| {
            #[allow(clippy::cast_precision_loss)]
            let back = (n - 1 - i) as f32;
            g.x + g.w - 1.0 - back * step
        };
        let to_y = |v: f32, top: f32| g.y + g.h - 2.0 - (v / top).min(1.0) * (g.h - 4.0);
        for (k, pick) in [
            (1, (|s: &NetSample| s.sent) as fn(&NetSample) -> f32),
            (2, |s: &NetSample| s.received),
            (0, |s: &NetSample| s.rtt_ms),
        ] {
            let top = if k == 0 { top_rtt } else { top_rate };
            let points: Vec<(f32, f32)> = samples
                .iter()
                .enumerate()
                .map(|(i, s)| (to_x(i), to_y(pick(s), top)))
                .collect();
            if points.len() > 1 {
                canvas.polyline(&points, colors[k], 1.5);
            }
        }
        canvas.text(
            g.x + 4.0,
            g.y + 2.0,
            layout::SMALL_SIZE,
            &format!("{} · {top_rtt:.0} ms", rate(top_rate)),
            color::text_faint(),
        );
        canvas.stroke_rect(g.x, g.y, g.w, g.h, color::border(), 1.0);
    }

    /// The Profiler's middle column: the busiest slices of the frame
    /// (panels, editor work, presenting), by average time. Returns its
    /// width (0 when there's no room).
    fn profiler_sections(&mut self, canvas: &mut Canvas, rect: Rect, x: f32) -> f32 {
        const W: f32 = 290.0;
        if rect.w < 900.0 {
            return 0.0;
        }
        let pad = layout::PAD;
        let row_h = layout::ROW_H.min((rect.h - 2.0 * pad) / 6.0).max(14.0);
        let mut y = rect.y + pad;
        let cols = [x + W - 116.0, x + W - 60.0];
        canvas.text(
            x,
            y,
            layout::SMALL_SIZE,
            "Inside the frame",
            color::text_faint(),
        );
        for (cx, head) in cols.iter().zip(["avg", "max"]) {
            canvas.text(*cx, y, layout::SMALL_SIZE, head, color::text_faint());
        }
        y += row_h;
        // The GPU block goes under the slices, at the bottom of this column:
        // its room is kept back first, so a long list of slices never hides
        // it.
        let gpu_rows = self.profiler.gpu_passes().len();
        let wanted = if gpu_rows == 0 {
            2.0
        } else {
            gpu_rows as f32 + 2.0
        };
        // Half the column at most: the slices above are the panel's point, so
        // a device with many passes must not push them out of it.
        let gpu_height = wanted.min((rect.h / row_h * 0.5).max(2.0));
        let bottom = (rect.y + rect.h - gpu_height * row_h - 4.0).max(y);
        let sections = self.profiler.sections();
        if sections.is_empty() {
            canvas.text(x, y, layout::SMALL_SIZE, "—", color::text_faint());
        }
        for s in sections {
            if y + row_h > bottom {
                break;
            }
            canvas.text_clipped(
                x,
                y,
                layout::SMALL_SIZE,
                s.name,
                color::text_dim(),
                cols[0] - x - 6.0,
            );
            for (cx, v) in cols.iter().zip([s.avg, s.max]) {
                canvas.text(
                    *cx,
                    y,
                    layout::SMALL_SIZE,
                    &format!("{v:.2}"),
                    color::text_dim(),
                );
            }
            y += row_h;
        }
        // What the device itself spent, a pass at a time, with the frame's
        // whole GPU time under them. The figures are a few frames behind the
        // graph beside them, by design (see `automata_renderer::timing`).
        y = bottom;
        let gpu_cols = [x + W - 150.0, x + W - 100.0, x + W - 50.0];
        if y + row_h > rect.y + rect.h {
            return W + pad;
        }
        canvas.text(x, y, layout::SMALL_SIZE, "On the GPU", color::text_faint());
        for (cx, head) in gpu_cols.iter().zip(["now", "avg", "max"]) {
            canvas.text(*cx, y, layout::SMALL_SIZE, head, color::text_faint());
        }
        y += row_h;
        if self.profiler.gpu_passes().is_empty() {
            if y + row_h <= rect.y + rect.h {
                canvas.text(
                    x,
                    y,
                    layout::SMALL_SIZE,
                    "— no timings on this device",
                    color::text_faint(),
                );
            }
            return W + pad;
        }
        for pass in self.profiler.gpu_passes() {
            if y + row_h > rect.y + rect.h {
                break;
            }
            let sum = pass.summary();
            canvas.text_clipped(
                x,
                y,
                layout::SMALL_SIZE,
                pass.name,
                color::text_dim(),
                gpu_cols[0] - x - 6.0,
            );
            for (cx, v) in gpu_cols.iter().zip([sum.last, sum.avg, sum.max]) {
                canvas.text(
                    *cx,
                    y,
                    layout::SMALL_SIZE,
                    &format!("{v:.2}"),
                    color::text_dim(),
                );
            }
            y += row_h;
        }
        if y + row_h <= rect.y + rect.h {
            let sum = self.profiler.gpu_total();
            canvas.text(x, y, layout::SMALL_SIZE, "Total", color::text());
            for (cx, v) in gpu_cols.iter().zip([sum.last, sum.avg, sum.max]) {
                canvas.text(
                    *cx,
                    y,
                    layout::SMALL_SIZE,
                    &format!("{v:.2}"),
                    color::text(),
                );
            }
        }
        W + pad
    }

    /// The Profiler tab: a legend with figures on the left, the stacked
    /// per-frame graph on the right.
    pub(super) fn profiler_body(&mut self, canvas: &mut Canvas, rect: Rect) {
        if rect.h < 24.0 {
            return;
        }
        if self.profiler.view == ProfilerView::Network {
            self.profiler_net_body(canvas, rect);
            return;
        }
        let pad = layout::PAD;
        let legend_w = 250.0_f32.min(rect.w * 0.45);
        let row_h = layout::ROW_H.min((rect.h - 2.0 * pad) / 6.0).max(14.0);
        let mut y = rect.y + pad;
        let x = rect.x + pad;
        let cols = [x + 104.0, x + 152.0, x + 200.0];
        for (cx, head) in cols.iter().zip(["now", "avg", "max"]) {
            canvas.text(*cx, y, layout::SMALL_SIZE, head, color::text_faint());
        }
        y += row_h;
        let mut rows: Vec<(String, tiny_skia::Color, Summary)> = (0..4)
            .map(|i| {
                (
                    PART_NAMES[i].to_string(),
                    part_color(i),
                    self.profiler.summary(|s| s.parts()[i]),
                )
            })
            .collect();
        rows.push((
            "Frame".to_string(),
            color::text(),
            self.profiler.summary(|s| s.total),
        ));
        for (i, (name, c, sum)) in rows.iter().enumerate() {
            if y + row_h > rect.y + rect.h {
                break;
            }
            if i < 4 {
                canvas.fill_rounded(x, y + 3.0, 9.0, 9.0, 2.0, *c);
            }
            let fg = if i < 4 {
                color::text_dim()
            } else {
                color::text()
            };
            canvas.text(x + 16.0, y, layout::SMALL_SIZE, name, fg);
            for (cx, v) in cols.iter().zip([sum.last, sum.avg, sum.max]) {
                canvas.text(*cx, y, layout::SMALL_SIZE, &format!("{v:.2}"), fg);
            }
            y += row_h;
        }
        let fps = self.profiler.summary(|s| s.total).avg;
        if fps > 0.0 && y + row_h <= rect.y + rect.h {
            canvas.text(
                x + 16.0,
                y,
                layout::SMALL_SIZE,
                &format!("{:.0} fps · ms per frame", 1000.0 / fps),
                color::text_faint(),
            );
        }

        let middle = self.profiler_sections(canvas, rect, rect.x + legend_w + pad);
        let legend_w = legend_w + middle;

        // --- Graph ---
        let g = Rect::new(
            rect.x + legend_w + pad,
            rect.y + pad,
            (rect.w - legend_w - 2.0 * pad).max(0.0),
            (rect.h - 2.0 * pad).max(0.0),
        );
        if g.w < 40.0 || g.h < 20.0 {
            return;
        }
        canvas.fill_rounded(g.x, g.y, g.w, g.h, layout::RADIUS, color::field());
        let top = self.profiler.scale_ms();
        let to_y = |ms: f32| g.y + g.h - (ms / top).min(1.0) * g.h;
        // Budget lines: 60 fps and 30 fps (and beyond as the scale grows).
        let mut line = 1000.0 / 60.0;
        while line <= top + 0.01 {
            let ly = to_y(line).round();
            if ly > g.y + 2.0 {
                canvas.fill_rect(g.x, ly, g.w, 1.0, color::border());
                let fps = (1000.0 / line).round();
                canvas.text(
                    g.x + 4.0,
                    ly + 2.0,
                    layout::SMALL_SIZE,
                    &format!("{line:.1} ms · {fps} fps"),
                    color::text_faint(),
                );
            }
            line *= 2.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let bar = g.w / HISTORY as f32;
        let n = self.profiler.len();
        let hover = self.hot(g).then(|| {
            let from_right = (g.x + g.w - self.p.x) / bar;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let back = from_right.max(0.0) as usize;
            n.checked_sub(back + 1)
        });
        let hover = hover.flatten();
        let samples: Vec<FrameSample> = self.profiler.samples().copied().collect();
        for (i, s) in samples.iter().enumerate() {
            // Edges on whole pixels, so neighbouring bars and stacked parts
            // meet without seams.
            #[allow(clippy::cast_precision_loss)]
            let x0 = (g.x + g.w - (n - i) as f32 * bar).round();
            #[allow(clippy::cast_precision_loss)]
            let x1 = (g.x + g.w - (n - i - 1) as f32 * bar).round().max(x0 + 1.0);
            let mut acc = 0.0;
            for (k, v) in s.parts().iter().enumerate() {
                if *v <= 0.0 {
                    continue;
                }
                let (y0, y1) = (to_y(acc).round(), to_y(acc + v).round());
                let mut c = part_color(k);
                if hover.is_some_and(|h| h != i) {
                    c.apply_opacity(0.55);
                }
                if y0 > y1 {
                    canvas.fill_rect(x0, y1, x1 - x0, y0 - y1, c);
                }
                acc += v;
            }
            // The whole frame as a faint cap above the measured parts.
            let ty = to_y(s.total).round();
            canvas.fill_rect(x0, ty, x1 - x0, 1.0, color::text_faint());
        }
        if n == 0 {
            canvas.text(
                g.x + 10.0,
                g.y + g.h / 2.0 - 7.0,
                layout::SMALL_SIZE,
                "Frame timings appear here as the editor runs.",
                color::text_faint(),
            );
        }
        if let Some(i) = hover {
            let s = samples[i];
            self.cursor = CursorHint::Default;
            let text = format!(
                "scripts {:.2} · physics {:.2} · render {:.2} · ui {:.2} · frame {:.2} ms",
                s.scripts, s.physics, s.render, s.ui, s.total
            );
            let tw = canvas.measure_text(layout::SMALL_SIZE, &text) + 12.0;
            let tx = (g.x + g.w - tw - 4.0).max(g.x);
            canvas.fill_rounded(tx, g.y + 4.0, tw, 20.0, layout::RADIUS, color::raised());
            canvas.text(
                tx + 6.0,
                g.y + 7.0,
                layout::SMALL_SIZE,
                &text,
                color::text(),
            );
        }
        canvas.stroke_rect(g.x, g.y, g.w, g.h, color::border(), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(total: f32) -> FrameSample {
        FrameSample {
            scripts: 1.0,
            physics: 2.0,
            render: 3.0,
            ui: 4.0,
            total,
        }
    }

    #[test]
    fn keeps_a_bounded_history_and_summarises_it() {
        let mut p = Profiler::default();
        assert!(p.is_empty());
        for i in 0..(HISTORY + 10) {
            #[allow(clippy::cast_precision_loss)]
            p.record(sample(10.0 + i as f32));
        }
        assert_eq!(p.len(), HISTORY);
        let s = p.summary(|s| s.total);
        #[allow(clippy::cast_precision_loss)]
        let last = 10.0 + (HISTORY + 9) as f32;
        assert!((s.last - last).abs() < 1e-3);
        assert!((s.max - last).abs() < 1e-3);
        assert!(s.avg < s.max);
        assert!((p.summary(|s| s.physics).avg - 2.0).abs() < 1e-4);
        // Paused: nothing is recorded.
        p.paused = true;
        p.record(sample(999.0));
        assert!((p.summary(|s| s.total).last - last).abs() < 1e-3);
        p.clear();
        assert!(p.is_empty());
    }

    #[test]
    fn sections_average_per_frame_and_report_busiest_first() {
        let mut p = Profiler::default();
        assert_eq!(p.sections(), Vec::<Section>::new());
        for _ in 0..200 {
            p.add("UI: inspector", 1.0);
            p.add("UI: inspector", 1.0); // twice in a frame adds up
            p.add("Scene render", 8.0);
            p.end_frame();
        }
        let s = p.sections();
        assert_eq!(s[0].name, "Scene render", "busiest first");
        assert!((s[0].avg - 8.0).abs() < 0.01);
        assert!((s[1].last - 2.0).abs() < 1e-4);
        assert!((s[1].avg - 2.0).abs() < 0.01);
        // A frame without the section counts as zero.
        p.end_frame();
        assert!(p.sections().iter().all(|s| s.last == 0.0));
        let report = p.report();
        assert!(report.contains("Scene render"));
        assert!(report.contains("Editor UI"));
        // Paused: nothing moves.
        p.paused = true;
        p.add("Scene render", 500.0);
        p.end_frame();
        assert!(p.sections()[0].max < 9.0);
        p.clear();
        assert_eq!(p.sections(), Vec::<Section>::new());
    }

    #[test]
    fn gpu_passes_average_the_frames_that_answer() {
        use automata_renderer::PassTime;
        let timing = |passes: &[(&'static str, f32)], total: f32| {
            let mut times = GpuPassTimes {
                passes: Vec::new(),
                total,
            };
            for &(name, ms) in passes {
                times.passes.push(PassTime { name, ms });
            }
            times
        };
        let mut p = Profiler::default();
        // A device that answers nothing says so by staying empty.
        p.record_gpu(None);
        assert_eq!(p.gpu_passes(), []);
        assert!(!p.report().contains("on the gpu"));
        for _ in 0..200 {
            p.record_gpu(Some(timing(&[("Shadows", 2.0), ("Scene", 6.0)], 8.0)));
        }
        let rows = p.gpu_passes();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Shadows", "the renderer's own order");
        assert_eq!(rows[1].name, "Scene");
        assert!((rows[1].avg - 6.0).abs() < 0.01);
        assert!((p.gpu_total().avg - 8.0).abs() < 0.01);
        let report = p.report();
        assert!(report.contains("-- on the gpu --"));
        assert!(report.contains("GPU total"));
        // One pass stops being recorded: its row leaves, the other stays.
        p.record_gpu(Some(timing(&[("Scene", 4.0)], 4.0)));
        let rows = p.gpu_passes();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Scene");
        assert!((rows[0].last - 4.0).abs() < 1e-4);
        // Paused, and a frame whose readback is still out: nothing moves.
        p.paused = true;
        p.record_gpu(Some(timing(&[("Scene", 99.0)], 99.0)));
        assert!((p.gpu_passes()[0].last - 4.0).abs() < 1e-4);
        p.paused = false;
        p.record_gpu(None);
        assert!((p.gpu_passes()[0].last - 4.0).abs() < 1e-4);
        p.clear();
        assert_eq!(p.gpu_passes(), []);
        assert_eq!(p.gpu_total(), Summary::default());
    }

    #[test]
    fn network_figures_keep_a_bounded_history() {
        let mut p = Profiler::default();
        assert!(p.net_latest().is_none());
        for i in 0..(HISTORY + 5) {
            #[allow(clippy::cast_precision_loss)]
            p.record_net(NetSample {
                mode: "client",
                rtt_ms: i as f32,
                ..NetSample::default()
            });
        }
        assert_eq!(p.net_samples().count(), HISTORY);
        let rtt = p.net_summary(|s| s.rtt_ms);
        #[allow(clippy::cast_precision_loss)]
        let last = (HISTORY + 4) as f32;
        assert!((rtt.last - last).abs() < 1e-3 && (rtt.max - last).abs() < 1e-3);
        assert_eq!(p.net_rows()[0].1 .0, format!("{last:.0} ms"));
        assert_eq!(net_status(p.net_latest().unwrap()), "Joined · 0 players");
        let relayed = NetSample {
            mode: "hosting",
            code: Some("ABCD-12".into()),
            players: vec![(1, "Ann".into(), 0.0)],
            ..NetSample::default()
        };
        assert_eq!(
            net_status(&relayed),
            "Hosting · join code ABCD-12 · 1 player"
        );
        p.paused = true;
        p.record_net(NetSample::default());
        assert_eq!(p.net_latest().unwrap().mode, "client");
        p.clear();
        assert!(p.net_latest().is_none());
        assert_eq!(bytes(840.0), "840 B");
        assert_eq!(rate(1234.0), "1.2 KB/s");
        assert_eq!(bytes(2_500_000.0), "2.50 MB");
    }

    #[test]
    fn scale_steps_through_frame_budgets() {
        let mut p = Profiler::default();
        assert!((p.scale_ms() - 1000.0 / 60.0).abs() < 1e-3);
        p.record(sample(20.0));
        assert!((p.scale_ms() - 2000.0 / 60.0).abs() < 1e-3);
        p.record(sample(50.0));
        assert!((p.scale_ms() - 4000.0 / 60.0).abs() < 1e-3);
    }
}
