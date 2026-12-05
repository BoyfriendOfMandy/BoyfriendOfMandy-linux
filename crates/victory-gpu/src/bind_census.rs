//! Diagnostics: how much of each draw's and dispatch's binding repeats the one before it, in a line per frame
//! window. Counted only, nothing changes; diagnostics builds alone count.
//!
//! Stage 0 of the design "bind by change" (the independent audit's finding that every draw and dispatch is bound
//! from nothing, `draw.rs` `State::bind`: 7.5 ms a frame at the boat and 12.9 on the street on the translating
//! threads, M). Whether skipping what repeats is worth building turns on three numbers this module counts:
//! - the bindings by what the title changed since the binding before on the same list ([`Change`]), from the
//!   changes the list's state already counts (`draw.rs` `State::rebinds`). The design stops at its stage 2 if
//!   fewer than about a third of them change nothing;
//! - the host calls a frame the binding makes, by kind ([`Call`]): what skipping a call whose value is the same
//!   would take off vkd3d-proton's and the driver's time on those threads;
//! - among the pipelines drawn in the window, the distinct root signature objects against their distinct
//!   serialized blobs ([`drawn`]). Each host pipeline makes its own root signature, and Direct3D 12 drops every
//!   root argument when the object changes; more objects than blobs is what interning them by their blob (the
//!   design's stage 1) would join.
//!
//! The counts are added on the translating threads, eight of them at about 3,800 draws a frame (M): each thread
//! adds to counters of its own, on cache lines no other thread writes ([`add`]), and the frame line sums them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What the title changed since a list's binding before this one, as the binding finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// The first binding on its host list since the title's list was reset or cut: nothing is bound yet.
    First,
    /// Nothing: whatever the title set since, it set to what it was.
    Nothing,
    /// Root constants alone.
    Constants,
    /// Other bindings (heaps, tables, root views, vertex or index buffers), with the same host pipeline.
    Others,
    /// The host pipeline.
    Pipeline,
}

/// The kinds of change, as [`Change`] numbers them.
const CHANGES: usize = 5;

/// Of the bindings that found [`Change::Nothing`], those where our own work had bound a pipeline of its own on
/// the host list since (a clamp pass, the indirect light's stand-in, the rest pipeline after a mesh pipeline):
/// what binding again has to set anyway.
const NOTHING_AFTER_OURS: usize = CHANGES;

/// A host call the binding of a draw or dispatch makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Call {
    /// `SetDescriptorHeaps`.
    Heaps,
    /// `Set{Graphics,Compute}RootSignature`.
    RootSignature,
    /// `SetPipelineState`.
    Pipeline,
    /// `Set{Graphics,Compute}Root32BitConstant(s)`: a stage's user data, a dispatch's thread count.
    Constants,
    /// `Set{Graphics,Compute}Root{ConstantBuffer,ShaderResource,UnorderedAccess}View`: root views, the title's and
    /// ours.
    RootView,
    /// `Set{Graphics,Compute}RootDescriptorTable`: the title's root views bound as one-view tables.
    Table,
    /// `IASetVertexBuffers`.
    VertexBuffers,
    /// `IASetIndexBuffer`.
    IndexBuffer,
}

/// The kinds of call, as [`Call`] numbers them.
const CALLS: usize = 8;

/// Counters: the [`Change`]s, [`NOTHING_AFTER_OURS`], then the [`Call`]s.
const COUNTERS: usize = CHANGES + 1 + CALLS;

/// One thread's counters, on cache lines of their own: only that thread writes them, and the frame line reads
/// them.
#[repr(align(64))]
struct Mine([AtomicU64; COUNTERS]);

/// Every thread that has counted: its counters, and what the last frame line read of them.
static THREADS: Mutex<Vec<(Arc<Mine>, [u64; COUNTERS])>> = Mutex::new(Vec::new());

thread_local! {
    /// The calling thread's counters, listed in [`THREADS`] at its first count.
    static MINE: Arc<Mine> = {
        let mine = Arc::new(Mine([const { AtomicU64::new(0) }; COUNTERS]));
        THREADS.lock().unwrap_or_else(|e| e.into_inner()).push((mine.clone(), [0; COUNTERS]));
        mine
    };
}

/// Adds one to counter `which` of the calling thread. Its own thread alone writes a counter, so a load and a
/// store add without a locked instruction, and the reader, which never writes it, misses nothing.
#[inline]
fn add(which: usize) {
    // (Nothing is counted while the thread's locals are being let go.)
    let _ = MINE.try_with(|mine| {
        let counter = &mine.0[which];
        counter.store(counter.load(Ordering::Relaxed).wrapping_add(1), Ordering::Relaxed);
    });
}

