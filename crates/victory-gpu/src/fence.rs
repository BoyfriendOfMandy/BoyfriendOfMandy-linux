//! Fences: a 64-bit value and the events waiting for it. Nothing runs on a
//! GPU yet, so only signals (the title's, later our queues') move one.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::object::{self, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 5] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    // ID3D12Fence1.
    guid(
        0x433685fe,
        0xe22b,
        0x4ca0,
        [0xa8, 0xdb, 0xb5, 0xb4, 0xf4, 0xdd, 0x0e, 0x4a],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// Who waits for the value to reach theirs, in the order they came: the
    /// title's events and, with [`own_waiters`], threads in a blocking wait.
    waiters: Mutex<Vec<(u64, Waiter)>>,
}

/// One who waits for a fence's value ([`Fence::waiters`]).
enum Waiter {
    /// The title's event (a handle as an integer), set once the value is
    /// reached.
    Event(usize),
    /// A thread in a blocking wait ([`block_until`] with [`own_waiters`]),
    /// woken once the value is reached.
    Thread(Arc<Woken>),
}

impl Waiter {
    /// The value it waits for is reached.
    fn reached(&self) {
        match self {
            Waiter::Event(event) => set_event(*event),
            Waiter::Thread(woken) => woken.wake(),
        }
    }
}

/// The word a thread in a blocking wait sleeps on with [`own_waiters`]: 0
/// until a write reaches the value it waits for, then 1. It is the thread's
/// own, so a write that does not reach that value does not wake it, as a
/// wake of the fence value's address does.
#[derive(Default)]
struct Woken(AtomicU32);

impl Woken {
    fn wake(&self) {
        self.0.store(1, Ordering::Release);
        #[cfg(windows)]
        // SAFETY: wakes the one thread that may sleep on this word.
        unsafe {
            windows_sys::Win32::System::Threading::WakeByAddressSingle((&raw const self.0).cast());
        }
    }

