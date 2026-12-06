//! The title's view slots go back to its pool only when no list in flight can name them (build plan part A3,
//! `VICTORY_TEXTURES`: the `view_pool_free` group). Adapted from the larp project's `crates/larp-gpu/src/slotfree.rs`
//! (GPL-3.0, as this program is).
//!
//! The title gives a view slot back with `desc_view_pool_free`, a lock-free push onto a list that is last in, first
//! out, with no frame count and no fence: the slot freed last is the next one handed out. Two of its paths free a slot
//! while frames in flight still pick it by the index in their data (a material's parameter change, a mip record's
//! release): lists recorded before the free, and lists of the frame being recorded at the free, recorded after it,
//! carry the index (larp's reading of this build). On the console that shows nothing: at most one frame is in flight,
//! and a slot handed out again names nothing until its texture's reads are complete. Here the slot's next view is of
//! a host texture whose bytes are copied in at the next submission, and a list sent before reads it as it was left.
//!
//! So the push waits: [`defer`] (from the detour of `desc_view_pool_free`, on the title's thread) queues the slot, and
//! it is pushed ([`send`], at each later free and once a present) when [`FRAMES`] frames have begun since and every
//! submission started by then has finished ([`Queue::ready`]). The frames counted are the title's submit thread's
//! (`crate::frame::current`); its render thread waits for the present before the last, no more, so the count rises by
//! three before every list that can name the slot is submitted. Until the push no view can be written in the slot:
//! the pool does not have it. The slot's record reads as no view from the free on ([`defer`] clears the word the push
//! will overwrite with the list's link; no title code reads a freed slot's record).
//!
//! The pool has no count of its own and its allocation returns 0 from an empty list, untested by its callers. More
//! than [`LIMIT`] slots waiting is taken as a fault of this module's: the oldest are pushed early, counted and said
//! once.
//!
//! What the push calls is the title's function as it was, a compare-and-exchange loop on the pool's globals that may
//! run on any thread.
//!
//! Left out of larp's: the holds of larp's texture registry on a freed slot's host slot (with larp's handles, not
//! ported), and the diagnostics of host slots made null while their slot waits.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Frames the submit thread must have begun since a free before its stamp is taken (see the file).
pub(crate) const FRAMES: u64 = 3;

/// Slots waiting at most. The pool holds 327,680; larp's driven run freed up to some 2,800 a frame (M, larp).
pub(crate) const LIMIT: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Waiting {
    slot: u64,
    /// The frame of the free.
    frame: u64,
    /// The last submission started when [`FRAMES`] frames had begun since the free; 0 until then.
    stamp: u64,
}

/// The slots waiting for their push, oldest first.
#[derive(Default)]
pub(crate) struct Queue {
    waiting: VecDeque<Waiting>,
    most: usize,
}

/// What [`Queue::ready`] gives: the slots to push, oldest first, and how many of them go early (over the limit).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Ready {
    pub(crate) slots: Vec<u64>,
    pub(crate) early: u64,
    /// Frames the pushed slots waited, summed.
    pub(crate) waited: u64,
}

impl Queue {
    /// The title freed `slot` in `frame`.
    pub(crate) fn defer(&mut self, slot: u64, frame: u64) {
        self.waiting.push_back(Waiting { slot, frame, stamp: 0 });
        self.most = self.most.max(self.waiting.len());
    }

    /// The slots whose wait is over in `frame`, with `started` the last submission begun and `finished` the last of
    /// which all before it have finished, and more than `limit` waiting pushed early: each slot is stamped with the
    /// submissions started once [`FRAMES`] frames have begun since its free, and goes when they have finished.
    pub(crate) fn ready(&mut self, frame: u64, started: u64, finished: u64, limit: usize) -> Ready {
        let mut out = Ready::default();
        // Oldest first, so the frames and the stamps rise along the queue.
        for w in self.waiting.iter_mut() {
            if w.stamp != 0 {
                continue;
            }
            if frame < w.frame + FRAMES {
                break;
            }
            w.stamp = started.max(1);
        }
        while let Some(w) = self.waiting.front() {
            let over = self.waiting.len() > limit;
            let due = w.stamp != 0 && finished >= w.stamp;
            if !over && !due {
                break;
            }
            out.early += u64::from(!due);
            out.waited += frame.saturating_sub(w.frame);
            out.slots.push(w.slot);
            self.waiting.pop_front();
        }
        out
    }

    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }
}

static QUEUE: Mutex<Option<Queue>> = Mutex::new(None);

/// `desc_view_pool_free` as it was, as an address; 0 until the detour is placed.
static PUSH: AtomicUsize = AtomicUsize::new(0);

const DEFERRED: usize = 0;
const PUSHED: usize = 1;
const EARLY: usize = 2;
const WAITED_FRAMES: usize = 3;
const COUNTS: usize = 4;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static EARLY_SAID: AtomicU64 = AtomicU64::new(0);

