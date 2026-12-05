//! One pool of helper threads for every spread of work, each helper with a slot of its own
//! (`VICTORY_ONE_POOL=1`; off by default: the five pools as before).
//!
//! Without it, work is spread over five pools: `crate::shadow::wide`'s, and `crate::land`'s four (landing,
//! the bytes under flights' writes, views, records), with 16 helpers among those four. Each spread there
//! takes one lock of its pool's queue, wakes helpers through a condition variable they all sleep on, and
//! sleeps on another until they are done; `wide` also boxes each job again with clones of two shared counts,
//! and `land`'s pools take their lock again for every number handed out and let one caller in at a time
//! (independent audit, section 5 item 10: `crates/victory-gpu/src/shadow.rs:2174-2231`,
//! `crates/victory-gpu/src/land.rs:51-57`, `345-367`).
//!
//! Here one set of helpers serves them all ([`each`]). Each helper has a slot on a cache line of its own. A
//! caller takes idle helpers by their slots (one compare-and-swap each, at most as many as its pool had),
//! puts the work in, and wakes exactly those; the numbers are handed out by one counter; the caller does its
//! own share, takes back the helpers that have not begun (they would find nothing left), waits awake a
//! bounded while for the rest ([`caller_spin_us`]) and only then sleeps. The pool takes no lock, allocates
//! nothing and has no condition variable. A caller that finds no helper idle does the work alone, so no
//! spread waits for another: the views and the records, which had pools apart because each kept the other
//! waiting, now share helpers and never wait for each other.
//!
//! Size: at most the overhead a spread adds to its work. Helpers are woken about 95 times a frame (M, the
//! note at `crate::shadow`'s `spin`), and a spread costs about 18 us beyond its work on an idle machine (M,
//! `shadow::wide_tests::pass_overhead`): at most about 1.7 ms a frame, most of it on the submitting thread
//! (D). In that benchmark on 4 shared cores under Wine (a debug build), the two were within the machine's
//! noise: medians of 44 to 67 us a pass beyond the work either way (M). What it takes away in play is A
//! until the harness's rows are run.
//!
//! What stays the same: every number is handed to `f` exactly once, and the call returns when every call
//! of `f` has; a panic in `f` reaches the caller. `VICTORY_PASSES_HOT` keeps only the old pool's helpers
//! awake; these spin `VICTORY_WIDE_SPIN` microseconds for work, as those do, before they sleep.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::Thread;

/// Whether spreads of work go to the one pool (`VICTORY_ONE_POOL=1`; with `VICTORY_AB` naming it in a
/// diagnostics build, on and off while the title runs: each spread is whole on one side).
pub(crate) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = ON_HERE.get() {
        return on;
    }
    crate::asked_for!("VICTORY_ONE_POOL")
}

#[cfg(test)]
thread_local! {
    /// For tests: the switch as this thread sees it (`None`: as the environment says). A spread is whole on the
    /// side its calling thread picks, so tests side by side may each take their own.
    static ON_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// For tests: [`on`] on this thread.
#[cfg(test)]
pub(crate) fn set_on_here(on: Option<bool>) {
    ON_HERE.set(on);
}

/// Calls `f` with every number below `count`, on this thread and on at most `most` helpers of the one
/// pool, and returns when every call has. A panic in `f` is passed on here.
pub(crate) fn each(most: usize, count: usize, f: &(dyn Fn(usize) + Sync)) {
    pool().each(most, count, f);
}

/// The one pool: as many helpers as the largest of the pools it stands for had.
fn pool() -> &'static Spread {
    static POOL: OnceLock<&'static Spread> = OnceLock::new();
    POOL.get_or_init(|| {
        let helpers = crate::shadow::wide_threads().max(crate::land::most_helpers()).clamp(1, Spread::MOST);
        tracing::info!(helpers, spin_us = caller_spin_us(), "spreads of work go to one pool of helpers (VICTORY_ONE_POOL=1)");
        Spread::new("victory-spread", helpers, caller_spin_us(), helper_spin_us())
    })
}

/// Microseconds the caller waits awake for the helpers' last calls before it sleeps: `VICTORY_WAIT_SPIN`
/// when it is set (0: not at all), else 50. A sleeping caller is not running again for 50 us and more after
/// it is woken (M, the timeline of 2026-11-27 at `crate::shadow::wait_spin`), and its helper's last call is
/// microseconds away more often than not.
fn caller_spin_us() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("VICTORY_WAIT_SPIN").ok().map_or(50, |v| v.trim().parse().unwrap_or(0u64).min(2000))
    })
}

