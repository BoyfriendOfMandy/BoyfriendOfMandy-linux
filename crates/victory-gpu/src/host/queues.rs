//! The host's two queues (build plan part D5, `VICTORY_ASYNC_QUEUE=on`). (Ported in part from the larp project's
//! crates/larp-gpu/src/queues.rs, GPL-3.0, as this program is, with the rule of its crates/larp-gpu/src/barriers.rs
//! that a queue's lists name only what its type may hold, adapted to our resource states.)
//!
//! The title has one graphics queue and four compute queues, ordered against each other only by its own fences (its
//! value waits and bottom-of-pipe writes, and its queue fences). Its graphics and copy queues' submissions run on the
//! host's direct queue, as before; those of its compute queues on the host's compute queue, one host queue for the
//! four, in the order they are submitted ([`for_kind`]). Unlike larp, whose second queue is a direct queue, ours is of
//! the compute type, which the card runs beside its drawing: so the host lists of the title's compute lists are
//! compute lists, and they hold only what one may (`super::two_queues` says what is cut out of them, and where).
//!
//! Each queue has a fence of its own: the direct queue's is the host's (`Host::fence`, its last value behind the
//! submission lock), the compute queue's is [`Compute`]'s. A flight in the air is known by its queue and the value
//! signalled there behind it, and the flights land in the order they were sent, whichever queue each ran on: a later
//! flight that has run waits for an earlier one that has not (`super::landable_on`).
//!
//! The two queues are ordered against each other by host fence waits (`ID3D12CommandQueue::Wait` on the other queue's
//! fence, at a value already signalled, so that no two waits can stand for each other), placed:
//! - by the plan's reasons ([`super::two_queues::Plan::needs`]), before a submission's first part;
//! - between a submission's parts on the two queues, each behind the one before it ([`Why::Parts`]): a part's prelude
//!   that moves a texture out of a drawing state, a depth twin's copy, a compare of copies in the card's memory;
//! - before the layer's sends on the direct queue (the sends to copies in the card's memory, `Host::card_before`,
//!   whichever queue the lists run on; tile mappings): behind every flight of the compute queue the card may still
//!   run ([`Why::Sends`]): what its shaders read or write through views picked from a heap is not tracked, and on one
//!   queue a send never ran beside a flight sent before it;
//! - with the relay, before its fetch of card copies' pieces on the direct queue: behind every flight of the compute
//!   queue, and the compute queue's lists sent after it behind it ([`Why::Fetch`]), so that it never reads a piece a
//!   flight of the other queue is writing, as on one queue.
//!
//! The upload queue's copies (`super::upq`, the copy sends among them) are waited for by both queues where they are
//! sent: either queue's later lists may read them.
//!
//! Settles and the title's fence waits order the queues on the CPU: what they wait for has run.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;

use super::two_queues::{COMPUTE_STATES, Engine, Why};
use super::{Host, fail};

/// The title's queue kind (`D3D12_COMMAND_LIST_TYPE`: 2 compute) as the host queue its lists run on: the compute
/// queue if there is one ([`super::two_queues::real`], and the host made it), else the direct queue.
pub(crate) fn for_kind(kind: u32) -> Engine {
    engine_of(kind, super::host().is_some_and(|h| h.compute.is_some()))
}

/// [`for_kind`] with `compute`: whether the host has a compute queue.
pub(crate) fn engine_of(kind: u32, compute: bool) -> Engine {
    if kind == 2 && compute { Engine::Compute } else { Engine::Direct }
}

/// The other host queue.
pub(crate) const fn other(engine: Engine) -> Engine {
    match engine {
        Engine::Direct => Engine::Compute,
        Engine::Compute => Engine::Direct,
    }
}

/// A host queue's name for the log.
pub(crate) fn name(engine: Engine) -> &'static str {
    match engine {
        Engine::Direct => "direct",
        Engine::Compute => "compute",
    }
}

/// The D3D12 list type of a host queue.
pub(crate) fn list_type(engine: Engine) -> D3D12_COMMAND_LIST_TYPE {
    match engine {
        Engine::Direct => D3D12_COMMAND_LIST_TYPE_DIRECT,
        Engine::Compute => D3D12_COMMAND_LIST_TYPE_COMPUTE,
    }
}

/// The state a list of `engine`'s queue moves a texture to when the layer asks for `state`: on a compute list only
/// the bits a compute list may name (vertex and constant buffer, unordered access, the non-pixel shader's read,
/// indirect argument, copy destination and source, acceleration structure; larp's barriers.rs keeps each queue's
/// layouts to the accesses its type allows in the same way). So the two read states a shader's read asks for (0x40 |
/// 0x80, `crate::draw`) are the first alone there, and a drawing state alone (a target, depth, the pixel shader's
/// read, a resolve) is the common state: the list that draws with it moves it there in its prelude, on the direct
/// queue. On a direct list, `state` as it is.
pub(crate) fn state_for(engine: Engine, state: u32) -> u32 {
    match engine {
        Engine::Direct => state,
        Engine::Compute => compute_state(state),
    }
}

/// [`state_for`] on a compute list.
pub(crate) fn compute_state(state: u32) -> u32 {
    let kept = state & COMPUTE_STATES;
    if kept != state {
        CUT_STATES.fetch_add(1, Ordering::Relaxed);
    }
    kept
}