/// What each counter grew by since the last call, all threads together. A thread that has ended is read a last
/// time and let go.
fn take() -> [u64; COUNTERS] {
    let mut sum = [0u64; COUNTERS];
    let mut threads = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    threads.retain_mut(|(mine, last)| {
        // Its thread let its counters go after its last add: once that is seen, the fence makes its adds seen.
        let ended = Arc::strong_count(mine) == 1;
        if ended {
            std::sync::atomic::fence(Ordering::Acquire);
        }
        for (i, (total, last)) in sum.iter_mut().zip(last.iter_mut()).enumerate() {
            let now = mine.0[i].load(Ordering::Relaxed);
            *total += now.wrapping_sub(*last);
            *last = now;
        }
        !ended
    });
    sum
}

/// What changed since the binding before on the same list: `first` when it is the first on its host list,
/// `before` and `now` the list's counts of changes the title made ([`crate::draw`] `State::rebinds`: root
/// constants, the rest) at that binding and at this one, `pipeline_before` and `pipeline_now` the host pipelines
/// they bind.
pub(crate) fn change(
    first: bool,
    before: [u64; 2],
    now: [u64; 2],
    pipeline_before: usize,
    pipeline_now: usize,
) -> Change {
    if first {
        Change::First
    } else if pipeline_before != pipeline_now {
        Change::Pipeline
    } else if before[1] != now[1] {
        Change::Others
    } else if before[0] != now[0] {
        Change::Constants
    } else {
        Change::Nothing
    }
}

/// A draw or dispatch is being bound, after `change`; `ours` if our own work bound a pipeline on the host list
/// since the binding before.
pub(crate) fn bound(change: Change, ours: bool) {
    add(change as usize);
    if change == Change::Nothing && ours {
        add(NOTHING_AFTER_OURS);
    }
}

/// The binding of a draw or dispatch made a host call of kind `call`.
#[inline]
pub(crate) fn called(call: Call) {
    add(CHANGES + 1 + call as usize);
}

/// The frame window [`drawn`] notes pipelines in; one more at each frame line.
static WINDOW: AtomicU64 = AtomicU64::new(1);

/// The pipelines first drawn in this window: host pipeline, root signature object, its blob hashed.
static DRAWN: Mutex<Vec<(usize, usize, u64)>> = Mutex::new(Vec::new());

/// What a host pipeline keeps for [`drawn`]: its root signature's blob, hashed, and the last window it was
/// noted in.
#[derive(Debug)]
pub(crate) struct Drawn {
    blob: u64,
    window: AtomicU64,
}

impl Drawn {
    /// For a pipeline whose root signature was made from `blob`.
    pub(crate) fn of(blob: &[u8]) -> Drawn {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        blob.hash(&mut hasher);
        Drawn { blob: hasher.finish(), window: AtomicU64::new(0) }
    }
}

/// A host pipeline (`pipeline`, of root signature object `root`) is bound for a draw or dispatch. Noted once a
/// window: the pipeline's own word is read at every binding, written at its first in a window.
#[inline]
pub(crate) fn drawn(pipeline: usize, root: usize, census: &Drawn) {
    let window = WINDOW.load(Ordering::Relaxed);
    if census.window.load(Ordering::Relaxed) == window {
        return;
    }
    census.window.store(window, Ordering::Relaxed);
    // (Two threads may both note it: the line counts distinct ones.)
    DRAWN.lock().unwrap_or_else(|e| e.into_inner()).push((pipeline, root, census.blob));
}

/// Of the pipelines noted: how many, their distinct root signature objects, and those objects' distinct blobs.
fn distinct(drawn: &[(usize, usize, u64)]) -> [usize; 3] {
    let count = |of: &dyn Fn(&(usize, usize, u64)) -> u64| {
        drawn.iter().map(of).collect::<std::collections::HashSet<u64>>().len()
    };
    [count(&|d| d.0 as u64), count(&|d| d.1 as u64), count(&|d| d.2)]
}