/// Microseconds a helper waits awake for work before it sleeps: `VICTORY_WIDE_SPIN`, as the old pool's
/// helpers (0, the default: not at all).
fn helper_spin_us() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| std::env::var("VICTORY_WIDE_SPIN").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// What a slot says, when it does not hold the address of a [`Task`] to begin (tasks are aligned to more
/// than these).
const STARTING: usize = 1;
/// The helper waits for work.
const IDLE: usize = 2;
/// The helper is at a task.
const RUNNING: usize = 3;

/// A helper's slot: [`STARTING`], [`IDLE`], [`RUNNING`], or the address of the task a caller gave it and it
/// has not begun.
#[repr(align(64))]
struct Slot {
    state: AtomicUsize,
    /// The helper, to wake; set before the slot is first [`IDLE`].
    thread: OnceLock<Thread>,
}

/// One call of [`Spread::each`]: on the caller's stack until every helper given it is done with it.
#[repr(align(8))]
struct Task {
    /// The caller's work, its lifetime left out: [`Spread::each`] does not return while a helper may call
    /// it.
    f: *const (dyn Fn(usize) + Sync),
    /// The next number to hand out.
    next: AtomicUsize,
    count: usize,
    /// Helpers given the task and not done with it, and those the caller may still give it.
    helping: AtomicUsize,
    panicked: AtomicBool,
    /// The caller, woken by the last helper.
    caller: Thread,
}

// SAFETY: `f` may be called from any thread (`Sync`); the rest is atomics and a thread handle. The task is
// shared only while `Spread::each` keeps it alive.
unsafe impl Sync for Task {}

impl Task {
    /// Calls the work with numbers until none is left; a panic stops the handing out.
    fn run(&self) -> std::thread::Result<()> {
        // SAFETY: the caller of `Spread::each` keeps `f` alive until no helper is at the task.
        let f = unsafe { &*self.f };
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            loop {
                let i = self.next.fetch_add(1, Ordering::Relaxed);
                if i >= self.count {
                    break;
                }
                f(i);
            }
        }));
        if ran.is_err() {
            self.next.store(self.count, Ordering::Relaxed);
        }
        ran
    }
}

/// Helpers, each with its slot.
pub(crate) struct Spread {
    slots: Box<[Slot]>,
    /// Microseconds a caller waits awake for its helpers before it sleeps.
    caller_spin_us: u64,
}

impl Spread {
    /// Helpers at most: a caller notes those it took in one word.
    const MOST: usize = 64;

