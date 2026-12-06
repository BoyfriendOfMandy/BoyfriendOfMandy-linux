//! Descriptor heaps: zeroed memory, with handles that are plain addresses
//! (CPU and GPU alike, as on the console).
//!
//! Descriptor sizes: views 32 bytes and samplers 16, the size of RDNA 2's
//! image and sampler descriptors, so a title that copies descriptors itself
//! moves whole ones. Render target and depth views are ours alone; 128 bytes
//! leaves room for whatever stride a title assumes.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::gates::{Shared, SharedRead, SharedWrite};
use crate::object::{self, DESCRIPTOR_HEAP, E_INVALIDARG, HRESULT, Iid, Object, Table, This, guid};
use crate::resource::{Memory, PAGEABLE_IIDS};

#[cfg(windows)]
pub(crate) mod blocks;
#[cfg(windows)]
pub(crate) mod host;
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) mod census;
/// Described tables turned into host slots (build plan part B1, `VICTORY_TABLES`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod stage;

thread_local! {
    /// Set while this thread runs the pass over textures picked by index
    /// (`crate::draw::State::heap_textures`): its waits for the locks below
    /// are counted apart from other threads' ([`LOCK_WAITS`]).
    pub(crate) static IN_TEXTURE_PASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Nanoseconds threads waited for a lock another thread held, since the
/// last 5-second line: the queue of textures picked by index's
/// (`host::TextureQueue`) by the texture pass's thread and by the others
/// (the threads that note slot writes in it), then the table of views'
/// ([`ViewTable`]) likewise. Only waits are counted: a lock taken at once costs
/// nothing here (`try_lock` first).
pub(crate) static LOCK_WAITS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// A wait for lock `which` (0: the texture queue's, 1: the views table's)
/// that began at `started` is over: counted in [`LOCK_WAITS`].
pub(crate) fn waited(which: usize, started: std::time::Instant) -> u64 {
    let other = usize::from(!IN_TEXTURE_PASS.get());
    let ns = started.elapsed().as_nanos() as u64;
    LOCK_WAITS[2 * which + other].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    ns
}

/// The places that take the lock of the queue of textures picked by index
/// (`host::TextureQueue`), counted apart in [`QUEUE_LOCK`].
pub(crate) mod queue_site {
    /// The pass asks what is known of a slot, or tells what came of it.
    pub(crate) const TELL: usize = 0;
    /// The pass takes the slots due and the queue's counts.
    pub(crate) const DUE: usize = 1;
    /// Slots made due by memory mapped, unmapped or written, by room on
    /// the card again, by levels waiting for it.
    pub(crate) const MADE_DUE: usize = 2;
    /// A slot's record made, copied in or made by a draw or the pass: the
    /// slot queued, kept, or taken out.
    pub(crate) const WRITE: usize = 3;
    /// A draw read the slot through a table: taken out.
    pub(crate) const TABLE: usize = 4;
    /// Slots made stale by a newer view of other memory: taken out.
    pub(crate) const STALE: usize = 5;
    /// Anything else (counts for the lines, the bakes' news).
    pub(crate) const OTHER: usize = 6;
    pub(crate) const COUNT: usize = 7;
}

/// Since the last 5-second line, by [`queue_site`]: the times the texture
/// queue's lock was taken; the nanoseconds threads waited for it; the
/// nanoseconds it was held by the places that hold it for many slots at a
/// time (the slots due, slots made due, stale views); and the times it was
/// not taken because what was asked would have changed nothing
/// (`host::QueueMarks`).
pub(crate) static QUEUE_LOCK: [[std::sync::atomic::AtomicU64; queue_site::COUNT]; 4] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; queue_site::COUNT] }; 4];

const HEAP_IIDS: [Iid; 4] = [
    guid(
        0x8efb471d,
        0x616c,
        0x4f49,
        [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapDesc {
    kind: u32,
    count: u32,
    flags: u32,
    nodes: u32,
}

/// Newer titles (the title) pass the description followed by
/// memory of their own for the descriptors: an address and its size in
/// bytes, or a null address to have the heap allocate (inferred from the
/// title's call sites; older titles pass the plain description).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Placement {
    address: u64,
    size: u64,
}

#[repr(C)]
pub(crate) struct Heap {
    object: Object,
    desc: HeapDesc,
    /// The first descriptor: in `memory`, or in the title's own memory.
    pub(crate) start: u64,
    memory: Option<Memory>,
    /// Shader-visible view and sampler heaps get a host heap with the same
    /// descriptor order when a draw first uses them (decision 0007, step
    /// 3); slots written before wait in `pending`.
    #[cfg(windows)]
    host: std::sync::OnceLock<Option<host::HostHeap>>,
    #[cfg(windows)]
    pending: std::sync::Mutex<Vec<u32>>,
    /// Changed pages of a placed shader-visible heap. Some titles copy
    /// descriptor records into it as bytes, without a descriptor API call.
    #[cfg(windows)]
    written: Option<crate::watch::Tracked>,
}

pub(crate) fn heap<'a>(this: This) -> &'a Heap {
    // SAFETY: called from descriptor heap methods only.
    unsafe { &*this.cast::<Heap>() }
}

impl Heap {
    /// Whether this is a sampler heap.
    pub(crate) fn samplers(&self) -> bool {
        self.desc.kind == SAMPLERS
    }

    /// The host heap, made on first use from what the title wrote so far.
    /// Made late because a host view heap the size of the title's
    /// costs over 100 MB of commit, which its boot needs for its page pool.
    #[cfg(windows)]
    pub(crate) fn host(&self) -> Option<&host::HostHeap> {
        if let Some(h) = self.host.get() {
            return h.as_ref();
        }
        if self.desc.flags & SHADER_VISIBLE == 0 || !matches!(self.desc.kind, VIEWS_KIND | SAMPLERS)
        {
            return None;
        }
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        // A recorder can take the fast path as soon as the OnceLock is
        // initialized. Publish only after replaying the queued writes.
        self.host
            .get_or_init(|| {
                let step = u64::from(increment(self.desc.kind)?);
                let mut h = host::HostHeap::new(self.samplers(), self.desc.count)?;
                {
                    let mut batch = host::QueueFlusher::new_unpublished(&mut h);
                    for i in pending.drain(..) {
                        batch.mirror(i, self.start + u64::from(i) * step, false);
                    }
                }
                Some(h)
            })
            .as_ref()
    }

    /// The handle of descriptor `index` of this heap.
    #[cfg(windows)]
    pub(crate) fn handle(&self, index: u32) -> Option<u64> {
        let step = u64::from(increment(self.desc.kind)?);
        (index < self.desc.count).then(|| self.start + u64::from(index) * step)
    }

    /// The descriptor index of `handle` in this heap, if it lies in it.
    pub(crate) fn index(&self, handle: u64) -> Option<u32> {
        let step = u64::from(increment(self.desc.kind)?);
        let at = handle.checked_sub(self.start)?;
        let index = at / step;
        (index < u64::from(self.desc.count)).then_some(index as u32)
    }
}

const VIEWS_KIND: u32 = 0;
const SAMPLERS: u32 = 1;
const SHADER_VISIBLE: u32 = 1;

/// Shader-visible heaps by address range, for mirroring descriptor writes:
/// start, end, heap.
#[cfg(windows)]
///
/// Held shared while a heap found here is used (by every thread that writes
/// descriptors, and by [`sync_heaps`]), alone only where heaps come and go.
static SHADER_HEAPS: std::sync::RwLock<Vec<(u64, u64, usize)>> = std::sync::RwLock::new(Vec::new());

/// Makes the host descriptor for what the title wrote at `handle`, if it
/// is in a shader-visible heap. Keeps `SHADER_HEAPS` locked for the duration
/// so `Heap::drop` cannot free the heap concurrently.
#[cfg(windows)]
fn mirror(handle: u64) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    let Some(&(_, _, at)) = heaps
        .iter()
        .find(|&&(start, end, _)| (start..end).contains(&handle))
    else {
        return;
    };
    // SAFETY: registered heaps stay alive until `Heap::drop`, which takes
    // the `SHADER_HEAPS` lock we hold here.
    let heap = unsafe { &*(at as *const Heap) };
    let Some(index) = heap.index(handle) else {
        return;
    };
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            host.mirror(index, handle, false);
        }
        return;
    }
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => pending.push(index),
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                host.mirror(index, handle, false);
            }
        }
    }
}

/// Mirrors `count` consecutive descriptors of stride `step` starting at `dst`,
/// hoisting the `SHADER_HEAPS` lookup when
/// `count > 1` and the range lies inside a single shader-visible heap.
#[cfg(windows)]
fn mirror_range(dst: u64, count: u32, step: u64) {
    if count == 0 {
        return;
    }
    if count == 1 {
        mirror(dst);
        return;
    }
    let Some(len) = u64::from(count).checked_mul(step) else {
        return;
    };
    let Some(range_end) = dst.checked_add(len) else {
        return;
    };
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    let mut overlaps = heaps.iter().filter(|&&(start, end, _)| dst < end && start < range_end);
    let Some(&(start, end, at)) = overlaps.next() else {
        return;
    };
    if dst < start || range_end > end || overlaps.next().is_some() {
        drop(heaps);
        for i in 0..u64::from(count) {
            mirror(dst + i * step);
        }
        return;
    };
    // SAFETY: registered heaps stay alive until `Heap::drop`, which takes
    // the `SHADER_HEAPS` lock we hold here.
    let heap = unsafe { &*(at as *const Heap) };
    let Some(first) = heap.index(dst) else {
        return;
    };
    let Some(heap_step) = increment(heap.desc.kind).map(u64::from) else {
        return;
    };
    if heap_step != step || dst - start != u64::from(first) * step {
        drop(heaps);
        for i in 0..u64::from(count) {
            mirror(dst + i * step);
        }
        return;
    }
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            for i in 0..count {
                let index = first + i;
                if index >= heap.desc.count {
                    break;
                }
                host.mirror(index, dst + u64::from(i) * step, false);
            }
        }
        return;
    }
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => {
            let avail = heap.desc.count.saturating_sub(first).min(count);
            pending.extend(first..first + avail);
        }
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                for i in 0..count {
                    let index = first + i;
                    if index >= heap.desc.count {
                        break;
                    }
                    host.mirror(index, dst + u64::from(i) * step, false);
                }
            }
        }
    }
}

/// Whether [`sync_heaps`] is done (`VICTORY_HEAP_SYNC=0`: not).
#[cfg(windows)]
fn sync_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HEAP_SYNC").is_none_or(|v| v != "0"))
}

/// Whether a submission's [`sync_heaps`] is done by a thread of its own
/// beside the rest of the preparing (`VICTORY_HEAP_SYNC_ASIDE=0`: in front of
/// it, as before).
///
/// It took 13 ms a frame of the submitting thread (session play-1125-0203:
/// 230 changed heap pages and 470,000 slots in 30 submissions). What it makes
/// are the host heap's descriptors, which the card reads: it has to be done
/// before the lists go to the queue, and nothing of the preparing looks at
/// them (what a draw reads through a table it made itself, when recorded).
#[cfg(windows)]
fn sync_aside() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| sync_on() && std::env::var_os("VICTORY_HEAP_SYNC_ASIDE").is_none_or(|v| v != "0"))
}

/// How long that thread waits for a submission before it makes a round of its
/// own (`VICTORY_HEAP_SYNC_EARLY=<ms>`, 4 if not given; `0`: none). The title
/// copies its records while it records, and the first submission of a frame
/// found all of them: 8 ms waited for (run cpu-2). A round made meanwhile
/// leaves it those written since.
#[cfg(windows)]
fn sync_early() -> Option<std::time::Duration> {
    static EVERY: std::sync::OnceLock<Option<std::time::Duration>> = std::sync::OnceLock::new();
    *EVERY.get_or_init(|| {
        let ms = std::env::var("VICTORY_HEAP_SYNC_EARLY").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(4u64);
        (ms > 0).then(|| std::time::Duration::from_millis(ms))
    })
}

/// The thread's work: rounds asked for, rounds done.
#[cfg(windows)]
static SYNC_ROUNDS: (std::sync::Mutex<(u64, u64)>, std::sync::Condvar) = (std::sync::Mutex::new((0, 0)), std::sync::Condvar::new());

/// [`sync_heaps`], begun; done when it is dropped (with [`sync_aside`]), or
/// when this returns.
#[cfg(windows)]
pub(crate) struct SyncedHeaps(Option<u64>);

#[cfg(windows)]
pub(crate) fn begin_sync_heaps() -> SyncedHeaps {
    if !sync_aside() {
        sync_heaps();
        return SyncedHeaps(None);
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    static THREAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    STARTED.call_once(|| {
        let made = std::thread::Builder::new().name("victory-heap-sync".into()).spawn(|| {
            crate::cores::keep_on_fast_cores("victory-heap-sync");
            // (The submitting thread waits for its rounds.)
            let mut priority = crate::cores::Priority::new();
            let rounds = || SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner());
            /// A round is over, however it ends.
            struct Over;
            impl Drop for Over {
                fn drop(&mut self) {
                    SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner()).1 += 1;
                    SYNC_ROUNDS.1.notify_all();
                }
            }
            // Between the rounds asked for, while submissions come.
            let mut last = std::time::Instant::now();
            loop {
                let mut r = rounds();
                let mut asked = r.0 != r.1;
                while !asked {
                    let Some(every) = sync_early().filter(|_| last.elapsed().as_millis() < 500) else {
                        r = SYNC_ROUNDS.1.wait(r).unwrap_or_else(|e| e.into_inner());
                        asked = r.0 != r.1;
                        continue;
                    };
                    let (back, over) = SYNC_ROUNDS.1.wait_timeout(r, every).unwrap_or_else(|e| e.into_inner());
                    r = back;
                    asked = r.0 != r.1;
                    if over.timed_out() {
                        break;
                    }
                }
                drop(r);
                priority.keep();
                let _over = asked.then(|| {
                    last = std::time::Instant::now();
                    Over
                });
                let _round =
                    crate::timeline::span(if asked { "the heaps' records, for a submission" } else { "the heaps' records, early" });
                let _ = std::panic::catch_unwind(sync_heaps);
            }
        });
        THREAD.store(made.is_ok(), std::sync::atomic::Ordering::Release);
    });
    if !THREAD.load(std::sync::atomic::Ordering::Acquire) {
        sync_heaps();
        return SyncedHeaps(None);
    }
    let mut rounds = SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner());
    rounds.0 += 1;
    let mine = rounds.0;
    drop(rounds);
    SYNC_ROUNDS.1.notify_all();
    SyncedHeaps(Some(mine))
}

/// [`begin_sync_heaps`] for a submission that needs round `mark` (one that
/// began after what it reads was written, `crate::heap_marks`): asked for if
/// it has not been. 0: as [`begin_sync_heaps`]. Ported from
/// Belobug/VIctory-Belobug-AMD 673be0e and a609a2f.
#[cfg(windows)]
pub(crate) fn begin_sync_heaps_after(mark: u64) -> SyncedHeaps {
    if mark == 0 || !sync_aside() {
        return begin_sync_heaps();
    }
    // (The thread is started by the first `begin_sync_heaps`.)
    let mut rounds = SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner());
    if rounds.1 == 0 && rounds.0 == 0 {
        drop(rounds);
        return begin_sync_heaps();
    }
    let asked = rounds.0 < mark;
    rounds.0 = rounds.0.max(mark);
    drop(rounds);
    use crate::heap_marks::{EARLY_ROUNDS, LATE_ROUNDS, STATS};
    if asked {
        SYNC_ROUNDS.1.notify_all();
        STATS[LATE_ROUNDS].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    } else {
        STATS[EARLY_ROUNDS].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    SyncedHeaps(Some(mark))
}

/// The number of a round of the heaps' records that begins after this call,
/// asked for if none is waiting to begin (at the title's submit: the round
/// runs while the submission waits in the line). 0 if the records are not
/// synced by a thread of their own (or it has not started yet).
#[cfg(windows)]
pub(crate) fn round_after_now() -> u64 {
    if !sync_aside() {
        return 0;
    }
    let mut rounds = SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner());
    if rounds.1 == 0 && rounds.0 == 0 {
        return 0;
    }
    let (round, ask) = crate::heap_marks::round_after(rounds.0, rounds.1);
    if ask {
        rounds.0 = round;
        drop(rounds);
        SYNC_ROUNDS.1.notify_all();
        crate::heap_marks::STATS[crate::heap_marks::ROUNDS_ASKED].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    round
}

/// The number of the first round that begins after this call, not asked for
/// ([`begin_sync_heaps_after`] asks for it if nobody did).
#[cfg(windows)]
pub(crate) fn round_mark() -> u64 {
    if !sync_aside() {
        return 0;
    }
    let rounds = SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner());
    if rounds.1 == 0 && rounds.0 == 0 {
        return 0;
    }
    rounds.0 + 1
}

/// Whether `[at, at + len)` touches the title memory of a placed
/// shader-visible heap of descriptors.
#[cfg(windows)]
pub(crate) fn in_shader_heap(at: usize, len: usize) -> bool {
    let (from, to) = (at as u64, at as u64 + len as u64);
    SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner()).iter().any(|&(start, end, _)| from < end && start < to)
}

