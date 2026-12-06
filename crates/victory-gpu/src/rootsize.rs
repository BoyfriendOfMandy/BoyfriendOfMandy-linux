//! The sizes of root shader resource views, as the engine's setters store
//! them (`VICTORY_ROOT_SIZE=<file>`, `victory_loader::root_size_hook`).
//!
//! The title binds a root view by address alone, so the layer takes it as
//! all that is left of its buffer and brings all of that up to date for
//! every draw (`draw.rs`: `root_view`, `root_srv_table`). Mesh vertex streams
//! sit in buffers that run on for megabytes past them. The engine knows the
//! size: its setter stores it in the recording context before the bind.
//!
//! **Looked up by address, graphics only.** Every graphics setter call
//! records the size it stored for the address it stored; a graphics root
//! view bind at that address takes the largest size ever recorded for it.
//! Compute binds stay unsized.
//!
//! *Tried first and dropped (2026-12-06, do not try again here):* larp's
//! rule, "carried, not looked up" (`crates/larp-gpu/src/rootsize.rs`): the
//! size kept for the thread that ran the setter and taken by the next bind
//! of that address on that thread. In this layer it never matched once
//! (runs rootsize-1..3: 15–34k setter calls a second, 0 binds sized): the
//! engine's setter runs on one thread and the binds come later from other
//! threads (the list threads), so a thread-local size is always stored over
//! before a bind on its thread. The stored address is the one bound (the
//! setter adds 0x4_0000_0000 to what it is given); sizes seen 0x7e520 to
//! 0xff200.
//!
//! *The risk of the lookup* (why larp left it): a bind the setters never
//! made can take a size an earlier view at that address had, and a buffer
//! reused at an address with a larger view would be refreshed short. The
//! largest size seen per address and graphics only narrow that; the log
//! counts addresses stored with differing sizes. If geometry goes stale
//! (meshes without bodies, exploded triangles) with this on, the lookup is
//! the cause: record it below and drop the idea.
//!
//! **What it changes.** Only how much is brought up to date: the bytes
//! asked of the guards and copied stop at the size. The view itself still
//! runs to the copy's end, as before.

use std::collections::HashMap;
use std::sync::Mutex;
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

/// Graphics views: address as stored by the setter, the largest size stored
/// for it.
static SIZES: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
/// ponytail: unbounded until this many addresses, then started over; an LRU if it ever fills in a run.
const MAX_ADDRESSES: usize = 1 << 20;

/// Counts since the last report.
static LEARNED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static SIZED: AtomicU64 = AtomicU64::new(0);
static UNSIZED: AtomicU64 = AtomicU64::new(0);
static GREW: AtomicU64 = AtomicU64::new(0);
static SHRANK: AtomicU64 = AtomicU64::new(0);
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

/// Runs the setter as it was, then records what it stored in the context.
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
    LEARNED[i].fetch_add(1, Relaxed);
    if !compute {
        // SAFETY: the context's two fields the sites file names, just written
        // by the setter.
        let (stored, size) = unsafe {
            (
                std::ptr::read_unaligned((context + ADDRESS_AT[i].load(Relaxed)) as *const u64),
                u64::from(std::ptr::read_unaligned(
                    (context + SIZE_AT[i].load(Relaxed)) as *const u32,
                )),
            )
        };
        if stored != 0 && size != 0 {
            record(stored, size);
        }
    }
    report();
    out
}

fn record(address: u64, size: u64) {
    let mut sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    let sizes = sizes.get_or_insert_with(HashMap::new);
    if sizes.len() >= MAX_ADDRESSES {
        sizes.clear();
    }
    let known = sizes.entry(address).or_insert(size);
    if size > *known {
        GREW.fetch_add(1, Relaxed);
        *known = size;
    } else if size < *known {
        SHRANK.fetch_add(1, Relaxed);
    }
}

/// The size for a root view bind of the kind at `address`: the largest a
/// graphics setter stored for it; `u64::MAX` (no limit) for compute, without
/// the hooks, or for an address no setter stored.
pub(crate) fn take(compute: bool, address: u64) -> u64 {
    if !ON.load(Relaxed) {
        return u64::MAX;
    }
    let size = if compute {
        None
    } else {
        let sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
        sizes.as_ref().and_then(|s| s.get(&address).copied())
    };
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
    let addresses = SIZES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(0, HashMap::len);
    let mb = |b: u64| b as f64 / 1048576.0;
    tracing::info!(
        "root sizes (VICTORY_ROOT_SIZE, by address), this window: setter calls {} graphics {} compute, \
         binds sized {} unsized {}; addresses stored again larger {} smaller {}; {} addresses known; \
         refreshed {:.1} MB, spared {:.1} MB",
        LEARNED[0].swap(0, Relaxed),
        LEARNED[1].swap(0, Relaxed),
        SIZED.swap(0, Relaxed),
        UNSIZED.swap(0, Relaxed),
        GREW.swap(0, Relaxed),
        SHRANK.swap(0, Relaxed),
        addresses,
        mb(ASKED.swap(0, Relaxed)),
        mb(SPARED.swap(0, Relaxed)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graphics_bind_takes_the_largest_size_stored_for_its_address() {
        ON.store(true, Relaxed);
        record(0x8_1000, 256);
        record(0x8_1000, 512);
        record(0x8_1000, 128);
        assert_eq!(take(false, 0x8_1000), 512);
        assert_eq!(
            take(false, 0x8_1000),
            512,
            "not used up: any thread, any number of binds"
        );
        assert_eq!(take(false, 0x8_2000), u64::MAX);
        assert_eq!(take(true, 0x8_1000), u64::MAX, "compute stays unsized");
        assert_eq!(cut(4096, 512), 512);
        assert_eq!(cut(100, 512), 100);
        assert_eq!(cut(4096, u64::MAX), 4096);
    }
}
