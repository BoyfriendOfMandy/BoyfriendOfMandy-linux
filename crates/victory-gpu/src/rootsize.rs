//! The sizes of root shader resource views, as the engine's setters store
//! them (`VICTORY_ROOT_SIZE=<file>`, `victory_loader::root_size_hook`).
//!
//! The title binds a root view by address alone, so the layer takes it as
//! all that is left of its buffer and brings all of that up to date for
//! every draw (`draw.rs`: `root_view`, `root_srv_table`). Mesh vertex streams
//! sit in buffers that run on for megabytes past them. The engine knows the
//! size: its setter stores it in the recording context before the bind.
//!
//! **Carried, not looked up** (larp's rule, `crates/larp-gpu/src/rootsize.rs`,
//! GPL-3.0): what a setter stored is kept for the thread that ran it and its
//! kind (graphics or compute), and the next root view bind of that kind on
//! that thread takes it if it binds that very address; it is then used up.
//! An address-to-size map gave sizes to binds the setters never saw.
//!
//! **What it changes.** Only how much is brought up to date: the bytes
//! asked of the guards and copied stop at the size. The view itself still
//! runs to the copy's end, as before. It assumes a shader reads no further
//! than the engine's size (larp: sizes seen reach 0.58 MB). If one did, the
//! bytes past it would stay as an earlier refresh left them: stale
//! geometry, which is what to look for in a run with it on.

use std::cell::Cell;
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed},
};
use std::time::Instant;

static ON: AtomicBool = AtomicBool::new(false);
/// What runs each setter as it was (graphics, compute), set by the detour.
pub static ORIGINAL: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static ADDRESS_AT: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static SIZE_AT: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

thread_local! {
    /// Per kind: (address, size) the setter last stored on this thread and no
    /// bind has taken yet; address 0 for none.
    static SET: [Cell<(u64, u64)>; 2] = const { [Cell::new((0, 0)), Cell::new((0, 0))] };
}

/// Counts since the last report: setter calls, sized binds, unsized binds,
/// sizes stored over before a bind took them, bytes not asked thanks to a
/// size, bytes asked with one.
static LEARNED: AtomicU64 = AtomicU64::new(0);
static SIZED: AtomicU64 = AtomicU64::new(0);
static UNSIZED: AtomicU64 = AtomicU64::new(0);
static UNCONSUMED: AtomicU64 = AtomicU64::new(0);
static SPARED: AtomicU64 = AtomicU64::new(0);
static ASKED: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

type Setter = unsafe extern "win64" fn(usize, u64, u64) -> u64;

/// The handler for a setter of the kind (`compute`).
pub fn handler(compute: bool) -> usize {
    if compute {
        compute_setter as Setter as usize
    } else {
        graphics_setter as Setter as usize
    }
}

/// A setter of the kind was detoured: its context stores the address at
/// `address_at` and the size (a dword) at `size_at`. Turns sizes on.
pub fn placed(compute: bool, address_at: usize, size_at: usize) {
    let i = usize::from(compute);
    ADDRESS_AT[i].store(address_at, Relaxed);
    SIZE_AT[i].store(size_at, Relaxed);
    ON.store(true, Relaxed);
}

unsafe extern "win64" fn graphics_setter(context: usize, address: u64, size: u64) -> u64 {
    // SAFETY: called by the title in place of its setter, with its arguments.
    unsafe { learn(false, context, address, size) }
}

unsafe extern "win64" fn compute_setter(context: usize, address: u64, size: u64) -> u64 {
    // SAFETY: as above.
    unsafe { learn(true, context, address, size) }
}

/// Runs the setter as it was, then keeps what it stored in the context.
///
/// # Safety
/// The title's call of the setter: `context` is its live recording context.
unsafe fn learn(compute: bool, context: usize, address: u64, size: u64) -> u64 {
    let i = usize::from(compute);
    // SAFETY: the detour stored the original before the first call could
    // reach here; it has the setter's signature.
    let original: Setter =
        unsafe { std::mem::transmute::<usize, Setter>(ORIGINAL[i].load(Acquire)) };
    let out = unsafe { original(context, address, size) };
    // SAFETY: the context's two fields the sites file names, just written by
    // the setter on this thread.
    let (stored, size) = unsafe {
        (
            std::ptr::read_unaligned((context + ADDRESS_AT[i].load(Relaxed)) as *const u64),
            u64::from(std::ptr::read_unaligned(
                (context + SIZE_AT[i].load(Relaxed)) as *const u32,
            )),
        )
    };
    let before = SET.with(|s| s[i].replace((stored, size)));
    if before.0 != 0 {
        UNCONSUMED.fetch_add(1, Relaxed);
    }
    LEARNED.fetch_add(1, Relaxed);
    report();
    out
}

/// The size for a root view bind of the kind at `address` on this thread,
/// used up; `u64::MAX` (no limit) when the setters are not hooked or did not
/// store this address.
pub(crate) fn take(compute: bool, address: u64) -> u64 {
    if !ON.load(Relaxed) {
        return u64::MAX;
    }
    let i = usize::from(compute);
    let size = SET.with(|s| {
        let (a, size) = s[i].get();
        if a == address && a != 0 {
            s[i].set((0, 0));
            Some(size)
        } else {
            None
        }
    });
    report();
    match size {
        Some(size) => {
            SIZED.fetch_add(1, Relaxed);
            size
        }
        None => {
            UNSIZED.fetch_add(1, Relaxed);
            u64::MAX
        }
    }
}

/// How much of `left` bytes to bring up to date for a view of `size`
/// ([`take`]); counts what the size spared.
pub(crate) fn cut(left: u64, size: u64) -> u64 {
    if size == u64::MAX {
        return left;
    }
    let len = left.min(size);
    SPARED.fetch_add(left - len, Relaxed);
    ASKED.fetch_add(len, Relaxed);
    len
}

/// Once a second at most, the counts since the last report.
fn report() {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_secs();
    let last = LAST.load(Relaxed);
    if now <= last || LAST.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let mb = |b: u64| b as f64 / 1048576.0;
    tracing::info!(
        "root sizes (VICTORY_ROOT_SIZE), this window: {} setter calls, binds sized {} unsized {}, {} sizes stored over \
         before a bind; refreshed {:.1} MB, spared {:.1} MB",
        LEARNED.swap(0, Relaxed),
        SIZED.swap(0, Relaxed),
        UNSIZED.swap(0, Relaxed),
        UNCONSUMED.swap(0, Relaxed),
        mb(ASKED.swap(0, Relaxed)),
        mb(SPARED.swap(0, Relaxed)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_size_goes_to_the_next_bind_of_that_address_only() {
        ON.store(true, Relaxed);
        SET.with(|s| s[0].set((0x1000, 256)));
        assert_eq!(take(false, 0x2000), u64::MAX);
        assert_eq!(take(true, 0x1000), u64::MAX);
        assert_eq!(take(false, 0x1000), 256);
        assert_eq!(take(false, 0x1000), u64::MAX);
        assert_eq!(cut(4096, 256), 256);
        assert_eq!(cut(100, 256), 100);
        assert_eq!(cut(4096, u64::MAX), 4096);
    }
}