#[cfg(windows)]
impl Drop for SyncedHeaps {
    fn drop(&mut self) {
        let Some(mine) = self.0 else {
            return;
        };
        let began = std::time::Instant::now();
        let mut rounds = SYNC_ROUNDS.0.lock().unwrap_or_else(|e| e.into_inner());
        while rounds.1 < mine {
            rounds = SYNC_ROUNDS.1.wait(rounds).unwrap_or_else(|e| e.into_inner());
        }
        drop(rounds);
        SYNCED[6].fetch_add(began.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Mirrors records copied directly into placed shader-visible heaps. Calls
/// to `Create*View` are already mirrored by [`mirror`]; raw CPU copies leave
/// only write-watch pages to reveal which slots changed.
///
/// Upstream VIctory 86a5ed6 does the same and counts 1,300 to 14,400 such
/// slots a frame in the world of the title this fork works on, against a
/// few hundred views made by calls; without it those host slots stayed
/// null, or went on showing what they showed before.
/// `VICTORY_HEAP_SYNC=0`: not done, as before. [`SYNCED`] counts.
#[cfg(windows)]
pub(crate) fn sync_heaps() {
    use std::sync::atomic::Ordering::Relaxed;
    if !sync_on() {
        return;
    }
    let started = std::time::Instant::now();
    let (mut pages, mut looked, mut mirrored, mut tabled, mut later) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let (mut views, mut bytes) = (0u64, 0u64);
    // Records left to described tables (`VICTORY_TABLES`).
    let mut left = 0u64;
    let mut spent = [0u64; 3];
    let since = |at: std::time::Instant| at.elapsed().as_nanos() as u64;
    let mut kinds = [0u64; 5];
    let mut short = 0u64;
    let mut wait: Vec<u32> = Vec::new();
    let frame = crate::frame::current();
    let (pages_a_job, records_a_job) = sync_jobs();
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    for &(start, end, at) in heaps.iter() {
        // SAFETY: registered heaps are live (removed when dropped).
        let heap = unsafe { &*(at as *const Heap) };
        let (Some(Some(host)), Some(written), Some(step)) =
            (heap.host.get(), &heap.written, increment(heap.desc.kind))
        else {
            continue;
        };
        let step = u64::from(step);
        // Capped host heaps have no counterparts for the title slots reserved
        // for per-draw tables; raw writes there must not be mirrored.
        let mirrored_count = heap.desc.count.min(host.count());
        // The slots described tables cover (`VICTORY_TABLES`; none without it).
        let covered = if crate::tablefill::on() { host.coverage() } else { None };
        // The records of some frames ago that no draw read through a table
        // since: a shader may pick them by index.
        let before = host.copied_before(frame);
        let of_tables = std::sync::atomic::AtomicU64::new(0);
        crate::land::each_view(true, before.len().div_ceil(records_a_job), &|n| {
            for &index in before.chunks(records_a_job).nth(n).unwrap_or_default() {
                if host.copied_tabled(index, frame) || sync_leaves(covered, index, frame) {
                    of_tables.fetch_add(1, Relaxed);
                } else {
                    host.mirror(index, start + u64::from(index) * step, false);
                }
            }
        });
        let of_tables = of_tables.into_inner();
        tabled += of_tables;
        mirrored += before.len() as u64 - of_tables;
        kinds[4] += before.len() as u64 - of_tables;
        // Those of the changed pages, made together at the end.
        let mut make: Vec<u32> = Vec::new();
        let began = std::time::Instant::now();
        let taken = written.take(start as usize, end as usize);
        spent[0] += since(began);
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for (range_from, range_end) in taken {
            let mut page = range_from & !(crate::watch::PAGE - 1);
            while page < range_end {
                parts.push((page.max(range_from), (page + crate::watch::PAGE).min(range_end)));
                page += crate::watch::PAGE;
            }
        }
        // A few pages a thread at a time: read, compared with what was last
        // seen there and sorted out, beside one another (14 ms a frame of one
        // thread at 160 pages, run faults-6).
        let began = std::time::Instant::now();
        let copied = host.copied_begin(step as usize);
        let samplers = heap.samplers();
        let in_place = sync_in_place() && step == 32 && crate::safecopy::on();
        let found: Vec<std::sync::Mutex<SyncPart>> = parts.chunks(pages_a_job).map(|_| Default::default()).collect();
        crate::land::each_view(true, found.len(), &|n| {
            let mut out = SyncPart::default();
            let mut page_bytes: Vec<u8> = Vec::new();
            let mut changed: Vec<u32> = Vec::new();
            let mut bits: Vec<u64> = Vec::new();
            for &(from, to) in parts.chunks(pages_a_job).nth(n).unwrap_or_default() {
                let slots = changed_slots(from, to, start as usize, step, mirrored_count);
                // A record that straddles the range's ends is left
                // to the range that holds its first byte.
                let first = ((from - start as usize) as u64).div_ceil(step).max(slots.start);
                let lead = (start + first * step) as usize;
                let records: &[u8] = if in_place {
                    // Read where they are, each record once, and compared
                    // as it is read (`host::Copied::changes_in_place`).
                    let count = (to.saturating_sub(lead) as u64 / step).min(slots.end.saturating_sub(first));
                    changed.clear();
                    // SAFETY: as below; title memory is read by a copy that
                    // fails where a page is not there.
                    let whole =
                        unsafe { copied.changes_in_place(first as u32, lead as *const u8, count as usize, &mut bits, &mut changed) };
                    out.pages += 1;
                    out.views += u64::from(crate::watch::guarded(from, to));
                    out.bytes += (to - from) as u64;
                    out.looked += count;
                    out.short += u64::from(!whole);
                    // What was read of the changed records is in the records
                    // last seen now.
                    // SAFETY: this part's records alone, which nothing else
                    // writes meanwhile.
                    unsafe { copied.seen(first as u32, count as usize) }
                } else {
                    // The page's records are read through the kernel, into a
                    // copy: a page the title unmaps meanwhile fails the read
                    // where 2,048 reads in place would fault.
                    page_bytes.resize(to - from, 0);
                    if !crate::host::read_into(from as *const u8, &mut page_bytes) {
                        continue;
                    }
                    out.pages += 1;
                    out.views += u64::from(crate::watch::guarded(from, to));
                    out.bytes += (to - from) as u64;
                    let Some(records) = page_bytes.get(lead.wrapping_sub(from)..) else {
                        continue;
                    };
                    let count = (records.len() as u64 / step).min(slots.end.saturating_sub(first));
                    out.looked += count;
                    // Only the records that are not the ones last seen
                    // there (`host::Copied::changes`).
                    changed.clear();
                    // SAFETY: the parts are ranges of the heap apart from one
                    // another, and only records that lie whole in one are its.
                    unsafe { copied.changes(first as u32, &records[..(count * step) as usize], &mut changed) };
                    records
                };
                for &index in &changed {
                    if sync_leaves(covered, index, frame) {
                        out.left += 1;
                        continue;
                    }
                    let at = (u64::from(index) - first) as usize * step as usize;
                    let word = |n: usize| {
                        records
                            .get(at + 4 * n..at + 4 * n + 4)
                            .and_then(|b| b.try_into().ok())
                            .map_or(0, u32::from_le_bytes)
                    };
                    if !samplers && word(0) == VIEW_TAG {
                        // A draw's own table: the draw makes what it
                        // reads of it (`draw.rs` `tables`).
                        if host.copied_tabled(index, frame) {
                            out.tabled += 1;
                            continue;
                        }
                        // Buffer views and placed textures get no host
                        // slot from this anyway, they wait for a draw
                        // or a pass: noted some frames on, unless a
                        // draw's table turns out to hold them.
                        if matches!(word(2) >> KIND_SHIFT, CONSTANT | PLACED) && host.copied_waits() {
                            out.wait.push(index);
                            continue;
                        }
                    }
                    // No view, in a slot that shows none: nothing to make or
                    // unmake (32,000 of 41,000 a frame on the water, run
                    // b2-water).
                    if word(0) != VIEW_TAG && host.shows_none(index) {
                        out.nothing += 1;
                        continue;
                    }
                    out.make.push(index);
                    out.kinds[if samplers {
                        3
                    } else if word(0) != VIEW_TAG {
                        0
                    } else if word(2) >> KIND_SHIFT == 0 {
                        1
                    } else {
                        2
                    }] += 1;
                }
            }
            *found[n].lock().unwrap_or_else(|e| e.into_inner()) = out;
        });
        drop(copied);
        for part in found {
            let mut part = part.into_inner().unwrap_or_else(|e| e.into_inner());
            pages += part.pages;
            views += part.views;
            bytes += part.bytes;
            looked += part.looked;
            short += part.short;
            tabled += part.tabled;
            kinds[0] += part.nothing;
            later += part.wait.len() as u64;
            left += part.left;
            mirrored += part.make.len() as u64;
            wait.append(&mut part.wait);
            make.append(&mut part.make);
            for (kind, n) in kinds.iter_mut().zip(part.kinds) {
                *kind += n;
            }
        }
        spent[1] += since(began);
        let began = std::time::Instant::now();
        crate::land::each_view(true, make.len().div_ceil(records_a_job), &|n| {
            for &index in make.chunks(records_a_job).nth(n).unwrap_or_default() {
                host.mirror(index, start + u64::from(index) * step, false);
            }
        });
        spent[2] += since(began);
        if !wait.is_empty() {
            host.copied_wait(frame, std::mem::take(&mut wait));
        }
    }
    drop(heaps);
    let micros = started.elapsed().as_micros() as u64;
    for (count, n) in SYNCED.iter().zip([pages, looked, mirrored, micros, tabled, later]) {
        count.fetch_add(n, Relaxed);
    }
    let [taking, reading, making] = spent;
    for (count, n) in SYNC_SPLIT.iter().zip([views, bytes, taking, reading, making]) {
        count.fetch_add(n, Relaxed);
    }
    for (count, n) in SYNCED_KINDS.iter().zip(kinds) {
        count.fetch_add(n, Relaxed);
    }
    SYNC_SHORT.fetch_add(short, Relaxed);
    if left > 0 {
        crate::tablefill::add(crate::tablefill::N::SyncLeft, left);
    }
    // Slots written since the last round whose textures wait for a pass:
    // one is asked for now (`VICTORY_TEXTURES_AT_ONCE`).
    host::round_over();
}

/// The title slots of a view heap that described tables cover (build plan part B1, `VICTORY_TABLES`): a draw that
/// reads such a table makes what it reads in a range of host slots of its own (`stage`), not in the title's slots, so
/// the heaps' sync ([`sync_heaps`]) leaves the records the title copies into them to the draws, as it leaves those
/// of draws' tables made afresh (`host::HostHeap::copied_tabled`). A slot counts as covered for [`COVER_FRAMES`]
/// frames after a described table was last made over it: a slot of the transient pages no described table takes any
/// more goes back to the sync.
///
/// A stamp per slot: the frame plus one, in 32 bits (0: never covered).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Coverage(Box<[std::sync::atomic::AtomicU32]>);

/// Frames for which a slot a described table was made over stays covered ([`Coverage`]).
const COVER_FRAMES: u32 = 8;

#[cfg_attr(not(windows), allow(dead_code))]
impl Coverage {
    /// For a heap of `count` slots, none covered.
    pub(crate) fn new(count: u32) -> Self {
        Coverage((0..count).map(|_| std::sync::atomic::AtomicU32::new(0)).collect())
    }

    /// A described table whose first slot is `first` was made in `frame`, its layout naming `entries` (each an
    /// index from `first`, `crate::tablefill::INDEX`, with its class above): those slots are covered (those past the
    /// heap are not).
    pub(crate) fn cover(&self, first: u32, entries: &[u32], frame: u64) {
        let stamp = (frame as u32).wrapping_add(1).max(1);
        for &e in entries {
            if let Some(slot) = first.checked_add(e & crate::tablefill::INDEX).and_then(|i| self.0.get(i as usize)) {
                slot.store(stamp, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    /// Whether slot `index` is covered in `frame`.
    pub(crate) fn covers(&self, index: u32, frame: u64) -> bool {
        let Some(slot) = self.0.get(index as usize) else {
            return false;
        };
        let stamp = slot.load(std::sync::atomic::Ordering::Relaxed);
        stamp != 0 && (frame as u32).wrapping_add(1).wrapping_sub(stamp) <= COVER_FRAMES
    }
}

/// Whether the heaps' sync leaves the record in slot `index` to the described tables in `frame`: only where a
/// coverage is kept (`VICTORY_TABLES`: none without the part, and then every slot is synced as before) and covers it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn sync_leaves(coverage: Option<&Coverage>, index: u32, frame: u64) -> bool {
    coverage.is_some_and(|c| c.covers(index, frame))
}

/// Pages [`sync_heaps`] read in place of which a part could not be read
/// ([`sync_in_place`]), since the last frame line.
#[cfg(windows)]
static SYNC_SHORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether [`sync_heaps`] reads a changed page's records where they are, each
/// once, and compares each with the one last seen as it reads it, 32 bytes at
/// a time (`VICTORY_SYNC_IN_PLACE=1`; off by default: into a copy of the page
/// first, through the kernel, then compared, as before).
///
/// Ported from Belobug/VIctory-Belobug-AMD 15ab94e (measured there: the copy
/// and the compare were each a pass over all of the page, 7.4 and 5.3 ms a
/// frame of the six threads for 35 MB, run heapsync-ab1; on by default there
/// since 8822ed4). Here the round's "reading and comparing" was 2.6-3.1 ms a
/// frame (release run 233354), and the submitting thread waits for the
/// round. A page the title unmaps meanwhile fails where the copy failed; the
/// records before the place are taken as they were read.
#[cfg(windows)]
fn sync_in_place() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_SYNC_IN_PLACE") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SYNC_IN_PLACE").is_some_and(|v| v != "0"))
}

/// Of those mirrored, since the last frame line: no view, a view of an object,
/// another, a sampler; waited and no draw came.
#[cfg(windows)]
static SYNCED_KINDS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// What a thread found on its pages of a heap, for [`sync_heaps`].
#[cfg(windows)]
#[derive(Default)]
struct SyncPart {
    pages: u64,
    views: u64,
    bytes: u64,
    looked: u64,
    tabled: u64,
    nothing: u64,
    make: Vec<u32>,
    wait: Vec<u32>,
    kinds: [u64; 5],
    /// Pages read in place not all there ([`SYNC_SHORT`]).
    short: u64,
    /// Records left to described tables ([`sync_leaves`]).
    left: u64,
}

/// Pages [`sync_heaps`] gives a thread at a time.
#[cfg(windows)]
const SYNC_PAGES: usize = 8;

/// Records [`sync_heaps`] gives a thread at a time.
#[cfg(windows)]
const SYNC_AT_A_TIME: usize = 256;

/// With `VICTORY_SYNC_FINE=1`: pages and records [`sync_heaps`] gives a thread
/// at a time.
#[cfg(windows)]
const SYNC_PAGES_FINE: usize = 2;
#[cfg(windows)]
const SYNC_AT_A_TIME_FINE: usize = 64;

/// Pages and records [`sync_heaps`] gives a thread at a time
/// (`VICTORY_SYNC_FINE=1`: [`SYNC_PAGES_FINE`] and [`SYNC_AT_A_TIME_FINE`];
/// off by default: [`SYNC_PAGES`] and [`SYNC_AT_A_TIME`], as before).
///
/// Ported from Belobug/VIctory-Belobug-AMD a284ca7: a round for a submission
/// finds a dozen pages or so; by eight a job that was two jobs, on two of the
/// six threads, while the submission waited for the round (2 to 3.4 ms at a
/// time, their run city4).
#[cfg(windows)]
fn sync_jobs() -> (usize, usize) {
    #[cfg(feature = "diagnostics")]
    if let Some(fine) = crate::ab::pick("VICTORY_SYNC_FINE") {
        return if fine { (SYNC_PAGES_FINE, SYNC_AT_A_TIME_FINE) } else { (SYNC_PAGES, SYNC_AT_A_TIME) };
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("VICTORY_SYNC_FINE").is_some_and(|v| v != "0")) {
        (SYNC_PAGES_FINE, SYNC_AT_A_TIME_FINE)
    } else {
        (SYNC_PAGES, SYNC_AT_A_TIME)
    }
}

/// Since the last frame line, of [`sync_heaps`]: changed pages of placed
/// shader-visible heaps looked at, slots on them, slots whose record was
/// not the one last seen and was mirrored, the microseconds it took; then
/// new records left to the draws that read them through a table, and new
/// records that waited for one ([`host::HostHeap::copied_wait`]); and the
/// microseconds submissions waited for it ([`sync_aside`]).
#[cfg(windows)]
pub(crate) static SYNCED: [std::sync::atomic::AtomicU64; 7] = [const { std::sync::atomic::AtomicU64::new(0) }; 7];

/// The same, of [`SYNCED`]'s pages: those in view memory that was guarded;
/// bytes read; nanoseconds asking what was written, reading it and comparing
/// it with what was last seen, making views.
#[cfg(windows)]
static SYNC_SPLIT: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// With the frame line: what [`sync_heaps`] did per frame over `frames`.
/// Nothing while no heap page changed.
#[cfg(windows)]
pub(crate) fn sync_line(frames: f64) {
    crate::tablefill::line(frames);
    let [twins, moved, lost, biased] =
        [0, 1, 2, 3].map(|i| host::TWINS[i].swap(0, std::sync::atomic::Ordering::Relaxed));
    if twins > 0 {
        tracing::info!(
            "raw twins of buffer views made per frame (VICTORY_RAW_VIEWS=0: none): {:.0}, of them {:.1} that do not begin on 16 bytes ({:.1} null), {:.1} kept from the 16 bytes before with a bias (VICTORY_TWIN_BIAS=1)",
            twins as f64 / frames,
            moved as f64 / frames,
            lost as f64 / frames,
            biased as f64 / frames
        );
    }
    let [pages, looked, mirrored, micros, tabled, later, waited] = [0, 1, 2, 3, 4, 5, 6].map(|i| SYNCED[i].swap(0, std::sync::atomic::Ordering::Relaxed));
    let split = [0, 1, 2, 3, 4].map(|i| SYNC_SPLIT[i].swap(0, std::sync::atomic::Ordering::Relaxed) as f64);
    let kinds = [0, 1, 2, 3, 4].map(|i| SYNCED_KINDS[i].swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    let short = SYNC_SHORT.swap(0, std::sync::atomic::Ordering::Relaxed);
    let quick = [0, 1].map(|i| host::SPANS_QUICK[i].swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    if quick[0] > 0.0 || sync_jobs().0 == SYNC_PAGES_FINE {
        tracing::info!(
            "writes of view slots per frame (VICTORY_SPANS_QUICK=1): {:.0} leaving the placed views' spans alone, {:.0} under \
             their lock; the heaps' records in jobs of {} pages (VICTORY_SYNC_FINE)",
            quick[0],
            quick[1],
            sync_jobs().0
        );
    }
    if pages == 0 {
        return;
    }
    if sync_in_place() {
        tracing::info!(
            "the heaps' records read where they are (VICTORY_SYNC_IN_PLACE=1): {:.1} pages per frame, {short} of them not all \
             there since the last line",
            pages as f64 / frames
        );
    }
    tracing::info!(
        "descriptor records the title copied into its heap as bytes (VICTORY_HEAP_SYNC=0: not looked for): per frame \
         {:.1} changed heap pages, {:.0} slots looked at, {:.1} whose record was new and was mirrored, {:.1} new ones of \
         draws' tables left to the draws, {:.1} that waited for a draw first, {:.2} ms ({:.2} ms waited for); of the mirrored \
         {:.0} no views (with those of slots that show none), {:.0} of objects, {:.0} others, {:.0} samplers, {:.0} that waited and no draw came; \
         {:.1} of the pages guarded views, {:.1} MB read; {:.2} ms asking, {:.2} reading and comparing, {:.2} making",
        pages as f64 / frames,
        looked as f64 / frames,
        mirrored as f64 / frames,
        tabled as f64 / frames,
        later as f64 / frames,
        micros as f64 / 1000.0 / frames,
        waited as f64 / 1000.0 / frames,
        kinds[0],
        kinds[1],
        kinds[2],
        kinds[3],
        kinds[4],
        split[0] / frames,
        split[1] / (1 << 20) as f64 / frames,
        split[2] / 1e6 / frames,
        split[3] / 1e6 / frames,
        split[4] / 1e6 / frames
    );
}

/// Title descriptor slots in a changed byte range that have host counterparts.
/// `range_end` is exclusive.
#[cfg(windows)]
fn changed_slots(
    range_from: usize,
    range_end: usize,
    heap_start: usize,
    step: u64,
    mirrored_count: u32,
) -> std::ops::Range<u64> {
    let from = (range_from - heap_start) as u64;
    let to = (range_end - heap_start) as u64;
    let first = from / step;
    let last = to.div_ceil(step).min(u64::from(mirrored_count));
    first.min(last)..last
}

/// The title's view heap that shaders of a list without one get their views
/// from (`draw.rs`, `bind`): the title's structure builder binds root views
/// only, and the host shows those, and memory by address, through heap slots.
/// The biggest there is. `VICTORY_LENT_HEAP=0`: none, such a dispatch is
/// dropped, as before.
#[cfg(windows)]
pub(crate) fn lent_heap() -> Option<usize> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("VICTORY_LENT_HEAP").is_none_or(|v| v != "0")) {
        return None;
    }
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    heaps
        .iter()
        // SAFETY: registered heaps are live (removed when dropped).
        .map(|&(_, _, h)| (h, unsafe { &*(h as *const Heap) }))
        .filter(|(_, heap)| !heap.samplers() && matches!(heap.host.get(), Some(Some(_))))
        .max_by_key(|(_, heap)| heap.desc.count)
        .map(|(h, _)| h)
}

/// `f` of the title heap at `heap`, if that heap still exists; it stays
/// until `f` is done.
#[cfg(windows)]
pub(crate) fn with_heap<T>(heap: usize, f: impl FnOnce(&Heap) -> T) -> Option<T> {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    // SAFETY: registered heaps are live (removed when dropped).
    heaps.iter().any(|&(_, _, h)| h == heap).then(|| f(unsafe { &*(heap as *const Heap) }))
}

/// Gives back dynamic slots of the host heap behind the title heap at
/// `heap`, if that host heap instance (`id`) still exists.
#[cfg(windows)]
pub(crate) fn release_dynamic(heap: usize, id: u64, first: u32, n: u32) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    if heaps.iter().any(|&(_, _, h)| h == heap)
        // SAFETY: registered heaps are live (removed when dropped).
        && let Some(Some(host)) = unsafe { &*(heap as *const Heap) }.host.get()
    {
        host.release(id, first, n);
    }
}

/// Gives back all the dynamic slots a list took (`ranges`: the title heap,
/// its host heap's identity, the first slot and the count, as
/// [`release_dynamic`] takes them), and empties `ranges`.
///
/// One range at a time, each under a take of the table of heaps and of the
/// heap's slot lock; or with `VICTORY_KEPT_APART=1` in batches
/// ([`release_dynamic_batches`]).
#[cfg(windows)]
pub(crate) fn release_dynamic_all(ranges: &mut Vec<(usize, u64, u32, u32)>) {
    release_dynamic_all_as(ranges, host::kept_apart());
}

#[cfg(windows)]
fn release_dynamic_all_as(ranges: &mut Vec<(usize, u64, u32, u32)>, batches: bool) {
    if batches {
        release_dynamic_batches(ranges);
        ranges.clear();
    } else {
        for (heap, id, first, n) in ranges.drain(..) {
            release_dynamic(heap, id, first, n);
        }
    }
}

/// [`release_dynamic`] of every range in `ranges`, in their order: the table
/// of heaps taken once, and the ranges of one heap that follow each other
/// (nearly always all of them) handed to it together
/// ([`host::HostHeap::release_batch`]).
#[cfg(windows)]
fn release_dynamic_batches(ranges: &[(usize, u64, u32, u32)]) {
    if ranges.is_empty() {
        return;
    }
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    for run in ranges.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let (heap, id, ..) = run[0];
        if heaps.iter().any(|&(_, _, h)| h == heap)
            // SAFETY: registered heaps are live (removed when dropped).
            && let Some(Some(host)) = unsafe { &*(heap as *const Heap) }.host.get()
        {
            host.release_batch(id, run.iter().map(|&(_, _, first, n)| (first, n)));
        }
    }
}

/// Runs `f` with the host heap of the title's largest view heap, if there is
/// one (nothing is waited for).
#[cfg(windows)]
pub(crate) fn with_view_heap<T>(f: impl FnOnce(&host::HostHeap) -> T) -> Option<T> {
    let heaps = SHADER_HEAPS.try_read().ok()?;
    let host = heaps
        .iter()
        // SAFETY: registered heaps are live (removed when dropped).
        .map(|&(_, _, at)| unsafe { &*(at as *const Heap) })
        .filter(|heap| !heap.samplers())
        .filter_map(|heap| heap.host.get()?.as_ref())
        .max_by_key(|host| host.count())?;
    Some(f(host))
}

/// Makes dynamic slot `index` of the host heap behind the title heap at
/// `heap`, if that heap still exists, the constant buffer view of `size`
/// bytes of `buffer` at `gpu`.
#[cfg(windows)]
pub(crate) fn constant_slot(
    heap: usize,
    index: u32,
    buffer: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    gpu: u64,
    size: u32,
) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    if heaps.iter().any(|&(_, _, h)| h == heap)
        // SAFETY: registered heaps are live (removed when dropped).
        && let Some(Some(host)) = unsafe { &*(heap as *const Heap) }.host.get()
    {
        host.constant_at(index, buffer, gpu, size);
    }
}