    fn woken(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    /// Sleeps until woken or `ms` pass: whether it was woken (or woke for no
    /// reason) rather than the time passing.
    fn sleep(&self, ms: u32) -> bool {
        #[cfg(windows)]
        {
            let asleep = 0u32;
            // SAFETY: a word of ours and a value to compare it with, both alive
            // for the call.
            unsafe {
                windows_sys::Win32::System::Threading::WaitOnAddress(
                    (&raw const self.0).cast(),
                    (&raw const asleep).cast(),
                    size_of::<u32>(),
                    ms,
                ) != 0
            }
        }
        #[cfg(not(windows))]
        {
            let _ = ms;
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.woken()
        }
    }
}

/// Of `waiters` (in the order they came), those that wait for `value` or
/// less are told ([`Waiter::reached`]), in that order, and leave the list;
/// the others stay, in order. What a signal and a bottom-of-pipe write into
/// the value have always done with the title's events.
fn tell_reached<T>(waiters: &mut Vec<(u64, T)>, value: u64, mut tell: impl FnMut(&T)) {
    waiters.retain(|(wanted, waiter)| {
        let reached = *wanted <= value;
        if reached {
            tell(waiter);
        }
        !reached
    });
}

/// Whether a thread in a blocking wait for a fence's value
/// ([`block_until`]: the title's `SetEventOnCompletion` with no event) waits
/// in the fence's list of waiters, on a word of its own, so that only a write
/// that reaches its value wakes it (`VICTORY_FENCE_WAITERS=1`; off by
/// default; `VICTORY_AB` can name it).
///
/// The audit's section 5 item 13 (`g/queue.rs:868-912`; `g/fence.rs:45`,
/// `233-255`): each fence write takes a global mutex and wakes all waiters.
/// Read again: the title's events were already kept per fence and set only
/// when their value is reached ([`tell_reached`]). What a write wakes,
/// whatever its value, are these threads: each sleeps on the fence value's
/// address, and every signal and every bottom-of-pipe write into the value
/// wakes all that sleep there (`WakeByAddressAll`, which stays, for the
/// title's own waits on that address). A thread so woken does a slice's work
/// before it sleeps again: what queues hold is looked at
/// (`crate::queue::release_held`), and with flights sent ahead
/// (`VICTORY_LATE_WAIT`) they are settled first, under the submission lock
/// (`crate::host::settle_for_fence`).
///
/// Size: A, not measured: how often the title waits so has not been counted
/// (the frame-rate line, [`line`], counts it now: the waits, and the sleeps a
/// write ended without reaching their value). D, for each such wake: a
/// thread woken, a look at what queues hold and, with flights sent ahead, a
/// settle under the submission lock. The title's busiest thread is not among
/// these waiters: it polls the value at its address in a loop of its own
/// (`notes/NEXT-SESSIONS-AND-BATCH.md`, 2026-12-05) and sees a write when it
/// is made, with the switch or without.
///
/// Left as it was: the global mutex, `LIVE`, which a bottom-of-pipe write
/// takes to find the fence its address is in ([`written`]). The thread that
/// lands flights makes nearly all of those writes, and fences are made and
/// let go rarely, so nobody waits for that lock (D). Events are still set
/// under the fence's own lock, in the order they came, as before.
fn own_waiters() -> bool {
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Some(on) = crate::ab::pick("VICTORY_FENCE_WAITERS") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_FENCE_WAITERS"))
}

/// Since the last frame-rate line: blocking waits begun ([`block_until`]),
/// their sleeps, and the sleeps a write ended without reaching the value
/// waited for (or that ended for no reason).
static BLOCKED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// For the frame-rate line: [`BLOCKED`] per frame (nothing if no thread
/// waited so).
pub(crate) fn line(frames: f64) {
    let [waits, sleeps, early] = BLOCKED.each_ref().map(|b| b.swap(0, Ordering::Relaxed));
    if waits == 0 && sleeps == 0 {
        return;
    }
    let frames = frames.max(1.0);
    tracing::info!(
        "blocking fence waits (no event) per frame: {:.2} begun, {:.1} sleeps of up to {SLICE_MS} ms, {:.1} of them woken \
         before the value they wait for (VICTORY_FENCE_WAITERS={}: 1 wakes them only when it is reached)",
        waits as f64 / frames,
        sleeps as f64 / frames,
        early as f64 / frames,
        u8::from(own_waiters()),
    );
}

/// Live fences by the address of their value, which titles also write
/// through a list's bottom-of-pipe writes ([`written`]).
static LIVE: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

impl Drop for Fence {
    fn drop(&mut self) {
        LIVE.lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&((&raw const self.value) as usize));
    }
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
    });
    LIVE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((&raw const fence.value) as usize, &raw const *fence as usize);
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    #[cfg(windows)]
    // SAFETY: the title passed an event handle.
    unsafe {
        windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void)
    };
    #[cfg(not(windows))]
    let _ = event;
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}
pub(crate) extern "system" fn completed(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
/// The title's `GetCompletedValue`.
extern "system" fn completed_called(this: This) -> u64 {
    let value = completed(this);
    #[cfg(all(windows, feature = "diagnostics"))]
    crate::timeline::polled(this as usize, value);
    value
}
extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    if fence.value.load(Ordering::Acquire) >= value {
        if !event.is_null() {
            set_event(event as usize);
        }
        return S_OK;
    }
    #[cfg(all(windows, feature = "diagnostics"))]
    crate::timeline::told("an event asked for", this as usize, value);
    if event.is_null() {
        drop(waiters);
        block_until(fence, value);
        return S_OK;
    }
    waiters.push((value, Waiter::Event(event as usize)));
    S_OK
}

/// After this long a blocking wait says so in the log, once, and runs what
/// queues still hold as a present would: the thread blocked here cannot
/// present.
const BLOCKED_LONG: std::time::Duration = std::time::Duration::from_secs(2);

/// The most a blocking wait sleeps at a time ([`block_until`]).
const SLICE_MS: u32 = 10;

/// A null event: the call "will not return until the specified fence
/// value(s) have been reached" (`ID3D12Fence::SetEventOnCompletion`). It
/// waits in slices, and between them sends on and settles what may set the
/// value: submissions sent to the card and not waited for
/// (`crate::host::late`), and what queues hold behind a wait.
fn block_until(fence: &Fence, value: u64) {
    BLOCKED[0].fetch_add(1, Ordering::Relaxed);
    block_until_as(fence, value, own_waiters(), SLICE_MS);
}

