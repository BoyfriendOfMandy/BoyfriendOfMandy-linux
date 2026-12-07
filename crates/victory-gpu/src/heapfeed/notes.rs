//! The fed heap's notes (build plan of 2026-12-06, part A1, `VICTORY_FEED_NOTES`): a statement of the title's no
//! longer copies its bytes on the title's thread.
//!
//! **A note.** The statement leaves where its bytes lie, how many there are, a sequence number and its kind in a ring
//! of its thread's own ([`Notes::note`]). Only that thread writes the ring and only a drain reads it, one drain at a
//! time, so no lock guards it: the thread publishes each note with one store, and the drain hands the room back with
//! another. When the thread's ring is full, the statement copies in place as before (`super::card::in_place`), and
//! nothing is lost.
//!
//! **A drain** takes every ring's notes ([`Notes::take`]), joins the ranges that overlap or touch, and copies them out
//! of title memory into the fed copy's CPU side (`super::card::drain`). It runs ahead of each submission, before the
//! ranges that go to the card are taken (`crate::host` `card_before`), on a worker thread of ours in between, and
//! before the card's own ranges change at a flip (`super::cards_own`).
//!
//! **The sequence.** One counter numbers every note and the copy's first fill ([`Notes::sequence`]). A note older than
//! the fill is carried by it: its bytes were written before the note was numbered, and the fill read title memory
//! after it was. So the drain drops it ([`carried`]), and a fill after a note leaves the fill's bytes. Between notes
//! the order does not matter: every copy takes title memory as it is at the drain, which holds the latest of the
//! title's writes and of the layer's own (`super::layer_wrote` leaves a note too).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release, SeqCst};
use std::sync::{Arc, Mutex, OnceLock};

/// Notes a thread's ring holds before its statements copy in place again (24 bytes each).
pub(crate) const RING: usize = 2048;

/// One statement, noted: title memory `[start, start + len)`, its number in [`Notes::sequence`], and its kind
/// (`super::Event`'s number).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) start: usize,
    pub(crate) len: usize,
    pub(crate) seq: u64,
    pub(crate) event: u8,
}

/// The sequence number takes the low 56 bits of a slot's third word, the kind the high 8.
const SEQ_BITS: u32 = 56;

/// One thread's notes: `slots[i % len]` for `head <= i < tail`. The thread that owns it moves `tail`, the drain moves
/// `head`.
struct Ring {
    slots: Box<[[AtomicU64; 3]]>,
    head: AtomicU64,
    tail: AtomicU64,
    /// Its thread has ended: once empty, the drain lets it go.
    dead: AtomicBool,
}

impl Ring {
    fn new(capacity: usize) -> Ring {
        Ring {
            slots: (0..capacity).map(|_| [const { AtomicU64::new(0) }; 3]).collect(),
            head: AtomicU64::new(0),
            tail: AtomicU64::new(0),
            dead: AtomicBool::new(false),
        }
    }

    /// Notes in it now (as its own thread sees it).
    fn len(&self) -> usize {
        (self.tail.load(Relaxed) - self.head.load(Acquire)) as usize
    }

    /// `note` added by the ring's own thread: false if the ring is full.
    fn push(&self, note: Note) -> bool {
        let capacity = self.slots.len() as u64;
        let tail = self.tail.load(Relaxed);
        if tail - self.head.load(Acquire) >= capacity {
            return false;
        }
        let slot = &self.slots[(tail % capacity) as usize];
        slot[0].store(note.start as u64, Relaxed);
        slot[1].store(note.len as u64, Relaxed);
        slot[2].store(note.seq | u64::from(note.event) << SEQ_BITS, Relaxed);
        // (Publishes the slot to the drain.)
        self.tail.store(tail + 1, Release);
        true
    }

    /// Every note in it, into `into`, by the one drain: their room goes back to the thread. How many.
    fn take(&self, into: &mut Vec<Note>) -> usize {
        let capacity = self.slots.len() as u64;
        let head = self.head.load(Relaxed);
        let tail = self.tail.load(Acquire);
        for i in head..tail {
            let slot = &self.slots[(i % capacity) as usize];
            let word = slot[2].load(Relaxed);
            into.push(Note {
                start: slot[0].load(Relaxed) as usize,
                len: slot[1].load(Relaxed) as usize,
                seq: word & ((1 << SEQ_BITS) - 1),
                event: (word >> SEQ_BITS) as u8,
            });
        }
        // (Hands the slots back once they are read.)
        self.head.store(tail, Release);
        (tail - head) as usize
    }
}

/// The rings of every thread that left notes, and the sequence.
pub(crate) struct Notes {
    /// Every ring; locked to add one, and by a drain, which is so one at a time.
    rings: Mutex<Vec<Arc<Ring>>>,
    /// The last number given ([`Notes::sequence`]).
    seq: AtomicU64,
    /// Notes in the rings now, for a look with no lock ([`Notes::waiting`]).
    pending: AtomicU64,
    capacity: usize,
    /// Its own number among every [`Notes`] made, given at its first note: a thread's rings are found by it.
    id: OnceLock<u64>,
}

/// The rings this thread writes, one per [`Notes`] (by its number); marked dead when the thread ends.
struct Mine(Vec<(u64, Arc<Ring>)>);

impl Drop for Mine {
    fn drop(&mut self) {
        for (_, ring) in &self.0 {
            ring.dead.store(true, Release);
        }
    }
}

thread_local! {
    static MINE: RefCell<Mine> = const { RefCell::new(Mine(Vec::new())) };
}