#[cfg(windows)]
impl Drop for Heap {
    fn drop(&mut self) {
        let at = std::ptr::from_ref::<Heap>(self) as usize;
        let mut heaps = SHADER_HEAPS.write().unwrap_or_else(|e| e.into_inner());
        heaps.retain(|&(_, _, h)| h != at);
    }
}

/// Bytes per descriptor, by heap type (views, samplers, render targets,
/// depth).
fn increment(kind: u32) -> Option<u32> {
    [32, 16, 128, 128].get(kind as usize).copied()
}

/// Device method.
pub(crate) extern "system" fn increment_size(_: This, kind: u32) -> u32 {
    increment(kind).unwrap_or(0)
}

/// What our render target views hold: the resource and the view
/// description, turned into a host view when a command uses them.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RtvRecord {
    tag: u32,
    described: u32,
    pub(crate) resource: This,
    desc: [u32; 6],
}
const RTV_TAG: u32 = u32::from_le_bytes(*b"vRTV");
const _: () = assert!(size_of::<RtvRecord>() <= 112);

impl RtvRecord {
    /// All the view it records is made from: records with equal keys have
    /// equal views (of the same host texture).
    #[cfg(windows)]
    pub(crate) fn key(&self) -> (usize, [u32; 7]) {
        let mut words = [self.described; 7];
        words[1..].copy_from_slice(&self.desc);
        (self.resource as usize, words)
    }

    /// The view description in the host's type (the same layout).
    #[cfg(windows)]
    pub(crate) fn desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RENDER_TARGET_VIEW_DESC> {
        const TEXTURE_2D: u32 = 4;
        self.host_desc(TEXTURE_2D)
    }

    /// The depth view description in the host's type (the same layout).
    #[cfg(windows)]
    pub(crate) fn depth_desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_STENCIL_VIEW_DESC> {
        const TEXTURE_2D: u32 = 3;
        self.host_desc(TEXTURE_2D)
    }

    /// The description words as a host type, the format as the host has it.
    /// Without one, a typeless host copy gets a 2D view (`dimension`) in
    /// the title's format, which the host needs spelled out.
    #[cfg(windows)]
    fn host_desc<T>(&self, dimension: u32) -> Option<T> {
        assert!(size_of::<T>() <= size_of::<[u32; 6]>());
        let mut words = if self.described != 0 {
            self.desc
        } else {
            [
                crate::resource::view_format(self.resource)?,
                dimension,
                0,
                0,
                0,
                0,
            ]
        };
        // A target or depth view: of a target, in its stand-in format.
        words[0] = crate::resource::target_format(crate::resource::pc_format(words[0]));
        // SAFETY: both host view descriptions are 24 bytes in this layout.
        Some(unsafe { (&raw const words).cast::<T>().read_unaligned() })
    }
}

/// Device method: records the view at `handle` (descriptor memory).
pub(crate) extern "system" fn create_rtv(
    _: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    if handle == 0 {
        return;
    }
    // SAFETY: the title passes a description or null.
    let described = unsafe { desc.as_ref() };
    let record = RtvRecord {
        tag: RTV_TAG,
        described: u32::from(described.is_some()),
        resource,
        desc: described.copied().unwrap_or_default(),
    };
    // SAFETY: the handle is a descriptor slot, at least 112 bytes.
    unsafe { (handle as *mut RtvRecord).write_unaligned(record) };
}

/// Device method: a depth view, recorded as render target views are.
pub(crate) extern "system" fn create_dsv(
    this: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    create_rtv(this, resource, desc, handle);
    if handle != 0 {
        // SAFETY: just written by `create_rtv`.
        unsafe { (handle as *mut u32).write_unaligned(DSV_TAG) };
    }
}
const DSV_TAG: u32 = u32::from_le_bytes(*b"vDSV");

/// A shader view or sampler as the title described it (descriptions in the
/// host's layout, kept as words), for the host to build its own from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum View {
    /// Constant buffer: GPU address and size.
    Constant(u64, u32),
    /// Shader resource: resource, description (none: the resource's own).
    Shader(usize, Option<[u32; 10]>),
    /// Unordered access: resource, counter resource, description.
    Unordered(usize, usize, Option<[u32; 10]>),
    Sampler([u32; 13]),
    /// The console's own sampler description: flags, filters per axis,
    /// addressing, LOD and anisotropy settings, border color, then
    /// console-only tuning words.
    ConsoleSampler([u32; 27]),
    /// A view of memory without a resource object: whether it is unordered
    /// access, the resource description, then the view's (the plain one
    /// followed by the memory address and console fields).
    Placed(bool, [u32; 14], [u32; 16]),
}

impl View {
    /// Whether the view reads buffer memory (constant buffers, buffer views
    /// of resources or of memory) or memory the title placed a texture in:
    /// such views get host slots only for draws.
    #[cfg(windows)]
    fn is_buffer(&self) -> bool {
        match self {
            View::Constant(..) | View::Placed(..) => true,
            View::Shader(r, _) | View::Unordered(r, _, _) => {
                crate::resource::buffer_bytes(*r as This).is_some()
            }
            View::Sampler(_) | View::ConsoleSampler(_) => false,
        }
    }
}

/// Every distinct view in use; a descriptor holds a tag, an index into it
/// and the entry's generation, which survive titles copying descriptors as
/// bytes. A view of a resource lives as long as the resource: when the
/// title releases it, its entries are freed for reuse under a new
/// generation, so descriptors (and host slots made from them) naming the
/// old one go stale instead of naming whatever is made at the same address
/// next.
///
/// Views without a resource object have nothing that releases them, and a
/// title copies descriptors as bytes, so nothing says when the last
/// descriptor naming an entry is gone: such entries were kept for the run.
/// The title writes some 14,000 constant buffer views a frame,
/// each at the address its constants have that frame: 2,450,139 entries
/// after four minutes of play, 1,047 MB with the index, and 11,000 more
/// every second (run 65). So the two kinds that carry an address are not
/// entries any more: their records name them whole ([`constant_words`],
/// [`placed_words`]), and the table holds only what is bounded: views of
/// resource objects (freed with the resource), samplers (as many as there
/// are sampler states), and the shapes of placed views (their descriptions
/// without the address: as many as the title has kinds of textures and
/// buffers, however often it moves them).
/// `VICTORY_VIEW_INLINE=0`: every view is an entry, as before.
struct Views {
    /// Each entry's view and generation.
    list: Vec<(View, u32)>,
    index: Lookup<View, u32>,
    /// Entries naming each resource.
    by_resource: Lookup<usize, Vec<u32>>,
    free: Vec<u32>,
    /// The shapes of views of placed memory, unless they are kept under a
    /// lock of their own ([`ViewTable::shapes`]): then nothing is here.
    placed: ViewShapes,
    /// Entries of views that no resource releases (constant buffer views
    /// and views of placed memory that did not fit a record), oldest first,
    /// with the generation each was made at: past [`ownerless_cap`] the
    /// oldest is freed, so they cannot grow for the whole run.
    ownerless: std::collections::VecDeque<(u32, u32)>,
    /// With the table published ([`ViewTable::published`]): the entries made or freed since they were last published.
    changed: Option<Vec<u32>>,
}

/// The shapes of views of placed memory, and where each is. Shapes are only
/// ever added.
struct ViewShapes {
    shapes: Vec<Shape>,
    shape_index: Lookup<Shape, u32>,
    /// With the table published ([`ViewTable::published`]): the shapes added since they were last published.
    changed: Option<Vec<u32>>,
}

/// A 64-bit hash for the tables of views with `VICTORY_VIEW_SHAPES_SPLIT=1`
/// ([`Lookup::Hash`]): a rotation, an exclusive or and a multiplication for
/// every 8 bytes, as the compiler's own tables use. (After upstream
/// VIctory-NVIDIA 9a8249b2, whose `finish` gave the state as it was: a key
/// that is an object's address has its low four bits clear, a multiplication
/// leaves them clear, and the table picks its place by the low bits. So the
/// state is turned before it is given, as rustc-hash 2 does.)
#[derive(Default)]
struct WordHasher(u64);

impl WordHasher {
    const K: u64 = 0x517c_c1b7_2722_0a95;

    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::K);
    }
}

impl std::hash::Hasher for WordHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_ne_bytes(c.try_into().expect("8 bytes")));
        }
        for &b in chunks.remainder() {
            self.add(u64::from(b));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
}

type HashedMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<WordHasher>>;

/// A map of the tables of views: the ordered tree it always was, or with
/// `VICTORY_VIEW_SHAPES_SPLIT=1` a hash table ([`WordHasher`]), which finds
/// a key in one step where the tree compares up to 31 words at each of a
/// dozen nodes, under the lock. Nothing goes by the order of the keys, so
/// either holds the same and answers the same.
enum Lookup<K, V> {
    Tree(std::collections::BTreeMap<K, V>),
    Hash(HashedMap<K, V>),
}

impl<K: Ord + std::hash::Hash, V> Lookup<K, V> {
    fn new(hashed: bool) -> Self {
        if hashed {
            Lookup::Hash(HashedMap::default())
        } else {
            Lookup::Tree(std::collections::BTreeMap::new())
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        match self {
            Lookup::Tree(map) => map.get(key),
            Lookup::Hash(map) => map.get(key),
        }
    }

    fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self {
            Lookup::Tree(map) => map.insert(key, value),
            Lookup::Hash(map) => map.insert(key, value),
        }
    }

    fn remove(&mut self, key: &K) -> Option<V> {
        match self {
            Lookup::Tree(map) => map.remove(key),
            Lookup::Hash(map) => map.remove(key),
        }
    }

    /// The value of `key`, a default one put there if it has none.
    fn or_default(&mut self, key: K) -> &mut V
    where
        V: Default,
    {
        match self {
            Lookup::Tree(map) => map.entry(key).or_default(),
            Lookup::Hash(map) => map.entry(key).or_default(),
        }
    }

    #[cfg_attr(not(any(test, all(windows, feature = "diagnostics"))), allow(dead_code))]
    fn len(&self) -> usize {
        match self {
            Lookup::Tree(map) => map.len(),
            Lookup::Hash(map) => map.len(),
        }
    }
}

impl ViewShapes {
    fn new(hashed: bool, published: bool) -> Self {
        ViewShapes {
            shapes: Vec::new(),
            shape_index: Lookup::new(hashed),
            changed: published.then(Vec::new),
        }
    }
}

impl Views {
    fn new(hashed: bool, published: bool) -> Self {
        Views {
            list: Vec::new(),
            index: Lookup::new(hashed),
            by_resource: Lookup::new(hashed),
            free: Vec::new(),
            placed: ViewShapes::new(hashed, published),
            ownerless: std::collections::VecDeque::new(),
            changed: published.then(Vec::new),
        }
    }

    /// Entry `i` was made or freed: published with the next [`ViewTable::publish`].
    fn changed(&mut self, i: u32) {
        if let Some(changed) = &mut self.changed {
            changed.push(i);
        }
    }
}

/// The table of views ([`Views`]) and its locks.
///
/// Read far more often than written: every slot a draw reads through a
/// table is looked up here, on several recording threads at once in the
/// world. Readers share it; only a view not seen before (a new table entry
/// or shape) and a released resource take it alone.
///
/// `VICTORY_VIEW_SHAPES_SPLIT=1` ([`view_shapes_split`]; off by default),
/// after upstream VIctory-NVIDIA 9a8249b2:
/// - the shapes of placed views are under a lock of their own
///   ([`ViewTable::shapes`]), so reading a placed view (most of what a draw
///   reads) neither waits for nor holds up whoever writes a table entry or
///   forgets a resource, and the two kinds of readers are not on one lock's
///   word;
/// - the maps are hash tables ([`Lookup`]);
/// - forgetting a resource that has no entries takes the table shared, not
///   alone ([`ViewTable::forget`]).
///
/// `VICTORY_VIEW_GATES=1` ([`view_gates`]; off by default): the table's
/// locks are taken shared through a gate of the reading thread's own
/// (`crate::gates`), so the threads that read the table do not write one
/// lock's word in turn; whoever changes the table takes every gate. With or
/// without the split.
///
/// `VICTORY_VIEW_TABLE` ([`view_table`]; build plan part B5, off unless the
/// part or `VICTORY_ARCH=new` asks): the readers of entries and shapes take
/// no lock. Each entry is published as an immutable snapshot of its view and
/// generation ([`published`]), replaced whole when the entry is made or
/// freed, and let go only once no reader that began before the replacement
/// may still read it (by epoch); each shape is published once, as it is
/// added. A reader sees the old snapshot or the new one, never a mix, and a
/// record whose generation is not the entry's own is refused as before. The
/// writers keep the table's locks, and publish before they let them go, so a
/// record written after a writer returned finds its view published. What a
/// writer looks up before it writes (whether a view has an entry already,
/// [`ViewTable::words_for`]) keeps its shared lock.
///
/// Records' words, the entries' numbers and generations, and the shapes'
/// numbers are the same in every one of these ways
/// (`the_split_table_answers_as_the_one_lock`).
struct ViewTable {
    views: Shared<Views>,
    /// The shapes, if they are apart (`split`); else [`Views::placed`] has
    /// them and nothing takes this lock.
    shapes: Shared<ViewShapes>,
    split: bool,
    /// The entries and shapes as published for readers that take no lock
    /// (`VICTORY_VIEW_TABLE`); none without it.
    published: Option<Published>,
}

/// What a [`ViewTable`] publishes for readers that take no lock: each entry's
/// view and generation, each shape.
struct Published {
    entries: published::Slots<(View, u32)>,
    shapes: published::Slots<Shape>,
}

/// Whether the shapes of placed views have a lock of their own, the table's
/// maps are hash tables and forgetting a resource looks before it takes the
/// table alone ([`ViewTable`]): `VICTORY_VIEW_SHAPES_SPLIT=1`, read once
/// when the table is made. Off by default: one lock and ordered trees, as
/// before.
fn view_shapes_split() -> bool {
    crate::switch::on("VICTORY_VIEW_SHAPES_SPLIT")
}

/// Whether the locks of the table of views are taken through gates
/// ([`ViewTable`], `crate::gates`): `VICTORY_VIEW_GATES=1`, read once when
/// the table is made. Off by default: plain reader-writer locks, as before.
fn view_gates() -> bool {
    crate::switch::on("VICTORY_VIEW_GATES")
}

/// Whether the table of views is read with no lock ([`ViewTable`]): `VICTORY_VIEW_TABLE=1` or `VICTORY_ARCH=new`
/// (build plan part B5; its own `0` wins), read once when the table is made. Off by default: readers take its
/// locks, as before.
fn view_table() -> bool {
    crate::larp_part_fixed!("VICTORY_VIEW_TABLE")
}

static TABLE: std::sync::LazyLock<ViewTable> =
    std::sync::LazyLock::new(|| ViewTable::with(view_shapes_split(), view_gates(), view_table()));

/// A lock of the table of views taken shared: at once, or after a wait
/// that is counted ([`waited`]).
fn shared<T>(lock: &Shared<T>) -> SharedRead<'_, T> {
    lock.read(|started| {
        waited(1, started);
    })
}

/// As [`shared`], taken alone.
fn alone<T>(lock: &Shared<T>) -> SharedWrite<'_, T> {
    lock.write(|started| {
        waited(1, started);
    })
}

/// The shapes of placed views, held shared: under the table's one lock, or
/// under their own ([`ViewTable`]).
enum ShapesRead<'a> {
    Joint(SharedRead<'a, Views>),
    Apart(SharedRead<'a, ViewShapes>),
}

impl std::ops::Deref for ShapesRead<'_> {
    type Target = ViewShapes;

    fn deref(&self) -> &ViewShapes {
        match self {
            ShapesRead::Joint(views) => &views.placed,
            ShapesRead::Apart(shapes) => shapes,
        }
    }
}

/// What a walk over many records reads the table of views through, each
/// lock taken at most once and only when a record needs it: the entries,
/// and the shapes of placed views (under the entries' lock, or their own).
///
/// With the table published (`VICTORY_VIEW_TABLE`) the reader is in the
/// table's epochs from its first look to its end ([`published::Pin`]): what
/// it found stays readable while it lives, and it takes no lock.
pub(crate) struct ViewsReader<'a> {
    table: &'a ViewTable,
    views: Option<SharedRead<'a, Views>>,
    shapes: Option<SharedRead<'a, ViewShapes>>,
    /// Its way into the published table, once it looked (none inside: no
    /// reader's place left, it reads under the locks).
    pin: Option<Option<published::Pin>>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl<'a> ViewsReader<'a> {
    /// The published table, with this reader in its epochs.
    fn published(&mut self) -> Option<&'a Published> {
        let table: &'a ViewTable = self.table;
        let published = table.published.as_ref()?;
        self.pin.get_or_insert_with(published::Pin::new).as_ref()?;
        Some(published)
    }

    fn views(&mut self) -> &Views {
        let table = self.table;
        self.views.get_or_insert_with(|| table.views_read())
    }

    fn shapes(&mut self) -> &ViewShapes {
        let table = self.table;
        if table.split {
            self.shapes.get_or_insert_with(|| shared(&table.shapes))
        } else {
            &self.views().placed
        }
    }

    /// Entry `i`'s view, if `generation` is still the entry's own.
    pub(crate) fn entry(&mut self, i: u32, generation: u32) -> Option<&View> {
        if let Some(published) = self.published() {
            // SAFETY: this reader is in the epochs while it lives, and the view
            // is borrowed from it.
            match unsafe { published.entries.get(i as usize) } {
                published::Got::Here((view, current)) => return (*current == generation).then_some(view),
                published::Got::Empty => return None,
                published::Got::Beyond => {}
            }
        }
        let (view, current) = self.views().list.get(i as usize)?;
        (*current == generation).then_some(view)
    }

    /// The shape the record words `i` and `generation` of a placed view
    /// number.
    pub(crate) fn shape(&mut self, i: u32, generation: u32) -> Option<&Shape> {
        let at = (payload(i, generation) >> PLACED_ADDRESS_BITS) as usize;
        if let Some(published) = self.published() {
            // SAFETY: as in `entry`; a shape is never replaced.
            match unsafe { published.shapes.get(at) } {
                published::Got::Here(shape) => return Some(shape),
                published::Got::Empty => return None,
                published::Got::Beyond => {}
            }
        }
        self.shapes().shapes.get(at)
    }

    /// The view of placed memory the record words name.
    pub(crate) fn placed_of(&mut self, i: u32, generation: u32) -> Option<View> {
        let shape = *self.shape(i, generation)?;
        Some(placed_view(&shape, i, generation))
    }
}

