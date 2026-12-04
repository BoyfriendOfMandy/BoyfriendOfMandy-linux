//! A lock for what many threads read at once and few change: readers enter
//! through a gate of their thread's own, so they do not write one another's
//! memory.
//!
//! A reader-writer lock is one word that every reader writes twice, to come
//! and to go. Read from eight list threads on the cores of two chips, that
//! word's line of memory goes from core to core at every read, and taking
//! the lock shared costs more than what is read under it: in a processor
//! profile of the running process `descriptor::views_read`, which does
//! nothing else, took 34.6 ms a frame at one place and 51.0 at another,
//! summed over the threads.
//!
//! Here there are [`GATES`] such words, each on lines of its own. A reader
//! takes the one its thread was given, shared; whoever changes the value
//! takes them all, alone, in their order. So a reader shares its word with
//! no thread or few, and changing the value costs [`GATES`] takes, which is
//! right where reads are many thousand a frame and changes a few.
//!
//! [`Shared`] is the lock as its users see it: a plain reader-writer lock,
//! as before, or one with gates. What is read and written under either is
//! the same.

use std::cell::UnsafeCell;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};
use std::time::Instant;

/// How many gates a [`Gated`] has: more than the threads that read at once
/// (eight list threads, the threads that sync heaps, the title's).
pub(crate) const GATES: usize = 32;

/// One reader-writer word on lines of memory of its own (two lines: the
/// processor fetches the neighbouring line along).
#[repr(align(128))]
struct Gate(RwLock<()>);

/// A value behind [`GATES`] gates.
pub(crate) struct Gated<T> {
    gates: [Gate; GATES],
    value: UnsafeCell<T>,
}

// SAFETY: as `RwLock<T>`. The value is reached only through `read`, which
// gives `&T` to threads that each hold a gate shared, and `write`, which
// gives `&mut T` to the one thread that holds every gate alone.
unsafe impl<T: Send> Send for Gated<T> {}
// SAFETY: as above.
unsafe impl<T: Send + Sync> Sync for Gated<T> {}

/// The gate of this thread: threads are given the gates in turn.
fn mine() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static MINE: usize = NEXT.fetch_add(1, Relaxed) % GATES);
    // (A thread that is ending has lost its number: any gate serves.)
    MINE.try_with(|gate| *gate).unwrap_or(0)
}

impl<T> Gated<T> {
    pub(crate) fn new(value: T) -> Self {
        Gated {
            gates: std::array::from_fn(|_| Gate(RwLock::new(()))),
            value: UnsafeCell::new(value),
        }
    }

    /// The value, shared: through this thread's gate. `waited` is told when
    /// a wait for it began, if there was one.
    pub(crate) fn read(&self, waited: impl FnOnce(Instant)) -> GatedRead<'_, T> {
        let gate = &self.gates[mine()].0;
        let held = match gate.try_read() {
            Ok(held) => held,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                let started = Instant::now();
                let held = gate.read().unwrap_or_else(|e| e.into_inner());
                waited(started);
                held
            }
        };
        GatedRead {
            // SAFETY: a gate is held shared, so no thread holds them all
            // alone: nothing has `&mut T` until `held` is let go, which the
            // guard's lifetime ties this reference to.
            value: unsafe { &*self.value.get() },
            _held: held,
        }
    }

    /// The value, alone: through every gate, taken in their order (two
    /// threads that both want it do not hold part of the gates each).
    /// `waited` is told when the first wait for a gate began, if any did.
    pub(crate) fn write(&self, waited: impl FnOnce(Instant)) -> GatedWrite<'_, T> {
        let mut started = None;
        let held = std::array::from_fn(|at| {
            let gate = &self.gates[at].0;
            match gate.try_write() {
                Ok(held) => held,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    started.get_or_insert_with(Instant::now);
                    gate.write().unwrap_or_else(|e| e.into_inner())
                }
            }
        });
        if let Some(started) = started {
            waited(started);
        }
        GatedWrite {
            // SAFETY: every gate is held alone, so no reader has `&T` and no
            // other writer `&mut T` until `held` is let go, which the
            // guard's lifetime ties this reference to.
            value: unsafe { &mut *self.value.get() },
            _held: held,
        }
    }
}

