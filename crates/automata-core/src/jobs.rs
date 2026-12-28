//! A small job system: work split into chunks, run on several threads, and
//! given back in the order the chunks were asked for.
//!
//! It is the foundation for running a frame's scene systems in parallel. A
//! system that reads the world and writes its own output — encoding the draw
//! list, resolving the transform chains of independent hierarchies — can hand
//! its work to [`map_chunks`] and get the pieces back in world order, so the
//! result is identical to the single-threaded one, frame after frame.
//!
//! There is no dependency, no `unsafe` (the threads are scoped, so a job can
//! borrow the frame's data) and no unbounded queue: the items are cut into
//! chunks up front and the threads take the next chunk from a counter, which
//! is enough for the handful of long jobs a frame has.
//!
//! ```
//! use automata_core::jobs;
//!
//! let squares = jobs::map_chunks(&[1, 2, 3, 4], 2, |chunk| {
//!     chunk.iter().map(|n| n * n).collect::<Vec<_>>()
//! });
//! assert_eq!(squares, vec![vec![1, 4], vec![9, 16]]);
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// How many jobs run at once: the cores this machine gives us, never zero.
#[must_use]
pub fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// Runs `job` on every chunk of `items` and returns the results in chunk
/// order: `items.chunks(chunk)` decides the pieces, and a `chunk` of 0 means
/// one item per chunk.
///
/// The output is the same however many cores run it, so a caller can keep
/// ordering (and with it determinism) while spreading the work out. With one
/// usable core the work runs inline.
pub fn map_chunks<T, R>(items: &[T], chunk: usize, job: impl Fn(&[T]) -> R + Sync) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    let chunk = chunk.max(1);
    let chunks = items.len().div_ceil(chunk);
    let threads = workers().min(chunks);
    if threads <= 1 {
        return sequentially(items, chunk, job);
    }

    // One slot per chunk: a thread writes its result and moves on, and the
    // slots are read back in order once the scope joins.
    let slots: Mutex<Vec<Option<R>>> = Mutex::new((0..chunks).map(|_| None).collect());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= chunks {
                    break;
                }
                let start = index * chunk;
                let end = (start + chunk).min(items.len());
                let result = job(&items[start..end]);
                let mut slots = slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                slots[index] = Some(result);
            });
        }
    });

    let slots = slots
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    slots
        .into_iter()
        .map(|result| result.expect("every chunk ran"))
        .collect()
}

/// The same chunks and the same order as [`map_chunks`], on the calling
/// thread: what a job does when there is one core, and what the parallel
/// version is tested against.
pub fn sequentially<T, R>(items: &[T], chunk: usize, job: impl Fn(&[T]) -> R) -> Vec<R> {
    items.chunks(chunk.max(1)).map(job).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn results_come_back_in_chunk_order() {
        let items: Vec<u32> = (0..10).collect();
        let squared = map_chunks(&items, 3, |chunk| {
            chunk.iter().map(|n| n * n).collect::<Vec<_>>()
        });
        assert_eq!(
            squared,
            vec![vec![0, 1, 4], vec![9, 16, 25], vec![36, 49, 64], vec![81]]
        );
    }

    #[test]
    fn nothing_to_do_is_no_chunks() {
        let empty: [u8; 0] = [];
        assert!(map_chunks(&empty, 4, |chunk| chunk.len()).is_empty());
    }

    #[test]
    fn a_chunk_of_zero_is_one_item() {
        let items: Vec<u8> = (0..3).collect();
        assert_eq!(map_chunks(&items, 0, |chunk| chunk.len()), vec![1, 1, 1]);
    }

    #[test]
    fn more_chunks_than_cores_still_line_up() {
        let items: Vec<u64> = (0..97).collect();
        let parallel = map_chunks(&items, 1, |chunk| chunk[0]);
        let single = sequentially(&items, 1, |chunk| chunk[0]);
        assert_eq!(parallel, single);
        assert_eq!(parallel.len(), 97);
    }

    #[test]
    fn one_thread_gives_the_same_answer() {
        let items: Vec<u64> = (0..100).collect();
        let parallel = map_chunks(&items, 7, |chunk| chunk.iter().sum::<u64>());
        let single = sequentially(&items, 7, |chunk| chunk.iter().sum::<u64>());
        assert_eq!(parallel, single);
    }

    #[test]
    fn spreads_the_work_over_the_cores() {
        // Eight equal jobs: with more than one core they have to finish in
        // two thirds of the time, with one there is nothing to spread.
        if workers() < 2 {
            return;
        }
        let items: Vec<u32> = (0..8).collect();
        let started = Instant::now();
        let single = sequentially(&items, 1, burn);
        let one_at_a_time = started.elapsed();
        let started = Instant::now();
        let spread = map_chunks(&items, 1, burn);
        let at_once = started.elapsed();
        assert_eq!(spread, single);
        assert!(
            at_once * 3 < one_at_a_time * 2,
            "eight jobs took {at_once:?} at once and {one_at_a_time:?} one at a time"
        );
    }

    /// Arithmetic a chunk can be timed on.
    fn burn(chunk: &[u32]) -> u64 {
        let mut acc = chunk.iter().copied().map(u64::from).sum::<u64>();
        for _ in 0..200_000 {
            acc = acc.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            std::hint::black_box(acc);
        }
        acc
    }
}