/// A [`ViewsReader`] of the table of views.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn views_reader() -> ViewsReader<'static> {
    TABLE.reader()
}

/// How many table entries of views without a resource are kept
/// ([`Views::ownerless`]). Once the shapes of placed views are full (the
/// title makes far more of them than it has kinds of textures: 4,194,304
/// after half an hour of play), every placed view it writes becomes such an
/// entry, some 15,000 a second: kept for the run they took 16.7 GB after 70
/// minutes and the frame rate fell by half. A descriptor names the view it
/// was written with for a frame or a few, so the oldest of a million are
/// long out of use; one naming a freed entry reads as stale (no view).
/// `VICTORY_OWNERLESS_VIEWS=<n>` keeps `n` (0: all, as before).
fn ownerless_cap() -> usize {
    static CAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("VICTORY_OWNERLESS_VIEWS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(1 << 20)
    })
}
const VIEW_TAG: u32 = u32::from_le_bytes(*b"vVIE");

/// A record is the tag and two words, `i` and `generation` (the host keeps
/// them as one 64-bit key per slot). The top two bits of `generation` say
/// what the other 62 bits are: 0, entry `i` of the table at that
/// generation; [`CONSTANT`], a constant buffer view, whole; [`PLACED`], a
/// view of placed memory: its address and the number of its shape.
const KIND_SHIFT: u32 = 30;
/// Table generations stay below the kind bits (and above 0).
const GENERATIONS: u32 = (1 << KIND_SHIFT) - 1;
const CONSTANT: u32 = 1;
const PLACED: u32 = 2;
/// Bits of a constant buffer view's address in its record: any address a
/// program can have. The 15 bits above them are its size.
const CONSTANT_ADDRESS_BITS: u32 = 47;
/// Bits of a placed view's address in its record: placed memory is title
/// memory, which lies below 1 TiB. The 22 bits above them number its shape.
const PLACED_ADDRESS_BITS: u32 = 40;
const SHAPES: usize = 1 << (62 - PLACED_ADDRESS_BITS);

/// A view of placed memory without its address: whether it is unordered
/// access, the resource description, and the view's words but the two that
/// hold the address (10 and 11).
type Shape = (bool, [u32; 14], [u32; 14]);

/// Whether constant buffer views and views of placed memory are named whole
/// in their records ([`Views`]). On by default; `VICTORY_VIEW_INLINE=0`
/// makes every view a table entry, as before.
fn inline() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_VIEW_INLINE").is_none_or(|v| v != "0"))
}

/// Views named whole in their records since the start: constant buffer
/// views, views of placed memory (for the memory line).
static NAMED_WHOLE: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// The two record words of the 62 bits `payload` of kind `kind`.
fn kind_words(kind: u32, payload: u64) -> [u32; 2] {
    [payload as u32, kind << KIND_SHIFT | (payload >> 32) as u32]
}

/// The 62 bits two record words carry beside their kind.
fn payload(i: u32, generation: u32) -> u64 {
    u64::from(generation & GENERATIONS) << 32 | u64::from(i)
}

/// The record words that name the constant buffer view of `size` bytes at
/// `address` whole; `None` if they cannot: an address past 47 bits, or a
/// size of 16 KiB or more that is no multiple of 256 or reaches 4 MiB (the
/// size has 15 bits: bytes below 16 KiB, else units of 256 bytes). Such a
/// view is a table entry.
fn constant_words(address: u64, size: u32) -> Option<[u32; 2]> {
    if address >> CONSTANT_ADDRESS_BITS != 0 {
        return None;
    }
    let code = if size < 1 << 14 {
        u64::from(size)
    } else if size.is_multiple_of(256) && size >> 8 < 1 << 14 {
        1 << 14 | u64::from(size >> 8)
    } else {
        return None;
    };
    Some(kind_words(CONSTANT, code << CONSTANT_ADDRESS_BITS | address))
}

/// The constant buffer view [`constant_words`] named.
fn constant_of(i: u32, generation: u32) -> View {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if code >> 14 == 0 { code } else { (code & 0x3fff) << 8 };
    View::Constant(payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size)
}

/// A placed view's shape and its address.
fn shape_of(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> (Shape, u64) {
    let mut rest = [0u32; 14];
    rest[..10].copy_from_slice(&desc[..10]);
    rest[10..].copy_from_slice(&desc[12..]);
    (
        (unordered, *resource, rest),
        u64::from(desc[10]) | u64::from(desc[11]) << 32,
    )
}

/// Diagnostics: which words of placed views' shapes vary. Each new shape's
/// 29 words (unordered, the resource's 14, the view's 14 without its
/// address) go into a set per word, of at most 4,096 values; at 1,000 shapes
/// and then every 50,000 the distinct values per word are logged, with the
/// last shape's words. (Shapes were meant to be as many as the title has
/// kinds of textures and buffers; run leak1 filled all 4,194,304.)
#[cfg(all(windows, feature = "diagnostics"))]
fn shape_census(shape: &Shape, count: usize) {
    use std::collections::HashSet;
    static SEEN: std::sync::Mutex<Vec<HashSet<u32>>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.is_empty() {
        seen.resize_with(29, HashSet::new);
    }
    let (unordered, resource, rest) = shape;
    let words: Vec<u32> = std::iter::once(u32::from(*unordered)).chain(resource.iter().copied()).chain(rest.iter().copied()).collect();
    for (set, &w) in seen.iter_mut().zip(&words) {
        if set.len() < 4096 {
            set.insert(w);
        }
    }
    if count == 1000 || (count > 0 && count.is_multiple_of(50_000)) {
        let distinct: Vec<String> = seen.iter().map(|s| s.len().to_string()).collect();
        let last: Vec<String> = words.iter().map(|w| format!("{w:x}")).collect();
        tracing::info!(
            shapes = count,
            "placed view shapes, distinct values per word (0 unordered, 1-14 the resource, 15-24 the view's words 0-9, 25-28 its words 12-15): {}; the last: {}",
            distinct.join(" "),
            last.join(" ")
        );
    }
}

/// The record words that name the view of placed memory at `address` with
/// shape number `shape`.
fn placed_words(shape: u32, address: u64) -> [u32; 2] {
    kind_words(PLACED, u64::from(shape) << PLACED_ADDRESS_BITS | address)
}

impl ViewShapes {
    /// The number of `shape`, a new one if it is not there yet; `None` when
    /// the shapes are full (the view is then a table entry).
    fn shape(&mut self, shape: Shape) -> Option<u32> {
        if let Some(&at) = self.shape_index.get(&shape) {
            return Some(at);
        }
        if self.shapes.len() >= SHAPES {
            return None;
        }
        #[cfg(all(windows, feature = "diagnostics"))]
        shape_census(&shape, self.shapes.len());
        let at = self.shapes.len() as u32;
        self.shapes.push(shape);
        self.shape_index.insert(shape, at);
        if let Some(changed) = &mut self.changed {
            changed.push(at);
        }
        Some(at)
    }

    /// The view of placed memory [`placed_words`] named.
    fn placed_of(&self, i: u32, generation: u32) -> Option<View> {
        let shape = self.shapes.get((payload(i, generation) >> PLACED_ADDRESS_BITS) as usize)?;
        Some(placed_view(shape, i, generation))
    }
}

/// The view of placed memory of `shape` at the address the record words `i`
/// and `generation` hold ([`placed_words`]).
fn placed_view(&(unordered, resource, rest): &Shape, i: u32, generation: u32) -> View {
    let address = payload(i, generation) & ((1 << PLACED_ADDRESS_BITS) - 1);
    let mut desc = [0u32; 16];
    desc[..10].copy_from_slice(&rest[..10]);
    (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
    desc[12..].copy_from_slice(&rest[10..]);
    View::Placed(unordered, resource, desc)
}

impl Views {
    /// The record words of `view` as a table entry, if it has one.
    fn entry_of(&self, view: &View) -> Option<[u32; 2]> {
        let &i = self.index.get(view)?;
        Some([i, self.list[i as usize].1])
    }

    /// The record words of `view` as a table entry: its entry (a new or a
    /// freed one if the view is not there yet) and that entry's generation.
    fn entry(&mut self, view: View) -> [u32; 2] {
        self.entry_kept(view, ownerless_cap())
    }

    /// [`entry`](Self::entry), keeping at most `cap` entries of views
    /// without a resource (0: all).
    fn entry_kept(&mut self, view: View, cap: usize) -> [u32; 2] {
        let ownerless = view.resources() == [0, 0] && matches!(view, View::Constant(..) | View::Placed(..));
        let fresh = !self.index.contains_key(&view);
        let words = self.entry_made(view);
        if ownerless && fresh {
            self.ownerless.push_back((words[0], words[1]));
            while cap != 0 && self.ownerless.len() > cap {
                let (i, generation) = self.ownerless.pop_front().expect("longer than cap");
                self.free_ownerless(i, generation);
            }
        }
        words
    }

    /// Frees entry `i` if it still holds the view it had at `generation`
    /// (it may have been freed and made again for another view since).
    fn free_ownerless(&mut self, i: u32, generation: u32) {
        let Some((view, current)) = self.list.get(i as usize).cloned() else {
            return;
        };
        if current != generation || self.index.get(&view) != Some(&i) {
            return;
        }
        self.index.remove(&view);
        self.list[i as usize].1 = ((generation + 1) & GENERATIONS).max(1);
        self.free.push(i);
        self.changed(i);
    }

    fn entry_made(&mut self, view: View) -> [u32; 2] {
        let i = match self.index.get(&view) {
            Some(&i) => i,
            None => {
                let i = match self.free.pop() {
                    Some(i) => {
                        self.list[i as usize].0 = view.clone();
                        i
                    }
                    None => {
                        self.list.push((view.clone(), 1));
                        self.list.len() as u32 - 1
                    }
                };
                for r in view.resources().into_iter().filter(|&r| r != 0) {
                    self.by_resource.or_default(r).push(i);
                }
                self.index.insert(view, i);
                self.changed(i);
                i
            }
        };
        [i, self.list[i as usize].1]
    }
}

impl ViewTable {
    #[cfg_attr(not(test), allow(dead_code))]
    fn new(split: bool, gates: bool) -> Self {
        Self::with(split, gates, false)
    }

    /// A table split or not, through gates or not, and published for readers
    /// that take no lock or not (`VICTORY_VIEW_TABLE`).
    fn with(split: bool, gates: bool, published: bool) -> Self {
        ViewTable {
            views: Shared::new(Views::new(split, published), gates),
            shapes: Shared::new(ViewShapes::new(split, published), gates),
            split,
            published: published.then(|| Published { entries: published::Slots::new(), shapes: published::Slots::new() }),
        }
    }

    /// The entries `views` made or freed, and the shapes it added (with the
    /// shapes under its lock), published: by a writer, before it lets the
    /// table go.
    fn publish(&self, views: &mut Views) {
        let Some(p) = &self.published else {
            return;
        };
        let Views { list, changed, placed, .. } = views;
        for i in changed.iter_mut().flat_map(|c| c.drain(..)) {
            if let Some(entry) = list.get(i as usize) {
                p.entries.set(i as usize, entry.clone(), &published::DOMAIN);
            }
        }
        self.publish_shapes(placed);
        published::DOMAIN.collect_some();
    }

    /// The shapes `shapes` added, published (as [`ViewTable::publish`]).
    fn publish_shapes(&self, shapes: &mut ViewShapes) {
        let Some(p) = &self.published else {
            return;
        };
        let ViewShapes { shapes: list, changed, .. } = shapes;
        for at in changed.iter_mut().flat_map(|c| c.drain(..)) {
            if let Some(shape) = list.get(at as usize) {
                p.shapes.set(at as usize, *shape, &published::DOMAIN);
            }
        }
    }

    /// Entry `i`'s view if `generation` is still its own, read with no lock
    /// (`VICTORY_VIEW_TABLE`); `None` where that cannot be (the table not
    /// published, no reader's place left, an entry past those published).
    fn published_entry(&self, i: u32, generation: u32) -> Option<Option<View>> {
        let p = self.published.as_ref()?;
        let _in = published::Pin::new()?;
        // SAFETY: this thread is in the epochs until `_in` goes.
        match unsafe { p.entries.get(i as usize) } {
            published::Got::Here((view, current)) => Some((*current == generation).then(|| view.clone())),
            published::Got::Empty => Some(None),
            published::Got::Beyond => None,
        }
    }

    /// The view of placed memory the record words name, read with no lock (as
    /// [`ViewTable::published_entry`]).
    fn published_placed(&self, i: u32, generation: u32) -> Option<Option<View>> {
        let p = self.published.as_ref()?;
        let _in = published::Pin::new()?;
        // SAFETY: as above.
        match unsafe { p.shapes.get((payload(i, generation) >> PLACED_ADDRESS_BITS) as usize) } {
            published::Got::Here(shape) => Some(Some(placed_view(shape, i, generation))),
            published::Got::Empty => Some(None),
            published::Got::Beyond => None,
        }
    }

    fn views_read(&self) -> SharedRead<'_, Views> {
        shared(&self.views)
    }

    fn views_write(&self) -> SharedWrite<'_, Views> {
        alone(&self.views)
    }

    fn shapes_read(&self) -> ShapesRead<'_> {
        if self.split {
            ShapesRead::Apart(shared(&self.shapes))
        } else {
            ShapesRead::Joint(self.views_read())
        }
    }

    /// The number of `shape`, made if it is new ([`ViewShapes::shape`]),
    /// with the shapes taken alone.
    fn shape_made(&self, shape: Shape) -> Option<u32> {
        if self.split {
            let mut shapes = alone(&self.shapes);
            let made = shapes.shape(shape);
            self.publish_shapes(&mut shapes);
            made
        } else {
            let mut views = self.views_write();
            let made = views.placed.shape(shape);
            self.publish(&mut views);
            made
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn reader(&self) -> ViewsReader<'_> {
        ViewsReader {
            table: self,
            views: None,
            shapes: None,
            pin: None,
        }
    }

    /// The two words that name `view` in a record: the view itself where its
    /// kind allows ([`Views`]), else its table entry.
    fn words_for(&self, view: View) -> [u32; 2] {
        use std::sync::atomic::Ordering::Relaxed;
        if inline() {
            match &view {
                View::Constant(address, size) => {
                    if let Some(words) = constant_words(*address, *size) {
                        NAMED_WHOLE[0].fetch_add(1, Relaxed);
                        return words;
                    }
                }
                View::Placed(unordered, resource, desc) => {
                    let (shape, address) = shape_of(*unordered, resource, desc);
                    if address >> PLACED_ADDRESS_BITS == 0 {
                        // Nearly every placed view has a shape seen before.
                        let known = self.shapes_read().shape_index.get(&shape).copied();
                        let shape = known.or_else(|| self.shape_made(shape));
                        if let Some(shape) = shape {
                            NAMED_WHOLE[1].fetch_add(1, Relaxed);
                            return placed_words(shape, address);
                        }
                    }
                }
                _ => {}
            }
        }
        // A view written before keeps its entry and generation.
        if let Some(words) = self.views_read().entry_of(&view) {
            return words;
        }
        let mut views = self.views_write();
        let words = views.entry(view);
        self.publish(&mut views);
        words
    }

    /// The views naming `resource` go stale ([`forget`]).
    fn forget(&self, resource: usize) {
        // Most resources released never had a view written of them: with the
        // table split that is seen with the table shared, and the readers
        // are not held up (upstream 9a8249b2). (A view of it written by
        // another thread just after the look stays, as it would have had
        // this call taken the table alone a moment sooner.)
        if self.split && !self.views_read().by_resource.contains_key(&resource) {
            return;
        }
        let mut views = self.views_write();
        let Some(entries) = views.by_resource.remove(&resource) else {
            return;
        };
        for i in entries {
            let (view, generation) = views.list[i as usize].clone();
            // Entries freed through a view's other resource may hold another
            // view by now.
            if views.index.get(&view) != Some(&i) || !view.resources().contains(&resource) {
                continue;
            }
            views.index.remove(&view);
            // (Below the bits that say a record is no table entry.)
            views.list[i as usize].1 = ((generation + 1) & GENERATIONS).max(1);
            // The view's other resource (a counter) keeps a stale entry, which
            // `forget` of that resource skips.
            views.free.push(i);
            views.changed(i);
        }
        self.publish(&mut views);
    }

    /// The view the record words `i` and `generation` name: the one they hold
    /// whole, or the view of entry `i` if `generation` is still its own.
    fn view_at(&self, i: u32, generation: u32) -> Option<View> {
        match generation >> KIND_SHIFT {
            0 => {
                if let Some(found) = self.published_entry(i, generation) {
                    return found;
                }
                let views = self.views_read();
                let (view, current) = views.list.get(i as usize)?;
                (*current == generation).then(|| view.clone())
            }
            CONSTANT => Some(constant_of(i, generation)),
            PLACED => {
                if let Some(found) = self.published_placed(i, generation) {
                    return found;
                }
                self.shapes_read().placed_of(i, generation)
            }
            _ => None,
        }
    }
}

/// The two words that name `view` in a record ([`ViewTable::words_for`]).
fn words_for(view: View) -> [u32; 2] {
    TABLE.words_for(view)
}

#[cfg_attr(not(any(test, all(windows, feature = "diagnostics"))), allow(dead_code))]
fn views_read() -> SharedRead<'static, Views> {
    TABLE.views_read()
}

#[cfg_attr(not(any(test, all(windows, feature = "diagnostics"))), allow(dead_code))]
fn shapes_read() -> ShapesRead<'static> {
    TABLE.shapes_read()
}

/// For the memory line: the distinct views kept ([`Views`]), those of them
/// free for reuse, and the bytes the table and its index hold for them (an
/// estimate: an entry of the table, and one of the index with its share of
/// a tree node; the shapes likewise); then the entries that are constant
/// buffer views and views of placed memory (those that did not fit a
/// record, or all of them with `VICTORY_VIEW_INLINE=0`), the shapes of
/// placed views kept, and the views named whole in their records since the
/// start: constant buffer views, views of placed memory.
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn views_kept() -> [u64; 8] {
    use std::sync::atomic::Ordering::Relaxed;
    // (One lock at a time: with one lock for both, a second shared take of
    // it behind a waiting writer would never be given.)
    let (shapes_kept, shapes_indexed, shapes_len) = {
        let shapes = shapes_read();
        (shapes.shapes.capacity() as u64, shapes.shape_index.len() as u64, shapes.shapes.len() as u64)
    };
    let views = views_read();
    let each = size_of::<(View, u32)>() as u64;
    let shape = size_of::<Shape>() as u64;
    let (mut constants, mut placed) = (0, 0);
    for (view, _) in &views.list {
        match view {
            View::Constant(..) => constants += 1,
            View::Placed(..) => placed += 1,
            _ => {}
        }
    }
    [
        views.list.len() as u64,
        views.free.len() as u64,
        views.list.capacity() as u64 * each
            + views.index.len() as u64 * each * 3 / 2
            + shapes_kept * shape
            + shapes_indexed * shape * 3 / 2,
        constants,
        placed,
        shapes_len,
        NAMED_WHOLE[0].load(Relaxed),
        NAMED_WHOLE[1].load(Relaxed),
    ]
}

impl View {
    /// The resource objects the view names.
    fn resources(&self) -> [usize; 2] {
        match *self {
            View::Shader(r, _) => [r, 0],
            View::Unordered(r, counter, _) => [r, counter],
            _ => [0, 0],
        }
    }