/// [`block_until`], sleeping up to `slice_ms` at a time: on a word of its own
/// in the fence's list of waiters (`own`: [`own_waiters`]), or on the fence
/// value's address. The times a write told it (`own`) while the value it then
/// found was below `value`: none, unless the value went back meanwhile.
fn block_until_as(fence: &Fence, value: u64, own: bool, slice_ms: u32) -> u64 {
    let start = std::time::Instant::now();
    let mut said = false;
    let mut told_early = 0;
    loop {
        #[cfg(windows)]
        if crate::host::late() {
            crate::queue::before_sync();
            crate::host::settle_for_fence();
        }
        let current = fence.value.load(Ordering::Acquire);
        if current >= value {
            return told_early;
        }
        BLOCKED[1].fetch_add(1, Ordering::Relaxed);
        let mut told = false;
        let woke = if own {
            let woken = Arc::new(Woken::default());
            {
                let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
                // Looked at again under the lock that a write tells its
                // waiters under: a write after this finds this thread listed.
                if fence.value.load(Ordering::Acquire) >= value {
                    return told_early;
                }
                waiters.push((value, Waiter::Thread(woken.clone())));
            }
            let woke = woken.sleep(slice_ms);
            told = woken.woken();
            if !told {
                // Not told: the slice is over (or it woke for no reason). Off
                // the list until the next sleep (a write that told it
                // meanwhile took it off already).
                let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
                waiters.retain(|(_, w)| !matches!(w, Waiter::Thread(t) if Arc::ptr_eq(t, &woken)));
            }
            woke
        } else {
            sleep_on_value(fence, current, slice_ms)
        };
        if fence.value.load(Ordering::Acquire) >= value {
            return told_early;
        }
        told_early += u64::from(told);
        if woke {
            BLOCKED[2].fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(windows)]
        crate::queue::release_held(false);
        if !said && start.elapsed() >= BLOCKED_LONG {
            said = true;
            tracing::warn!(
                value,
                now = fence.value.load(Ordering::Acquire),
                "a blocking fence wait has not been met for two seconds: what queues hold runs, and the wait goes on"
            );
            #[cfg(windows)]
            crate::queue::release_forced();
        }
    }
}

/// Sleeps on the fence value's address while it holds `current`, until a
/// write wakes it (`WakeByAddressAll`) or `ms` pass: whether it was woken
/// (or woke for no reason) rather than the time passing.
fn sleep_on_value(fence: &Fence, current: u64, ms: u32) -> bool {
    #[cfg(windows)]
    // SAFETY: the fence's value and a value to compare it with, both alive
    // for the call.
    unsafe {
        windows_sys::Win32::System::Threading::WaitOnAddress(
            (&raw const fence.value).cast(),
            (&raw const current).cast(),
            size_of::<u64>(),
            ms,
        ) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = ms;
        std::thread::sleep(std::time::Duration::from_millis(1));
        fence.value.load(Ordering::Acquire) != current
    }
}

/// Moves the fence to `value` and sets the events that waited for it.
pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    #[cfg(all(windows, feature = "diagnostics"))]
    crate::timeline::told("a fence set", this as usize, value);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    fence.value.store(value, Ordering::Release);
    #[cfg(all(windows, feature = "diagnostics"))]
    crate::fence_path::told(value_address(this), value);
    tell_reached(&mut waiters, value, Waiter::reached);
    drop(waiters);
    #[cfg(windows)]
    // SAFETY: wake any guest thread polling/blocking via WaitOnAddress on the fence's GPU VA.
    unsafe {
        windows_sys::Win32::System::Threading::WakeByAddressAll((&raw const fence.value).cast());
    }
}
/// Whether `bytes` at `at` reach into a live fence's value: a list's
/// bottom-of-pipe write there tells the title what the fence holds, as a
/// signal does (the relay's `VICTORY_RELAY_EACH` lands up to the first such).
pub(crate) fn holds_value(at: usize, bytes: usize) -> bool {
    value_at(at, bytes).is_some()
}

/// The address of the live fence value that `bytes` at `at` reach into.
pub(crate) fn value_at(at: usize, bytes: usize) -> Option<usize> {
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.range(..at + bytes)
        .next_back()
        .map(|(&start, _)| start)
        .filter(|&start| at < start + size_of::<u64>())
}

/// Where the fence's value lives: what slot 0x60 hands the title.
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn value_address(this: This) -> usize {
    value_place(this)
}

/// [`value_address`] in every build: what a signal of the fence sets, as a
/// bottom-of-pipe write into it does (build plan C2 keeps both in order by
/// it, `crate::host`'s short path).
pub(crate) fn value_place(this: This) -> usize {
    (&raw const fence(this).value) as usize
}

