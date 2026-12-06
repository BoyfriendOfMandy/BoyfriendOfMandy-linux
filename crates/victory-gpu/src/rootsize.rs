//! The sizes of root shader resource views, as the engine has them, and the
//! use of them (adapted from the larp project's `rootsize.rs`, GPL-3.0).
//!
//! The title binds a root view by address alone, so the layer took all that
//! is left of the view's copy from there and brought that up to date for
//! every bind (`draw.rs`, `root_srv_table` and `root_view`); Session T
//! measured about 95 % of those bytes never read. The engine's two setters
//! store the size beside the address before the bind; the loader hooks them
//! (victory-loader `root_sizes`) and hands on what each stored
//! ([`learned`]).
//!
//! **Carried, not looked up.** What a setter stored is kept for the thread
//! that ran it and for its kind (compute or graphics). The next root shader
//! resource view bind of that kind on that thread takes it if it binds that
//! very address, in the same frame or the next ([`bound`]); it is then used
//! up. An address-to-size map gave sizes to binds the setters never saw, in
//! larp's measurements (a builder's binds matched an address some other
//! view of another size once had).
//!
//! **What it is used for.** A view with a size is brought up to date for
//! exactly that many bytes ([`refresh_len`]); the view itself still runs to
//! its copy's end. Without one (no setter ran for it, another address,
//! another thread, a constant buffer, an unordered access view, the hooks
//! not placed) all that is left is brought up to date, as before.
//!
//! What it assumes: a shader reads no further than the engine's size. If one
//! does, the bytes past it stay as they were at an earlier refresh.
//! `VICTORY_ROOT_SIZES_OFF=1` (or `VICTORY_AB` naming it) brings back the
//! old way, for comparison.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

static HOOKED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// What the setters of each kind (graphics, compute) last stored on this
    /// thread and no bind has taken yet: (address, size, frame); address 0
    /// for none.
    static SET: [Cell<(u64, u64, u64)>; 2] = const { [Cell::new((0, 0, 0)), Cell::new((0, 0, 0))] };
}

/// Counts since the last line: setter calls, binds with a size, binds
/// without, bytes brought up to date by size, and the bytes all that was
/// left would have been.
static LEARNED: AtomicU64 = AtomicU64::new(0);
static SIZED: AtomicU64 = AtomicU64::new(0);
static UNSIZED: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(0);
static PRESENTS: AtomicU64 = AtomicU64::new(0);
/// Presents between lines.
const LINE_PRESENTS: u64 = 300;

/// The loader hooked the setters: binds take the sizes they store from now
/// on.
pub fn hooked() {
    HOOKED.store(true, Relaxed);
}

/// Whether sizes are used now: the setters hooked, and the comparison
/// switch (`VICTORY_ROOT_SIZES_OFF`, also by `VICTORY_AB`) not asking for
/// the old way.
#[cfg(windows)]
fn on() -> bool {
    HOOKED.load(Relaxed) && !crate::asked_for!("VICTORY_ROOT_SIZES_OFF")
}

#[cfg(not(windows))]
fn on() -> bool {
    HOOKED.load(Relaxed)
}

/// A setter of the compute kind (`compute`) or the graphics one stored
/// `address` for a bind to come on this thread, with the view's `size` in
/// bytes.
pub fn learned(compute: bool, address: u64, size: u64) {
    if address == 0 {
        return;
    }
    LEARNED.fetch_add(1, Relaxed);
    let frame = crate::frame::current();
    SET.with(|set| set[usize::from(compute)].set((address, size, frame)));
}

/// What `entry` (a kind's carried setter store) gives a bind of `address`
/// in frame `now`: its size if it is that address, stored this frame or the
/// last, with a size; the entry is then used up. 0 for none.
fn take(entry: &Cell<(u64, u64, u64)>, address: u64, now: u64) -> u64 {
    let (at, size, frame) = entry.get();
    if address == 0 || at != address || now.saturating_sub(frame) > 1 {
        return 0;
    }
    entry.set((0, 0, 0));
    size
}

/// The title bound a root shader resource view at `address`, of the compute
/// kind or the graphics one, on this thread: the size the engine's setter of
/// that kind stored for it (used up now), or 0 for none.
pub(crate) fn bound(compute: bool, address: u64) -> u64 {
    if !on() {
        return 0;
    }
    let now = crate::frame::current();
    let size = SET.with(|set| take(&set[usize::from(compute)], address, now));
    if size == 0 {
        UNSIZED.fetch_add(1, Relaxed);
    } else {
        SIZED.fetch_add(1, Relaxed);
    }
    size
}