/// A [`Gated`] value held shared.
pub(crate) struct GatedRead<'a, T> {
    value: &'a T,
    _held: RwLockReadGuard<'a, ()>,
}

/// A [`Gated`] value held alone.
pub(crate) struct GatedWrite<'a, T> {
    value: &'a mut T,
    _held: [RwLockWriteGuard<'a, ()>; GATES],
}

/// A value many threads read and few change, behind a reader-writer lock
/// or behind gates ([`Gated`]).
pub(crate) enum Shared<T> {
    Plain(RwLock<T>),
    Gated(Box<Gated<T>>),
}

impl<T> Shared<T> {
    pub(crate) fn new(value: T, gated: bool) -> Self {
        if gated {
            Shared::Gated(Box::new(Gated::new(value)))
        } else {
            Shared::Plain(RwLock::new(value))
        }
    }

    /// The value, shared; `waited` is told when a wait for it began, if
    /// there was one (a lock taken at once costs no look at the clock).
    pub(crate) fn read(&self, waited: impl FnOnce(Instant)) -> SharedRead<'_, T> {
        match self {
            Shared::Plain(lock) => SharedRead::Plain(match lock.try_read() {
                Ok(held) => held,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    let started = Instant::now();
                    let held = lock.read().unwrap_or_else(|e| e.into_inner());
                    waited(started);
                    held
                }
            }),
            Shared::Gated(gated) => SharedRead::Gated(gated.read(waited)),
        }
    }

    /// The value, alone; `waited` as for [`Shared::read`].
    pub(crate) fn write(&self, waited: impl FnOnce(Instant)) -> SharedWrite<'_, T> {
        match self {
            Shared::Plain(lock) => SharedWrite::Plain(match lock.try_write() {
                Ok(held) => held,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    let started = Instant::now();
                    let held = lock.write().unwrap_or_else(|e| e.into_inner());
                    waited(started);
                    held
                }
            }),
            Shared::Gated(gated) => SharedWrite::Gated(gated.write(waited)),
        }
    }
}

/// A [`Shared`] value held shared.
pub(crate) enum SharedRead<'a, T> {
    Plain(RwLockReadGuard<'a, T>),
    Gated(GatedRead<'a, T>),
}

impl<T> std::ops::Deref for SharedRead<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            SharedRead::Plain(held) => held,
            SharedRead::Gated(held) => held.value,
        }
    }
}

/// A [`Shared`] value held alone. (With gates it is their [`GATES`] guards,
/// on the stack: in a box, every change of the value would ask the heap.)
#[allow(clippy::large_enum_variant)]
pub(crate) enum SharedWrite<'a, T> {
    Plain(RwLockWriteGuard<'a, T>),
    Gated(GatedWrite<'a, T>),
}

impl<T> std::ops::Deref for SharedWrite<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            SharedWrite::Plain(held) => held,
            SharedWrite::Gated(held) => held.value,
        }
    }
}