/// The line of the frame window, per frame of its `frames`; the next window begins.
pub(crate) fn line(frames: f64) {
    let counts = take();
    let drawn = std::mem::take(&mut *DRAWN.lock().unwrap_or_else(|e| e.into_inner()));
    WINDOW.fetch_add(1, Ordering::Relaxed);
    let binds: u64 = counts[..CHANGES].iter().sum();
    if binds == 0 {
        return;
    }
    let frame = |i: usize| counts[i] as f64 / frames;
    let share = |i: usize| counts[i] as f64 * 100.0 / binds as f64;
    let call = |c: Call| frame(CHANGES + 1 + c as usize);
    let [pipelines, objects, blobs] = distinct(&drawn);
    tracing::info!(
        "bindings per frame: {:.0} of draws and dispatches; since the one before on their list the title \
         changed nothing at {:.0} ({:.0}%; at {:.0} of them our own work had bound another pipeline in between), \
         root constants alone at {:.0} ({:.0}%), other bindings at {:.0} ({:.0}%), the pipeline at {:.0} ({:.0}%); \
         {:.0} were first on their host list. Host calls per frame: {:.0} heaps, {:.0} root signatures, {:.0} \
         pipelines, {:.0} root constants, {:.0} root views, {:.0} one-view tables, {:.0} vertex buffers, {:.0} \
         index buffers. Pipelines drawn in the window: {pipelines}, with {objects} root signature objects of \
         {blobs} distinct blobs (more objects than blobs: what interning them by their blob would join)",
        binds as f64 / frames,
        frame(Change::Nothing as usize),
        share(Change::Nothing as usize),
        frame(NOTHING_AFTER_OURS),
        frame(Change::Constants as usize),
        share(Change::Constants as usize),
        frame(Change::Others as usize),
        share(Change::Others as usize),
        frame(Change::Pipeline as usize),
        share(Change::Pipeline as usize),
        frame(Change::First as usize),
        call(Call::Heaps),
        call(Call::RootSignature),
        call(Call::Pipeline),
        call(Call::Constants),
        call(Call::RootView),
        call(Call::Table),
        call(Call::VertexBuffers),
        call(Call::IndexBuffer),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first binding on a host list is first whatever changed; otherwise the pipeline counts before the
    /// other bindings, and they before root constants.
    #[test]
    fn a_binding_is_told_by_the_biggest_change() {
        assert_eq!(change(true, [0, 0], [0, 0], 1, 1), Change::First);
        assert_eq!(change(true, [0, 0], [3, 4], 1, 2), Change::First);
        assert_eq!(change(false, [3, 4], [3, 4], 1, 1), Change::Nothing);
        assert_eq!(change(false, [3, 4], [5, 4], 1, 1), Change::Constants);
        assert_eq!(change(false, [3, 4], [3, 5], 1, 1), Change::Others);
        assert_eq!(change(false, [3, 4], [5, 5], 1, 1), Change::Others);
        assert_eq!(change(false, [3, 4], [3, 4], 1, 2), Change::Pipeline);
        assert_eq!(change(false, [3, 4], [5, 5], 1, 2), Change::Pipeline);
    }

    /// The tests that read the counters, one at a time: a read takes what the others counted.
    static READING: Mutex<()> = Mutex::new(());

    /// Counts from many threads total what was counted, each read once.
    #[test]
    fn counts_from_many_threads_total_once() {
        let _reading = READING.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take();
        std::thread::scope(|s| {
            for t in 0..12usize {
                s.spawn(move || {
                    for _ in 0..1000 {
                        bound(Change::Nothing, t % 2 == 0);
                        called(Call::Table);
                    }
                    bound(Change::Pipeline, false);
                });
            }
        });
        // (Draws bound by other tests at the same time would only add.)
        let counts = take();
        assert!(counts[Change::Nothing as usize] >= 12_000);
        assert!(counts[NOTHING_AFTER_OURS] >= 6_000);
        assert!(counts[Change::Pipeline as usize] >= 12);
        assert!(counts[CHANGES + 1 + Call::Table as usize] >= 12_000);
        assert!(take()[Change::Nothing as usize] < 12_000, "a count is read once");
    }

    /// A thread that ended is read a last time, then let go.
    #[test]
    fn an_ended_threads_counts_are_read_and_let_go() {
        let _reading = READING.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take();
        let ended = Arc::new(Mine([const { AtomicU64::new(0) }; COUNTERS]));
        ended.0[Change::Constants as usize].store(5, Ordering::Relaxed);
        THREADS.lock().unwrap().push((ended.clone(), [0; COUNTERS]));
        let gone = Arc::downgrade(&ended);
        drop(ended);
        assert!(take()[Change::Constants as usize] >= 5);
        assert!(gone.upgrade().is_none(), "let go once read");
    }

    /// A thread's counters are on lines of their own.
    #[test]
    fn a_threads_counters_are_a_line_apart() {
        assert_eq!(std::mem::align_of::<Mine>(), 64);
    }

    /// A pipeline is noted once a window, and the line tells distinct pipelines, objects and blobs apart.
    #[test]
    fn pipelines_drawn_are_noted_once_a_window_and_told_apart() {
        let a = Drawn::of(b"layout a");
        let a_again = Drawn::of(b"layout a");
        let b = Drawn::of(b"layout b");
        assert_eq!(a.blob, a_again.blob);
        assert_ne!(a.blob, b.blob);
        // Pipelines 1 and 2 share a layout, each with its own object; pipeline 3 another layout.
        let noted = [(1, 10, a.blob), (2, 20, a_again.blob), (3, 30, b.blob), (1, 10, a.blob)];
        assert_eq!(distinct(&noted), [3, 3, 2]);
        // The same with one object a layout.
        let interned = [(1, 10, a.blob), (2, 10, a.blob), (3, 30, b.blob)];
        assert_eq!(distinct(&interned), [3, 2, 2]);
        // Once a window: a second binding in the window notes nothing.
        let c = Drawn::of(b"layout c");
        let before = DRAWN.lock().unwrap().iter().filter(|d| d.0 == 0xc0ffee).count();
        drawn(0xc0ffee, 0xc, &c);
        drawn(0xc0ffee, 0xc, &c);
        let after = DRAWN.lock().unwrap().iter().filter(|d| d.0 == 0xc0ffee).count();
        assert!(after - before <= 1, "noted at most once (a frame line between may have taken it)");
    }
}