    /// The texture object the view is of, if that texture has no host copy
    /// yet (`crate::resource::host_waits`): a slot written with such a
    /// view is left null until the texture is first used.
    #[cfg(windows)]
    fn waiting_texture(&self) -> Option<usize> {
        match *self {
            View::Shader(r, _) | View::Unordered(r, _, _)
                if crate::resource::host_waits(r as This) =>
            {
                Some(r)
            }
            _ => None,
        }
    }
}

/// Title slots (their handles) written with a view of a texture object
/// that had no host copy then, by texture. A title texture gets its host
/// copy on first use (`resource.rs` `Hosted`), and the title
/// writes each texture's views into its view heap when it creates the
/// texture: making those host slots would make every host copy at once.
/// They are made when the texture is: translated shaders index the heap
/// directly, so a slot is not always made again by the draw that reads it.
#[cfg(windows)]
static WAITING: std::sync::Mutex<std::collections::BTreeMap<usize, Vec<u64>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Textures given their host copy since [`make_waiting`] last ran.
#[cfg(windows)]
static MADE_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
/// Lock-free mirror of `!MADE_LATE.is_empty()` so [`make_waiting`] skips
/// locking on submissions with no newly-made textures.
#[cfg(windows)]
static HAS_MADE_LATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Title texture `resource` was given its host copy (called under that
/// texture's own lock: nothing else is locked here).
#[cfg(windows)]
pub(crate) fn texture_made(resource: usize) {
    let mut made = MADE_LATE.lock().unwrap_or_else(|e| e.into_inner());
    made.push(resource);
    HAS_MADE_LATE.store(true, std::sync::atomic::Ordering::Release);
}

/// The slot at `handle` was written with a view of texture `resource`,
/// which has no host copy: it waits for one.
#[cfg(windows)]
fn wait_for(resource: usize, handle: u64) {
    /// A texture with more slots waiting than this is in use for all we
    /// know (its views are being copied about): its host copy is made.
    const MOST: usize = 64;
    let many = {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let slots = waiting.entry(resource).or_default();
        if !slots.contains(&handle) {
            slots.push(handle);
        }
        slots.len() > MOST
    };
    // A small texture written through unordered access alone may be taken
    // from the heap by index only, by the programs that write it and those
    // that read it: no list would ever name it, and the slot would wait for
    // ever (`crate::resource::made_with_its_view`).
    static UNORDERED_NOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = !many && crate::resource::made_with_its_view(resource as This);
    if now {
        let n = UNORDERED_NOW.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!(
                n,
                "host copies made for small unordered-access textures when their views were written into the view heap, since the start (VICTORY_UNORDERED_NOW_KB)"
            );
        }
    }
    if many || now {
        // Makes it, and notes it made.
        let _ = crate::resource::host_copy(resource as This);
    } else if !crate::resource::host_waits(resource as This) {
        // Made by another thread since the slot was looked at: that making
        // may have been taken by `make_waiting` before this slot was noted.
        texture_made(resource);
    }
}

/// Makes the host slots that waited for a texture's host copy, for the
/// textures made since the last call. Called before a submission runs, by
/// the thread that submits: a slot is read when a list runs.
#[cfg(windows)]
pub(crate) fn make_waiting() {
    if !HAS_MADE_LATE.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let made = {
        let mut guard = MADE_LATE.lock().unwrap_or_else(|e| e.into_inner());
        HAS_MADE_LATE.store(false, std::sync::atomic::Ordering::Release);
        std::mem::take(&mut *guard)
    };
    for resource in made {
        let handles = WAITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&resource);
        for handle in handles.into_iter().flatten() {
            // Only if the slot still holds a view of that texture: the
            // title may have written it since (and a view of another
            // texture without a host copy must go on waiting).
            // (Looked up first: the handle is read only while its heap is
            // there.)
            // (The heap stays while the lock is held: `mirror`.)
            let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
            let Some(&(_, _, at)) = heaps.iter().find(|&&(start, end, _)| (start..end).contains(&handle)) else {
                continue;
            };
            // SAFETY: a registered heap, live while the lock is held.
            let heap = unsafe { &*(at as *const Heap) };
            let Some(index) = heap.index(handle) else {
                continue;
            };
            let same = match view(handle) {
                Some(View::Shader(r, _) | View::Unordered(r, _, _)) => r == resource,
                _ => false,
            };
            if same && let Some(Some(host)) = heap.host.get() {
                host.mirror(index, handle, true);
            }
        }
    }
}

// Slot eviction (`VICTORY_SLOT_EVICT=1`, `crate::resource::slot_evict`): memory stack by
// skornuta (skornuta/victory-memory-stack 57fb136, GPL-3.0), patch 06 and its base.

/// For `crate::resource::slot_evict`: of the host textures `raws` (raw
/// pointer to title texture), those shown only by title slots a draw makes
/// again by itself (`HostHeap::slots_showing`), with those slots as (heap,
/// index). A texture any other slot shows is left out (the third result
/// counts them). So is one any of whose slots a draw's table showed after
/// frame `cutoff` (the second result counts them): a texture drawn through
/// a table every frame never asks for its host copy again, so its last use
/// is old although it is on screen. The fourth result: with
/// `VICTORY_SAMPLED_MARKS=1`, the textures left out for the third reason
/// that no shader marked since `cutoff` through any of their slots, and no
/// table showed (`crate::sampled`): those eviction could take if it trusted
/// the marks. With `VICTORY_SAMPLED_EVICT=1` it does, for those whose
/// other slots are all a draw's to make again: their slots picked by index
/// come with the others, flagged (the third field), and are queued again
/// once a shader reads them (`crate::sampled::evicted`).
#[cfg(windows)]
#[allow(clippy::type_complexity)]
pub(crate) fn evictable_slots(
    raws: &std::collections::HashMap<usize, usize>,
    frame: u64,
    cutoff: u64,
) -> (std::collections::HashMap<usize, Vec<(usize, u32, bool)>>, u64, u64, Vec<usize>) {
    let set: std::collections::HashSet<usize> = raws.keys().copied().collect();
    let mut by_texture: std::collections::HashMap<usize, Vec<(usize, u32, bool)>> = std::collections::HashMap::new();
    let mut blocked = std::collections::HashSet::new();
    // Blocked for another reason than being picked by index.
    let mut other = std::collections::HashSet::new();
    let mut seen = std::collections::HashSet::new();
    let mut sampled = std::collections::HashSet::new();
    {
        // (The heaps stay while the lock is held: `mirror`.)
        let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
        for &(_, _, at) in heaps.iter() {
            // SAFETY: a registered heap, live while the lock is held.
            let Some(Some(host)) = unsafe { &*(at as *const Heap) }.host.get() else {
                continue;
            };
            for (index, raw, ok, lately, indexed) in host.slots_showing(&set, frame, cutoff) {
                if lately {
                    seen.insert(raw);
                }
                if crate::sampled::sampled_since(index, cutoff).unwrap_or(true) {
                    sampled.insert(raw);
                }
                if ok || indexed {
                    by_texture.entry(raw).or_default().push((at, index, indexed));
                }
                if !ok {
                    blocked.insert(raw);
                }
                if !ok && !indexed {
                    other.insert(raw);
                }
            }
        }
    }
    let kept = seen.iter().filter(|raw| !blocked.contains(raw)).count() as u64;
    let cold = blocked
        .iter()
        .filter(|raw| !sampled.contains(raw) && !seen.contains(raw))
        .filter_map(|raw| raws.get(raw).copied())
        .collect();
    let trusted = crate::sampled::evict_on();
    by_texture.retain(|raw, _| {
        !seen.contains(raw) && (!blocked.contains(raw) || trusted && !other.contains(raw) && !sampled.contains(raw))
    });
    (
        by_texture.into_iter().filter_map(|(raw, slots)| Some((*raws.get(&raw)?, slots))).collect(),
        kept,
        blocked.len() as u64,
        cold,
    )
}

/// Puts the slots of title texture `resource` back to waiting for its host
/// copy ([`evictable_slots`]): null now, made again when the texture is
/// ([`make_waiting`]) or after the draw that reads them through a table.
/// Returns how many were made. Called before the host copy is let go.
#[cfg(windows)]
pub(crate) fn evict_slots(resource: usize, slots: &[(usize, u32, bool)]) -> u64 {
    let mut n = 0;
    for &(at, index, indexed) in slots {
        // (The heap stays while the lock is held: `mirror`.)
        let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
        if !heaps.iter().any(|&(_, _, h)| h == at) {
            continue;
        }
        // SAFETY: a registered heap, live while the lock is held.
        let heap = unsafe { &*(at as *const Heap) };
        let (Some(handle), Some(Some(host))) = (heap.handle(index), heap.host.get()) else {
            continue;
        };
        if host.texture_slot_evicted(index) {
            drop(heaps);
            if indexed {
                crate::sampled::evicted(at, index);
            }
            let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
            let handles = waiting.entry(resource).or_default();
            if !handles.contains(&handle) {
                handles.push(handle);
            }
            n += 1;
        }
    }
    n
}

/// Slot `index` of heap `at`, picked by index and put back to null by slot
/// eviction, was read by a shader since (`crate::sampled`): queued again
/// ([`HostHeap::texture_slot_sampled_again`]) if the heap is still there.
#[cfg(windows)]
pub(crate) fn sampled_again(at: usize, index: u32) {
    // (The heap stays while the lock is held: `mirror`.)
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    if !heaps.iter().any(|&(_, _, h)| h == at) {
        return;
    }
    // SAFETY: a registered heap, live while the lock is held.
    if let Some(Some(host)) = unsafe { &*(at as *const Heap) }.host.get() {
        host.texture_slot_sampled_again(index);
    }
}

/// Shaders read the title slots `slots` by an index they worked out since
/// their marks were last taken (`crate::sampled`), while some slot showed
/// the grey stand-in: told to every view heap
/// ([`host::HostHeap::slots_sampled`]).
#[cfg(windows)]
pub(crate) fn sampled_standin(slots: &[u32]) {
    // (The heaps stay while the lock is held: `mirror`.)
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    for &(_, _, at) in heaps.iter() {
        // SAFETY: a registered heap, live while the lock is held.
        if let Some(Some(host)) = unsafe { &*(at as *const Heap) }.host.get() {
            host.slots_sampled(slots);
        }
    }
}

fn record(handle: u64, view: View) {
    if handle == 0 {
        return;
    }
    let [i, generation] = words_for(view);
    // SAFETY: the handle is a descriptor slot, at least 16 bytes.
    unsafe { (handle as *mut [u32; 3]).write_unaligned([VIEW_TAG, i, generation]) };
    // A persistent table written (`VICTORY_TABLES`): its description is found again.
    if crate::tablefill::on() {
        crate::tablefill::written(handle, 32);
    }
    #[cfg(windows)]
    mirror(handle);
}

/// The title released `resource`: the views naming it go stale.
pub(crate) fn forget(resource: usize) {
    #[cfg(windows)]
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&resource);
    TABLE.forget(resource);
}

/// The view the record words `i` and `generation` name
/// ([`ViewTable::view_at`]).
fn view_at(i: u32, generation: u32) -> Option<View> {
    TABLE.view_at(i, generation)
}

/// The words of the record at `handle`, if they are a view's.
pub(crate) fn record_at(handle: u64) -> Option<[u32; 3]> {
    if handle == 0 {
        return None;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    let words = unsafe { (handle as *const [u32; 3]).read_unaligned() };
    (words[0] == VIEW_TAG).then_some(words)
}

/// The view recorded at `handle`, if one is (and its resource is alive).
pub(crate) fn view(handle: u64) -> Option<View> {
    if handle == 0 {
        return None;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    let [tag, i, generation] = unsafe { (handle as *const [u32; 3]).read_unaligned() };
    if tag != VIEW_TAG {
        return None;
    }
    view_at(i, generation)
}

/// A description of `N` words, if the title passes one.
fn words<const N: usize>(desc: *const [u32; N]) -> Option<[u32; N]> {
    // SAFETY: the title passes a description or null.
    (!desc.is_null()).then(|| unsafe { desc.read_unaligned() })
}

/// Device method.
///
/// A null `desc` writes a null CBV (`Constant(0, 0)`), as D3D12's
/// `CreateConstantBufferView` does with a null description: leaving the slot
/// untouched would keep a stale view active (Marvisak/VIctory#2449).
pub(crate) extern "system" fn create_cbv(_: This, desc: *const [u32; 4], handle: u64) {
    let view = match words(desc) {
        Some([lo, hi, size, _]) => {
            let address = u64::from(lo) | u64::from(hi) << 32;
            View::Constant(address, size)
        }
        None => View::Constant(0, 0),
    };
    record(handle, view);
}

/// Device method.
pub(crate) extern "system" fn create_srv(
    _: This,
    resource: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    record(handle, View::Shader(resource as usize, words(desc)));
}

/// Device method.
pub(crate) extern "system" fn create_uav(
    _: This,
    resource: This,
    counter: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let view = View::Unordered(resource as usize, counter as usize, words(desc));
    record(handle, view);
}

/// Device methods 0x230 and 0x238: shader resource and unordered access
/// views of memory the title placed itself, `(resource desc, view desc,
/// handle)`.
pub(crate) extern "system" fn create_placed_srv(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let (resource, desc) = normal_placed(false, resource, desc);
        #[cfg(all(windows, feature = "diagnostics"))]
        crate::re_mem::placed_view(false, &desc);
        record(handle, View::Placed(false, resource, desc));
    }
}

pub(crate) extern "system" fn create_placed_uav(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let (resource, desc) = normal_placed(true, resource, desc);
        #[cfg(all(windows, feature = "diagnostics"))]
        crate::re_mem::placed_view(true, &desc);
        record(handle, View::Placed(true, resource, desc));
    }
}

/// A placed view as the title gives it carries bytes no view reads: the
/// padding of the resource description (words 1 and 13), of a shader
/// resource view's description (word 3), and the union's words past the
/// member of the view's dimension. The title leaves them as its stack held
/// them, so nearly every view of placed memory was a shape of its own: run
/// leak1 filled the 4,194,304 shapes the records can name in 20 minutes on
/// the water, then made 5.6 million table entries that nothing lets go
/// (3.3 GB), and the frame time doubled; the reported slow-down, white
/// picture and stuttering sound after long play. Those bytes are cleared.
/// With `VICTORY_PLACED_FOLD=1`, a buffer view's first element is folded
/// into its address and its buffer's width made the view's own length, so
/// views of one ring of buffers at many offsets are one shape (off: it
/// swapped clothing for single frames).
/// `VICTORY_PLACED_NORMAL=0`: kept as the title gave them, as before.
/// `VICTORY_PLACED_FOLD=1`: [`normal_placed`] also folds a buffer view's
/// first element into its address.
fn placed_fold() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLACED_FOLD").is_some_and(|v| v == "1"))
}

fn normal_placed(unordered: bool, mut resource: [u32; 14], mut desc: [u32; 16]) -> ([u32; 14], [u32; 16]) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("VICTORY_PLACED_NORMAL").is_none_or(|v| v != "0")) {
        return (resource, desc);
    }
    resource[1] = 0;
    resource[13] = 0;
    // The union's first word, and the words of the dimension's member
    // (unknown dimensions keep all of them).
    let (start, used) = if unordered {
        (2, match desc[1] {
            1 => 7,
            2 => 1,
            3 => 3,
            4 => 2,
            5 => 4,
            6 => 1,
            7 => 2,
            8 => 3,
            _ => 8,
        })
    } else {
        desc[3] = 0;
        (4, match desc[1] {
            1 => 5,
            2 => 3,
            3 => 5,
            4 => 4,
            5 => 6,
            6 => 1,
            7 => 2,
            8 => 3,
            9 => 3,
            10 => 5,
            11 => 2,
            _ => 6,
        })
    };
    for w in &mut desc[(start + used).min(10)..10] {
        *w = 0;
    }
    // A buffer view of a buffer: its first element into its address
    // (`VICTORY_PLACED_FOLD=1`; off by default). With it on, characters'
    // clothing and caps changed to other variants of theirs for single frames
    // in cutscenes (the boat ride, RTX 5070, 2026-11-27): views the title
    // keeps apart were taken for one. `VICTORY_PLACED_NORMAL=0` (no
    // clearing either) had it gone too; the clearing above alone was our
    // own before this merge, and keeps the shapes from leaking.
    if resource[0] == 1 && desc[1] == 1 && placed_fold() {
        let (count, stride, flags) = if unordered { (desc[4], desc[5], desc[8]) } else { (desc[6], desc[7], desc[8]) };
        // (Raw: a flag of 1 in both kinds of view.)
        let element = if stride > 0 {
            u64::from(stride)
        } else if flags & 1 != 0 {
            4
        } else {
            crate::resource::element(desc[0]).map_or(0, |(bytes, _)| bytes)
        };
        if element > 0 {
            let first = u64::from(desc[start]) | u64::from(desc[start + 1]) << 32;
            let address = (u64::from(desc[10]) | u64::from(desc[11]) << 32).wrapping_add(first.wrapping_mul(element));
            let len = u64::from(count) * element;
            (desc[start], desc[start + 1]) = (0, 0);
            (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
            (resource[4], resource[5]) = (len as u32, (len >> 32) as u32);
        }
    }
    (resource, desc)
}

/// Device method.
pub(crate) extern "system" fn create_sampler(_: This, desc: *const [u32; 13], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::Sampler(desc));
    }
}

/// Device method 0x1e8.
pub(crate) extern "system" fn create_sampler_x(_: This, desc: *const [u32; 27], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::ConsoleSampler(desc));
    }
}

/// Device method: `count` descriptors of `kind` from `src` to `dst`.
pub(crate) extern "system" fn copy_simple(_: This, count: u32, dst: u64, src: u64, kind: u32) {
    let Some(step) = increment(kind).map(u64::from) else {
        return;
    };
    let len = u64::from(count) * step;
    if dst != 0 && src != 0 {
        // SAFETY: both ranges are descriptor slots the title owns.
        #[cfg(windows)]
        unsafe {
            crate::titlewrite::put(dst as *mut u8, src as *const u8, len as usize)
        };
        // SAFETY: as above.
        #[cfg(not(windows))]
        unsafe {
            std::ptr::copy(src as *const u8, dst as *mut u8, len as usize)
        };
        // Persistent tables written (`VICTORY_TABLES`): their descriptions are found again.
        if crate::tablefill::on() {
            crate::tablefill::written(dst, len);
        }
        #[cfg(windows)]
        mirror_range(dst, count, step);
    }
}

/// Device method: ranges of descriptors (start and count each) gathered
/// from the sources and scattered to the destinations, in order.
#[allow(clippy::too_many_arguments)] // the method's own arguments
pub(crate) extern "system" fn copy(
    _: This,
    dst_ranges: u32,
    dst_starts: *const u64,
    dst_sizes: *const u32,
    src_ranges: u32,
    src_starts: *const u64,
    src_sizes: *const u32,
    kind: u32,
) {
    let Some(step) = increment(kind) else {
        return;
    };
    if dst_starts.is_null() || src_starts.is_null() {
        return;
    }
    // (Read as they are reached, where two lists were made for every call
    // only to be walked once: per-frame review 2026-12-01. The copies
    // write descriptors, never the title's arrays of ranges.)
    scatter(
        copy_ranges(dst_ranges, dst_starts, dst_sizes),
        copy_ranges(src_ranges, src_starts, src_sizes),
        step,
        |n, to, from| copy_simple(std::ptr::null(), n, to, from, kind),
    );
}

/// Each range of a [`copy`] as (start, count), in order; a null size array
/// means one descriptor per range.
fn copy_ranges(n: u32, starts: *const u64, sizes: *const u32) -> impl Iterator<Item = (u64, u32)> {
    (0..n as usize).map(move |i| {
        // SAFETY: the title passes `n` starts and sizes (or null sizes).
        unsafe {
            (
                *starts.add(i),
                if sizes.is_null() { 1 } else { *sizes.add(i) },
            )
        }
    })
}