impl<T> std::ops::DerefMut for SharedWrite<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        match self {
            SharedWrite::Plain(held) => held,
            SharedWrite::Gated(held) => held.value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GATES, Gate, Shared};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    /// Each gate has its two lines of memory to itself.
    #[test]
    fn gates_do_not_share_lines() {
        assert_eq!(std::mem::align_of::<Gate>(), 128);
        assert_eq!(std::mem::size_of::<[Gate; GATES]>(), 128 * GATES);
    }

    /// With gates as with the plain lock: nobody reads while the value is
    /// being changed, and no change is lost. Writers change the value's
    /// parts one after the other (with other threads let in between, if the
    /// lock lets them), readers on more threads than there are gates find
    /// the parts alike every time, and every change is there in the end.
    #[test]
    fn readers_never_see_a_change_under_way() {
        const WRITERS: u64 = 3;
        const CHANGES: u64 = 1_000;
        for gated in [false, true] {
            let value = Shared::new([0u64; 6], gated);
            let done = AtomicBool::new(false);
            let (reads, waits) = (AtomicU64::new(0), AtomicU64::new(0));
            std::thread::scope(|scope| {
                for _ in 0..GATES + 4 {
                    scope.spawn(|| {
                        let mut seen = 0;
                        while !done.load(Relaxed) {
                            let held = value.read(|_| {
                                waits.fetch_add(1, Relaxed);
                            });
                            let first = held[0];
                            assert!(held.iter().all(|part| *part == first), "gated {gated}: {:?}", *held);
                            assert!(first >= seen, "gated {gated}: the value went back");
                            seen = first;
                            drop(held);
                            reads.fetch_add(1, Relaxed);
                            std::thread::yield_now();
                        }
                    });
                }
                let writers: Vec<_> = (0..WRITERS)
                    .map(|_| {
                        scope.spawn(|| {
                            for _ in 0..CHANGES {
                                let mut held = value.write(|_| {
                                    waits.fetch_add(1, Relaxed);
                                });
                                let next = held[0] + 1;
                                for (at, part) in held.iter_mut().enumerate() {
                                    *part = next;
                                    if at == 2 {
                                        std::thread::yield_now();
                                    }
                                }
                                drop(held);
                                std::thread::yield_now();
                            }
                        })
                    })
                    .collect();
                for writer in writers {
                    writer.join().expect("no writer failed");
                }
                // The readers go on until they have read often enough, however the
                // scheduler shared the processor out while the writers ran.
                while reads.load(Relaxed) <= 1_000 {
                    std::thread::yield_now();
                }
                done.store(true, Relaxed);
            });
            assert_eq!(*value.read(|_| {}), [WRITERS * CHANGES; 6], "gated {gated}: every change is there");
            assert!(reads.into_inner() > 1_000, "gated {gated}");
            // Whether a reader or writer ever found the lock taken is up to the
            // scheduler (a Windows runner once ran them without overlap); the next
            // test makes a writer wait on purpose.
            let _ = waits.into_inner();
        }
    }

    /// A writer held back by a reader is told it waited, with the plain lock
    /// and with gates: the reader holds the value until long after the writer
    /// asked for it.
    #[test]
    fn a_writer_held_back_by_a_reader_is_told_it_waited() {
        use std::sync::mpsc::channel;
        for gated in [false, true] {
            let value = Shared::new(0u64, gated);
            let waited = AtomicBool::new(false);
            let (held_tx, held_rx) = channel();
            std::thread::scope(|scope| {
                let value = &value;
                scope.spawn(move || {
                    let held = value.read(|_| {});
                    held_tx.send(()).expect("the writer listens");
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    drop(held);
                });
                held_rx.recv().expect("the reader holds it");
                *value.write(|_| waited.store(true, Relaxed)) += 1;
            });
            assert!(waited.into_inner(), "gated {gated}: the writer was told it waited");
            assert_eq!(*value.read(|_| panic!("nobody holds it")), 1, "gated {gated}");
        }
    }

    /// The same changes and reads on one thread give the same either way.
    #[test]
    fn gated_holds_what_the_plain_lock_holds() {
        let (plain, gated) = (Shared::new(Vec::new(), false), Shared::new(Vec::new(), true));
        for n in 0..500u32 {
            for value in [&plain, &gated] {
                let mut held = value.write(|_| panic!("nobody else holds it"));
                held.push(n * n);
                if n % 7 == 3 {
                    held.swap_remove(n as usize / 2);
                }
            }
            assert_eq!(*plain.read(|_| {}), *gated.read(|_| {}));
        }
        assert!(plain.read(|_| {}).len() > 400);
    }
}