/// A list's bottom-of-pipe write of `bytes` at `at` has landed
/// (`crate::queue::Written::write`). If it went into a fence's value (the
/// console hands out its address), the events waiting for what the fence
/// holds now are set, as a signal sets them.
pub(crate) fn written(at: usize, bytes: usize) {
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((&start, &fence)) = live.range(..at + bytes).next_back() else {
        return;
    };
    if start + size_of::<u64>() <= at {
        return;
    }
    // SAFETY: a live fence: one being dropped is taken off the list first,
    // under the lock held here.
    let fence = unsafe { &*(fence as *const Fence) };
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    let value = fence.value.load(Ordering::Acquire);
    #[cfg(all(windows, feature = "diagnostics"))]
    crate::fence_path::told(start, value);
    tell_reached(&mut waiters, value, Waiter::reached);
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    let _called = crate::timeline::span("a fence set");
    set(this, value);
    // A queue may have waited for it: what it held runs now.
    #[cfg(windows)]
    crate::queue::release_held(false);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed_called as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

/// A copy of what the card wrote into a readback object or texture, by where it is recorded (build plan part A4).
/// Read by the relay's short path (part C2, stage S), which tells a flight straight from its host fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum ReadbackCopy {
    /// Recorded in the writer's own submission, behind its lists (`crate::texback`'s copies of textures shaders
    /// write): finished when that submission's host fence is.
    Behind,
    /// Made at the title's read lock, a submission of its own on the layer's copy queue (`crate::copyback`): the read
    /// lock waits on that queue's fence, and the writer's flight is finished without it.
    AtReadLock,
}