/// The descriptors of the ranges `src` gathered and scattered to the ranges
/// `dst` ([`copy_ranges`]), in order, `step` bytes apart: `copy(n, to,
/// from)` for each run of `n` that lies in one range of each. Stops where
/// `dst` has no room left.
fn scatter(
    mut dst: impl Iterator<Item = (u64, u32)>,
    src: impl Iterator<Item = (u64, u32)>,
    step: u32,
    mut copy: impl FnMut(u32, u64, u64),
) {
    let (mut to, mut room) = dst.next().unwrap_or((0, 0));
    for (mut from, mut left) in src {
        while left > 0 {
            while room == 0 {
                let Some(next) = dst.next() else { return };
                (to, room) = next;
            }
            let n = left.min(room);
            copy(n, to, from);
            let bytes = u64::from(n) * u64::from(step);
            (to, from, room, left) = (to + bytes, from + bytes, room - n, left - n);
        }
    }
}

/// The view recorded at `handle`, if one is.
pub(crate) fn rtv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, RTV_TAG)
}

/// The depth view recorded at `handle`, if one is.
pub(crate) fn dsv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, DSV_TAG)
}

fn tagged_record(handle: u64, tag: u32) -> Option<RtvRecord> {
    if handle == 0 {
        return None;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    let record = unsafe { (handle as *const RtvRecord).read_unaligned() };
    (record.tag == tag).then_some(record)
}

/// Device method.
pub(crate) extern "system" fn create_heap(
    _: This,
    desc_ptr: *const HeapDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc_ptr.as_ref() }) else {
        return E_INVALIDARG;
    };
    let Some(size) = increment(desc.kind).map(|i| u64::from(i) * u64::from(desc.count.max(1)))
    else {
        return E_INVALIDARG;
    };
    // SAFETY: read only as a hint: a title that passes the plain
    // description has its own stack or data after it.
    let placement = unsafe { desc_ptr.add(1).cast::<Placement>().read_unaligned() };
    // shortcut: a placement is recognised by its size matching the count,
    // since the plain and extended descriptions share the slot and the
    // interface version; find the flag that tells them apart if a title
    // trips over this.
    let placed = placement.address != 0 && placement.size == size;
    tracing::debug!(?desc, placed, "descriptor heap");
    let (start, memory) = if placed {
        if placement.address.checked_add(size).is_none() {
            return E_INVALIDARG;
        }
        (placement.address, None)
    } else {
        match Memory::zeroed(size, 64) {
            Ok(memory) => (memory.address(), Some(memory)),
            Err(hr) => return hr,
        }
    };
    let visible = desc.flags & SHADER_VISIBLE != 0 && matches!(desc.kind, VIEWS_KIND | SAMPLERS);
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc,
        start,
        memory,
        #[cfg(windows)]
        host: std::sync::OnceLock::new(),
        #[cfg(windows)]
        pending: Default::default(),
        #[cfg(windows)]
        written: (placed && visible)
            .then(|| crate::watch::track(start as usize, size as usize, true))
            .flatten(),
    });
    #[cfg(windows)]
    if visible {
        let at = std::ptr::from_ref::<Heap>(&heap) as usize;
        let mut heaps = SHADER_HEAPS.write().unwrap_or_else(|e| e.into_inner());
        heaps.push((start, start + size, at));
    }
    #[cfg(not(windows))]
    let _ = visible;
    object::hand_out(DESCRIPTOR_HEAP, heap, iid, &HEAP_IIDS, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &HEAP_IIDS).then_some(this);
    object::answer(DESCRIPTOR_HEAP, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Heap>(this)
}
extern "system" fn desc(this: This, out: *mut HeapDesc) {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a description.
        unsafe { out.write(heap(this).desc) };
    }
}
/// The same address for the CPU and the GPU start.
extern "system" fn start(this: This) -> u64 {
    heap(this).start
}

/// IUnknown 3, object 4, device child 1, heap 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<DESCRIPTOR_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = desc as *const (); // 0x40
    f[9] = start as *const (); // 0x48 CPU
    f[10] = start as *const (); // 0x50 GPU
    Table(f)
};

/// A shader-visible view heap of `count` slots in memory of its own, for tests.
#[cfg(test)]
pub(crate) fn test_view_heap(count: u32) -> This {
    // (The plain description, with nothing after it that looks like a placement.)
    let descs = [HeapDesc { kind: VIEWS_KIND, count, flags: SHADER_VISIBLE, nodes: 0 }, HeapDesc { kind: 0, count: 0, flags: 0, nodes: 0 }];
    let mut out = std::ptr::null();
    assert_eq!(create_heap(std::ptr::null(), descs.as_ptr(), &HEAP_IIDS[0], &mut out), crate::object::S_OK);
    out
}

/// The title writes `view` at `handle`, as its view creations do, for tests.
#[cfg(test)]
pub(crate) fn test_record(handle: u64, view: View) {
    record(handle, view);
}