/// States asked for on compute lists that lost a drawing bit ([`compute_state`]), since the last line.
static CUT_STATES: AtomicU64 = AtomicU64::new(0);

/// Compute lists cut into a direct part (`crate::list::direct_part`), and of them those swapped whole (nothing
/// recorded yet), since the last line.
static DIRECT_PARTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A compute list was cut into a direct part (`untouched`: swapped whole).
pub(crate) fn direct_part_cut(untouched: bool) {
    DIRECT_PARTS[usize::from(untouched)].fetch_add(1, Ordering::Relaxed);
}

/// Whether a host list moving a texture from `before` to `after` may be a list of `engine`'s queue: on a compute
/// list neither may hold a drawing state.
pub(crate) fn may_move(engine: Engine, before: u32, after: u32) -> bool {
    engine == Engine::Direct || (before | after) & !COMPUTE_STATES == 0
}

/// The host's compute queue, made with the host when the queue is asked for ([`super::two_queues::real`]).
pub(crate) struct Compute {
    pub(crate) queue: ID3D12CommandQueue,
    pub(crate) fence: ID3D12Fence,
    /// The last value signalled on `fence` (by the submitting thread, under the submission lock; with the relay under
    /// `QUEUE_ORDER` too).
    pub(crate) sent: AtomicU64,
    /// The compute queue's value the direct queue waits behind, and the direct queue's value the compute queue waits
    /// behind (by [`Engine`]). Held while a wait is put on a queue: the relay's thread puts the direct queue's waits
    /// for its fetch beside the submitting thread's, and a wait taken as there must be on the queue already.
    pub(crate) waits: Mutex<[u64; 2]>,
    /// The relay's last fetch on the direct queue (its fence and value) and the value of it the compute queue waits
    /// behind.
    pub(crate) fetch: Mutex<Option<(ID3D12Fence, u64)>>,
    pub(crate) fetch_waited: AtomicU64,
}

// SAFETY: D3D12 objects are free-threaded; the event is waited on by one thread at a time (the submission lock).
unsafe impl Send for Compute {}
// SAFETY: as above.
unsafe impl Sync for Compute {}

impl Compute {
    /// The queue, its fence and its event on `device`, with Streamline's proxy if frame generation made the direct
    /// queue through it (`crate::streamline::proxied_compute_queue`).
    pub(crate) fn make(device: &ID3D12Device) -> Option<Compute> {
        // SAFETY: plain object creation.
        let made = unsafe {
            (|| -> windows::core::Result<Compute> {
                let queue = match crate::streamline::proxied_compute_queue(device) {
                    Some(queue) => queue,
                    None => device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                        Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                        ..Default::default()
                    })?,
                };
                Ok(Compute {
                    queue,
                    fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                    sent: AtomicU64::new(0),
                    waits: Mutex::new([0; 2]),
                    fetch: Mutex::new(None),
                    fetch_waited: AtomicU64::new(0),
                })
            })()
        };
        match made {
            Ok(compute) => {
                tracing::info!("the host's compute queue is made: the title's compute queues run there (VICTORY_ASYNC_QUEUE=on)");
                Some(compute)
            }
            Err(e) => {
                tracing::warn!(error = %e, "no host compute queue: the title's compute queues run on the direct queue");
                None
            }
        }
    }
}

thread_local! {
    /// Lists of the submission this thread prepares went to the direct queue ahead of the rest (the sends to copies in
    /// the card's memory, `Host::card_before`), with no signal behind them yet.
    static AHEAD: Cell<bool> = const { Cell::new(false) };
}

/// A submission begins: nothing of it was sent ahead.
pub(super) fn begin_submission() {
    AHEAD.set(false);
}

/// Whether part of the submission being prepared went to the direct queue ahead ([`Host::direct_ahead`]).
pub(super) fn ahead() -> bool {
    AHEAD.get()
}

/// Where a submission's sending stands ([`Host::send_part`]).
#[derive(Debug, Default)]
pub(super) struct Sending {
    /// The queue the last part went to, and whether lists went there since the last signal.
    current: Option<(Engine, bool)>,
    /// The value signalled behind its last part on each queue.
    pub(super) signalled: [Option<u64>; 2],
    /// The wait the plan put before the first part on `.0`'s queue, if not placed yet.
    first: Option<(Engine, u64, Why)>,
    /// Whether that wait was placed.
    pub(super) waited_first: bool,
    /// A copy of a texture the submission names in flight on the copy queue (`Host::copy_backs_named`): its fence
    /// and value, waited for before the first part.
    copy: Option<(ID3D12Fence, u64)>,
}

impl Sending {
    /// A submission's sending: what went ahead to the direct queue ([`ahead`]) is its first part; `first` the plan's
    /// wait before its first part on that queue.
    pub(super) fn begin(first: Option<(Engine, u64, Why)>, copy: Option<(ID3D12Fence, u64)>) -> Sending {
        Sending {
            current: AHEAD.replace(false).then_some((Engine::Direct, true)),
            first,
            copy,
            ..Sending::default()
        }
    }
}

/// The parts of `engines` (each list's queue), in order: runs of one queue, as ranges of the lists, cut also at
/// `cuts` (places where the lists go to the queue in a call of their own).
pub(crate) fn parts(engines: &[Engine], cuts: &[usize]) -> Vec<(Engine, std::ops::Range<usize>)> {
    let mut out: Vec<(Engine, std::ops::Range<usize>)> = Vec::new();
    for (i, &engine) in engines.iter().enumerate() {
        match out.last_mut() {
            Some((e, range)) if *e == engine && !cuts.contains(&i) => range.end = i + 1,
            _ => out.push((engine, i..i + 1)),
        }
    }
    out
}