#[cfg_attr(not(test), allow(dead_code))]
impl ReadbackCopy {
    /// Whether the copy is finished once the writer's submission's host fence is reached: what lets a flight be told
    /// straight from its host fence (part C2) without waiting for a copy made at a read lock.
    pub(crate) fn finished_at_writers_fence(self) -> bool {
        self == ReadbackCopy::Behind
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::slot;

    /// Build plan part A4: a copy recorded in the writer's submission is finished at its host fence; a copy-back at a
    /// read lock is not (it waits on the copy queue's own fence).
    #[test]
    fn only_a_copy_behind_the_writer_is_finished_at_its_fence() {
        assert!(ReadbackCopy::Behind.finished_at_writers_fence());
        assert!(!ReadbackCopy::AtReadLock.finished_at_writers_fence());
    }

    /// Only writes that reach into a live fence's value tell the title;
    /// a released fence's address is no fence's any more.
    #[test]
    fn writes_into_a_fence_value_are_known() {
        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 0, 0, &FENCE_IIDS[0], &mut f), S_OK);
        let at = slot::<extern "system" fn(This) -> u64>(f, 0x60)(f) as usize;
        assert!(holds_value(at, 8));
        assert!(holds_value(at, 4));
        assert!(holds_value(at + 4, 4), "the value's high half");
        assert!(holds_value(at - 4, 8), "a write reaching into it");
        assert!(!holds_value(at + 8, 4), "just past it");
        assert!(!holds_value(at - 4, 4), "just before it");
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
        assert!(!holds_value(at, 8), "released");
    }

    #[cfg(windows)]
    #[test]
    fn signals_set_waiting_events() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 1, 0, &FENCE_IIDS[0], &mut f), S_OK);
        assert_eq!(slot::<extern "system" fn(This) -> u64>(f, 0x40)(f), 1);
        // SAFETY: plain auto-reset event.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());
        let wait = slot::<extern "system" fn(This, u64, *mut c_void) -> HRESULT>(f, 0x48);
        let signal = slot::<extern "system" fn(This, u64) -> HRESULT>(f, 0x50);
        assert_eq!(wait(f, 5, event), S_OK);
        // SAFETY: a valid event.
        assert_ne!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        assert_eq!(signal(f, 5), S_OK);
        // SAFETY: as above.
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        assert_eq!(wait(f, 5, event), S_OK, "already reached");
        // SAFETY: as above.
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        // The title reads the value at the fence's address.
        let at = slot::<extern "system" fn(This) -> u64>(f, 0x60)(f);
        // SAFETY: the fence's value.
        assert_eq!(unsafe { *(at as *const u64) }, 5);
        // SAFETY: ours.
        unsafe { CloseHandle(event) };
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
    }

    /// A null event blocks until the value is reached, however long that
    /// takes, by a signal from another thread or by a write at the fence's
    /// address; it neither fails nor gives up.
    #[test]
    fn a_null_event_blocks_until_the_value_is_reached() {
        type Wait = extern "system" fn(This, u64, *mut c_void) -> HRESULT;
        blocks_until_reached(|f, value| assert_eq!(slot::<Wait>(f, 0x48)(f, value, std::ptr::null_mut()), S_OK));
    }

    /// The same, the thread waiting in the fence's list of waiters on a word
    /// of its own (`VICTORY_FENCE_WAITERS=1`).
    #[test]
    fn a_blocking_wait_on_its_own_word_lasts_until_the_value_is_reached() {
        blocks_until_reached(|f, value| assert_eq!(block_until_as(fence(f), value, true, SLICE_MS), 0));
    }

    /// A blocking wait made by `wait(fence, value)`, as
    /// [`a_null_event_blocks_until_the_value_is_reached`] says.
    fn blocks_until_reached(wait: impl Fn(This, u64)) {
        type Signal = extern "system" fn(This, u64) -> HRESULT;
        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 0, 0, &FENCE_IIDS[0], &mut f), S_OK);
        let address = f as usize;
        let late = std::time::Duration::from_millis(400);

        let signaller = std::thread::spawn(move || {
            std::thread::sleep(late);
            let f = address as This;
            slot::<Signal>(f, 0x50)(f, 3)
        });
        let start = std::time::Instant::now();
        wait(f, 3);
        assert!(start.elapsed() >= late, "returned before the signal");
        assert_eq!(completed(f), 3);
        assert_eq!(signaller.join().unwrap(), S_OK);

        // A list's bottom-of-pipe write at the fence's GPU address.
        let at = slot::<extern "system" fn(This) -> u64>(f, 0x60)(f) as usize;
        let writer = std::thread::spawn(move || {
            std::thread::sleep(late);
            crate::queue::Written::Value(7).write(at as *mut u8, 8);
        });
        let start = std::time::Instant::now();
        wait(f, 7);
        assert!(start.elapsed() >= late, "returned before the write");
        assert_eq!(completed(f), 7);
        writer.join().unwrap();
        assert!(fence(f).waiters.lock().unwrap().is_empty(), "nobody is left in the list");
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
    }

    /// What a signal and a bottom-of-pipe write did with the title's events
    /// before [`tell_reached`] (the code as it was, to compare with).
    fn told_before(waiters: &mut Vec<(u64, usize)>, value: u64, set: &mut Vec<usize>) {
        waiters.retain(|&(wanted, event)| {
            let reached = wanted <= value;
            if reached {
                set.push(event);
            }
            !reached
        });
    }

    /// Over seeded runs of waiters joining and writes (mostly forward, now
    /// and then back): [`tell_reached`] tells the same waiters, in the same
    /// order, as the code before it, and leaves the same list; it tells every
    /// waiter whose value the write reaches, and no other.
    #[test]
    fn reached_waiters_are_told_in_order_as_before() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut writes = 0;
        for _ in 0..500 {
            let (mut before, mut now): (Vec<(u64, usize)>, Vec<(u64, usize)>) = (Vec::new(), Vec::new());
            let mut value = 0u64;
            for id in 0..64 {
                if next(3) == 0 {
                    value = if next(8) == 0 { value.saturating_sub(next(4)) } else { value + next(4) };
                    let waiting = now.clone();
                    let (mut set, mut told) = (Vec::new(), Vec::new());
                    told_before(&mut before, value, &mut set);
                    tell_reached(&mut now, value, |&id| told.push(id));
                    assert_eq!(told, set, "the same waiters told, in the same order, at {value}");
                    assert_eq!(now, before, "the same left, in the same order");
                    let reached: Vec<usize> = waiting.iter().filter(|w| w.0 <= value).map(|w| w.1).collect();
                    assert_eq!(told, reached, "every waiter reached, and no other, in the order they came");
                    assert!(now.iter().all(|w| w.0 > value), "nobody reached is left");
                    writes += 1;
                } else {
                    // (Some for a value reached already: a write tells them.)
                    let wanted = (value + next(6)).saturating_sub(1);
                    before.push((wanted, id));
                    now.push((wanted, id));
                }
            }
        }
        assert!(writes > 5000, "{writes} writes");
    }

    /// With `VICTORY_FENCE_WAITERS`: threads in blocking waits for 3, 5 and 7
    /// wait in the fence's list. A write wakes those whose value it reaches,
    /// by a signal or by a bottom-of-pipe write at the fence's address, long
    /// before their sleep would end; the others stay asleep and listed.
    #[test]
    fn own_waiters_wake_when_their_value_is_reached_and_not_before() {
        type Signal = extern "system" fn(This, u64) -> HRESULT;
        // Far longer than the test: a thread that returns was woken by a write.
        const ASLEEP_MS: u32 = 120_000;
        let soon = std::time::Duration::from_secs(5);
        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 0, 0, &FENCE_IIDS[0], &mut f), S_OK);
        let address = f as usize;
        let signal = |value| assert_eq!(slot::<Signal>(address as This, 0x50)(address as This, value), S_OK);
        let threads: Vec<_> = [3u64, 5, 7]
            .into_iter()
            .map(|wanted| {
                let (send, back) = std::sync::mpsc::channel();
                let thread = std::thread::spawn(move || {
                    let told_early = block_until_as(fence(address as This), wanted, true, ASLEEP_MS);
                    send.send(completed(address as This)).unwrap();
                    told_early
                });
                (wanted, back, thread)
            })
            .collect();
        // The values the threads listed wait for, in order.
        let listed = || {
            let mut values: Vec<u64> = fence(address as This)
                .waiters
                .lock()
                .unwrap()
                .iter()
                .filter(|w| matches!(w.1, Waiter::Thread(_)))
                .map(|w| w.0)
                .collect();
            values.sort_unstable();
            values
        };
        let until_listed = |values: &[u64]| {
            let start = std::time::Instant::now();
            while listed() != values {
                assert!(start.elapsed() < soon, "listed {:?}, not {values:?}", listed());
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let not_back = |which: &[usize]| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for &i in which {
                assert!(threads[i].1.try_recv().is_err(), "the wait for {} returned early", threads[i].0);
            }
        };
        let back = |i: usize| {
            let at = threads[i].1.recv_timeout(soon).expect("woken by the write that reached its value");
            assert!(at >= threads[i].0, "returned at {at}, before {}", threads[i].0);
        };
        until_listed(&[3, 5, 7]);
        // (A waiter a write tells leaves the list in that write: what is
        // listed when it returns is whom it did not tell.)
        signal(2);
        assert_eq!(listed(), [3, 5, 7], "a write below their values told none of them");
        not_back(&[0, 1, 2]);
        signal(3);
        assert_eq!(listed(), [5, 7], "the write of 3 told the wait for 3 alone");
        back(0);
        not_back(&[1, 2]);
        // A list's bottom-of-pipe write at the fence's address.
        let at = slot::<extern "system" fn(This) -> u64>(f, 0x60)(f) as usize;
        crate::queue::Written::Value(6).write(at as *mut u8, 8);
        assert_eq!(listed(), [7], "the write of 6 told the wait for 5 alone");
        back(1);
        not_back(&[2]);
        signal(7);
        assert_eq!(listed(), [0u64; 0], "the write of 7 told the last");
        back(2);
        for (wanted, _, thread) in threads {
            assert_eq!(thread.join().unwrap(), 0, "the wait for {wanted} was told before its value");
        }
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
    }

    #[test]
    fn fence1_interface_is_created_and_queried() {
        const FENCE1_IID: Iid = guid(
            0x433685fe,
            0xe22b,
            0x4ca0,
            [0xa8, 0xdb, 0xb5, 0xb4, 0xf4, 0xdd, 0x0e, 0x4a],
        );
        type Query = extern "system" fn(This, *const Iid, *mut This) -> HRESULT;
        type Flags = extern "system" fn(This) -> u32;
        type Release = extern "system" fn(This) -> u32;

        // Direct creation as ID3D12Fence1, and GetCreationFlags at slot 0x58.
        let mut f1 = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 3, 0x5, &FENCE1_IID, &mut f1), S_OK);
        assert!(!f1.is_null());
        assert_eq!(slot::<Flags>(f1, 0x58)(f1), 0x5);
        assert_eq!(slot::<Release>(f1, 0x10)(f1), 0);

        // QueryInterface from ID3D12Fence to ID3D12Fence1 returns the same object.
        let mut f = std::ptr::null();
        assert_eq!(
            create(std::ptr::null(), 0, 0x2, &FENCE_IIDS[0], &mut f),
            S_OK
        );
        let mut queried = std::ptr::null();
        assert_eq!(slot::<Query>(f, 0x00)(f, &FENCE1_IID, &mut queried), S_OK);
        assert_eq!(queried, f);
        assert_eq!(slot::<Flags>(queried, 0x58)(queried), 0x2);
        assert_eq!(slot::<Release>(queried, 0x10)(queried), 1);
        assert_eq!(slot::<Release>(f, 0x10)(f), 0);
    }

    /// The title's events and threads waiting on their own words
    /// (`VICTORY_FENCE_WAITERS`) on one fence: a signal sets the events and
    /// wakes the threads it reaches, and leaves the rest.
    #[cfg(windows)]
    #[test]
    fn events_and_own_waiters_are_told_together() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 0, 0, &FENCE_IIDS[0], &mut f), S_OK);
        let address = f as usize;
        let wait = slot::<extern "system" fn(This, u64, *mut c_void) -> HRESULT>(f, 0x48);
        let signal = slot::<extern "system" fn(This, u64) -> HRESULT>(f, 0x50);
        // SAFETY: plain auto-reset events.
        let events = [(); 3].map(|()| unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) });
        assert!(events.iter().all(|e| !e.is_null()));
        // SAFETY (below): valid events.
        let set = |e| unsafe { WaitForSingleObject(e, 0) } == WAIT_OBJECT_0;
        assert_eq!(wait(f, 4, events[0]), S_OK);
        let (send, back) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let told_early = block_until_as(fence(address as This), 5, true, 120_000);
            send.send(completed(address as This)).unwrap();
            told_early
        });
        let start = std::time::Instant::now();
        while !fence(f).waiters.lock().unwrap().iter().any(|w| matches!(w.1, Waiter::Thread(_))) {
            assert!(start.elapsed() < std::time::Duration::from_secs(5), "the thread never waited");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(wait(f, 5, events[1]), S_OK);
        assert_eq!(wait(f, 6, events[2]), S_OK);

        assert_eq!(signal(f, 5), S_OK);
        assert_eq!(back.recv_timeout(std::time::Duration::from_secs(5)), Ok(5), "the thread for 5 is woken");
        assert!(set(events[0]), "the event for 4 is set");
        assert!(set(events[1]), "the event for 5 is set");
        assert!(!set(events[2]), "the event for 6 is not");
        let left: Vec<u64> = fence(f).waiters.lock().unwrap().iter().map(|w| w.0).collect();
        assert_eq!(left, [6]);
        assert_eq!(thread.join().unwrap(), 0, "told before its value");
        for e in events {
            // SAFETY: ours.
            unsafe { CloseHandle(e) };
        }
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
    }

    /// A list's bottom-of-pipe write at the fence's GPU address sets the
    /// events waiting for the value it writes, as a signal does.
    #[cfg(windows)]
    #[test]
    fn a_write_at_the_fence_address_sets_waiting_events() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 0, 0, &FENCE_IIDS[0], &mut f), S_OK);
        let wait = slot::<extern "system" fn(This, u64, *mut c_void) -> HRESULT>(f, 0x48);
        let at = slot::<extern "system" fn(This) -> u64>(f, 0x60)(f) as *mut u8;
        // SAFETY: plain auto-reset events.
        let events = [(); 2].map(|()| unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) });
        assert!(events.iter().all(|e| !e.is_null()));
        assert_eq!(wait(f, 5, events[0]), S_OK);
        assert_eq!(wait(f, 9, events[1]), S_OK);
        // SAFETY (below): valid events.
        let set = |e| unsafe { WaitForSingleObject(e, 0) } == WAIT_OBJECT_0;

        crate::queue::Written::Value(5).write(at, 8);
        assert_eq!(completed(f), 5);
        assert!(set(events[0]), "the event for 5 is set");
        assert!(!set(events[1]), "the event for 9 is not");
        // Four bytes, the low half of the value.
        crate::queue::Written::Value(9).write(at, 4);
        assert_eq!(completed(f), 9);
        assert!(set(events[1]), "the event for 9 is set");

        for e in events {
            // SAFETY: ours.
            unsafe { CloseHandle(e) };
        }
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
    }
}