    /// Starts `helpers` threads named `name-<n>`; they spin up to `helper_spin_us` microseconds for work
    /// before they sleep.
    pub(crate) fn new(name: &'static str, helpers: usize, caller_spin_us: u64, helper_spin_us: u64) -> &'static Spread {
        let helpers = helpers.min(Spread::MOST);
        let spread: &'static Spread = Box::leak(Box::new(Spread {
            slots: (0..helpers).map(|_| Slot { state: AtomicUsize::new(STARTING), thread: OnceLock::new() }).collect(),
            caller_spin_us,
        }));
        let started: Vec<&Slot> = spread
            .slots
            .iter()
            .enumerate()
            // (A helper that is not there is only missed: its slot is never idle.)
            .filter(|&(i, slot)| std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || help(slot, helper_spin_us)).is_ok())
            .map(|(_, slot)| slot)
            .collect();
        // Ready before the first spread, which would otherwise find none of them idle (a second at most).
        let began = std::time::Instant::now();
        while started.iter().any(|slot| slot.state.load(Ordering::Acquire) == STARTING) && began.elapsed().as_secs() < 1 {
            std::thread::yield_now();
        }
        spread
    }

    /// Calls `f` with every number below `count`, on this thread and on at most `most` idle helpers, and
    /// returns when every call has. A panic in `f`, here or on a helper, is passed on.
    pub(crate) fn each(&self, most: usize, count: usize, f: &(dyn Fn(usize) + Sync)) {
        let want = most.min(count.saturating_sub(1)).min(self.slots.len());
        if want == 0 {
            (0..count).for_each(f);
            return;
        }
        let task = Task {
            // SAFETY: only the lifetime is left out; this call does not return while a helper may call it.
            f: unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync + 'static)>(f) },
            next: AtomicUsize::new(0),
            count,
            // As many as may be given it: one that is done early cannot bring it to nothing before the
            // others are given it.
            helping: AtomicUsize::new(want),
            panicked: AtomicBool::new(false),
            caller: std::thread::current(),
        };
        let address = &task as *const Task as usize;
        let mut taken = 0u64;
        let mut given = 0;
        for (i, slot) in self.slots.iter().enumerate() {
            if given == want {
                break;
            }
            if slot.state.load(Ordering::Relaxed) == IDLE
                && slot.state.compare_exchange(IDLE, address, Ordering::AcqRel, Ordering::Relaxed).is_ok()
            {
                taken |= 1 << i;
                given += 1;
                slot.thread.get().expect("set before the slot is idle").unpark();
            }
        }
        // Those not given it are not waited for.
        task.helping.fetch_sub(want - given, Ordering::AcqRel);
        let ran = task.run();
        // Every number is handed out: a helper that has not begun would find none. Taken back, it is not
        // waited for (a slot that holds this task's address holds this call's: no other task is at that
        // address while this one is).
        for (i, slot) in self.slots.iter().enumerate() {
            if taken >> i & 1 != 0 && slot.state.compare_exchange(address, IDLE, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
                task.helping.fetch_sub(1, Ordering::AcqRel);
            }
        }
        crate::shadow::spin_for(self.caller_spin_us, || task.helping.load(Ordering::Acquire) == 0);
        while task.helping.load(Ordering::Acquire) != 0 {
            std::thread::park();
        }
        // (No helper holds the task now.)
        if let Err(panic) = ran {
            std::panic::resume_unwind(panic);
        }
        assert!(!task.panicked.load(Ordering::Relaxed), "a spread job panicked on a helper");
    }
}

