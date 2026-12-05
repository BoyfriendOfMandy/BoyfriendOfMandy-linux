//! Counters many threads add to and one reads now and then, kept a cache line apart by thread.
//!
//! A plain shared array of counters is one or two cache lines that every adding thread takes in turn: on the
//! eight translating threads, an add per indirect execution (about 3,800 a frame) passes those lines back and
//! forth (independent audit, section 5 item 8; item 9 the same for each piece landed). Here each thread adds
//! to a stripe of its own, chosen once per thread, and the reader sums the stripes. The totals are the same;
//! only who owns the line changes.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Stripes: more than the threads that add at once (eight translating, eight landing), fewer than would make
/// the reader's sum costly.
const STRIPES: usize = 16;

#[repr(align(64))]
struct Line<const N: usize>([AtomicU64; N]);

/// `N` counters, striped by thread.
pub(crate) struct Striped<const N: usize> {
    stripes: [Line<N>; STRIPES],
}

impl<const N: usize> Striped<N> {
    pub(crate) const fn new() -> Self {
        Striped { stripes: [const { Line([const { AtomicU64::new(0) }; N]) }; STRIPES] }
    }

    /// Adds `n` to counter `which` on the calling thread's stripe.
    #[inline]
    pub(crate) fn add(&self, which: usize, n: u64) {
        self.stripes[stripe()].0[which].fetch_add(n, Ordering::Relaxed);
    }

    /// Each counter's total over the stripes, and every stripe set back to zero.
    pub(crate) fn take(&self) -> [u64; N] {
        std::array::from_fn(|i| self.stripes.iter().map(|s| s.0[i].swap(0, Ordering::Relaxed)).sum())
    }

    /// Counter `which`'s total now, left as it is.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn get(&self, which: usize) -> u64 {
        self.stripes.iter().map(|s| s.0[which].load(Ordering::Relaxed)).sum()
    }
}

/// The calling thread's stripe, chosen at its first add, round robin.
#[inline]
fn stripe() -> usize {
    thread_local! {
        static STRIPE: usize = {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            NEXT.fetch_add(1, Ordering::Relaxed) % STRIPES
        };
    }
    STRIPE.with(|s| *s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adds from many threads at once total exactly what a shared counter would, and a take empties them.
    #[test]
    fn adds_from_many_threads_total_as_one_counter() {
        static COUNTS: Striped<3> = Striped::new();
        std::thread::scope(|s| {
            for t in 0..24u64 {
                s.spawn(move || {
                    for i in 0..1000 {
                        COUNTS.add(0, 1);
                        COUNTS.add(1, t);
                        if i % 10 == 0 {
                            COUNTS.add(2, 2);
                        }
                    }
                });
            }
        });
        assert_eq!(COUNTS.get(0), 24_000);
        assert_eq!(COUNTS.take(), [24_000, (0..24).sum::<u64>() * 1000, 24 * 100 * 2]);
        assert_eq!(COUNTS.take(), [0, 0, 0]);
    }

    /// Each stripe is a cache line of its own.
    #[test]
    fn stripes_are_a_line_apart() {
        assert_eq!(std::mem::align_of::<Line<1>>(), 64);
        assert!(std::mem::size_of::<Line<12>>() >= 64);
    }
}