impl Notes {
    /// Notes whose threads' rings hold `capacity` notes each.
    pub(crate) const fn new(capacity: usize) -> Notes {
        Notes {
            rings: Mutex::new(Vec::new()),
            seq: AtomicU64::new(0),
            pending: AtomicU64::new(0),
            capacity,
            id: OnceLock::new(),
        }
    }

    /// The next number of the sequence (the first is 1): every note takes one, and so does the copy's first fill.
    pub(crate) fn sequence(&self) -> u64 {
        self.seq.fetch_add(1, SeqCst) + 1
    }

    /// This thread's ring, made and listed at its first note.
    fn ring(&self) -> Arc<Ring> {
        static IDS: AtomicU64 = AtomicU64::new(0);
        let key = *self.id.get_or_init(|| IDS.fetch_add(1, Relaxed));
        MINE.with(|mine| {
            let mut mine = mine.borrow_mut();
            if let Some((_, ring)) = mine.0.iter().find(|(k, _)| *k == key) {
                return ring.clone();
            }
            let ring = Arc::new(Ring::new(self.capacity.max(1)));
            self.rings.lock().unwrap_or_else(|e| e.into_inner()).push(ring.clone());
            mine.0.push((key, ring.clone()));
            ring
        })
    }

    /// A statement of title memory `[start, start + len)` of kind `event`, noted on this thread's ring with the next
    /// number: the notes the ring holds then, or `None` if it was full (the caller copies in place).
    pub(crate) fn note(&self, start: usize, len: usize, event: u8) -> Option<usize> {
        let ring = self.ring();
        // (Numbered after the title's write, which came before the statement on this thread.)
        let seq = self.sequence();
        if !ring.push(Note { start, len, seq, event }) {
            return None;
        }
        self.pending.fetch_add(1, Relaxed);
        Some(ring.len())
    }

    /// Whether any ring holds notes (no lock).
    pub(crate) fn waiting(&self) -> bool {
        self.pending.load(Relaxed) > 0
    }

    /// Every ring's notes, into `into` (in no order between threads): the drain. The rings of threads that ended are
    /// let go once empty.
    pub(crate) fn take(&self, into: &mut Vec<Note>) {
        let mut rings = self.rings.lock().unwrap_or_else(|e| e.into_inner());
        let mut taken = 0;
        rings.retain(|ring| {
            // (Its thread's last note is in before it is marked dead.)
            let dead = ring.dead.load(Acquire);
            taken += ring.take(into);
            !dead
        });
        self.pending.fetch_sub(taken as u64, Relaxed);
    }

    /// Rings listed now (for the tests).
    #[cfg(test)]
    fn rings(&self) -> usize {
        self.rings.lock().unwrap().len()
    }
}

/// Whether the copy's first fill, numbered `fill` (0: none has begun), carries `note`: the note is older. Before any
/// fill every note is carried by the one to come.
pub(crate) fn carried(note: &Note, fill: u64) -> bool {
    fill == 0 || note.seq < fill
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_gives_its_notes_back_in_order_and_says_when_it_is_full() {
        let notes = Notes::new(4);
        for i in 0..4 {
            assert_eq!(notes.note(0x1000 + i, 16, i as u8), Some(i + 1));
        }
        assert_eq!(notes.note(0x2000, 16, 0), None, "full");
        assert!(notes.waiting());
        let mut taken = Vec::new();
        notes.take(&mut taken);
        assert!(!notes.waiting());
        assert_eq!(taken.iter().map(|n| n.start).collect::<Vec<_>>(), [0x1000, 0x1001, 0x1002, 0x1003]);
        assert_eq!(taken.iter().map(|n| n.event).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert!(taken.windows(2).all(|w| w[0].seq < w[1].seq), "numbered in order");
        // The room is back.
        assert_eq!(notes.note(0x3000, 8, 9), Some(1));
        taken.clear();
        notes.take(&mut taken);
        assert_eq!(taken, [Note { start: 0x3000, len: 8, seq: taken[0].seq, event: 9 }]);
    }

    #[test]
    fn the_sequence_numbers_notes_and_the_fill_together() {
        let notes = Notes::new(8);
        notes.note(0x1000, 4, 0);
        let fill = notes.sequence();
        notes.note(0x1000, 4, 0);
        let mut taken = Vec::new();
        notes.take(&mut taken);
        assert!(carried(&taken[0], fill), "a note before the fill is carried by it");
        assert!(!carried(&taken[1], fill), "a note after it is not");
        assert!(carried(&taken[1], 0), "before any fill every note is");
    }

    #[test]
    fn each_thread_has_its_ring_and_an_ended_threads_ring_goes_once_empty() {
        let notes = Arc::new(Notes::new(8));
        notes.note(0x10, 1, 0);
        let other = notes.clone();
        std::thread::spawn(move || {
            other.note(0x20, 1, 0);
        })
        .join()
        .unwrap();
        assert_eq!(notes.rings(), 2);
        let mut taken = Vec::new();
        notes.take(&mut taken);
        assert_eq!(taken.len(), 2, "the ended thread's note is taken");
        assert_eq!(notes.rings(), 1, "and its ring let go");
        // Another set of notes on this thread has a ring of its own.
        let more = Notes::new(8);
        more.note(0x30, 1, 0);
        assert_eq!(more.rings(), 1);
        taken.clear();
        notes.take(&mut taken);
        assert!(taken.is_empty());
    }
}