/// A helper: waits for its slot to be given a task, does what it can of it, and is idle again.
fn help(slot: &'static Slot, spin_us: u64) {
    let _ = slot.thread.set(std::thread::current());
    crate::cores::keep_helper_on_fast_cores("victory-spread");
    let mut priority = crate::cores::Priority::new();
    slot.state.store(IDLE, Ordering::Release);
    loop {
        crate::shadow::spin_for(spin_us, || slot.state.load(Ordering::Relaxed) > RUNNING);
        let address = slot.state.load(Ordering::Acquire);
        if address <= RUNNING {
            std::thread::park();
            continue;
        }
        // (Taken back by its caller meanwhile: nothing to do.)
        if slot.state.compare_exchange(address, RUNNING, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            continue;
        }
        priority.keep();
        // SAFETY: given this task and begun it: its caller waits for this helper before it lets it go.
        let task = unsafe { &*(address as *const Task) };
        let caller = task.caller.clone();
        let working = crate::timeline::span("a spread job");
        if task.run().is_err() {
            task.panicked.store(true, Ordering::Relaxed);
        }
        working.end();
        slot.state.store(IDLE, Ordering::Release);
        // The task is not touched after this: its caller may return at once.
        if task.helping.fetch_sub(1, Ordering::AcqRel) == 1 {
            caller.unpark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Spread;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    /// Waits awake `us` microseconds.
    fn busy(us: u64) {
        let began = std::time::Instant::now();
        while (began.elapsed().as_micros() as u64) < us {
            std::hint::spin_loop();
        }
    }

    struct Random(u64);

    impl Random {
        fn next(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    /// Many callers at once on few helpers, with counts and helper limits of every size, and work of
    /// varied length: every number is called exactly once in every call, and the work done is the same as
    /// on one thread, byte for byte.
    #[test]
    fn every_number_once_from_many_callers() {
        for (helpers, caller_spin) in [(1usize, 0u64), (3, 50), (8, 0), (8, 50)] {
            let spread = Spread::new("spread-test", helpers, caller_spin, 0);
            std::thread::scope(|s| {
                for caller in 0..16u64 {
                    s.spawn(move || {
                        let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ caller);
                        for _ in 0..200 {
                            let count = random.next(300);
                            let most = random.next(12);
                            let calls: Vec<AtomicU32> = (0..count).map(|_| AtomicU32::new(0)).collect();
                            let out: Vec<AtomicUsize> = (0..count).map(|_| AtomicUsize::new(0)).collect();
                            let slow = random.next(4) == 0;
                            spread.each(most, count, &|i| {
                                calls[i].fetch_add(1, Ordering::Relaxed);
                                if slow && i % 16 == 0 {
                                    busy(5);
                                }
                                out[i].store(i.wrapping_mul(0x9e37_79b9).rotate_left(7) ^ caller as usize, Ordering::Relaxed);
                            });
                            let ones = calls.iter().filter(|c| c.load(Ordering::Relaxed) == 1).count();
                            assert_eq!(ones, count, "{helpers} helpers, {count} numbers, {most} at most: each once");
                            let alone: Vec<usize> = (0..count).map(|i| i.wrapping_mul(0x9e37_79b9).rotate_left(7) ^ caller as usize).collect();
                            let got: Vec<usize> = out.iter().map(|o| o.load(Ordering::Relaxed)).collect();
                            assert_eq!(got, alone);
                        }
                    });
                }
            });
        }
    }

    /// Helpers do take part (the work is spread, not all on the caller), and never more than asked for.
    #[test]
    fn helpers_take_part_and_no_more_than_asked() {
        let spread = Spread::new("spread-test", 6, 50, 0);
        for most in [1usize, 2, 5] {
            let threads = std::sync::Mutex::new(std::collections::HashSet::new());
            let inside = AtomicUsize::new(0);
            let widest = AtomicUsize::new(0);
            spread.each(most, 64, &|_| {
                let now = inside.fetch_add(1, Ordering::AcqRel) + 1;
                widest.fetch_max(now, Ordering::AcqRel);
                threads.lock().unwrap().insert(std::thread::current().id());
                // (Until a helper is in too, five seconds at most: on a loaded machine one may be late.)
                let began = std::time::Instant::now();
                while threads.lock().unwrap().len() < 2 && began.elapsed().as_secs() < 5 {
                    std::thread::yield_now();
                }
                busy(100);
                inside.fetch_sub(1, Ordering::AcqRel);
            });
            let threads = threads.into_inner().unwrap().len();
            assert!(threads >= 2, "{most} at most: the work was spread ({threads} threads)");
            assert!(threads <= most + 1 && widest.into_inner() <= most + 1, "{most} at most, and the caller");
        }
    }

    /// Spreads from inside spread work (a job calling in turn, on a helper or on the caller), from several
    /// callers at once: all of it returns, every number once; no thread waits for itself.
    #[test]
    fn spreads_inside_spreads_finish() {
        let spread = Spread::new("spread-test", 4, 50, 0);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..50 {
                        let calls: Vec<AtomicU32> = (0..8 * 40).map(|_| AtomicU32::new(0)).collect();
                        spread.each(4, 8, &|outer| {
                            spread.each(4, 40, &|inner| {
                                calls[outer * 40 + inner].fetch_add(1, Ordering::Relaxed);
                            });
                        });
                        assert!(calls.iter().all(|c| c.load(Ordering::Relaxed) == 1));
                    }
                });
            }
        });
    }

    /// A job that panics, on the caller or on a helper, is told to the caller, and the pool goes on.
    #[test]
    fn a_panicking_job_reaches_the_caller() {
        let spread = Spread::new("spread-test", 3, 50, 0);
        for bad in 0..8usize {
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                spread.each(3, 8, &|i| {
                    busy(50);
                    assert_ne!(i, bad, "(expected)");
                });
            }));
            assert!(ran.is_err());
            let n = AtomicUsize::new(0);
            spread.each(3, 20, &|i| {
                n.fetch_add(i, Ordering::Relaxed);
            });
            assert_eq!(n.into_inner(), 190);
        }
    }

    /// No helpers, one number, or none asked for: all on the caller, in order.
    #[test]
    fn small_spreads_stay_on_the_caller() {
        let spread = Spread::new("spread-test", 2, 0, 0);
        let me = std::thread::current().id();
        for (most, count) in [(0usize, 10usize), (4, 1), (4, 0)] {
            let order = std::sync::Mutex::new(Vec::new());
            spread.each(most, count, &|i| {
                assert_eq!(std::thread::current().id(), me);
                order.lock().unwrap().push(i);
            });
            assert_eq!(order.into_inner().unwrap(), (0..count).collect::<Vec<_>>());
        }
    }
}