/// The table of views as published for readers that take no lock (`VICTORY_VIEW_TABLE`, build plan part B5;
/// [`ViewTable`]): slots of immutable snapshots, each replaced whole by the one writer of its table, and the epochs by
/// which a replaced snapshot is let go only once no reader may still read it.
///
/// A reader says it is in ([`Domain::enter`]): it writes the epoch it began in, on a line of memory of its own, and
/// reads whatever snapshots it finds until it says it is out ([`Domain::leave`]). A writer puts the new snapshot in
/// the slot, then retires the old one under the epoch it moves on from ([`Domain::retire`]). The old one is let go
/// ([`Domain::collect`]) once every reader in began in a later epoch: a reader that began after the epoch moved found
/// the new snapshot (the slot's write, the epoch's move, a reader's word and its reads of slots are all in one order),
/// and one that was in before keeps the old one until it leaves. Nothing a reader does writes memory another thread
/// writes.
mod published {
    use std::cell::Cell;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering::AcqRel, Ordering::Acquire, Ordering::Relaxed};
    use std::sync::atomic::{Ordering::Release, Ordering::SeqCst};

    /// Readers that can be in at once: a thread past them reads under the table's locks, as before.
    pub(super) const READERS: usize = 256;
    /// Retired snapshots a writer lets pile up before it looks at the readers ([`Domain::collect_some`]).
    const COLLECT_AT: usize = 32;

    /// A reader's word: the epoch it began in, 0 while it is out. On lines of its own (the processor fetches the
    /// neighbouring line along).
    #[repr(align(128))]
    struct Word(AtomicU64);

    /// The epochs, the readers' words, and the snapshots retired and not let go yet (with the epoch each was retired
    /// under).
    pub(super) struct Domain {
        epoch: AtomicU64,
        readers: [Word; READERS],
        taken: [AtomicBool; READERS],
        retired: Mutex<Vec<(u64, Box<dyn Send>)>>,
    }

    /// The domain of the layer's tables of views; a thread's reader place in it is its own for its life ([`Pin`]).
    pub(super) static DOMAIN: Domain = Domain::new();

    impl Domain {
        pub(super) const fn new() -> Self {
            Domain {
                epoch: AtomicU64::new(1),
                readers: [const { Word(AtomicU64::new(0)) }; READERS],
                taken: [const { AtomicBool::new(false) }; READERS],
                retired: Mutex::new(Vec::new()),
            }
        }

        /// A reader's place nobody has, now this caller's; none if all are taken.
        pub(super) fn claim(&self) -> Option<usize> {
            (0..READERS).find(|&i| self.taken[i].compare_exchange(false, true, AcqRel, Relaxed).is_ok())
        }

        /// The reader's place `reader` is given back (its thread ends).
        pub(super) fn give_back(&self, reader: usize) {
            self.readers[reader].0.store(0, Release);
            self.taken[reader].store(false, Release);
        }

        /// Reader `reader` is in: what it reads from now on stays until it leaves.
        pub(super) fn enter(&self, reader: usize) {
            let epoch = self.epoch.load(SeqCst);
            self.readers[reader].0.store(epoch, SeqCst);
        }

        /// Reader `reader` is out: it holds no snapshot.
        pub(super) fn leave(&self, reader: usize) {
            self.readers[reader].0.store(0, Release);
        }

        /// `old`, a snapshot no slot holds any more, is retired: let go once no reader may still read it.
        pub(super) fn retire(&self, old: Box<dyn Send>) {
            let epoch = self.epoch.fetch_add(1, SeqCst);
            self.retired.lock().unwrap_or_else(|e| e.into_inner()).push((epoch, old));
        }

        /// The snapshots retired before every reader that is in began, let go: how many.
        pub(super) fn collect(&self) -> usize {
            let mut retired = self.retired.lock().unwrap_or_else(|e| e.into_inner());
            if retired.is_empty() {
                return 0;
            }
            let oldest = self.readers.iter().map(|r| r.0.load(SeqCst)).filter(|&e| e != 0).min().unwrap_or(u64::MAX);
            let before = retired.len();
            retired.retain(|&(epoch, _)| epoch >= oldest);
            before - retired.len()
        }

        /// [`Domain::collect`] once [`COLLECT_AT`] snapshots wait.
        pub(super) fn collect_some(&self) {
            let waiting = self.retired.lock().unwrap_or_else(|e| e.into_inner()).len();
            if waiting >= COLLECT_AT {
                self.collect();
            }
        }

        /// Snapshots retired and not let go yet.
        #[cfg(test)]
        pub(super) fn waiting(&self) -> usize {
            self.retired.lock().unwrap_or_else(|e| e.into_inner()).len()
        }
    }

    /// Slots in a chunk, and chunks.
    const CHUNK_BITS: u32 = 10;
    const CHUNK: usize = 1 << CHUNK_BITS;
    const CHUNKS: usize = 1 << 12;

    struct Chunk<T>([AtomicPtr<T>; CHUNK]);

    /// Slots of snapshots, `CHUNKS * CHUNK` of them, the chunks made as the first of their slots is published and kept
    /// until the slots go. One writer at a time (the table's lock).
    pub(super) struct Slots<T> {
        chunks: Box<[AtomicPtr<Chunk<T>>]>,
    }

    /// What a slot holds for a reader.
    pub(super) enum Got<'a, T> {
        Here(&'a T),
        /// Nothing published there.
        Empty,
        /// Past the slots: the reader asks the table under its lock.
        Beyond,
    }

    impl<T: Send + 'static> Slots<T> {
        pub(super) fn new() -> Self {
            Slots { chunks: (0..CHUNKS).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect() }
        }

        /// Slot `i` as published.
        ///
        /// # Safety
        /// The caller is a reader that is in ([`Domain::enter`]) in the domain the slots retire into, and stays in
        /// while it holds what it found.
        pub(super) unsafe fn get(&self, i: usize) -> Got<'_, T> {
            let Some(chunk) = self.chunks.get(i >> CHUNK_BITS) else {
                return Got::Beyond;
            };
            let chunk = chunk.load(SeqCst);
            if chunk.is_null() {
                return Got::Empty;
            }
            // SAFETY: a chunk lives as long as the slots.
            let at = unsafe { &(*chunk).0[i & (CHUNK - 1)] }.load(SeqCst);
            if at.is_null() {
                return Got::Empty;
            }
            // SAFETY: a published snapshot, let go only once this reader is out (by the caller).
            Got::Here(unsafe { &*at })
        }

        /// Publishes `value` at slot `i`, the snapshot it replaces retired into `domain`. By the slots' one writer.
        /// False for a slot past the slots.
        pub(super) fn set(&self, i: usize, value: T, domain: &Domain) -> bool {
            let Some(top) = self.chunks.get(i >> CHUNK_BITS) else {
                return false;
            };
            let mut chunk = top.load(Acquire);
            if chunk.is_null() {
                chunk = Box::into_raw(Box::new(Chunk(std::array::from_fn(|_| AtomicPtr::new(std::ptr::null_mut())))));
                top.store(chunk, SeqCst);
            }
            // SAFETY: a chunk lives as long as the slots.
            let old = unsafe { &(*chunk).0[i & (CHUNK - 1)] }.swap(Box::into_raw(Box::new(value)), SeqCst);
            if !old.is_null() {
                // SAFETY: made by `Box::into_raw` above, and no slot holds it now.
                domain.retire(unsafe { Box::from_raw(old) });
            }
            true
        }
    }

    impl<T> Drop for Slots<T> {
        fn drop(&mut self) {
            for chunk in self.chunks.iter() {
                let chunk = chunk.load(Acquire);
                if chunk.is_null() {
                    continue;
                }
                // SAFETY: made by `Box::into_raw`; nothing reads the slots once they go.
                let chunk = unsafe { Box::from_raw(chunk) };
                for at in chunk.0.iter() {
                    let at = at.load(Acquire);
                    if !at.is_null() {
                        // SAFETY: as above.
                        drop(unsafe { Box::from_raw(at) });
                    }
                }
            }
        }
    }

    /// A thread's reader place in [`DOMAIN`], and how many [`Pin`]s it holds.
    struct Mine {
        reader: Cell<Option<usize>>,
        refused: Cell<bool>,
        depth: Cell<u32>,
    }

    impl Drop for Mine {
        fn drop(&mut self) {
            if let Some(reader) = self.reader.get() {
                DOMAIN.give_back(reader);
            }
        }
    }

    thread_local! {
        static MINE: Mine = const { Mine { reader: Cell::new(None), refused: Cell::new(false), depth: Cell::new(0) } };
    }

    /// The calling thread in [`DOMAIN`] while this lives: in at the first, out with the last. None if no reader's
    /// place was left for the thread (it reads under the locks).
    pub(super) struct Pin {
        reader: usize,
        /// Left on its thread.
        _here: std::marker::PhantomData<*const ()>,
    }

    impl Pin {
        pub(super) fn new() -> Option<Pin> {
            MINE.try_with(|mine| {
                let reader = match mine.reader.get() {
                    Some(reader) => reader,
                    None if mine.refused.get() => return None,
                    None => {
                        let Some(reader) = DOMAIN.claim() else {
                            mine.refused.set(true);
                            return None;
                        };
                        mine.reader.set(Some(reader));
                        reader
                    }
                };
                if mine.depth.get() == 0 {
                    DOMAIN.enter(reader);
                }
                mine.depth.set(mine.depth.get() + 1);
                Some(Pin { reader, _here: std::marker::PhantomData })
            })
            .ok()
            .flatten()
        }
    }

    impl Drop for Pin {
        fn drop(&mut self) {
            let _ = MINE.try_with(|mine| {
                let depth = mine.depth.get().saturating_sub(1);
                mine.depth.set(depth);
                if depth == 0 {
                    DOMAIN.leave(self.reader);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{S_OK, slot};

    /// A sequence of numbers that is the same every run.
    fn numbers(mut seed: u64) -> impl FnMut() -> u64 {
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        }
    }

    /// A placed view of shape `shape` at `address`, as records keep them.
    fn placed_view(shape: u32, address: u64) -> View {
        let resource: [u32; 14] = std::array::from_fn(|k| 0x9100_0000 + shape * 16 + k as u32);
        let mut desc: [u32; 16] = std::array::from_fn(|k| 0x9200_0000 + shape * 32 + k as u32);
        (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
        View::Placed(shape.is_multiple_of(3), resource, desc)
    }

    /// `VICTORY_VIEW_SHAPES_SPLIT=1` changes how the table of views is
    /// locked and looked up, not what it holds: the same views written,
    /// read and forgotten in the same order give the same record words
    /// (entries' numbers and generations, shapes' numbers) and the same
    /// views back, with one lock and trees and with the shapes apart and
    /// hash tables. `VICTORY_VIEW_GATES=1` likewise, with and without the
    /// split.
    #[test]
    fn the_split_table_answers_as_the_one_lock() {
        for gates in [false, true] {
            the_table_answers_as_the_one_lock(ViewTable::new(true, gates));
        }
        the_table_answers_as_the_one_lock(ViewTable::new(false, true));
        // Published for readers that take no lock (`VICTORY_VIEW_TABLE`), split or not.
        the_table_answers_as_the_one_lock(ViewTable::with(false, false, true));
        the_table_answers_as_the_one_lock(ViewTable::with(true, true, true));
    }

    fn the_table_answers_as_the_one_lock(split: ViewTable) {
        let one = ViewTable::new(false, false);
        let mut next = numbers(0x9E37_79B9_7F4A_7C15);
        // Records written so far, to read back (stale ones too).
        let mut written: Vec<[u32; 2]> = Vec::new();
        let mut kinds = [0u32; 7];
        for step in 0..40_000u32 {
            let resource = 0x7000_0000 + (next() % 96) as usize * 0x40;
            let desc = (!next().is_multiple_of(3)).then(|| [(next() % 5) as u32; 10]);
            let kind = (next() % 16) as usize;
            let view = match kind {
                0..=3 => Some(View::Shader(resource, desc)),
                4 | 5 => Some(View::Unordered(resource, 0x7100_0000 + (next() % 8) as usize * 0x40, desc)),
                // Placed views that fit a record, and (past 1 TiB) that do not.
                6..=8 => Some(placed_view((next() % 40) as u32, 0xd_0000_0000 + (next() % 4096) * 0x100)),
                9 => Some(placed_view((next() % 40) as u32, 1 << 41 | (next() % 64) << 8)),
                // Constant buffer views that fit a record, and that do not.
                10 => Some(View::Constant(0x6_0000_0000 + (next() % 512) * 0x100, 256)),
                11 => Some(View::Constant(0x6_0000_0000 + (next() % 64) * 0x100, (1 << 14) + 1 + (next() % 4) as u32)),
                12 => Some(View::Sampler([(next() % 6) as u32; 13])),
                _ => None,
            };
            kinds[kind.min(13) / 2] += 1;
            match view {
                Some(view) => {
                    let words = one.words_for(view.clone());
                    assert_eq!(split.words_for(view.clone()), words, "step {step}: {view:?}");
                    assert_eq!(one.view_at(words[0], words[1]), Some(view.clone()), "step {step}");
                    assert_eq!(split.view_at(words[0], words[1]), Some(view), "step {step}");
                    written.push(words);
                }
                None if kind == 13 => {
                    let gone = if next().is_multiple_of(2) { resource } else { 0x7100_0000 + (next() % 8) as usize * 0x40 };
                    one.forget(gone);
                    split.forget(gone);
                }
                None if !written.is_empty() => {
                    let [i, generation] = written[(next() % written.len() as u64) as usize];
                    assert_eq!(split.view_at(i, generation), one.view_at(i, generation), "step {step}");
                }
                None => {}
            }
        }
        assert!(kinds.iter().all(|&n| n > 1_000), "every kind of step ran: {kinds:?}");
        // What the two hold in the end is the same, wherever the shapes are.
        let (a, b) = (one.views_read(), split.views_read());
        assert_eq!((&a.list, &a.free, &a.ownerless), (&b.list, &b.free, &b.ownerless));
        assert_eq!(a.index.len(), b.index.len());
        assert!(a.list.len() > 100 && !a.free.is_empty(), "{} entries, {} free", a.list.len(), a.free.len());
        for (i, (view, _)) in a.list.iter().enumerate() {
            assert_eq!(a.index.get(view), b.index.get(view), "entry {i}");
        }
        for resource in (0..96).map(|n| 0x7000_0000 + n * 0x40).chain((0..8).map(|n| 0x7100_0000 + n * 0x40)) {
            assert_eq!(a.by_resource.get(&resource), b.by_resource.get(&resource), "{resource:#x}");
        }
        drop((a, b));
        let (a, b) = (one.shapes_read(), split.shapes_read());
        assert_eq!(a.shapes, b.shapes);
        assert_eq!(a.shapes.len(), if inline() { 40 } else { 0 });
        assert!(a.shapes.iter().all(|shape| a.shape_index.get(shape) == b.shape_index.get(shape)));
        drop((a, b));
        // Apart, the shapes are not in the table's own part at all.
        assert_eq!(split.views_read().placed.shapes.is_empty(), split.split);
        assert!(shared(&one.shapes).shapes.is_empty());
    }

    /// The table of views with several threads on it at once, each writing
    /// views of its own resources and of placed memory (shapes all threads
    /// share), reading them back and forgetting its resources, with one lock
    /// and with the shapes apart, through plain locks and through gates: a
    /// record names the view it was written for
    /// until that view's resource is forgotten and never another view, and
    /// a shape has one number whoever asked first.
    #[test]
    fn the_table_of_views_holds_with_threads_reading_writing_and_forgetting() {
        const THREADS: usize = 6;
        const SHAPES: u32 = 24;
        for (split, gates, published) in
            [(false, false, false), (true, false, false), (false, true, false), (true, true, false), (false, false, true), (true, true, true)]
        {
            let table = ViewTable::with(split, gates, published);
            let shape_words: Vec<Vec<[u32; 2]>> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..THREADS)
                    .map(|t| {
                        let table = &table;
                        scope.spawn(move || {
                            let mut next = numbers(0xA076_1D64_78BD_642F ^ (t as u64 + 1) << 20);
                            let own = |n: u64| 0x5000_0000 + t * 0x10_0000 + n as usize * 0x40;
                            let mut live: Vec<(usize, [u32; 2], View)> = Vec::new();
                            let mut stale: Vec<[u32; 2]> = Vec::new();
                            for _ in 0..6_000 {
                                match next() % 8 {
                                    0..=2 => {
                                        let resource = own(next() % 32);
                                        let view = View::Shader(resource, Some([(next() % 4) as u32; 10]));
                                        let words = table.words_for(view.clone());
                                        assert_eq!(table.view_at(words[0], words[1]), Some(view.clone()));
                                        live.push((resource, words, view));
                                    }
                                    3 | 4 => {
                                        let view = placed_view((next() % u64::from(SHAPES)) as u32, 0xd_0000_0000 + (next() % 999) * 0x100);
                                        let words = table.words_for(view.clone());
                                        assert_eq!(table.view_at(words[0], words[1]), Some(view));
                                    }
                                    5 => {
                                        let resource = own(next() % 32);
                                        table.forget(resource);
                                        live.retain(|(r, words, _)| {
                                            if *r == resource {
                                                stale.push(*words);
                                            }
                                            *r != resource
                                        });
                                    }
                                    6 => {
                                        // Another thread's resource, which has no
                                        // views of this thread's: nothing of ours goes.
                                        table.forget(0x5000_0000 + ((t + 1) % THREADS) * 0x10_0000 + 33 * 0x40);
                                    }
                                    _ => {
                                        for (_, words, view) in live.iter().rev().take(8) {
                                            assert_eq!(table.view_at(words[0], words[1]).as_ref(), Some(view));
                                        }
                                        for words in stale.iter().rev().take(8) {
                                            assert_eq!(table.view_at(words[0], words[1]), None, "a forgotten resource's view");
                                        }
                                    }
                                }
                            }
                            for (_, words, view) in &live {
                                assert_eq!(table.view_at(words[0], words[1]).as_ref(), Some(view));
                            }
                            for words in &stale {
                                assert_eq!(table.view_at(words[0], words[1]), None);
                            }
                            (0..SHAPES).map(|shape| table.words_for(placed_view(shape, 0xd_0000_0000))).collect()
                        })
                    })
                    .collect();
                threads.into_iter().map(|t| t.join().expect("no thread failed")).collect()
            });
            let what = format!("split {split}, gates {gates}, published {published}");
            assert!(shape_words.iter().all(|words| *words == shape_words[0]), "{what}: a shape has one number");
            let shapes = table.shapes_read();
            assert_eq!(shapes.shapes.len(), if inline() { SHAPES as usize } else { 0 }, "split {split}, gates {gates}");
            drop(shapes);
            // Every entry the index names holds that view, and the free ones
            // are not named.
            let views = table.views_read();
            for (i, (view, _)) in views.list.iter().enumerate() {
                let named = views.index.get(view) == Some(&(i as u32));
                assert_ne!(named, views.free.contains(&(i as u32)), "{what}: entry {i} is named or free");
            }
            // What is published is what the table holds, entry by entry.
            if let Some(p) = &table.published {
                let _in = published::Pin::new().expect("a reader's place");
                for (i, entry) in views.list.iter().enumerate() {
                    // SAFETY: in, until `_in` goes.
                    let published::Got::Here(snapshot) = (unsafe { p.entries.get(i) }) else {
                        panic!("{what}: entry {i} not published");
                    };
                    assert_eq!(snapshot, entry, "{what}: entry {i}");
                }
            }
        }
    }

    /// A snapshot that counts when it is let go, and says whether it is whole (its four words alike).
    struct Snap([u64; 4], std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl Snap {
        fn new(v: u64, gone: &std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Self {
            Snap([v; 4], gone.clone())
        }
        /// Its value, checked whole.
        fn value(&self) -> u64 {
            assert!(self.0.iter().all(|&w| w == self.0[0]), "a whole snapshot: {:?}", self.0);
            self.0[0]
        }
    }

    impl Drop for Snap {
        fn drop(&mut self) {
            self.0 = [u64::MAX - 1, 0, 1, 2];
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// The value a reader finds at slot 0, if any.
    fn found(slots: &published::Slots<Snap>) -> Option<u64> {
        // SAFETY: the tests call this between a reader's enter and leave.
        match unsafe { slots.get(0) } {
            published::Got::Here(snap) => Some(snap.value()),
            _ => None,
        }
    }

    /// Publishing and reading stepped by hand (`VICTORY_VIEW_TABLE`, the build plan's part B5): a reader before a
    /// publish sees the old snapshot, one in during it keeps the old one whole until it leaves (it is not let go
    /// while the reader is in, however often the writer collects), one that comes in after sees the new; a reader in
    /// since after the retire does not hold the old one back; with no reader in, all is let go.
    #[test]
    fn publish_and_read_stepped_by_hand_each_see_one_whole_snapshot() {
        use std::sync::atomic::Ordering::SeqCst;
        let domain: &'static published::Domain = Box::leak(Box::new(published::Domain::new()));
        let slots = published::Slots::<Snap>::new();
        let gone = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (a, b) = (domain.claim().unwrap(), domain.claim().unwrap());
        assert_ne!(a, b);
        assert!(slots.set(0, Snap::new(1, &gone), domain));
        // Before.
        domain.enter(a);
        assert_eq!(found(&slots), Some(1));
        domain.leave(a);
        // During: `a` holds snapshot 1 while the writer replaces it.
        domain.enter(a);
        // SAFETY: `a` is in until it leaves below.
        let held = match unsafe { slots.get(0) } {
            published::Got::Here(snap) => snap,
            _ => panic!("published"),
        };
        assert!(slots.set(0, Snap::new(2, &gone), domain));
        assert_eq!(domain.waiting(), 1, "retired");
        assert_eq!(domain.collect(), 0, "a reader that was in before may still read it");
        assert_eq!(held.value(), 1, "whole, not let go");
        assert_eq!(found(&slots), Some(2), "a look after the publish finds the new one");
        // `b` comes in after the retire: it holds nothing back of what was retired before.
        domain.enter(b);
        assert_eq!(found(&slots), Some(2));
        assert_eq!(domain.collect(), 0, "`a` is still in");
        assert_eq!(held.value(), 1);
        assert_eq!(gone.load(SeqCst), 0);
        domain.leave(a);
        assert_eq!(domain.collect(), 1, "`a` left: only `b`, which came in after, is in");
        assert_eq!(gone.load(SeqCst), 1);
        // After.
        assert_eq!(found(&slots), Some(2));
        domain.leave(b);
        domain.enter(a);
        assert_eq!(found(&slots), Some(2));
        domain.leave(a);
        // A publish with nobody in is let go at the next collect.
        assert!(slots.set(0, Snap::new(3, &gone), domain));
        assert_eq!(domain.collect(), 1);
        assert_eq!(gone.load(SeqCst), 2);
        // A slot never published is empty; one past the slots sends the reader to the locks.
        domain.enter(a);
        // SAFETY: in.
        assert!(matches!(unsafe { slots.get(1) }, published::Got::Empty));
        // SAFETY: in.
        assert!(matches!(unsafe { slots.get(usize::MAX >> 1) }, published::Got::Beyond));
        domain.leave(a);
        assert!(!slots.set(usize::MAX >> 1, Snap::new(4, &gone), domain), "past the slots");
        drop(slots);
        assert_eq!(gone.load(SeqCst), 4, "the slots' own go with them (and the one refused)");
        domain.give_back(a);
        assert_eq!(domain.claim(), Some(a), "a place given back is taken again");
    }

    /// A record of an entry freed and made again for another view is refused: its generation is not the entry's own
    /// (`VICTORY_VIEW_TABLE`, read with no lock); the new record names the new view.
    #[test]
    fn a_stale_generation_is_refused_after_its_slot_is_reused() {
        let table = ViewTable::with(false, false, true);
        let first = View::Shader(0x7700_0000, Some([1; 10]));
        let [i, generation] = table.words_for(first.clone());
        assert_eq!(table.view_at(i, generation), Some(first));
        table.forget(0x7700_0000);
        assert_eq!(table.view_at(i, generation), None, "freed");
        let second = View::Shader(0x7700_0040, Some([2; 10]));
        let words = table.words_for(second.clone());
        assert_eq!(words[0], i, "the entry is made again");
        assert_ne!(words[1], generation);
        assert_eq!(table.view_at(i, generation), None, "the old record is refused");
        assert_eq!(table.view_at(words[0], words[1]), Some(second));
    }

    /// A reader that found a view keeps reading it whole while a writer frees its entry and makes it again for another
    /// view (on the same thread: the reader takes no lock a writer waits for); once the reader is gone the old record is
    /// refused and the new one found.
    #[test]
    fn a_reader_keeps_what_it_found_while_the_entry_is_made_again() {
        let table = ViewTable::with(true, false, true);
        let first = View::Unordered(0x7800_0000, 0, Some([3; 10]));
        let [i, generation] = table.words_for(first.clone());
        let mut reader = table.reader();
        let found = reader.entry(i, generation).expect("published");
        table.forget(0x7800_0000);
        let second = View::Shader(0x7800_0040, Some([4; 10]));
        let words = table.words_for(second.clone());
        assert_eq!(words[0], i);
        // Many writes, so that the writer collects what it retired.
        for n in 0..(2 * 32) {
            let other = View::Shader(0x7900_0000 + n * 0x40, None);
            table.words_for(other);
            table.forget(0x7900_0000 + n * 0x40);
        }
        assert_eq!(found, &first, "whole while the reader lives");
        drop(reader);
        assert_eq!(table.view_at(i, generation), None);
        assert_eq!(table.view_at(words[0], words[1]), Some(second));
    }

    /// The decision (`VICTORY_VIEW_TABLE`): a published table's readers read the published snapshots, not the table
    /// under its lock (negative control: with entry `i`'s snapshot one of no generation, the published table answers
    /// none where the table holds the view); a table not published (the switch off) reads under its lock, as before.
    #[test]
    fn readers_of_a_published_table_read_the_snapshots() {
        let view = View::Shader(0x7a00_0000, Some([5; 10]));
        let placed = placed_view(7, 0xd_0000_4000);
        for publish in [false, true] {
            let table = ViewTable::with(false, false, publish);
            assert_eq!(table.published.is_some(), publish);
            let [i, generation] = table.words_for(view.clone());
            let [pi, pg] = table.words_for(placed.clone());
            if let Some(p) = &table.published {
                // (The table's one writer is this thread.)
                p.entries.set(i as usize, (View::Constant(0, 0), 0), &published::DOMAIN);
            }
            let answer = table.view_at(i, generation);
            assert_eq!(answer, (!publish).then(|| view.clone()), "publish {publish}");
            assert_eq!(table.reader().entry(i, generation).cloned(), (!publish).then(|| view.clone()));
            assert_eq!(table.view_at(pi, pg), Some(placed.clone()), "placed views are published too");
        }
    }

    /// Keys that are objects' addresses (their low four bits clear) do not
    /// fall on a sixteenth of the hash table's places: the low bits of their
    /// hashes differ ([`WordHasher`]).
    #[test]
    fn the_hash_of_addresses_spreads_over_the_low_bits() {
        use std::hash::BuildHasher;
        let hasher = std::hash::BuildHasherDefault::<WordHasher>::default();
        let mut low = std::collections::BTreeSet::new();
        for n in 0..4096usize {
            low.insert(hasher.hash_one(0x1_8000_0000usize + n * 16) & 0xfff);
        }
        // 4,096 keys into 4,096 places at random leave about 63 % in use.
        assert!(low.len() > 2_300, "{} of 4096 places", low.len());
    }

    /// A null CBV description overwrites the slot (D3D12's null CBV), so a
    /// later read does not see the previous view (Marvisak/VIctory#2449).
    #[test]
    fn null_cbv_clears_a_stale_view() {
        let null = std::ptr::null();
        let slots = [0u64; 2 * 4];
        let a = slots.as_ptr() as u64;
        create_cbv(null, &[0x1000, 1, 256, 0], a);
        assert_eq!(view(a), Some(View::Constant(0x1_0000_1000, 256)));
        create_cbv(null, std::ptr::null(), a);
        assert_eq!(view(a), Some(View::Constant(0, 0)));
    }

    /// What newer titles pass; tests use it throughout, so that reading the
    /// placement stays inside the value.
    #[repr(C)]
    struct Extended(HeapDesc, Placement);

    fn create(desc: HeapDesc, placement: Placement, out: &mut This) -> HRESULT {
        let extended = Extended(desc, placement);
        create_heap(std::ptr::null(), &extended.0, &HEAP_IIDS[0], out)
    }

    /// A list's dynamic slots go back to the heaps they came from, one range
    /// at a time and in batches (`VICTORY_KEPT_APART=1`) alike: ranges of
    /// two heaps in any order, a range noted with a host heap's identity
    /// that is not its heap's (the heap was made anew since: it stays
    /// taken), and a heap that is gone.
    #[cfg(windows)]
    #[test]
    fn a_lists_dynamic_slots_go_back_to_their_heaps_singly_and_in_batches() {
        let desc = HeapDesc { kind: VIEWS_KIND, count: 16, flags: SHADER_VISIBLE, nodes: 1 };
        let none = Placement { address: 0, size: 0 };
        let (mut a, mut b): (This, This) = (std::ptr::null(), std::ptr::null());
        assert_eq!(create(desc, none, &mut a), S_OK);
        assert_eq!(create(desc, none, &mut b), S_OK);
        let (Some(host_a), Some(host_b)) = (heap(a).host(), heap(b).host()) else {
            eprintln!("no host descriptor heap; skipped");
            return;
        };
        let (at_a, at_b) = (std::ptr::from_ref(heap(a)) as usize, std::ptr::from_ref(heap(b)) as usize);
        let free = || (host_a.dynamic_free(), host_b.dynamic_free());
        let all = free();
        let mut after = Vec::new();
        for batches in [false, true] {
            let mut list = Vec::new();
            let mut stale = Vec::new();
            for n in 1..=150u32 {
                let (at, host) = if n % 5 < 3 { (at_a, host_a) } else { (at_b, host_b) };
                let first = host.dynamic(1 + n % 7).expect("room for a table");
                if n.is_multiple_of(40) {
                    // Noted with another host heap's identity.
                    list.push((at, host.id() ^ (1 << 40), first, 1 + n % 7));
                    stale.push((at, host.id(), first, 1 + n % 7));
                } else {
                    list.push((at, host.id(), first, 1 + n % 7));
                }
                if n.is_multiple_of(50) {
                    // No heap is at this address.
                    list.push((at_a ^ 0x8, host.id(), first, 1));
                }
            }
            let kept: u32 = stale.iter().map(|range| range.3).sum();
            release_dynamic_all_as(&mut list, batches);
            assert!(list.is_empty());
            assert_eq!(free().0 + free().1 + kept, all.0 + all.1, "batches {batches}");
            after.push(free());
            release_dynamic_all_as(&mut stale, batches);
            assert_eq!(free(), all, "batches {batches}");
        }
        assert_eq!(after[0], after[1], "the same slots free on each heap either way");
    }

    #[cfg(windows)]
    #[test]
    fn raw_heap_sync_stops_before_dynamic_host_slots() {
        let start = 0x1000usize;
        let step = 32;
        let capped = 5;
        assert_eq!(
            changed_slots(
                start + 3 * step + 4,
                start + 4 * step + 8,
                start,
                step as u64,
                capped
            ),
            3..5
        );
        assert_eq!(
            changed_slots(
                start + 6 * step,
                start + 9 * step,
                start,
                step as u64,
                capped
            ),
            5..5
        );
    }

    #[test]
    fn heaps_hold_count_descriptors_from_their_start() {
        let null = std::ptr::null();
        let desc = HeapDesc {
            kind: 0,
            count: 1000,
            flags: 1,
            nodes: 0,
        };
        let none = Placement {
            address: 0,
            size: 0,
        };
        let mut h = null;
        assert_eq!(create(desc, none, &mut h), S_OK);
        let cpu = slot::<extern "system" fn(This) -> u64>(h, 0x48)(h);
        assert_eq!(cpu % 64, 0);
        assert_eq!(slot::<extern "system" fn(This) -> u64>(h, 0x50)(h), cpu);
        assert_eq!(increment_size(null, 0), 32);
        // SAFETY: the heap holds 1000 descriptors of 32 bytes.
        unsafe { (cpu as *mut u8).add(999 * 32 + 31).write(1) };
        assert_eq!(increment_size(null, 9), 0);
        let bad = HeapDesc { kind: 9, ..desc };
        assert_eq!(create(bad, none, &mut h), E_INVALIDARG);
    }

    /// A descriptor copied into a placed heap as bytes is mirrored before
    /// the next submission, even though no descriptor method saw the copy.
    #[cfg(windows)]
    #[test]
    fn records_copied_as_bytes_are_made_at_the_next_sync() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        let memory = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                crate::watch::PAGE,
                MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH,
                PAGE_READWRITE,
            )
        };
        assert!(!memory.is_null());
        let desc = HeapDesc {
            kind: SAMPLERS,
            count: 64,
            flags: SHADER_VISIBLE,
            nodes: 1,
        };
        let placement = Placement {
            address: memory as u64,
            size: 64 * 16,
        };
        let mut h: This = std::ptr::null();
        assert_eq!(create(desc, placement, &mut h), S_OK);
        if let Some(host) = heap(h).host() {
            let mut elsewhere = [0u64; 2];
            let source = elsewhere.as_mut_ptr() as u64;
            let sampler = [21, 3, 3, 3, 0, 1, 0, 0, 0, 0, 0, 0x7f7f_ffff, 0];
            create_sampler(std::ptr::null(), &sampler, source);
            // SAFETY: the heap slot and source both hold 16 descriptor bytes.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    source as *const u8,
                    memory.cast::<u8>().add(5 * 16),
                    16,
                )
            };
            assert!(!host.made(5));
            sync_heaps();
            assert!(host.made(5));
        }
        slot::<extern "system" fn(This) -> u32>(h, 0x10)(h);
        // SAFETY: this allocation belongs to the test.
        unsafe { VirtualFree(memory, 0, MEM_RELEASE) };
    }

    /// Two placed views alike but for the words their kind does not use
    /// (the padding after the component mapping, the union's unused tail)
    /// are one record; a used word still tells them apart.
    #[test]
    fn placed_views_ignore_unused_view_words() {
        let mut slot = [0u32; 8];
        let handle = slot.as_mut_ptr() as u64;
        let null = std::ptr::null();
        let resource = [1, 0, 0, 0, 0x4000, 0, 1, 0x10001, 0, 1, 0, 1, 0, 0];
        // A structured buffer view: words 4-5 first element, 6 count, 7
        // stride, 8 flags; 3 and 9 are not used.
        let srv = [0, 1, 0x1688, 0, 16, 0, 64, 16, 0, 0, 0x1000, 0x6, 0, 0, 0, 0];
        // An unordered buffer view: words 2-3 first element, 4 count, 5
        // stride, 6-7 counter offset, 8 flags; 9 is not used.
        let uav = [0, 1, 16, 0, 64, 16, 0, 0, 0, 0, 0x1000, 0x6, 0, 0, 0, 0];
        for (unordered, create, desc, unused, used) in [
            (false, create_placed_srv as extern "system" fn(_, _, _, _), srv, [3usize, 9], 6usize),
            (true, create_placed_uav, uav, [9, 9], 4),
        ] {
            create(null, &resource, &desc, handle);
            let first = slot;
            // Kept as `normal_placed` makes it (a buffer view's first element folded into its address).
            let (r, d) = normal_placed(unordered, resource, desc);
            assert_eq!(view(handle), Some(View::Placed(unordered, r, d)));
            let mut noisy = desc;
            for w in unused {
                noisy[w] = 0xdead_beef;
            }
            create(null, &resource, &noisy, handle);
            assert_eq!(slot, first, "unused words left out");
            let mut other = desc;
            other[used] += 1;
            create(null, &resource, &other, handle);
            assert_ne!(slot, first, "a used word counts");
        }
        // A 2D texture view uses four words of the union (4-7): 8 and 9 go.
        let mut tex = [28, 4, 0x1688, 0x77, 0, 1, 0, 0, 0x55, 0x66, 0x2000, 0x6, 0, 0, 0, 0];
        create_placed_srv(null, &resource, &tex, handle);
        tex[3] = 0;
        (tex[8], tex[9]) = (0, 0);
        assert_eq!(view(handle), Some(View::Placed(false, resource, tex)));
    }

    #[test]
    fn placed_views_share_resources_across_description_padding() {
        let mut slot = [0u32; 8];
        let handle = slot.as_mut_ptr() as u64;
        let view_desc = [0u32; 16];
        let null = std::ptr::null();
        let mut resource = [3, 0, 0, 0, 8, 0, 8, 0x10001, 28, 1, 0, 0, 0, 0];
        let expected = resource;
        for (unordered, create) in [
            (false, create_placed_srv as extern "system" fn(_, _, _, _)),
            (true, create_placed_uav),
        ] {
            create(null, &expected, &view_desc, handle);
            let first = slot;
            resource[1] = 0xaaaa_aaaa;
            resource[13] = 0xbbbb_bbbb;
            create(null, &resource, &view_desc, handle);
            assert_eq!(slot, first);
            assert_eq!(
                view(handle),
                Some(View::Placed(unordered, expected, view_desc))
            );
            let mut other = resource;
            other[12] = 4;
            create(null, &other, &view_desc, handle);
            assert_ne!(slot, first);
        }
    }

    #[test]
    fn views_survive_copies() {
        let null = std::ptr::null();
        let mut heap = vec![0u64; 4 * 8]; // four 32-byte slots
        let at = |i: usize| heap.as_ptr() as u64 + 32 * i as u64;
        let (s0, s1, s2, s3) = (at(0), at(1), at(2), at(3));
        create_cbv(null, &[0x1000, 1, 256, 0], s0);
        assert_eq!(view(s0), Some(View::Constant(0x1_0000_1000, 256)));
        create_srv(null, null, std::ptr::null(), s1);
        assert_eq!(view(s1), Some(View::Shader(0, None)));
        // The same view twice is one entry.
        create_srv(null, null, std::ptr::null(), s2);
        // SAFETY: both slots are in `heap`.
        assert_eq!(unsafe { *(s1 as *const [u32; 3]) }, unsafe {
            *(s2 as *const [u32; 3])
        });
        // Two ranges of one into one range of two.
        let (dst, dst_n, src, src_n) = ([s2], [2u32], [s0, s1], [1u32, 1]);
        copy(
            null,
            1,
            dst.as_ptr(),
            dst_n.as_ptr(),
            2,
            src.as_ptr(),
            src_n.as_ptr(),
            0,
        );
        assert_eq!(view(s2), view(s0));
        assert_eq!(view(s3), view(s1));
        assert_eq!(view(at(0) + 8), None);
        heap[0] = 0;
    }

    /// Constant buffer views are named whole in their records: any address
    /// a program can have, any size below 16 KiB, multiples of 256 bytes
    /// up to 4 MiB; what does not fit says so.
    #[test]
    fn constant_views_fit_their_records() {
        let top = (1u64 << CONSTANT_ADDRESS_BITS) - 1;
        for address in [0u64, 0x100, 0x2602_0000, 0xd_6b60_0000, 0x7ffd_a34f_0000, top] {
            for size in [0u32, 1, 255, 256, 4000, (1 << 14) - 1, 1 << 14, 65536, (1 << 22) - 256] {
                let [i, generation] = constant_words(address, size).expect("fits");
                assert_eq!(generation >> KIND_SHIFT, CONSTANT);
                assert_eq!(view_at(i, generation), Some(View::Constant(address, size)), "{address:#x} {size}");
            }
        }
        assert_eq!(constant_words(top + 1, 256), None, "an address past 47 bits");
        assert_eq!(constant_words(0x1000, (1 << 14) + 1), None, "16 KiB or more, no multiple of 256");
        assert_eq!(constant_words(0x1000, 1 << 22), None, "4 MiB");
        // Different views never share their words.
        assert_ne!(constant_words(0x1000, 256), constant_words(0x1000, 512));
        assert_ne!(constant_words(0x1000, 256), constant_words(0x1100, 256));
        assert_ne!(constant_words(0x1000, 1 << 14), constant_words(0x1000, 64));
    }

    /// Entries of views no resource releases stay under their cap: the
    /// oldest go stale, the newest still name their views, entries are
    /// reused rather than added, and views of resources are never dropped.
    #[test]
    fn ownerless_entries_are_capped() {
        for hashed in [false, true] {
            ownerless_entries_are_capped_in(Views::new(hashed, false));
        }
    }

    fn ownerless_entries_are_capped_in(mut views: Views) {
        let placed = |n: u32| View::Placed(false, [n; 14], [n; 16]);
        let named = |views: &Views, words: [u32; 2], view: &View| {
            views.list.get(words[0] as usize).is_some_and(|(v, g)| *g == words[1] && v == view)
        };
        let words: Vec<[u32; 2]> = (0..10).map(|n| views.entry_kept(placed(n), 4)).collect();
        assert_eq!(views.index.len(), 4, "four kept");
        assert!(views.list.len() <= 5, "entries reused, not added: {}", views.list.len());
        for n in 0..6 {
            assert!(!named(&views, words[n], &placed(n as u32)), "entry {n} stale");
        }
        for n in 6..10 {
            assert!(named(&views, words[n], &placed(n as u32)), "entry {n} kept");
        }
        // The same view written again keeps its words.
        assert_eq!(views.entry_kept(placed(9), 4), words[9]);
        // A view of a resource is freed with the resource only.
        let shader = View::Shader(0x1234, None);
        let kept = views.entry_kept(shader.clone(), 4);
        for n in 10..40 {
            views.entry_kept(placed(n), 4);
        }
        assert!(named(&views, kept, &shader));
        assert!(views.list.len() <= 6);
        // 0 keeps them all.
        for n in 40..60 {
            views.entry_kept(placed(n), 0);
        }
        assert_eq!(views.index.len(), 1 + 4 + 20);
    }

    /// The leak of run 65: a title that writes constant buffer views and
    /// views of placed memory at ever new addresses adds nothing to the
    /// table; one shape stands for all the placed views alike.
    #[test]
    fn buffer_views_differing_in_padding_are_one_shape_and_offsets_stay_apart() {
        if !inline() {
            return;
        }
        let null = std::ptr::null();
        let slots = [0u64; 4];
        let at = slots.as_ptr() as u64;
        // A raw buffer view of 17 dwords (format 0x27, raw flag), its
        // resource 0x1_0000 bytes wide; padding as a stack might leave it.
        let resource = |junk: u32, width: u32| -> [u32; 14] {
            [1, junk, 0, 0, width, 0, 1, 0x10001, 0, 1, 0, 1, 0, junk ^ 0x5a5a]
        };
        let view_desc = |junk: u32, first: u32, address: u64| -> [u32; 16] {
            let mut d = [0u32; 16];
            d[..10].copy_from_slice(&[0x27, 1, 0x1688, junk, first, 0, 17, 0, 1, junk.rotate_left(7)]);
            (d[10], d[11]) = (address as u32, (address >> 32) as u32);
            d[12] = 0x16;
            d
        };
        let base = 0xd_7771_0000u64;
        let kept: [u32; 14] = [1, 0, 0, 0, 0x1_0000, 0, 1, 0x10001, 0, 1, 0, 1, 0, 0];
        let mut seen = Vec::new();
        for n in 0..500u32 {
            // Other padding every time, seven offsets into one ring.
            create_placed_srv(null, &resource(n.wrapping_mul(0x9e37_79b9), 0x1_0000), &view_desc(n.wrapping_mul(0x85eb_ca6b), n % 7, base), at);
            let Some(View::Placed(false, r, d)) = view(at) else { panic!("a placed view") };
            // Padding cleared; the first element and the address kept as given
            // (folding them is VICTORY_PLACED_FOLD=1, off: it swapped clothing).
            assert_eq!(u64::from(d[10]) | u64::from(d[11]) << 32, base);
            assert_eq!((d[4], d[5], d[6], r), (n % 7, 0, 17, kept));
            assert_eq!((r[1], r[13], d[3], d[9]), (0, 0, 0, 0));
            seen.push((r, d[..10].to_vec()));
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 7, "one shape for each offset, whatever the padding");
    }

    #[test]
    fn views_at_new_addresses_add_no_entries() {
        if !inline() {
            return;
        }
        let null = std::ptr::null();
        let slots = [0u64; 4];
        let at = slots.as_ptr() as u64;
        // A resource description and a view no other test uses; words 1 and
        // 13 are the description's padding, which placed views keep as zero.
        let resource: [u32; 14] = std::array::from_fn(|k| if k == 1 || k == 13 { 0 } else { 0x5ee0_0000 + k as u32 });
        let mut desc: [u32; 16] = std::array::from_fn(|k| 0x7a70_0000 + k as u32);
        // (As views are kept: their padding cleared, `normal_placed`.)
        let kept = normal_placed(false, resource, desc).0;
        let mine = |v: &View| match v {
            View::Constant(address, _) => (0x6_0000_0000..0x6_1000_0000).contains(address),
            View::Placed(_, r, _) => *r == kept,
            _ => false,
        };
        let entries = || views_read().list.iter().filter(|(v, _)| mine(v)).count();
        let shapes = || shapes_read().shapes.iter().filter(|s| s.1 == kept).count();
        for n in 0..20_000u64 {
            let address = 0x6_0000_0000 + n * 0x100;
            create_cbv(null, &[address as u32, (address >> 32) as u32, 512, 0], at);
            assert_eq!(view(at), Some(View::Constant(address, 512)));
            let placed = 0xd_4940_0000 + n * 0x1_0000;
            (desc[10], desc[11]) = (placed as u32, (placed >> 32) as u32);
            create_placed_srv(null, &resource, &desc, at);
            let (r, d) = normal_placed(false, resource, desc);
            assert_eq!(view(at), Some(View::Placed(false, r, d)));
        }
        assert_eq!(entries(), 0, "no table entries");
        assert_eq!(shapes(), 1, "one shape for 20,000 placed views");
        // The same shape, unordered: another shape.
        create_placed_uav(null, &resource, &desc, at);
        let (r, d) = normal_placed(true, resource, desc);
        assert_eq!(view(at), Some(View::Placed(true, r, d)));
        assert_eq!(shapes(), 2);
        // Placed memory past 1 TiB (not title memory) is a table entry.
        (desc[10], desc[11]) = (0, 0x100);
        create_placed_srv(null, &resource, &desc, at);
        let (r, d) = normal_placed(false, resource, desc);
        assert_eq!(view(at), Some(View::Placed(false, r, d)));
        assert_eq!(entries(), 1);
        // A record's words are the same for the same view (the host knows
        // a slot's view by them), and differ with the address.
        // SAFETY: both handles are slots of 32 bytes above.
        let words = |handle: u64| unsafe { *(handle as *const [u32; 3]) };
        let other = [0u64; 4];
        create_cbv(null, &[0x40, 6, 512, 0], at);
        create_cbv(null, &[0x40, 6, 512, 0], other.as_ptr() as u64);
        assert_eq!(words(at), words(other.as_ptr() as u64));
        create_cbv(null, &[0x140, 6, 512, 0], other.as_ptr() as u64);
        assert_ne!(words(at), words(other.as_ptr() as u64));
    }

    /// A released resource's views go stale; the same view of a new
    /// resource at the same address is a new record.
    #[test]
    fn views_die_with_their_resource() {
        let null = std::ptr::null();
        let slots = [0u64; 2 * 4];
        let (a, b) = (slots.as_ptr() as u64, slots.as_ptr() as u64 + 32);
        let resource = 0x7777_0000usize as This;
        create_srv(null, resource, std::ptr::null(), a);
        assert_eq!(view(a), Some(View::Shader(0x7777_0000, None)));
        forget(0x7777_0000);
        assert_eq!(view(a), None, "stale after release");
        create_srv(null, resource, std::ptr::null(), b);
        assert_eq!(view(b), Some(View::Shader(0x7777_0000, None)));
        // SAFETY: both slots are in `slots`.
        let (old, new) = unsafe { (*(a as *const [u32; 3]), *(b as *const [u32; 3])) };
        assert_ne!(old, new, "a new generation");
    }

    /// The title places its shader-visible heap in its own memory
    /// and checks that the heap starts there.
    #[test]
    fn placed_heaps_start_at_the_title_memory() {
        let mut memory = vec![0u8; 64 * 32];
        let address = memory.as_mut_ptr() as u64;
        let desc = HeapDesc {
            kind: 0,
            count: 64,
            flags: 1,
            nodes: 1,
        };
        let mut h = std::ptr::null();
        assert_eq!(
            create(
                desc,
                Placement {
                    address,
                    size: 64 * 32
                },
                &mut h
            ),
            S_OK
        );
        assert_eq!(slot::<extern "system" fn(This) -> u64>(h, 0x48)(h), address);
        assert_eq!(slot::<extern "system" fn(This) -> u64>(h, 0x50)(h), address);
        // A size that does not match the count is not a placement.
        assert_eq!(create(desc, Placement { address, size: 7 }, &mut h), S_OK);
        assert_ne!(slot::<extern "system" fn(This) -> u64>(h, 0x48)(h), address);
    }

    /// The heaps' sync and described tables (`VICTORY_TABLES`, the coverage decision): with nothing described (no
    /// coverage kept: the part off, or no described table made yet) every slot is synced; a slot a described table's
    /// layout names is left to the draws for a few frames after the table was last made over it, then synced again;
    /// slots the layout does not name, and entries past the heap, are synced.
    #[test]
    fn the_sync_leaves_only_slots_a_described_table_covers() {
        use crate::tablefill::{CBV, CLASS_SHIFT, UAV};
        assert!((0..64).all(|i| !sync_leaves(None, i, 100)), "nothing described: everything synced");
        let c = Coverage::new(16);
        assert!((0..16).all(|i| !sync_leaves(Some(&c), i, 0)), "nothing covered yet");
        // A table from slot 4 naming its entries 0, 2 (a constant view) and 3 (unordered), and one past the heap.
        c.cover(4, &[0, 2 | CBV << CLASS_SHIFT, 3 | UAV << CLASS_SHIFT, 30], 100);
        for i in [4, 6, 7] {
            assert!(sync_leaves(Some(&c), i, 100), "slot {i}");
        }
        for i in [3, 5, 8, 34] {
            assert!(!sync_leaves(Some(&c), i, 100), "slot {i}: not named");
        }
        assert!(sync_leaves(Some(&c), 4, 100 + u64::from(COVER_FRAMES)), "for a few frames");
        assert!(!sync_leaves(Some(&c), 4, 101 + u64::from(COVER_FRAMES)), "then synced again");
        // Made again: covered again.
        c.cover(4, &[0], 200);
        assert!(sync_leaves(Some(&c), 4, 200));
        assert!(!sync_leaves(Some(&c), 6, 200), "not named by the table made now");
    }
}