impl Host {
    /// The host's compute queue, if it made one.
    pub(crate) fn compute(&self) -> Option<&Compute> {
        self.compute.as_ref()
    }

    /// The queue of `engine` (the direct queue if there is no compute queue).
    pub(crate) fn queue_of(&self, engine: Engine) -> &ID3D12CommandQueue {
        match (engine, &self.compute) {
            (Engine::Compute, Some(c)) => &c.queue,
            _ => &self.queue,
        }
    }

    /// The fence of `engine`'s queue.
    pub(crate) fn fence_of(&self, engine: Engine) -> &ID3D12Fence {
        match (engine, &self.compute) {
            (Engine::Compute, Some(c)) => &c.fence,
            _ => &self.fence,
        }
    }

    /// The other queue's value `waiter`'s queue waits behind already.
    pub(super) fn waited_by(&self, waiter: Engine) -> u64 {
        self.compute.as_ref().map_or(0, |c| c.waits.lock().unwrap_or_else(|e| e.into_inner())[waiter as usize])
    }

    /// How far the card has run each queue, by [`Engine`] (the compute queue's 0 if there is none).
    pub(super) fn completed_values(&self) -> [u64; 2] {
        // SAFETY: plain queries.
        unsafe {
            [
                self.fence.GetCompletedValue(),
                self.compute.as_ref().map_or(0, |c| c.fence.GetCompletedValue()),
            ]
        }
    }

    /// Queue `waiter` waits for `value` on the other queue's fence (signalled already), unless it waits behind it
    /// already; for `why`.
    pub(super) fn wait_other(&self, waiter: Engine, value: u64, why: Why) {
        let Some(compute) = &self.compute else {
            return;
        };
        let mut waits = compute.waits.lock().unwrap_or_else(|e| e.into_inner());
        if value == 0 || waits[waiter as usize] >= value {
            return;
        }
        let fence = self.fence_of(other(waiter));
        // SAFETY: our queue and fence; the value was signalled, so the wait ends.
        if let Err(e) = unsafe { self.queue_of(waiter).Wait(fence, value) } {
            fail(format_args!("the host's {} queue could not wait for the other ({e})", name(waiter)));
        }
        waits[waiter as usize] = value;
        drop(waits);
        super::two_queues::waited(waiter, why);
    }

    /// The direct queue behind everything the compute queue was given ([`Why::Sends`], [`Why::Fetch`]): for sends of
    /// the layer's on the direct queue.
    pub(super) fn direct_behind_compute(&self, why: Why) {
        if let Some(compute) = &self.compute {
            self.wait_other(Engine::Direct, compute.sent.load(Ordering::Acquire), why);
        }
    }

    /// Sends `lists`, lists of the layer's for the submission being prepared, to the direct queue ahead of the rest
    /// (`Host::card_before`'s sends): behind every flight of the compute queue first ([`Why::Sends`]).
    ///
    /// # Safety
    /// Closed direct lists.
    pub(super) unsafe fn direct_ahead(&self, lists: &[Option<ID3D12CommandList>]) {
        if self.compute.is_some() {
            self.direct_behind_compute(Why::Sends);
            AHEAD.set(true);
        }
        // SAFETY: the caller's.
        unsafe { self.queue.ExecuteCommandLists(lists) };
    }

    /// Signals `engine`'s queue behind what went to it: the next value of its fence (the direct queue's is
    /// `submitted`, behind the submission lock).
    fn signal_queue(&self, engine: Engine, submitted: &mut u64) -> u64 {
        let (fence, value) = match (engine, &self.compute) {
            (Engine::Compute, Some(c)) => (&c.fence, c.sent.load(Ordering::Relaxed) + 1),
            _ => {
                *submitted += 1;
                (&self.fence, *submitted)
            }
        };
        // SAFETY: our queue and fence.
        if let Err(e) = unsafe { self.queue_of(engine).Signal(fence, value) } {
            fail(format_args!("a submission sent to the host's {} queue could not be followed by a signal ({e})", name(engine)));
        }
        if let (Engine::Compute, Some(c)) = (engine, &self.compute) {
            c.sent.store(value, Ordering::Release);
        }
        value
    }