/// The bytes to bring up to date for a root view with the engine's `size`
/// (0: none) where `left` bytes of its copy lie from its address on.
pub(crate) fn refresh_len(size: u64, left: u64) -> u64 {
    let len = if size == 0 { left } else { size.min(left) };
    if size != 0 {
        BYTES.fetch_add(len, Relaxed);
        LEFT.fetch_add(left, Relaxed);
    }
    len
}

/// The line, from the counts over `frames` frames.
fn line(frames: u64, learned: u64, sized: u64, unsized_: u64, bytes: u64, left: u64) -> String {
    let f = frames.max(1) as f64;
    format!(
        "root sizes (the engine's setters; VICTORY_ROOT_SIZES_OFF=1 for the old way), per frame: {:.0} setter \
         calls, {:.0} root view binds with a size, {:.0} without; {:.1} MB brought up to date by size where all \
         to the copy's end would be {:.1} MB",
        learned as f64 / f,
        sized as f64 / f,
        unsized_ as f64 / f,
        bytes as f64 / 1e6 / f,
        left as f64 / 1e6 / f
    )
}

/// The title presented: a line every [`LINE_PRESENTS`] presents while the
/// setters are hooked.
pub(crate) fn presented() {
    if !HOOKED.load(Relaxed) || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(LINE_PRESENTS) {
        return;
    }
    let text = line(
        LINE_PRESENTS,
        LEARNED.swap(0, Relaxed),
        SIZED.swap(0, Relaxed),
        UNSIZED.swap(0, Relaxed),
        BYTES.swap(0, Relaxed),
        LEFT.swap(0, Relaxed),
    );
    if on() {
        tracing::info!("{text}");
    } else {
        tracing::info!("{text} (sizes not used now: the old way)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bind_takes_the_size_stored_for_its_address_once() {
        let entry = Cell::new((0x1000, 0x300, 10));
        assert_eq!(take(&entry, 0x2000, 10), 0, "another address");
        assert_eq!(entry.get(), (0x1000, 0x300, 10), "kept for its own bind");
        assert_eq!(take(&entry, 0x1000, 10), 0x300);
        assert_eq!(take(&entry, 0x1000, 10), 0, "used up");
    }

    #[test]
    fn a_size_lasts_into_the_next_frame_and_no_further() {
        assert_eq!(take(&Cell::new((0x1000, 0x300, 10)), 0x1000, 11), 0x300);
        assert_eq!(take(&Cell::new((0x1000, 0x300, 10)), 0x1000, 12), 0);
        // A frame count that went back (it never does) is no gap.
        assert_eq!(take(&Cell::new((0x1000, 0x300, 10)), 0x1000, 9), 0x300);
    }

    #[test]
    fn a_null_bind_or_an_empty_entry_has_no_size() {
        assert_eq!(take(&Cell::new((0, 0, 0)), 0, 0), 0);
        assert_eq!(take(&Cell::new((0, 0, 0)), 0x1000, 0), 0);
    }

    #[test]
    fn the_kinds_and_the_threads_are_kept_apart() {
        HOOKED.store(true, Relaxed);
        learned(false, 0x5000, 0x80);
        learned(true, 0x5000, 0x40);
        let other = std::thread::spawn(|| bound(false, 0x5000)).join().unwrap();
        assert_eq!(other, 0, "another thread's bind takes nothing");
        assert_eq!(bound(true, 0x5000), 0x40);
        assert_eq!(bound(false, 0x5000), 0x80);
        assert_eq!(bound(false, 0x5000), 0);
        // A later store replaces an earlier one of its kind.
        learned(false, 0x6000, 0x10);
        learned(false, 0x7000, 0x20);
        assert_eq!(bound(false, 0x6000), 0);
        assert_eq!(bound(false, 0x7000), 0x20);
        // Null addresses are never stored.
        learned(true, 0, 0x99);
        assert_eq!(SET.with(|s| s[1].get()).0, 0);
    }

    #[test]
    fn a_sized_view_is_brought_up_to_date_for_its_size_within_its_copy() {
        assert_eq!(refresh_len(0, 6 << 20), 6 << 20, "no size: all that is left, as before");
        assert_eq!(refresh_len(0x300, 6 << 20), 0x300);
        assert_eq!(refresh_len(8 << 20, 6 << 20), 6 << 20, "never past the copy's end");
    }

    #[test]
    fn the_line_gives_per_frame_counts() {
        let text = line(300, 3000, 2700, 300, 300 * 2_000_000, 300 * 40_000_000);
        assert!(text.contains("10 setter calls, 9 root view binds with a size, 1 without"), "{text}");
        assert!(text.contains("2.0 MB brought up to date by size where all to the copy's end would be 40.0 MB"), "{text}");
        assert!(line(0, 0, 0, 0, 0, 0).contains("0 setter calls"));
    }
}