#[cfg(all(test, windows))]
mod audit_regressions {
    use super::*;
    #[test]
    fn audit_range_matches_individual_with_aliases() {
        let memory = [0u64; 16];
        let start = memory.as_ptr() as u64;
        let register = |start, count| {
            let h = Box::new(Heap {
                object: Object::new(&FUNCTIONS),
                desc: HeapDesc {
                    kind: 0,
                    count,
                    flags: SHADER_VISIBLE,
                    nodes: 0,
                },
                start,
                memory: None,
                host: Default::default(),
                pending: Default::default(),
                written: None,
            });
            SHADER_HEAPS.write().unwrap().push((
                start,
                start + u64::from(count) * 32,
                &*h as *const Heap as usize,
            ));
            h
        };
        let earlier = register(start + 32, 1);
        let later = register(start, 3);
        for i in 0..3 {
            mirror(start + i * 32);
        }
        let take = || {
            (
                std::mem::take(&mut *earlier.pending.lock().unwrap()),
                std::mem::take(&mut *later.pending.lock().unwrap()),
            )
        };
        let expected = take();
        mirror_range(start, 3, 32);
        assert_eq!(take(), expected);
    }
}

/// `copy` without its two lists (per-frame review 2026-12-01), against the
/// code it replaced.
#[cfg(test)]
mod copy_tests {
    use super::*;

    fn xorshift(state: &mut u64) -> u64 {
        let mut x = *state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *state = x;
        x
    }

    /// `copy` before the review, past its `increment`, with each
    /// `copy_simple` call noted as `(n, to, from)` instead of made.
    fn old_copy_calls(
        dst_ranges: u32,
        dst_starts: *const u64,
        dst_sizes: *const u32,
        src_ranges: u32,
        src_starts: *const u64,
        src_sizes: *const u32,
        step: u32,
    ) -> Vec<(u32, u64, u64)> {
        let mut calls = Vec::new();
        // Each range as (start, count); a null size array means one descriptor
        // per range.
        let ranges = |n: u32, starts: *const u64, sizes: *const u32| -> Vec<(u64, u32)> {
            (0..n as usize)
                .map(|i| {
                    // SAFETY: the title passes `n` starts and sizes (or null sizes).
                    unsafe {
                        (
                            *starts.add(i),
                            if sizes.is_null() { 1 } else { *sizes.add(i) },
                        )
                    }
                })
                .collect()
        };
        if dst_starts.is_null() || src_starts.is_null() {
            return calls;
        }
        let src = ranges(src_ranges, src_starts, src_sizes);
        let mut dst = ranges(dst_ranges, dst_starts, dst_sizes).into_iter();
        let (mut to, mut room) = dst.next().unwrap_or((0, 0));
        for (mut from, mut left) in src {
            while left > 0 {
                while room == 0 {
                    let Some(next) = dst.next() else { return calls };
                    (to, room) = next;
                }
                let n = left.min(room);
                calls.push((n, to, from));
                let bytes = u64::from(n) * u64::from(step);
                (to, from, room, left) = (to + bytes, from + bytes, room - n, left - n);
            }
        }
        calls
    }

    /// Seeded ranges (none to six a side, of none to six descriptors, or
    /// one each without sizes), more on either side: the same copies, in
    /// the same order, as before.
    #[test]
    fn scattered_as_before() {
        let mut seed = 0xC0B1_E5D3_5C21_7703;
        for _ in 0..5000 {
            let side = |seed: &mut u64| {
                let n = (xorshift(seed) % 7) as u32;
                let starts: Vec<u64> = (0..n).map(|_| xorshift(seed) >> 24).collect();
                let sizes: Vec<u32> = (0..n).map(|_| (xorshift(seed) % 7) as u32).collect();
                (n, starts, sizes, xorshift(seed).is_multiple_of(4))
            };
            let (dst_n, dst_starts, dst_sizes, dst_ones) = side(&mut seed);
            let (src_n, src_starts, src_sizes, src_ones) = side(&mut seed);
            let step = [1, 16, 32][(xorshift(&mut seed) % 3) as usize];
            let sizes = |sizes: &Vec<u32>, ones: bool| {
                if ones {
                    std::ptr::null()
                } else {
                    sizes.as_ptr()
                }
            };
            let (dst_sizes, src_sizes) = (sizes(&dst_sizes, dst_ones), sizes(&src_sizes, src_ones));
            let mut calls = Vec::new();
            scatter(
                copy_ranges(dst_n, dst_starts.as_ptr(), dst_sizes),
                copy_ranges(src_n, src_starts.as_ptr(), src_sizes),
                step,
                |n, to, from| calls.push((n, to, from)),
            );
            let before = old_copy_calls(
                dst_n,
                dst_starts.as_ptr(),
                dst_sizes,
                src_n,
                src_starts.as_ptr(),
                src_sizes,
                step,
            );
            assert_eq!(calls, before);
        }
    }
}