    /// Sends `lists`, of `engine`'s type, as the next part of a submission: behind its part before if that went to
    /// the other queue ([`Why::Parts`]), and behind the plan's wait if this is the first part on its queue. A part on
    /// the compute queue goes behind the relay's last fetch ([`Why::Fetch`]) and is signalled at once, under the
    /// queue's order while the relay may fetch: so whatever reads the compute queue's last value ([`Compute::sent`])
    /// to come behind it is behind every list sent there.
    ///
    /// # Safety
    /// Closed lists of `engine`'s type, kept alive until they have run; the submission lock is held (`submitted`).
    pub(super) unsafe fn send_part(&self, sending: &mut Sending, engine: Engine, lists: &[Option<ID3D12CommandList>], submitted: &mut u64) {
        if lists.is_empty() {
            return;
        }
        if let Some((current, open)) = sending.current
            && current != engine
        {
            if open {
                sending.signalled[current as usize] = Some(self.signal_queue(current, submitted));
            }
            sending.current = Some((current, false));
            self.wait_other(engine, sending.signalled[current as usize].unwrap_or(0), Why::Parts);
        }
        if let Some((first, value, why)) = sending.first
            && first == engine
        {
            sending.first = None;
            sending.waited_first = true;
            self.wait_other(engine, value, why);
        }
        // (The parts after it come behind it.)
        if let Some((fence, value)) = sending.copy.take() {
            self.wait_copy_back(self.queue_of(engine), &fence, value);
        }
        let Some(compute) = self.compute.as_ref().filter(|_| engine == Engine::Compute) else {
            // SAFETY: the caller's.
            unsafe { self.queue.ExecuteCommandLists(lists) };
            self.card_sent();
            sending.current = Some((Engine::Direct, true));
            return;
        };
        let order = super::relay().then(|| super::QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner()));
        let fetch = compute.fetch.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((fence, value)) = fetch
            && compute.fetch_waited.fetch_max(value, Ordering::AcqRel) < value
        {
            // SAFETY: our queue, the relay's fence at a value it signalled.
            if let Err(e) = unsafe { compute.queue.Wait(&fence, value) } {
                fail(format_args!("the host's compute queue could not wait for the relay's fetch ({e})"));
            }
            super::two_queues::waited(Engine::Compute, Why::Fetch);
        }
        // SAFETY: the caller's.
        unsafe { compute.queue.ExecuteCommandLists(lists) };
        sending.signalled[Engine::Compute as usize] = Some(self.signal_queue(Engine::Compute, submitted));
        drop(order);
        sending.current = Some((Engine::Compute, false));
    }

    /// The submission's parts are all sent: the signal behind the last of them, on its queue (a part on the compute
    /// queue was signalled as it went). The queue and value the submission is done at.
    pub(super) fn end_parts(&self, sending: &mut Sending, submitted: &mut u64) -> (Engine, u64) {
        let engine = sending.current.map_or(Engine::Direct, |c| c.0);
        if let Some((_, false)) = sending.current
            && let Some(value) = sending.signalled[engine as usize]
        {
            return (engine, value);
        }
        let value = self.signal_queue(engine, submitted);
        sending.signalled[engine as usize] = Some(value);
        sending.current = Some((engine, false));
        (engine, value)
    }

    /// Sends a submission's `lists` (or a group of them), each to the queue `engines` names, in parts
    /// ([`parts`], [`Host::send_part`]), the first part on its queue behind `first` (the plan's wait), and signals
    /// behind the last ([`Host::end_parts`]). Where it is done (queue, value), the value signalled behind its last part
    /// on each queue, and whether the plan's wait was placed.
    ///
    /// # Safety
    /// As [`Host::send_part`]'s, for every list.
    pub(super) unsafe fn send_submission(
        &self,
        lists: &[Option<ID3D12CommandList>],
        engines: &[Engine],
        cuts: &[usize],
        submitted: &mut u64,
        first: Option<(Engine, u64, Why)>,
        copy: Option<(ID3D12Fence, u64)>,
    ) -> ((Engine, u64), [Option<u64>; 2], bool) {
        let mut sending = Sending::begin(first, copy);
        for (engine, range) in parts(engines, cuts) {
            // SAFETY: the caller's.
            unsafe { self.send_part(&mut sending, engine, &lists[range], submitted) };
        }
        let end = self.end_parts(&mut sending, submitted);
        (end, sending.signalled, sending.waited_first)
    }

    /// The relay's fetch on the direct queue is about to go: behind every flight of the compute queue. Under
    /// `QUEUE_ORDER`.
    pub(super) fn before_fetch(&self) {
        self.direct_behind_compute(Why::Fetch);
    }

    /// The relay's fetch went to the direct queue, `value` signalled on `fence` behind it: the compute queue's next
    /// lists go behind it. Under `QUEUE_ORDER`.
    pub(super) fn fetch_sent(&self, fence: &ID3D12Fence, value: u64) {
        if let Some(compute) = &self.compute {
            *compute.fetch.lock().unwrap_or_else(|e| e.into_inner()) = Some((fence.clone(), value));
        }
    }

    /// Tiles are about to be mapped on `queue`: on the direct queue, behind every flight of the compute queue
    /// ([`Why::Sends`]: a flight may be reading the texture's other levels through a view picked from a heap).
    pub(crate) fn before_tiles(&self, queue: &ID3D12CommandQueue) {
        use windows::core::Interface;
        if self.compute.is_some() && queue.as_raw() == self.queue.as_raw() {
            self.direct_behind_compute(Why::Sends);
        }
    }
}

// ----- Moved out of host.rs (its size), unchanged -----

/// Copies of textures in flight on the copy queue of [`super::with_copy_queue_sync`]
/// (build plan part A4's texture half, at the title's reads,
/// `crate::copyback::buffers`): each texture's host copy (its address) and the
/// value signalled on that queue's fence behind its copy, with the fence.
/// A submission that names one of them goes to the card behind the copy
/// ([`Host::copy_backs_named`]): with D5's two host queues, or one, a list
/// submitted while the copy runs is not ordered against it otherwise.
pub(super) static COPYING: Mutex<(Vec<(usize, u64)>, Option<ID3D12Fence>)> = Mutex::new((Vec::new(), None));

/// Of `copying` (texture, value), the value a submission that names
/// `named` (sorted textures) waits for: the highest of those it names.
fn copies_in_flight(named: &[usize], copying: &[(usize, u64)]) -> Option<u64> {
    copying.iter().filter(|(t, _)| named.binary_search(t).is_ok()).map(|&(_, v)| v).max()
}