fn queue() -> std::sync::MutexGuard<'static, Option<Queue>> {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The detour is placed: `push` is `desc_view_pool_free` as it was.
pub fn placed(push: usize) {
    PUSH.store(push, Relaxed);
}

/// The title freed the view slot at `slot` (its record's address): the record reads as no view from here on, and the
/// slot goes back to the title's pool when no list in flight can name it (see the file). The slots that can go back
/// now do.
pub fn defer(slot: u64) {
    // SAFETY: the slot's record, which the title gave up with this call and which no thread writes until the pool
    // hands the slot out again; the push writes this word.
    unsafe { (slot as *mut u32).write_unaligned(0) };
    COUNT[DEFERRED].fetch_add(1, Relaxed);
    queue().get_or_insert_with(Queue::default).defer(slot, crate::frame::current());
    send();
}

/// Pushes the slots whose wait is over: from [`defer`] and once a present.
pub(crate) fn send() {
    let push = PUSH.load(Relaxed);
    if push == 0 {
        return;
    }
    let (started, finished) = crate::host::submissions();
    let ready = {
        let mut q = queue();
        let Some(q) = q.as_mut().filter(|q| q.len() > 0) else { return };
        q.ready(crate::frame::current(), started, finished, LIMIT)
    };
    if ready.early > 0 {
        COUNT[EARLY].fetch_add(ready.early, Relaxed);
        if EARLY_SAID.swap(1, Relaxed) == 0 {
            tracing::warn!(
                "freed view slots (VICTORY_TEXTURES): more than {LIMIT} wait to go back to the title's pool; the oldest \
                 go back before their lists have finished (said once; counted in the line)"
            );
        }
    }
    if ready.slots.is_empty() {
        return;
    }
    COUNT[PUSHED].fetch_add(ready.slots.len() as u64, Relaxed);
    COUNT[WAITED_FRAMES].fetch_add(ready.waited, Relaxed);
    // SAFETY: `desc_view_pool_free(slot)` as it was, for slots the title freed and nothing has taken since; a
    // compare-and-exchange loop on the pool's list, on any thread.
    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    for slot in ready.slots {
        push(slot);
    }
}

/// The line every 300 presents while the detour is placed: the frees held back and pushed, how long they waited, those
/// pushed early for the limit (expected 0).
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    if PUSH.load(Relaxed) == 0 {
        return;
    }
    send();
    if !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(300) {
        return;
    }
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let (waiting, most) = queue().as_ref().map_or((0, 0), |q| (q.len(), q.most));
    tracing::info!(
        "freed view slots (VICTORY_TEXTURES), last 300 presents: {} held back from the title's pool, {} given back \
         (after {:.1} frames on average), {} given back early for the limit of {LIMIT} (expected 0); {waiting} wait now, \
         the most at once {most}",
        c[DEFERRED],
        c[PUSHED],
        if c[PUSHED] > 0 { c[WAITED_FRAMES] as f64 / c[PUSHED] as f64 } else { 0.0 },
        c[EARLY],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plan's row: a freed slot is reused only after its fence. It waits for [`FRAMES`] frames, then for every
    /// submission started by then to finish; slots go back oldest first.
    #[test]
    fn a_freed_slot_goes_back_only_after_its_frames_and_its_fence() {
        let mut q = Queue::default();
        q.defer(0xA0, 10);
        q.defer(0xB0, 11);
        assert_eq!(q.ready(12, 40, 40, LIMIT).slots, Vec::<u64>::new(), "two frames: not yet stamped");
        assert_eq!(q.ready(13, 50, 49, LIMIT).slots, Vec::<u64>::new(), "stamped at 50; 49 finished");
        let r = q.ready(13, 52, 50, LIMIT);
        assert_eq!(r.slots, vec![0xA0], "its fence reached; the second is not stamped yet");
        assert_eq!((r.early, r.waited), (0, 3));
        assert_eq!(q.ready(14, 55, 54, LIMIT).slots, Vec::<u64>::new(), "the second, stamped at 55");
        assert_eq!(q.ready(14, 60, 55, LIMIT).slots, vec![0xB0]);
        assert_eq!(q.len(), 0);
    }

    /// Negative control: with no fence wait (a submission finished at once) the slot still waits its frames; and a
    /// queue past its limit pushes its oldest early, counted.
    #[test]
    fn the_frames_are_waited_even_with_nothing_in_flight_and_the_limit_pushes_early() {
        let mut q = Queue::default();
        q.defer(0xA0, 10);
        assert!(q.ready(10, 7, 7, LIMIT).slots.is_empty(), "the frame of its free");
        assert_eq!(q.ready(13, 7, 7, LIMIT).slots, vec![0xA0]);
        for slot in 0..4 {
            q.defer(slot, 20);
        }
        let r = q.ready(20, 7, 7, 2);
        assert_eq!(r.slots, vec![0, 1], "over the limit of two: the oldest two go early");
        assert_eq!(r.early, 2);
        assert_eq!(q.len(), 2);
    }
}
