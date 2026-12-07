//! The address destinations of the storage reads the layer serves, from
//! their enqueue to their end, for the layer's allocator in the streaming
//! pager's place (`VICTORY_PAGER=1`; victory-gpu `pager`): a block the title
//! gives back while a read still writes it rests until the read is done, as
//! the title's pager counts a block's users from a read's enqueue to its
//! batch's poll. Adapted from the larp project's
//! `dstorage::destination_in_flight` (GPL-3.0, as this program is).
//!
//! Kept only once the group is placed ([`track`], before the title runs);
//! without it every call here is one relaxed load.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Ranges by start address (several reads may name the same start), and
/// the longest ever held, which bounds a look for ranges that meet another.
#[derive(Debug, Default)]
pub(crate) struct Destinations {
    by_start: BTreeMap<usize, Vec<usize>>,
    longest: usize,
}

impl Destinations {
    /// A read now names `[at, at + len)`.
    pub(crate) fn add(&mut self, at: usize, len: usize) {
        if len == 0 {
            return;
        }
        self.by_start.entry(at).or_default().push(len);
        self.longest = self.longest.max(len);
    }

    /// A read that named `[at, at + len)` ended (or was dropped unrun);
    /// false if none was held.
    pub(crate) fn remove(&mut self, at: usize, len: usize) -> bool {
        let Some(lens) = self.by_start.get_mut(&at) else { return false };
        let Some(i) = lens.iter().position(|&n| n == len) else { return false };
        lens.swap_remove(i);
        if lens.is_empty() {
            self.by_start.remove(&at);
        }
        true
    }

    /// Whether a held read writes any of `[at, at + len)`.
    pub(crate) fn meets(&self, at: usize, len: usize) -> bool {
        let end = at.saturating_add(len.max(1));
        self.by_start
            .range(at.saturating_sub(self.longest)..end)
            .any(|(&start, lens)| lens.iter().any(|&n| start.saturating_add(n) > at))
    }
}

static ON: AtomicBool = AtomicBool::new(false);
static INDEX: Mutex<Destinations> = Mutex::new(Destinations { by_start: BTreeMap::new(), longest: 0 });

fn index() -> std::sync::MutexGuard<'static, Destinations> {
    INDEX.lock().unwrap_or_else(|e| e.into_inner())
}

/// The allocator in the pager's place asks from now on (before the title
/// runs, so that every read is held from its enqueue).
pub(crate) fn track() {
    ON.store(true, Relaxed);
}

/// A read naming `[at, at + len)` was enqueued: held here, and with the build plan's mip handles (part A3, victory-gpu
/// `mips`) a read into a handle's buffer holds the buffer's memory to its end (one load without a buffer).
pub(crate) fn enqueued(at: usize, len: usize) {
    victory_gpu::mips::enqueued(at, len);
    if ON.load(Relaxed) {
        index().add(at, len);
    }
}

/// A read naming `[at, at + len)` ran (`ok`: its bytes are there) and is ended: with the build plan's textures by
/// events (part A3, victory-gpu `texevents`), a read that wrote its destination is an event of the textures there
/// (one load without the part).
pub(crate) fn finished(at: usize, len: usize, ok: bool) {
    if ok {
        victory_gpu::texevents::storage_read(at, len);
    }
    // (A read into a mip handle's buffer lands there, part A3.)
    victory_gpu::mips::finished(at, len, ok);
    forget(at, len);
}

/// A read naming `[at, at + len)` was dropped unrun: it holds its destination no more.
pub(crate) fn ended(at: usize, len: usize) {
    victory_gpu::mips::ended(at, len);
    forget(at, len);
}

/// A read naming `[at, at + len)` ended, whether it ran or not.
fn forget(at: usize, len: usize) {
    if ON.load(Relaxed) {
        index().remove(at, len);
    }
}

/// Whether a storage read the layer serves, not finished, writes any of
/// `[at, at + len)`.
pub fn in_flight(at: usize, len: usize) -> bool {
    ON.load(Relaxed) && index().meets(at, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_held_from_its_enqueue_to_its_end() {
        let mut d = Destinations::default();
        d.add(0x1000, 0x100);
        assert!(d.meets(0x1000, 1));
        assert!(d.meets(0x10FF, 1));
        assert!(d.meets(0x0F00, 0x101), "a range that ends in it");
        assert!(!d.meets(0x1100, 0x100), "the range after it");
        assert!(!d.meets(0x0F00, 0x100), "the range before it");
        assert!(d.remove(0x1000, 0x100));
        assert!(!d.meets(0x1000, 0x100));
        assert!(!d.remove(0x1000, 0x100), "nothing held twice");
    }

    #[test]
    fn two_reads_of_one_start_are_held_apart() {
        let mut d = Destinations::default();
        d.add(0x1000, 0x100);
        d.add(0x1000, 0x10);
        assert!(d.remove(0x1000, 0x100));
        assert!(d.meets(0x1000, 1), "the short one still writes");
        assert!(!d.meets(0x1010, 0x10), "past the short one");
        assert!(d.remove(0x1000, 0x10));
        assert!(d.by_start.is_empty());
    }

    /// A long read that starts far below the range asked is found (the look
    /// goes back as far as the longest read held), and a short one there is
    /// not (negative control).
    #[test]
    fn a_long_read_from_far_below_is_found() {
        let mut d = Destinations::default();
        d.add(0x10_0000, 0x40_0000);
        d.add(0x20_0000, 0x10);
        assert!(d.meets(0x48_0000, 0x1000));
        assert!(!d.meets(0x50_0000, 0x1000));
        let mut short = Destinations::default();
        short.add(0x10_0000, 0x10);
        short.add(0x40_0000, 0x10);
        assert!(!short.meets(0x20_0000, 0x1000));
    }

    #[test]
    fn empty_ranges_are_never_held_and_the_top_of_memory_is_no_overflow() {
        let mut d = Destinations::default();
        d.add(0x1000, 0);
        assert!(!d.meets(0x1000, 1));
        d.add(usize::MAX - 0x10, 0x10);
        assert!(d.meets(usize::MAX - 1, 5));
    }
}