impl Host {
    /// The copy of the textures that `runs` name which is in flight on the
    /// copy queue ([`COPYING`]): its fence and the value behind it, for the
    /// submission's first part to wait for (build plan D5's ordering, with
    /// part A4's texture half). `None` without one, and at once without the
    /// part (`crate::copyback::buffers::any`).
    pub(super) fn copy_backs_named(&self, runs: &[&super::HostList]) -> Option<(ID3D12Fence, u64)> {
        if !crate::copyback::buffers::any() {
            return None;
        }
        let copying = COPYING.lock().unwrap_or_else(|e| e.into_inner());
        if copying.0.is_empty() {
            return None;
        }
        let mut named: Vec<usize> = Vec::new();
        for list in runs {
            named.extend(list.states.lock().unwrap_or_else(|e| e.into_inner()).keys().copied());
        }
        named.sort_unstable();
        let value = copies_in_flight(&named, &copying.0)?;
        Some((copying.1.clone()?, value))
    }

    /// `queue` waits on the card for a copy of a texture its next lists name
    /// ([`Host::copy_backs_named`]).
    pub(crate) fn wait_copy_back(&self, queue: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64) {
        // SAFETY: our queue; the copy queue's fence at a value signalled.
        if let Err(e) = unsafe { queue.Wait(fence, value) } {
            fail(format_args!("a submission could not wait for a texture's copy on the copy queue ({e})"));
        }
        COPY_BACK_WAITS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Submissions that waited on the card for a texture's copy-back in flight
/// ([`Host::copy_backs_named`]), since the start.
pub(crate) static COPY_BACK_WAITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Twins' copies a compute list would have recorded and left out
/// ([`HostList::twin_use`]; none is expected), since the start.
pub(crate) static TWIN_LEFT_OUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl super::HostList {
    /// The queue the list runs on ([`HostList::engine`]'s field).
    pub(crate) fn engine(&self) -> Engine {
        self.engine
    }

    /// For tests: the twins' copies recorded in the list itself.
    #[cfg(test)]
    pub(crate) fn twin_copies(&self) -> u32 {
        self.twin_copies.load(Ordering::Relaxed)
    }

    /// The state a barrier of this list moves `texture` to for `state`:
    /// [`legal_state`], and on a compute list only what it may name
    /// ([`queues::state_for`]), as [`HostList::transition`] notes it.
    pub(crate) fn legal_state(&self, texture: &ID3D12Resource, state: u32) -> u32 {
        state_for(self.engine, super::legal_state(texture, state))
    }

    /// Whether this is a compute list whose shaders wrote twins that their
    /// depth textures lack ([`HostList::twins_to_depth`]'s work): the title's
    /// next call on its list goes to a direct part, which copies them
    /// (`crate::list`), as does a depth texture's use after the write.
    pub(crate) fn twins_ahead(&self) -> bool {
        self.engine == Engine::Compute
            && self
                .twins
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .any(|u| u.behind[0] == Some(true) || u.late)
    }

    /// The twins this list wrote last ([`HostList::twins_ahead`]), for the
    /// direct part after it: there [`HostList::carry_twins`] copies them.
    pub(crate) fn twins_to_carry(&self) -> Vec<super::TwinUse> {
        self.twins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|u| u.behind[0] == Some(true) || u.late)
            .map(|u| super::TwinUse {
                depth: u.depth.clone(),
                twin: u.twin.clone(),
                needs: [false; 2],
                behind: [u.behind[0], None],
                writing: false,
                late: u.late,
            })
            .collect()
    }

    /// The twins a compute list before this one wrote last
    /// ([`HostList::twins_to_carry`]): this list's own from here on, given to
    /// their depth textures where it uses them or at its close.
    pub(crate) fn carry_twins(&self, carried: Vec<super::TwinUse>) {
        if carried.is_empty() {
            return;
        }
        let mut twins = self.twins.lock().unwrap_or_else(|e| e.into_inner());
        for u in carried {
            twins.insert(std::sync::Arc::as_ptr(&u.twin) as usize, u);
        }
        drop(twins);
        self.changed_something();
    }

}

impl Host {
    /// For tests: a host list of the compute queue's type, whether or not the
    /// host has the queue (it is recorded and closed, not run there).
    #[cfg(test)]
    pub(crate) fn compute_list(&self) -> super::HostList {
        self.make_list(Engine::Compute).expect("a compute list")
    }

}

/// For the frame-rate line, with the queue real.
pub(super) fn line(frames: f64) {
    let cut = CUT_STATES.swap(0, Ordering::Relaxed) as f64 / frames;
    let [parts, whole] = DIRECT_PARTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    if super::two_queues::real() && cut + parts + whole > 0.0 {
        tracing::info!(
            "the compute queue's lists per frame: {cut:.1} states asked that lost a drawing bit (the pixel shader's read, \
             or a drawing state alone: the common state there); {parts:.1} cut into a direct part, {whole:.1} recorded \
             on a direct list from their start (a call a compute list may not hold, or twins written); {} twin copies \
             left out since the start",
            TWIN_LEFT_OUT.load(Ordering::Relaxed)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's compute lists go to the compute queue when the host has one; its direct and copy lists, and
    /// everything without one, to the direct queue.
    #[test]
    fn lists_are_routed_by_their_kind() {
        assert_eq!(engine_of(2, true), Engine::Compute);
        for kind in [0, 1, 3] {
            assert_eq!(engine_of(kind, true), Engine::Direct, "kind {kind}");
        }
        for kind in [0, 2, 3] {
            assert_eq!(engine_of(kind, false), Engine::Direct, "kind {kind}, no compute queue");
        }
        assert_eq!(other(Engine::Direct), Engine::Compute);
        assert_eq!(other(Engine::Compute), Engine::Direct);
        assert_eq!(list_type(Engine::Compute), D3D12_COMMAND_LIST_TYPE_COMPUTE);
        assert_eq!(list_type(Engine::Direct), D3D12_COMMAND_LIST_TYPE_DIRECT);
    }

    /// No drawing state is ever named on a compute list: every state bit through the filter leaves only those a
    /// compute list may name; the reads of a shader are the non-pixel one; a drawing state alone is the common
    /// state. On a direct list nothing changes.
    #[test]
    fn a_compute_list_names_no_drawing_state() {
        const SHADER_RESOURCE: u32 = 0x40 | 0x80;
        const DEPTH_READ: u32 = 0x20;
        for bit in 0..32 {
            let state = 1u32 << bit;
            let kept = state_for(Engine::Compute, state);
            assert_eq!(kept & !COMPUTE_STATES, 0, "state {state:#x}");
            assert_eq!(state_for(Engine::Direct, state), state);
        }
        assert_eq!(state_for(Engine::Compute, SHADER_RESOURCE), 0x40);
        assert_eq!(state_for(Engine::Compute, DEPTH_READ | SHADER_RESOURCE), 0x40);
        assert_eq!(state_for(Engine::Compute, 0x8), 0x8, "unordered access stays");
        assert_eq!(state_for(Engine::Compute, 0x4), 0, "a target alone: common");
        assert_eq!(state_for(Engine::Compute, 0x80), 0, "the pixel read alone: common");
        assert_eq!(state_for(Engine::Compute, 0x400 | 0x800), 0x400 | 0x800, "copy states stay");
        // The generic read state: its drawing bits go.
        assert_eq!(state_for(Engine::Compute, 0xac3), 0xac3 & COMPUTE_STATES);
        assert!(may_move(Engine::Compute, 0x8, 0x40));
        assert!(!may_move(Engine::Compute, 0x4, 0x40), "out of a target");
        assert!(!may_move(Engine::Compute, 0x40, 0x10), "into depth");
        assert!(may_move(Engine::Direct, 0x4, 0x10));
    }

    /// The software device for the queue tests.
    fn warp() -> Option<ID3D12Device> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::*;
        use windows::core::Interface;
        // SAFETY: plain DXGI queries and device creation on the software adapter.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter = factory.EnumWarpAdapter().ok()?;
            let desc = adapter.cast::<IDXGIAdapter1>().ok()?.GetDesc1().ok()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                return None;
            }
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).ok()?;
            device
        }
    }

    /// An allocator taken anew (`VICTORY_ALLOCATOR_TRIM=1`, which `play.sh` sets) is of the list's own type, so a
    /// compute list resets on it ([`super::super::fresh_allocator`]); none is made before the age or without the
    /// switch. Negative control: on a direct allocator, which the trim always made before, the compute list is
    /// refused its reset (E_INVALIDARG, the 0x80070057 of every `VICTORY_ARCH=new` run in Session X).
    #[test]
    fn warp_an_allocator_taken_anew_is_of_the_lists_own_type() {
        use super::super::fresh_allocator;
        let Some(device) = warp() else {
            eprintln!("no software device: skipped");
            return;
        };
        // SAFETY: objects of the test's own; the list runs nothing.
        unsafe {
            let first: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &first, None).unwrap();
            list.Close().unwrap();
            let kind = list.GetType();
            assert_eq!(kind, D3D12_COMMAND_LIST_TYPE_COMPUTE);
            let mut made = 0;
            assert!(fresh_allocator(&device, kind, Some(30), 29_999, &mut made).is_none(), "not 30 s old yet");
            assert!(fresh_allocator(&device, kind, None, 60_000, &mut made).is_none(), "the switch off");
            assert_eq!(made, 0, "nothing made: the age stays");
            let fresh = fresh_allocator(&device, kind, Some(30), 30_000, &mut made).expect("30 s old: a new one");
            assert_eq!(made, 30_000);
            list.Reset(&fresh, None).expect("the compute list resets on its new allocator");
            list.Close().unwrap();
            let mut made = 0;
            let direct = fresh_allocator(&device, D3D12_COMMAND_LIST_TYPE_DIRECT, Some(30), 30_000, &mut made).unwrap();
            assert!(list.Reset(&direct, None).is_err(), "a compute list on a direct allocator is refused");
        }
    }

    /// A producer on the compute queue and a consumer on the direct queue (WARP): the consumer's queue passed a value
    /// the producer's flight writes, so the plan puts it behind the producer's value on the compute queue's fence
    /// ([`super::super::two_queues::Plan::needs`], [`Why::Value`]). The producer is held back behind a fence of the
    /// test's until a helper thread lets it go. With the planned wait the consumer reads what the producer wrote;
    /// without it (negative control, the wait left out) it reads the value from before.
    #[test]
    fn warp_a_consumer_on_the_direct_queue_waits_for_a_producer_on_the_compute_queue() {
        use super::super::two_queues::{Ask, Plan};
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::Interface;
        let Some(device) = warp() else {
            eprintln!("no software device: skipped");
            return;
        };
        const LEN: u64 = 256;
        let buffer = |heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain object creation.
            unsafe {
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: LEN,
                            Height: 1,
                            DepthOrArraySize: 1,
                            MipLevels: 1,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                            ..Default::default()
                        },
                        state,
                        None,
                        &mut made,
                    )
                    .unwrap();
            }
            made.unwrap()
        };
        let upload = |byte: u8| {
            let b = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            // SAFETY: an upload buffer of ours, `LEN` bytes.
            unsafe {
                b.Map(0, None, Some(&mut data)).unwrap();
                std::ptr::write_bytes(data.cast::<u8>(), byte, LEN as usize);
                b.Unmap(0, None);
            }
            b
        };
        // SAFETY (the rest): D3D12 calls on objects of this test, each waited for before its objects go.
        unsafe {
            let queue = |engine| {
                device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC {
                    Type: list_type(engine),
                    ..Default::default()
                })
            };
            let (direct, compute) = (queue(Engine::Direct).unwrap(), queue(Engine::Compute).unwrap());
            let fences: [ID3D12Fence; 2] = [
                device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(),
                device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(),
            ];
            let event = CreateEventW(None, false, false, None).unwrap();
            let wait_for = |fence: &ID3D12Fence, value: u64| {
                fence.SetEventOnCompletion(value, event).unwrap();
                WaitForSingleObject(event, INFINITE);
            };
            // A list of `engine`'s type copying `from` into `to`.
            let list = |engine, to: &ID3D12Resource, from: &ID3D12Resource| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(list_type(engine)).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, list_type(engine), &allocator, None).unwrap();
                list.CopyBufferRegion(to, 0, from, 0, LEN);
                list.Close().unwrap();
                (allocator, list)
            };
            let mut values = [0u64; 2];
            for planned in [true, false] {
                // The memory both read: the old bytes (1); the producer copies the new ones (2) over them.
                let shared = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let (old, new) = (upload(1), upload(2));
                let first = list(Engine::Direct, &shared, &old);
                direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
                values[0] += 1;
                direct.Signal(&fences[0], values[0]).unwrap();
                wait_for(&fences[0], values[0]);
                // The plan: submission 1 the producer on the compute queue, 2 the consumer, whose queue passed a value
                // the producer's flight writes.
                let mut plan = Plan::default();
                let producer = Ask {
                    number: 1,
                    title: Some(super::super::two_queues::COMPUTE),
                    holds: 0,
                    card: false,
                    steps: false,
                    tiles: false,
                    textures: &[],
                    after: 0,
                    engine: Some(Engine::Compute),
                };
                // The producer, held behind the gate, on the compute queue.
                let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let writer = list(Engine::Compute, &shared, &new);
                compute.Wait(&gate, 1).unwrap();
                compute.ExecuteCommandLists(&[Some(writer.1.cast().unwrap())]);
                values[1] += 1;
                compute.Signal(&fences[1], values[1]).unwrap();
                plan.went(&producer, 0, [None, Some(values[1])], (Engine::Compute, values[1]));
                assert!(fences[1].GetCompletedValue() < values[1], "the producer is held back");
                let consumer = Ask { number: 2, title: Some(0), after: 1, engine: Some(Engine::Direct), ..producer };
                let wait = plan.needs(&consumer, Engine::Direct, 0, 0);
                assert_eq!(wait, Some((values[1], Why::Value)), "the plan's wait");
                let opener = planned.then(|| {
                    let gate = gate.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        gate.Signal(1).unwrap();
                    })
                });
                // The consumer on the direct queue: behind the planned wait, or (negative control) not.
                if planned && let Some((value, _)) = wait {
                    direct.Wait(&fences[1], value).unwrap();
                }
                let readback = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                let reader = list(Engine::Direct, &readback, &shared);
                direct.ExecuteCommandLists(&[Some(reader.1.cast().unwrap())]);
                values[0] += 1;
                direct.Signal(&fences[0], values[0]).unwrap();
                wait_for(&fences[0], values[0]);
                let mut data = std::ptr::null_mut();
                readback.Map(0, None, Some(&mut data)).unwrap();
                let read = std::slice::from_raw_parts(data.cast::<u8>(), LEN as usize).to_vec();
                readback.Unmap(0, None);
                if planned {
                    assert!(read.iter().all(|&b| b == 2), "behind the planned wait: what the producer wrote");
                } else {
                    assert!(read.iter().all(|&b| b == 1), "negative control: without the wait, the value from before");
                    gate.Signal(1).unwrap();
                }
                if let Some(opener) = opener {
                    opener.join().unwrap();
                }
                // Both have run before their objects go.
                wait_for(&fences[1], values[1]);
                drop((first, writer, reader));
            }
        }
    }

    /// D5's ordering with part A4's texture half (WARP): a copy on the copy queue reads a resource while a
    /// submission that writes it is sent. The copy is held back behind a fence of the test's until a helper thread
    /// lets it go. The submission names the resource, which the copy names while it runs, so it waits for the copy's
    /// value (`super::super::copies_in_flight`): the copy reads the bytes from before. Without the wait (negative
    /// control) the submission's write runs first and the copy reads it.
    #[test]
    fn warp_a_submission_naming_a_texture_being_copied_runs_behind_the_copy() {
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::Interface;
        let Some(device) = warp() else {
            eprintln!("no software device: skipped");
            return;
        };
        const LEN: u64 = 256;
        let buffer = |heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain object creation.
            unsafe {
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: LEN,
                            Height: 1,
                            DepthOrArraySize: 1,
                            MipLevels: 1,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                            ..Default::default()
                        },
                        state,
                        None,
                        &mut made,
                    )
                    .unwrap();
            }
            made.unwrap()
        };
        let upload = |byte: u8| {
            let b = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            // SAFETY: an upload buffer of ours, `LEN` bytes.
            unsafe {
                b.Map(0, None, Some(&mut data)).unwrap();
                std::ptr::write_bytes(data.cast::<u8>(), byte, LEN as usize);
                b.Unmap(0, None);
            }
            b
        };
        // SAFETY (the rest): D3D12 calls on objects of this test, each waited for before its objects go.
        unsafe {
            let queue = |kind| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() });
            let direct = queue(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let copy = queue(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            let wait_for = |fence: &ID3D12Fence, value: u64| {
                fence.SetEventOnCompletion(value, event).unwrap();
                WaitForSingleObject(event, INFINITE);
            };
            let list = |kind, to: &ID3D12Resource, from: &ID3D12Resource| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).unwrap();
                list.CopyBufferRegion(to, 0, from, 0, LEN);
                list.Close().unwrap();
                (allocator, list)
            };
            const TEXTURE: usize = 0x7000;
            for planned in [true, false] {
                let resource = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let (old, new) = (upload(1), upload(2));
                let (direct_fence, copy_fence): (ID3D12Fence, ID3D12Fence) =
                    (device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(), device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap());
                let first = list(D3D12_COMMAND_LIST_TYPE_DIRECT, &resource, &old);
                direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
                direct.Signal(&direct_fence, 1).unwrap();
                wait_for(&direct_fence, 1);
                // The copy-back, held behind the gate, on the copy queue; named while it runs.
                let readback = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let copier = list(D3D12_COMMAND_LIST_TYPE_COPY, &readback, &resource);
                copy.Wait(&gate, 1).unwrap();
                copy.ExecuteCommandLists(&[Some(copier.1.cast().unwrap())]);
                copy.Signal(&copy_fence, 1).unwrap();
                let copying = [(TEXTURE, 1u64)];
                // A submission that names the texture (and writes it).
                let wait = super::copies_in_flight(&[TEXTURE], &copying);
                assert_eq!(wait, Some(1));
                if planned && let Some(value) = wait {
                    direct.Wait(&copy_fence, value).unwrap();
                }
                let writer = list(D3D12_COMMAND_LIST_TYPE_DIRECT, &resource, &new);
                direct.ExecuteCommandLists(&[Some(writer.1.cast().unwrap())]);
                direct.Signal(&direct_fence, 2).unwrap();
                if !planned {
                    // Negative control: the write runs while the copy is held back.
                    wait_for(&direct_fence, 2);
                }
                let opener = {
                    let gate = gate.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        gate.Signal(1).unwrap();
                    })
                };
                wait_for(&copy_fence, 1);
                wait_for(&direct_fence, 2);
                opener.join().unwrap();
                let mut data = std::ptr::null_mut();
                readback.Map(0, None, Some(&mut data)).unwrap();
                let read = std::slice::from_raw_parts(data.cast::<u8>(), LEN as usize).to_vec();
                readback.Unmap(0, None);
                if planned {
                    assert!(read.iter().all(|&b| b == 1), "behind the copy: the copy reads the bytes from before");
                } else {
                    assert!(read.iter().all(|&b| b == 2), "negative control: without the wait the write came first");
                }
                drop((first, copier, writer));
            }
        }
    }

    /// A submission's lists go to the queues in runs of one queue, cut also where a call of their own begins.
    #[test]
    fn parts_are_runs_of_one_queue() {
        use Engine::{Compute as C, Direct as D};
        assert_eq!(parts(&[D, D, C, C, D], &[]), vec![(D, 0..2), (C, 2..4), (D, 4..5)]);
        assert_eq!(parts(&[C, C, C], &[1]), vec![(C, 0..1), (C, 1..3)]);
        assert_eq!(parts(&[], &[]), vec![]);
        assert_eq!(parts(&[D], &[0]), vec![(D, 0..1)]);
    }
}

#[cfg(test)]
mod copy_back_order_tests {
    use super::copies_in_flight;

    /// Build plan D5's ordering with part A4's texture half: a submission that names a texture whose copy is in flight
    /// on the copy queue waits for that copy's value (the highest, if two copies of its textures are); one that names
    /// none of them waits for nothing; nothing in flight, nothing to wait for (negative control).
    #[test]
    fn a_submission_naming_a_texture_being_copied_waits_for_the_copy() {
        let copying = [(0x1000, 5), (0x2000, 6), (0x1000, 7)];
        assert_eq!(copies_in_flight(&[0x1000], &copying), Some(7));
        assert_eq!(copies_in_flight(&[0x2000, 0x3000], &copying), Some(6));
        assert_eq!(copies_in_flight(&[0x3000], &copying), None, "names none of them");
        assert_eq!(copies_in_flight(&[], &copying), None);
        assert_eq!(copies_in_flight(&[0x1000], &[]), None, "nothing in flight");
    }
}

