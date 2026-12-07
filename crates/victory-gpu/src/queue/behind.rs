//! Submissions prepared and sent by a thread of ours, in order, instead of by
//! the thread of the title that submits them (`VICTORY_ASYNC_SUBMIT=1`).
//!
//! The idea and the argument are fxceless/victory-fork's, commit f85101b6
//! (GPL-3.0-or-later, as this): a profile had the title's render thread inside
//! `queue::execute` for 202 of 292 ms of a frame while its recording threads
//! and the card stood idle, and the title does nothing with the result of that
//! work: it only has to be done before the lists run, in order. (Here, at
//! 77-79 ms a frame: 58 ms of it in the submit calls, the card idle for 37 ms
//! behind them.) What differs from that commit: one line for all queues, kept
//! in the order of the title's calls; the present stands in it too; nobody but
//! our thread runs what is in it.
//!
//! With the switch a submission's lists are taken from the title's lists (as
//! they are for every flight, `crate::list::detach`) and put in the [`Lane`],
//! with what they wait for, the queues' fence waits and signals, and the
//! presents. [`Lane::serve`], on a thread of ours, takes from it whatever is
//! free to run, the oldest first; within a queue the order is the title's,
//! always. What tells the title that work is done (fence values,
//! bottom-of-pipe writes) is told by the flights as before, when the card has
//! run them: later than the title's call by more than before, never earlier.
//!
//! What the title may do between its submit call and the moment our thread
//! prepares the lists, and why that is all right:
//!
//! - Reset or release the lists and allocators: their host sides, upload
//!   memory and draw state were taken out of them.
//! - Write upload memory, descriptors, constants for later lists: those of
//!   lists submitted are the card's to read until a fence behind them is
//!   reached, on the console as here; no fence behind them is reached before
//!   the lists have run ([`signal`] goes into the line behind them).
//! - Signal, wait, present on the queue: in the line behind them.
//! - Write a fence or a value in memory by the CPU: at once; our thread looks
//!   at what it stands at again ([`wake`], and every millisecond).
//! - Map pages (`CopyPageMappingsBatchX`): at once, as before, where the lists
//!   on the card may be reading them too; the bytes of uploads were read when
//!   the lists were recorded.
//! - Ask for something that has to see earlier submissions done (a read-back,
//!   a fence waited for without an event): [`drain`] first.
//! - Release a texture or a view's memory: what is retired waits for what is
//!   in the line too ([`queued`]).
//!
//! The line is bounded: a present returns when the one before it was shown
//! ([`frames_most`]), and a submission when at most [`runs_most`] are in the
//! line.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::This;

/// One thing in the line: what it stands at, if it does, and what it does.
pub(super) trait Work: Send {
    /// What has to be met before it goes.
    type Ask;
    fn ask(&self) -> Option<Self::Ask>;
    fn met(ask: &Self::Ask) -> bool;
    /// Whether it is a present: everything before it goes first, met or not.
    fn shows(&self) -> bool;
    /// Whether it is a submission.
    fn runs(&self) -> bool;
    /// Whether it stands for other work, which takes its place in the line
    /// once it is free to go ([`Work::unfold`]).
    fn folded(&self) -> bool {
        false
    }
    fn unfold(self) -> Vec<Self>
    where
        Self: Sized,
    {
        vec![self]
    }
    /// Waits until a folded one is free to go.
    fn settle(_: &Self::Ask) {}
    /// Takes `next`, what its queue was given behind it, along to be done with
    /// it; or gives it back. Whether it is a submission that was taken.
    fn take_along(&mut self, next: Self) -> Result<bool, Self>
    where
        Self: Sized,
    {
        Err(next)
    }
    /// Does it. `forced`: its wait was not met.
    fn go(self, forced: bool);
    /// A mark taken when an entry that runs is put in the line (by the thread
    /// that puts it, before the line's lock): the round of the heaps' records
    /// begun after that (`crate::heap_marks`). 0: none.
    fn mark_now() -> u64 {
        0
    }
    /// A mark taken when a wait goes or is taken along (on our thread): a
    /// round that begins after.
    fn mark_later() -> u64 {
        0
    }
    /// Whether what its queue has behind this wait may have been written
    /// only just before the wait was met (by the CPU, which writes, then
    /// meets the wait): it was met in memory. A wait met by a bottom-of-pipe
    /// write of a flight or of the submission it is taken along with is the
    /// card's order, not the CPU's.
    fn raises(&self) -> bool {
        true
    }
    /// Told just before [`Work::go`] of a submission: the highest mark of
    /// what it is made of and of the waits its queue went past.
    fn marked(&mut self, _mark: u64) {}
    /// `VICTORY_ASK_GROUP=check` ([`super::ask_group`]): the ranges its
    /// submission's one asking will ask about, if it is a submission whose
    /// lists are known and stand at nothing; else `None`.
    fn asked(&self) -> Option<Vec<(usize, usize)>> {
        None
    }
}

/// `VICTORY_ASK_GROUP=check` ([`super::ask_group`]): of `items` in order, the
/// submissions that one asking would serve with the one being taken, and the
/// ranges each asks about ([`Work::asked`]): up to the first thing that
/// stands at something (a wait, a memory value, lists being translated or
/// cut at their waits) or shows a frame; signals are passed over. Under the
/// line's lock: their lists' steps are walked here.
fn group_behind<W: Work>(items: &VecDeque<Entry<W>>) -> super::ask_group::Behind {
    let mut group = Vec::new();
    for e in items {
        if e.what.runs() {
            match e.what.asked() {
                Some(ranges) => group.push((e.number, ranges)),
                None => break,
            }
        } else if e.what.shows() || e.what.ask().is_some() {
            break;
        }
    }
    group
}

struct Entry<W> {
    number: u64,
    queue: usize,
    what: W,
    /// [`Work::mark_now`] when it was put in the line.
    mark: u64,
}

struct State<W> {
    /// In the order of the title's calls, whatever queue they were made on
    /// (empty while [`State::by_queue`]).
    items: VecDeque<Entry<W>>,
    /// While [`State::by_queue`]: each queue's entries, in the order of the
    /// title's calls ([`by_queue`]). A queue keeps its place once it has one.
    queues: Vec<(usize, VecDeque<Entry<W>>)>,
    /// Whether the entries are in `queues` rather than in `items`. Only the
    /// thread that does what is in the line changes it ([`Lane::step`]).
    by_queue: bool,
    /// The entries `queues` holds.
    held: usize,
    /// The number the next entry gets.
    next: u64,
    /// The queue whose entry is being done now (it is no longer in `items`;
    /// what that queue is given stays behind it all the same).
    running: Option<usize>,
    /// Times a look at the line was asked for, and the last of them that a
    /// whole look has followed.
    asked: u64,
    served: u64,
    /// Presents and submissions in the line or being done.
    presents: usize,
    runs: usize,
    /// Per queue, the highest [`Work::mark_later`] of the waits it went past:
    /// what is behind a wait may have been written only before the wait was
    /// met, not before it was put in the line.
    floors: Vec<(usize, u64)>,
}

impl<W> State<W> {
    /// The entries in the line.
    fn len(&self) -> usize {
        self.items.len() + self.held
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every entry in the line: in the line's order without
    /// [`State::by_queue`], queue by queue with it.
    fn entries(&self) -> impl Iterator<Item = &Entry<W>> {
        self.items.iter().chain(self.queues.iter().flat_map(|(_, entries)| entries.iter()))
    }

    /// Whether `queue` has anything in the line.
    fn has(&self, queue: usize) -> bool {
        if self.by_queue {
            self.queues.iter().any(|(q, entries)| *q == queue && !entries.is_empty())
        } else {
            self.items.iter().any(|e| e.queue == queue)
        }
    }

    /// The entries of `queue` ([`State::by_queue`]), a place made for them if
    /// it has none.
    fn queue(&mut self, queue: usize) -> &mut VecDeque<Entry<W>> {
        let at = match self.queues.iter().position(|(q, _)| *q == queue) {
            Some(at) => at,
            None => {
                self.queues.push((queue, VecDeque::new()));
                self.queues.len() - 1
            }
        };
        &mut self.queues[at].1
    }

    /// Adds `entry` at the end of the line.
    fn push_back(&mut self, entry: Entry<W>) {
        if self.by_queue {
            self.held += 1;
            self.queue(entry.queue).push_back(entry);
        } else {
            self.items.push_back(entry);
        }
    }

    /// The entries kept by queue (`by_queue`) or in one line, in the same
    /// order: the line's order is that of the entries' numbers, and entries
    /// that share a number (the parts of one entry, [`Lane::unfold`]) are of
    /// one queue and lie together, so each queue's entries in the line's
    /// order are its own in order, and the line is the queues' entries merged
    /// by number.
    fn keep(&mut self, by_queue: bool) {
        if self.by_queue == by_queue {
            return;
        }
        if by_queue {
            let items = std::mem::take(&mut self.items);
            self.by_queue = true;
            for entry in items {
                self.push_back(entry);
            }
        } else {
            let mut items = VecDeque::with_capacity(self.held);
            loop {
                let oldest = self
                    .queues
                    .iter_mut()
                    .filter_map(|(_, entries)| Some((entries.front()?.number, entries)))
                    .min_by_key(|(number, _)| *number);
                let Some((_, entries)) = oldest else {
                    break;
                };
                items.extend(entries.pop_front());
            }
            self.items = items;
            self.held = 0;
            self.by_queue = false;
        }
    }

    fn floor(&self, queue: usize) -> u64 {
        self.floors.iter().find(|f| f.0 == queue).map_or(0, |f| f.1)
    }

    fn raise(&mut self, queue: usize, mark: u64) {
        match self.floors.iter_mut().find(|f| f.0 == queue) {
            Some(f) => f.1 = f.1.max(mark),
            None => self.floors.push((queue, mark)),
        }
    }
}

/// See the module's text.
pub(super) struct Lane<W: Work> {
    state: Mutex<State<W>>,
    /// Something to look at.
    work: Condvar,
    /// Something was done, or a look at the line ended.
    moved: Condvar,
    /// Whether it keeps its entries by queue whatever the switch says (the
    /// tests'); `None`: as [`by_queue`] says.
    mode: Option<bool>,
    /// [`State::by_queue`], for a look without the lock: only the thread that
    /// does what is in the line changes either.
    in_queues: AtomicBool,
}

impl<W: Work> Lane<W> {
    pub(super) const fn new() -> Self {
        Self::with_mode(None)
    }

    /// A line that keeps its entries by queue or in one line, whatever the
    /// switch says.
    #[cfg(test)]
    const fn by(by_queue: bool) -> Self {
        Self::with_mode(Some(by_queue))
    }

    const fn with_mode(mode: Option<bool>) -> Self {
        Lane {
            state: Mutex::new(State {
                items: VecDeque::new(),
                queues: Vec::new(),
                by_queue: false,
                held: 0,
                next: 0,
                running: None,
                asked: 0,
                served: 0,
                presents: 0,
                runs: 0,
                floors: Vec::new(),
            }),
            work: Condvar::new(),
            moved: Condvar::new(),
            mode,
            in_queues: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<W>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(state: &mut State<W>, queue: usize, what: W, mark: u64) {
        state.presents += usize::from(what.shows());
        state.runs += usize::from(what.runs());
        let number = state.next;
        state.next += 1;
        state.push_back(Entry { number, queue, what, mark });
    }

    /// Adds to the end of the line, and has it looked at.
    pub(super) fn push(&self, queue: usize, what: impl IntoIterator<Item = W>) {
        let what: Vec<W> = what.into_iter().collect();
        let mark = if what.iter().any(W::runs) { W::mark_now() } else { 0 };
        let mut state = self.lock();
        for what in what {
            Self::put(&mut state, queue, what, mark);
        }
        state.asked += 1;
        drop(state);
        self.work.notify_one();
    }

    /// Adds `what` if `queue` has anything in the line or being done (or
    /// `always`); else does `now`, with nothing of the queue's able to come
    /// in between.
    pub(super) fn push_behind(&self, queue: usize, always: bool, what: W, now: impl FnOnce()) {
        let mut state = self.lock();
        if always || state.running == Some(queue) || state.has(queue) {
            Self::put(&mut state, queue, what, 0);
        } else {
            now();
        }
        state.asked += 1;
        drop(state);
        self.work.notify_one();
    }

    /// Has the line looked at: something an entry stands at may have moved.
    pub(super) fn wake(&self) {
        let mut state = self.lock();
        if state.is_empty() {
            return;
        }
        state.asked += 1;
        drop(state);
        self.work.notify_one();
    }

    /// Waits until everything in the line that is free to run has been done
    /// (what comes in after this call may not be).
    pub(super) fn drain(&self) {
        let folded: Vec<W::Ask> =
            self.lock().entries().filter(|e| e.what.folded()).filter_map(|e| e.what.ask()).collect();
        folded.iter().for_each(W::settle);
        let mut state = self.lock();
        if state.is_empty() && state.running.is_none() {
            return;
        }
        state.asked += 1;
        let ticket = state.asked;
        self.work.notify_one();
        while state.served < ticket {
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Waits until at most `most` presents are in the line.
    pub(super) fn wait_presents(&self, most: usize) {
        let mut state = self.lock();
        while state.presents > most {
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Waits until at most `most` submissions are in the line, or what is
    /// left of it stands at something.
    pub(super) fn wait_runs(&self, most: usize) {
        let mut state = self.lock();
        while state.runs > most && state.served < state.asked {
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Looks at the line for as long as the process runs.
    fn serve(&self) -> ! {
        loop {
            let (asked, limit) = {
                let mut state = self.lock();
                // About to stand: whether lists before it are still being
                // translated ([`WAIT_LISTS`]). Only counted; what it waits
                // for is as before.
                let stands = (state.asked == state.served).then(|| (Instant::now(), stands_for_lists(state.entries())));
                while state.asked == state.served {
                    if state.is_empty() {
                        state = self.work.wait(state).unwrap_or_else(|e| e.into_inner());
                    } else {
                        // It stands at something the CPU may write without
                        // a call of ours.
                        let (back, out) =
                            self.work.wait_timeout(state, Duration::from_millis(1)).unwrap_or_else(|e| e.into_inner());
                        state = back;
                        if out.timed_out() {
                            break;
                        }
                    }
                }
                if let Some((began, true)) = stands {
                    STATS[WAIT_LISTS].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
                }
                (state.asked, state.next)
            };
            self.look(limit);
            let mut state = self.lock();
            state.served = state.served.max(asked);
            drop(state);
            self.moved.notify_all();
        }
    }

    /// Does what is free to run of the entries before number `limit`.
    pub(super) fn look(&self, limit: u64) {
        while self.step(limit) {}
    }

    /// The parts of `entry`, which stands for them, in place `at`.
    fn unfold(state: &mut State<W>, at: usize, entry: Entry<W>) {
        let began = Instant::now();
        let (number, queue, runs, mark) = (entry.number, entry.queue, usize::from(entry.what.runs()), entry.mark);
        let parts = entry.what.unfold();
        STATS[UNFOLDING].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        state.runs -= runs;
        state.runs += parts.iter().filter(|p| p.runs()).count();
        for (i, what) in parts.into_iter().enumerate() {
            state.items.insert(at + i, Entry { number, queue, what, mark });
        }
    }

    /// [`Lane::unfold`] with the entries kept by queue: the parts of `entry`,
    /// the first of its queue, take its place at the front of its queue.
    fn unfold_first(state: &mut State<W>, entry: Entry<W>) {
        let began = Instant::now();
        let (number, queue, runs, mark) = (entry.number, entry.queue, usize::from(entry.what.runs()), entry.mark);
        let parts = entry.what.unfold();
        STATS[UNFOLDING].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        state.runs -= runs;
        state.runs += parts.iter().filter(|p| p.runs()).count();
        state.held += parts.len();
        let entries = state.queue(queue);
        for what in parts.into_iter().rev() {
            entries.push_front(Entry { number, queue, what, mark });
        }
    }

    /// Whether the entries are kept by queue for this step ([`by_queue`]),
    /// moved to the way asked for if they are not (under the lock only then).
    fn keep_by_queue(&self) -> bool {
        let want = self.mode.unwrap_or_else(by_queue);
        if self.in_queues.load(Relaxed) != want {
            self.lock().keep(want);
            self.in_queues.store(want, Relaxed);
        }
        want
    }

    /// Does one entry: the oldest that is the first of its queue and free to
    /// run. Whether there was one. Only one thread calls this.
    fn step(&self, limit: u64) -> bool {
        if self.keep_by_queue() {
            return self.step_by_queue(limit);
        }
        // Each queue's first entry, oldest first.
        let mut heads: Vec<(u64, usize, Option<W::Ask>, bool)> = Vec::new();
        // Whether one of them stands for others not known yet.
        let mut folded = false;
        {
            let state = self.lock();
            for e in state.items.iter().take_while(|e| e.number < limit) {
                if !heads.iter().any(|h| h.1 == e.queue) {
                    heads.push((e.number, e.queue, e.what.ask(), e.what.shows()));
                    folded |= e.what.folded();
                }
            }
        }
        let Some(&(first, ..)) = heads.first() else {
            return false;
        };
        let ready = heads.iter().find(|(number, _, ask, shows)| match ask {
            Some(ask) => W::met(ask),
            // A present comes behind everything given before it.
            None => !shows || *number == first || !super::forces(),
        });
        let (number, forced) = match ready {
            Some(head) => (head.0, false),
            None => {
                // Nothing is free to run. With a present in the line the
                // oldest goes on regardless: a wait is not kept across
                // frames (`super::present`). (Not while there is work whose
                // parts are not known: it may be what is waited for.)
                if folded {
                    return false;
                }
                let state = self.lock();
                if !super::forces() || !state.items.iter().any(|e| e.number < limit && e.what.shows()) {
                    return false;
                }
                (first, true)
            }
        };
        let mut entry = {
            let mut state = self.lock();
            let Some(at) = state.items.iter().position(|e| e.number == number) else {
                return false;
            };
            let Some(entry) = state.items.remove(at) else {
                return false;
            };
            state.running = Some(entry.queue);
            entry
        };
        let (shows, mut runs) = (entry.what.shows(), usize::from(entry.what.runs()));
        // The highest mark of what it is made of (`crate::heap_marks`).
        let mut mark = entry.mark;
        if entry.what.ask().is_some() && !entry.what.folded() && entry.what.raises() {
            // A wait that goes: what its queue has behind it was written
            // before it was met, which is now at the latest.
            let later = W::mark_later();
            self.lock().raise(entry.queue, later);
        }
        if entry.what.folded() {
            // Its parts take its place: behind everything before it, before
            // everything after it (they share its number; the first of them
            // is found first).
            let mut state = self.lock();
            state.running = None;
            let at = state.items.iter().position(|e| e.number > entry.number).unwrap_or(state.items.len());
            Self::unfold(&mut state, at, entry);
            drop(state);
            self.moved.notify_all();
            return true;
        }
        // `VICTORY_ASK_GROUP=check`: the numbers of the submissions it is
        // made of.
        let checking = runs > 0 && super::ask_group::check();
        let mut taken: Vec<u64> = Vec::new();
        if checking {
            taken.push(entry.number);
        }
        // What follows it in its queue, if that can go with it. (Nobody else
        // takes anything out, and what comes in goes to the end.)
        while runs > 0 && !forced {
            let next = {
                let mut state = self.lock();
                let at = state.items.iter().position(|e| e.queue == entry.queue && e.number < limit);
                at.and_then(|at| Some((at, state.items.remove(at)?)))
            };
            let Some((at, next)) = next else {
                break;
            };
            // (Back where it was: parts of one submission share a number.)
            if next.what.folded() {
                let free = next.what.ask().is_none_or(|ask| W::met(&ask));
                let mut state = self.lock();
                if free {
                    Self::unfold(&mut state, at, next);
                    continue;
                }
                state.items.insert(at, next);
                break;
            }
            let Entry { number, queue, what, mark: theirs } = next;
            let waits = what.ask().is_some() && what.raises();
            match entry.what.take_along(what) {
                Ok(run) => {
                    runs += usize::from(run);
                    if checking && run {
                        taken.push(number);
                    }
                    mark = mark.max(theirs);
                    if waits {
                        let later = W::mark_later();
                        self.lock().raise(queue, later);
                    }
                }
                Err(what) => {
                    self.lock().items.insert(at, Entry { number, queue, what, mark: theirs });
                    break;
                }
            }
        }
        if runs > 0 {
            let floor = self.lock().floor(entry.queue);
            entry.what.marked(mark.max(floor));
        }
        if checking {
            super::ask_group::taken(&taken, || group_behind(&self.lock().items));
        }
        entry.what.go(forced);
        {
            let mut state = self.lock();
            state.running = None;
            state.presents -= usize::from(shows);
            state.runs -= runs;
        }
        self.moved.notify_all();
        true
    }

    /// [`Lane::step`] with the entries kept by queue ([`by_queue`]): the same
    /// entry done the same way, with what is before it and behind it as
    /// before. Each queue's first entry is the front of its own entries, not
    /// found by a walk over the line; an entry is taken from the front of its
    /// queue, not from the middle of the line (which moved every entry
    /// behind it); and the line's lock is taken fewer times: the oldest
    /// first entry is taken under the lock its look took when it stands at
    /// nothing, a met wait's mark is raised only when there is a mark, and
    /// the queue's mark is read under the last lock that a submission's
    /// look for what goes along takes.
    fn step_by_queue(&self, limit: u64) -> bool {
        // Each queue's first entry, oldest first, and what it stands at (not
        // asked when the oldest stands at nothing).
        let mut heads: Vec<(u64, usize, Option<W::Ask>, bool)> = Vec::new();
        // Whether one of them stands for others not known yet.
        let mut folded = false;
        let taken = {
            let mut state = self.lock();
            for (queue, entries) in &state.queues {
                if let Some(e) = entries.front().filter(|e| e.number < limit) {
                    heads.push((e.number, *queue, None, e.what.shows()));
                    folded |= e.what.folded();
                }
            }
            heads.sort_unstable_by_key(|h| h.0);
            let Some(&(_, oldest, ..)) = heads.first() else {
                return false;
            };
            // The oldest stands at nothing: it is the one that goes (as a
            // present, it is behind nothing), whatever the others stand at.
            if state.queue(oldest).front().is_some_and(|e| e.what.ask().is_none())
                && let Some(entry) = state.queue(oldest).pop_front()
            {
                state.held -= 1;
                state.running = Some(oldest);
                Some((entry, false))
            } else {
                for head in &mut heads {
                    head.2 = state.queue(head.1).front().and_then(|e| e.what.ask());
                }
                None
            }
        };
        let (mut entry, forced) = match taken {
            Some(taken) => taken,
            None => {
                let first = heads[0].0;
                let ready = heads.iter().find(|(number, _, ask, shows)| match ask {
                    Some(ask) => W::met(ask),
                    // A present comes behind everything given before it.
                    None => !shows || *number == first || !super::forces(),
                });
                let (number, queue, forced) = match ready {
                    Some(head) => (head.0, head.1, false),
                    None => {
                        // Nothing is free to run: as in `step`.
                        if folded {
                            return false;
                        }
                        let state = self.lock();
                        if !super::forces() || !state.entries().any(|e| e.number < limit && e.what.shows()) {
                            return false;
                        }
                        (first, heads[0].1, true)
                    }
                };
                let mut state = self.lock();
                // (Nobody else takes anything out, and what comes in goes to
                // the end.)
                if state.queue(queue).front().is_none_or(|e| e.number != number) {
                    return false;
                }
                let Some(entry) = state.queue(queue).pop_front() else {
                    return false;
                };
                state.held -= 1;
                state.running = Some(queue);
                (entry, forced)
            }
        };
        let (shows, mut runs) = (entry.what.shows(), usize::from(entry.what.runs()));
        // The highest mark of what it is made of (`crate::heap_marks`).
        let mut mark = entry.mark;
        if entry.what.ask().is_some() && !entry.what.folded() && entry.what.raises() {
            // A wait that goes: what its queue has behind it was written
            // before it was met, which is now at the latest. (A mark of 0
            // raises nothing: a queue without one is at 0.)
            let later = W::mark_later();
            if later != 0 {
                self.lock().raise(entry.queue, later);
            }
        }
        if entry.what.folded() {
            // Its parts take its place, at the front of its queue.
            let mut state = self.lock();
            state.running = None;
            Self::unfold_first(&mut state, entry);
            drop(state);
            self.moved.notify_all();
            return true;
        }
        // The queue's mark, if read under the last lock of the look for what
        // goes along (only this thread raises it).
        let mut floor = None;
        // What follows it in its queue, if that can go with it.
        while runs > 0 && !forced {
            let next = {
                let mut state = self.lock();
                let entries = state.queue(entry.queue);
                let next = if entries.front().is_some_and(|e| e.number < limit) { entries.pop_front() } else { None };
                match next {
                    Some(next) => {
                        state.held -= 1;
                        next
                    }
                    None => {
                        floor = Some(state.floor(entry.queue));
                        break;
                    }
                }
            };
            // (Back where it was: parts of one submission share a number.)
            if next.what.folded() {
                let free = next.what.ask().is_none_or(|ask| W::met(&ask));
                let mut state = self.lock();
                if free {
                    Self::unfold_first(&mut state, next);
                    continue;
                }
                state.held += 1;
                state.queue(entry.queue).push_front(next);
                floor = Some(state.floor(entry.queue));
                break;
            }
            let Entry { number, queue, what, mark: theirs } = next;
            let waits = what.ask().is_some() && what.raises();
            match entry.what.take_along(what) {
                Ok(run) => {
                    runs += usize::from(run);
                    mark = mark.max(theirs);
                    if waits {
                        let later = W::mark_later();
                        if later != 0 {
                            self.lock().raise(queue, later);
                        }
                    }
                }
                Err(what) => {
                    let mut state = self.lock();
                    state.held += 1;
                    state.queue(queue).push_front(Entry { number, queue, what, mark: theirs });
                    floor = Some(state.floor(entry.queue));
                    break;
                }
            }
        }
        if runs > 0 {
            let floor = floor.unwrap_or_else(|| self.lock().floor(entry.queue));
            entry.what.marked(mark.max(floor));
        }
        entry.what.go(forced);
        {
            let mut state = self.lock();
            state.running = None;
            state.presents -= usize::from(shows);
            state.runs -= runs;
        }
        self.moved.notify_all();
        true
    }
}

type Recordings = std::sync::Arc<[std::sync::Arc<crate::list::thin::Recording>]>;

/// Build plan part C3, chunked send (`VICTORY_CHUNKED_SEND`, read once; it
/// needs `VICTORY_THIN=1`, [`crate::switch::prerequisites`]). A submission
/// whose lists are translated on the list threads ([`Job::Lists`]) stood in
/// the line until every one of them was translated, and went as one. With
/// the part each host list goes to the line as soon as it, and every list
/// before it, is translated: the submission goes in chunks, in its lists'
/// order ([`ready_prefix`]), as a queue that runs them one after the other
/// would. Its signals stand behind the last chunk, as they stood behind it.
fn chunked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::larp_part_fixed!("VICTORY_CHUNKED_SEND") && crate::switch::prerequisites("VICTORY_CHUNKED_SEND"))
}

/// How many of `done` (whether each of a submission's lists is translated,
/// in their order) go now ([`chunked`]): the ones before the first not done.
/// A list done out of order waits for those before it.
fn ready_prefix(done: impl IntoIterator<Item = bool>) -> usize {
    done.into_iter().take_while(|&d| d).count()
}

/// What the title's queues put in the line.
enum Job {
    /// The queue waits for the fence (its address) to reach the value.
    Wait(usize, u64),
    /// A part of a submission to the queue (its address) waits for a memory
    /// value.
    Value(usize, crate::list::ValueWait),
    /// A submission, or a part of one: the lists' host sides and the order
    /// they run in.
    Run(usize, Vec<crate::list::Detached>, Vec<usize>),
    /// A submission whose lists are being translated ([`crate::list::thin`]):
    /// the parts of it are known when they are.
    Lists(usize, Recordings),
    /// Parts taken along with a submission ([`crate::host::joins`]): where they
    /// begin in the order, the signals given behind them, and what the parts'
    /// lists write, as far as it was looked at ([`crate::host::joinable`]).
    Joined(usize, Vec<crate::list::Detached>, Vec<usize>, Vec<usize>, Vec<(usize, u64)>, crate::host::JoinedWrites),
    /// A signal of the queue's: the fence (its address), the value, the queue
    /// (its address).
    Signal(usize, u64, usize),
    /// A frame is shown: the base texture (and optional overlay plane) and the states their lists leave them in.
    Present(
        Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
        Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
        super::Shown,
    ),
}

// SAFETY: D3D12 objects are free-threaded; a job is touched by whoever put it
// in the line and then, once it is taken out, by our thread alone (the flights
// it becomes are handed to other threads the same way).
unsafe impl Send for Job {}

enum Ask {
    Wait(usize, u64),
    Value(crate::list::ValueWait),
    Lists(Recordings),
}

impl Work for Job {
    type Ask = Ask;

    fn ask(&self) -> Option<Ask> {
        match self {
            &Job::Wait(fence, value) => Some(Ask::Wait(fence, value)),
            Job::Value(_, wait) => Some(Ask::Value(*wait)),
            Job::Lists(_, lists) => Some(Ask::Lists(lists.clone())),
            _ => None,
        }
    }

    fn folded(&self) -> bool {
        matches!(self, Job::Lists(..))
    }

    fn unfold(self) -> Vec<Self> {
        let Job::Lists(queue, recordings) = self else {
            return vec![self];
        };
        // Chunked: the lists translated so far, in order; the rest stand
        // behind them as lists still being translated.
        let ready = if chunked() {
            // (Free once its first list is: it is, or is waited for here.)
            if let Some(first) = recordings.first() {
                first.wait();
            }
            ready_prefix(recordings.iter().map(|r| r.done())).max(1).min(recordings.len())
        } else {
            recordings.len()
        };
        let lists: Vec<This> = recordings[..ready].iter().map(|r| r.back()).collect();
        let mut jobs = jobs_of(queue as This, &lists);
        // It stood for one submission not begun.
        let runs = jobs.iter().filter(|j| j.runs()).count() as u64;
        STATS[RUNS].fetch_add(runs, Relaxed);
        if ready < recordings.len() {
            STATS[CHUNKS].fetch_add(1, Relaxed);
            // (The rest stands for the submission still.)
            QUEUED.fetch_add(runs, Relaxed);
            jobs.push(Job::Lists(queue, recordings[ready..].to_vec().into()));
        } else {
            QUEUED.fetch_add(runs, Relaxed);
            QUEUED.fetch_sub(1, Relaxed);
        }
        jobs
    }

    fn settle(ask: &Ask) {
        if let Ask::Lists(recordings) = ask {
            recordings.iter().for_each(|r| r.wait());
        }
    }

    fn mark_now() -> u64 {
        if crate::heap_marks::on() { crate::descriptor::round_after_now() } else { 0 }
    }

    fn mark_later() -> u64 {
        // (Asked for now: the round runs while the line does what is before
        // the part behind the wait.)
        if crate::heap_marks::on() { crate::descriptor::round_after_now() } else { 0 }
    }

    fn raises(&self) -> bool {
        // (Without the switch no mark is taken: the memory is not read.)
        if !crate::heap_marks::on() {
            return true;
        }
        match self {
            Job::Value(_, wait) => wait.met(),
            _ => true,
        }
    }

    fn marked(&mut self, mark: u64) {
        crate::heap_marks::set_mark(mark);
    }

    fn asked(&self) -> Option<Vec<(usize, usize)>> {
        let runs: Vec<&crate::host::HostList> = match self {
            Job::Run(_, lists, order) => order.iter().map(|&i| lists[i].host()).collect(),
            // Translated, and in one piece (as `jobs_of` will take it).
            Job::Lists(_, recordings) => {
                if !recordings.iter().all(|r| r.done()) {
                    return None;
                }
                let lists: Vec<This> = recordings.iter().map(|r| r.back()).collect();
                if lists.iter().any(|&l| crate::list::cut_list(l)) {
                    return None;
                }
                lists.iter().filter_map(|&l| crate::list::host_list_held(l)).collect()
            }
            _ => return None,
        };
        Some(crate::host::asked_spans(&runs))
    }

    fn met(ask: &Ask) -> bool {
        match ask {
            &Ask::Wait(fence, value) => crate::fence::completed(fence as This) >= value,
            Ask::Value(wait) => super::value_met(wait),
            // (Chunked: free once its first list is translated.)
            Ask::Lists(recordings) if chunked() => recordings.first().is_none_or(|r| r.done()),
            Ask::Lists(recordings) => recordings.iter().all(|r| r.done()),
        }
    }

    fn shows(&self) -> bool {
        matches!(self, Job::Present(..))
    }

    fn runs(&self) -> bool {
        matches!(self, Job::Run(..) | Job::Joined(..) | Job::Lists(..))
    }

    fn take_along(&mut self, next: Job) -> Result<bool, Job> {
        let (most, most_lists) = crate::host::joins();
        if most < 2 {
            return Err(next);
        }
        // What the parts so far write: kept once a part has joined (per-frame
        // review 2026-12-01), looked at here for a submission alone.
        let mut alone = crate::host::JoinedWrites::default();
        // Nothing but waits and signals that a submission may follow.
        let (queue, count, lists, signals, known) = match self {
            Job::Run(queue, lists, order) => (*queue, 1, (&*lists, &*order), &[][..], &mut alone),
            Job::Joined(queue, lists, order, parts, signals, known) => {
                (*queue, 1 + parts.len(), (&*lists, &*order), &signals[..], known)
            }
            _ => return Err(next),
        };
        let hosts = || lists.1.iter().map(|&i| lists.0[i].host());
        match &next {
            Job::Value(_, wait) => {
                let met = wait.met();
                let ahead = !met && crate::host::late_met_known(wait) == Some(true);
                if !met && !ahead && !hosts().any(|list| crate::host::will_meet(list, wait)) {
                    return Err(next);
                }
                // Met by a flight in the air: on a queue of its own the
                // submission would wait for it.
                if ahead && crate::host::two_queues::on() && !hosts().any(|list| crate::host::will_meet(list, wait)) {
                    crate::host::two_queues::value_passed(queue, wait);
                }
            }
            &Job::Wait(fence, value) => {
                if crate::fence::completed(fence as This) < value && !signals.iter().any(|&(f, v)| f == fence && v >= value) {
                    return Err(next);
                }
            }
            Job::Signal(..) => {}
            Job::Run(_, more, order) => {
                let runs: Vec<&crate::host::HostList> = order.iter().map(|&i| more[i].host()).collect();
                if count >= most || lists.1.len() + runs.len() > most_lists || !crate::host::joinable(hosts(), &runs, known) {
                    return Err(next);
                }
            }
            Job::Joined(..) | Job::Present(..) | Job::Lists(..) => return Err(next),
        }
        let taken = std::mem::replace(self, Job::Wait(0, 0));
        let (queue, mut lists, mut order, mut parts, mut signals, known) = match taken {
            Job::Run(queue, lists, order) => (queue, lists, order, Vec::new(), Vec::new(), alone),
            Job::Joined(queue, lists, order, parts, signals, known) => (queue, lists, order, parts, signals, known),
            other => {
                *self = other;
                return Err(next);
            }
        };
        let run = matches!(next, Job::Run(..));
        match next {
            Job::Run(_, more, then) => {
                parts.push(order.len());
                order.extend(then.into_iter().map(|i| i + lists.len()));
                lists.extend(more);
                STATS[JOINED].fetch_add(1, Relaxed);
            }
            Job::Signal(fence, value, _) => signals.push((fence, value)),
            _ => {}
        }
        *self = Job::Joined(queue, lists, order, parts, signals, known);
        Ok(run)
    }

    fn go(self, forced: bool) {
        let began = Instant::now();
        // The kind of queue the work is for, for its share of [`BUSY`].
        let kind = match &self {
            Job::Run(queue, ..) | Job::Joined(queue, ..) => super::kind_of(*queue),
            Job::Present(..) => Some(DIRECT_LISTS),
            _ => None,
        };
        let _doing = crate::timeline::span(match self {
            Job::Run(..) => "the line: a submission",
            Job::Joined(..) => "the line: submissions joined",
            Job::Present(..) => "the line: a present",
            Job::Signal(..) => "the line: a signal",
            _ => "the line: a wait that is met",
        });
        if forced {
            STATS[FORCED].fetch_add(1, Relaxed);
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::Forced, 1);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!("a queue still stood at a wait at a present: it was not met"));
        }
        match self {
            // (A folded one is unfolded, never done.)
            Job::Wait(..) | Job::Lists(..) => {}
            Job::Value(queue, wait) => {
                if !forced {
                    crate::host::two_queues::value_passed(queue, &wait);
                }
            }
            Job::Run(queue, lists, order) => {
                #[cfg(feature = "diagnostics")]
                crate::capture::op(queue, || format!("RUN submission of {} lists (its thread's)", order.len()));
                let after = crate::host::two_queues::take_after(queue);
                crate::host::two_queues::for_title(queue, super::kind_of(queue), after, || match crate::host::host() {
                    Some(host) => host.execute_late(lists, order),
                    None => drop(lists),
                });
                QUEUED.fetch_sub(1, Relaxed);
            }
            Job::Joined(queue, lists, order, parts, signals, _) => {
                #[cfg(feature = "diagnostics")]
                crate::capture::op(queue, || {
                    format!("RUN {} parts of submissions in one, {} lists (its thread's)", 1 + parts.len(), order.len())
                });
                let after = crate::host::two_queues::take_after(queue);
                crate::host::two_queues::for_title(queue, super::kind_of(queue), after, || match crate::host::host() {
                    Some(host) => host.execute_parts(lists, order, &parts),
                    None => drop(lists),
                });
                // (A part that had no list is one all the same.)
                QUEUED.fetch_sub(1 + parts.len() as u64, Relaxed);
                for (fence, value) in signals {
                    if !crate::host::late_signal(fence, value, queue) {
                        crate::fence::set(fence as This, value);
                    }
                }
            }
            Job::Signal(fence, value, queue) => {
                if !crate::host::late_signal(fence, value, queue) {
                    crate::fence::set(fence as This, value);
                }
            }
            Job::Present(texture, overlay, shown) => {
                if let Some((texture, state)) = texture {
                    // (Where its lists were not translated when the title
                    // presented: the state they left it in.)
                    let state = if state == u32::MAX { texture.state.load(Relaxed) } else { state };
                    let over = overlay.as_ref().map(|(ov, ov_state)| {
                        let st = if *ov_state == u32::MAX { ov.state.load(Relaxed) } else { *ov_state };
                        (&ov.texture, st)
                    });
                    super::show_planes(&texture.texture, state, over, shown);
                }
                QUEUED.fetch_sub(1, Relaxed);
            }
        }
        // (The mark was this submission's alone.)
        crate::heap_marks::set_mark(0);
        let took = began.elapsed().as_micros() as u64;
        STATS[BUSY].fetch_add(took, Relaxed);
        if let Some(at) = kind.and_then(busy_by_kind) {
            STATS[at].fetch_add(took, Relaxed);
        }
    }
}

/// Whether the line, about to stand with nothing free to run, holds a
/// submission whose lists are still being translated: what the list
/// threads keep it waiting for ([`WAIT_LISTS`]).
fn stands_for_lists<'a, W: Work + 'a>(items: impl IntoIterator<Item = &'a Entry<W>>) -> bool {
    items.into_iter().any(|e| e.what.folded() && e.what.ask().is_some_and(|ask| !W::met(&ask)))
}

/// The list types of Direct3D's queues: drawing, compute, copy.
const DIRECT_LISTS: u32 = 0;
const COMPUTE_LISTS: u32 = 2;
const COPY_LISTS: u32 = 3;

/// Where a queue's list type counts its share of [`BUSY`].
fn busy_by_kind(kind: u32) -> Option<usize> {
    match kind {
        DIRECT_LISTS => Some(BUSY_DIRECT),
        COMPUTE_LISTS => Some(BUSY_COMPUTE),
        COPY_LISTS => Some(BUSY_COPY),
        _ => None,
    }
}

static LANE: Lane<Job> = Lane::new();

/// Submissions and presents in the line that have not been given to the host
/// yet.
static QUEUED: AtomicU64 = AtomicU64::new(0);

/// Since the last frame-rate line: submissions put in the line, presents, the
/// times they found things in it (the sum of their numbers) and the most; what
/// threads of the title waited, in microseconds, for room in the line, at a
/// present, and for a drain, and the drains; what our thread worked; waits
/// not met at a present; parts joined; what our thread spent taking the
/// lists of submissions whose translation was done out of the line; what
/// our thread stood waiting for lists still being translated; and what it
/// worked by the kind of queue the work was for.
static STATS: [AtomicU64; 17] = [const { AtomicU64::new(0) }; 17];
const RUNS: usize = 0;
const PRESENTS: usize = 1;
const DEPTH: usize = 2;
const DEEPEST: usize = 3;
const ROOM: usize = 4;
const AT_PRESENT: usize = 5;
const DRAINING: usize = 6;
const DRAINS: usize = 7;
const BUSY: usize = 8;
const FORCED: usize = 9;
/// Parts prepared together with the one before them.
const JOINED: usize = 10;
/// Microseconds of [`Lane::unfold`] (the lists detached, new host lists
/// given to the title's lists), under the line's lock and not in [`BUSY`].
const UNFOLDING: usize = 11;
/// Microseconds [`Lane::serve`] stood, nothing free to run, while lists
/// before it were still being translated ([`stands_for_lists`]).
const WAIT_LISTS: usize = 12;
/// Of [`BUSY`]: the work for drawing queues (presents with them), compute
/// queues and copy queues ([`busy_by_kind`]).
const BUSY_DIRECT: usize = 13;
const BUSY_COMPUTE: usize = 14;
const BUSY_COPY: usize = 15;
/// Chunks a submission went in before its last ([`chunked`]).
const CHUNKS: usize = 16;

/// How many submissions may be in the line when a submit call returns
/// (`VICTORY_SUBMIT_DEPTH`; 64: about two frames of the title's).
fn runs_most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| number("VICTORY_SUBMIT_DEPTH").unwrap_or(64).max(1))
}

/// How many presents may be in the line when a present call returns
/// (`VICTORY_SUBMIT_FRAMES`; 1: the frame before is sent, this one may not be;
/// 0: both are).
fn frames_most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| number("VICTORY_SUBMIT_FRAMES").unwrap_or(1))
}

fn number(name: &str) -> Option<usize> {
    std::env::var(name).ok()?.trim().parse().ok()
}

thread_local! {
    /// This is the thread that does what is in the line.
    static OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether submissions are prepared by a thread of ours
/// (`VICTORY_ASYNC_SUBMIT=1`; needs flights with the present sent ahead, as
/// the relay has them, and lists cut at their waits).
pub(super) fn on() -> bool {
    // Diagnostics: on and off while the title runs (`crate::ab`).
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_ASYNC_SUBMIT") {
        return on && started();
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        (std::env::var_os("VICTORY_ASYNC_SUBMIT").is_some_and(|v| v == "1") || crate::list::thin::wanted()) && started()
    })
}

/// Whether the line keeps each queue's entries apart (`VICTORY_LINE_BY_QUEUE=1`;
/// off by default: one line for all queues, as before; `VICTORY_AB` can name
/// it, and the entries are moved from one way to the other at the next step).
///
/// What: [`Lane::step`] found each queue's first entry by a walk over the
/// whole line, took entries out of its middle (moving every entry behind
/// them), and took the line's lock four to six times for one entry. Kept by
/// queue, each queue's first entry is the front of its own entries and is
/// taken from there, and the lock is taken two to five times
/// (`Lane::step_by_queue`). The order in which entries are done, what goes
/// along with what, and the marks each is told are the same: the lane's
/// tests run both ways, and one test does 200 random lines both ways and
/// compares what was done and what the line held after each step.
///
/// Why: the independent audit, section 5 item 11 (`g/queue/behind.rs:322-445`
/// and `282` then): "each step of the line locks its state four to six
/// times". The thread that does this is the one that prepares every
/// submission, which occupied 36.0 of 37.7 ms of a frame (the audit's 4.5,
/// M), and the title's threads that put work in the line wait for the same
/// lock.
///
/// Size (D): the line holds up to [`runs_most`] submissions (64 by default)
/// with their waits and signals, so a walk is over up to some hundreds of
/// entries, for each of the 28 to 80 submissions of a frame, and a removal
/// from the middle moves up to that many entries of some hundred bytes each
/// (A). The lock is taken one or two times fewer per entry. Not measured: a
/// microsecond or a few per submission (A), so tenths of a millisecond a
/// frame at most, on that thread.
///
/// Not done, and why: waking on events instead of looking every millisecond
/// while the line stands ([`Lane::serve`]). Every event the layer sees already
/// wakes the line at once: the title's fence signals and every landing
/// (`crate::queue::release_held`), lists translated
/// (`crate::queue::line_moved`), anything put in the line. The millisecond is
/// for what no event tells: values in memory the title's processor writes
/// without a call (a part's wait, `Job::Value`), and fence values, whose
/// memory the console hands to the title.
fn by_queue() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_LINE_BY_QUEUE") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_LINE_BY_QUEUE"))
}

/// The line is about to be left for the way without it: everything in it is
/// done first. (At a present, by the title's thread that submits.)
#[cfg(feature = "diagnostics")]
pub(super) fn leave() {
    LANE.wait_presents(0);
    LANE.drain();
}

/// Starts the thread, once: whether there is one.
fn started() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !crate::host::late_free_present() || !super::cuts() {
            tracing::warn!("VICTORY_ASYNC_SUBMIT=1 needs the relay and lists cut at their waits: submissions are prepared by the thread that makes them");
            return false;
        }
        let worker = || {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
            // SAFETY: this thread's own priority.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
            crate::cores::keep_submit_core("victory-submit");
            OURS.set(true);
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| LANE.serve()));
            if ended.is_err() {
                // Nothing would ever be sent again, and the title's thread
                // would stand at its next present for good.
                crate::host::fail(format_args!("the thread that prepares and sends submissions panicked"));
            }
        };
        match std::thread::Builder::new().name("victory-submit".into()).spawn(worker) {
            Ok(_) => {
                tracing::info!(
                    frames = frames_most(),
                    runs = runs_most(),
                    "submissions are prepared and sent by a thread of ours, not by the thread that submits (VICTORY_ASYNC_SUBMIT=1)"
                );
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "no thread to prepare submissions: the threads that make them do");
                false
            }
        }
    })
}

/// Submissions in the line that the host has not begun
/// (`crate::host::retire` waits for them too).
pub(super) fn queued() -> u64 {
    QUEUED.load(Relaxed)
}

/// Something a queue may stand at moved.
pub(super) fn wake() {
    LANE.wake();
}

/// This thread does work the line waits for.
pub(super) fn no_drain_here() {
    OURS.set(true);
}

/// Before something that has to see the submissions made so far sent: they
/// are, as far as they are free to run. Not on our own thread, which is
/// inside one of them.
pub(super) fn drain() {
    if OURS.get() {
        return;
    }
    let began = Instant::now();
    LANE.drain();
    STATS[DRAINING].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    STATS[DRAINS].fetch_add(1, Relaxed);
}

/// A submission of `lists` to queue `this`.
pub(super) fn submit(this: This, lists: &[This]) {
    let queue = this as usize;
    if crate::list::thin::on() {
        let recordings = crate::list::thin::submitted(lists);
        if recordings.is_empty() {
            return;
        }
        let before = QUEUED.fetch_add(1, Relaxed);
        STATS[DEPTH].fetch_add(before, Relaxed);
        STATS[DEEPEST].fetch_max(before + 1, Relaxed);
        LANE.push(queue, [Job::Lists(queue, recordings)]);
        room(before + 1);
        return;
    }
    let jobs = jobs_of(this, lists);
    let runs = jobs.iter().filter(|j| j.runs()).count() as u64;
    let before = QUEUED.fetch_add(runs, Relaxed);
    STATS[RUNS].fetch_add(runs, Relaxed);
    STATS[DEPTH].fetch_add(before, Relaxed);
    STATS[DEEPEST].fetch_max(before + runs, Relaxed);
    LANE.push(queue, jobs);
    room(before + runs);
}

/// Waits for room in the line, with `queued` submissions in it.
fn room(queued: u64) {
    if queued > runs_most() as u64 {
        let began = Instant::now();
        let _waiting = crate::timeline::span("a submission waits for room in the line");
        LANE.wait_runs(runs_most());
        STATS[ROOM].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    }
}

/// What a submission of `lists` is in the line.
fn jobs_of(this: This, lists: &[This]) -> Vec<Job> {
    let queue = this as usize;
    // In one piece up to the first list that waits for a memory value, as
    // `super::submit_cut` runs them; the rest part by part.
    let first = lists.iter().position(|&l| crate::list::cut_list(l)).unwrap_or(lists.len());
    #[cfg(feature = "diagnostics")]
    crate::capture::op(queue, || {
        let named: Vec<String> = lists
            .iter()
            .map(|&l| match crate::list::host_list(l) {
                Some(h) => format!("{:#x}", std::ptr::from_ref(h) as usize),
                None => format!("title {l:?}"),
            })
            .collect();
        format!(
            "SUBMIT queue kind {} lists {named:?} to the line (the first {first} in one piece)",
            super::queue(this).kind
        )
    });
    let mut jobs: Vec<Job> = Vec::new();
    if first > 0 {
        let (taken, order) = crate::list::detach(&lists[..first]);
        jobs.push(Job::Run(queue, taken, order));
    }
    if first < lists.len() {
        for (waits, taken, order) in crate::list::detach_parts(&lists[first..]) {
            jobs.extend(waits.into_iter().map(|wait| Job::Value(queue, wait)));
            jobs.push(Job::Run(queue, taken, order));
        }
    }
    jobs
}

/// A signal of queue `this`: behind what it has in the line; if that is
/// nothing, behind the flights in the air, or now.
pub(super) fn signal(this: This, fence: This, value: u64) {
    let fence = fence as usize;
    LANE.push_behind(this as usize, false, Job::Signal(fence, value, this as usize), || {
        if !crate::host::late_signal(fence, value, this as usize) {
            crate::fence::set(fence as This, value);
        }
    });
}

/// Queue `this` waits for `fence`: nothing if it has nothing in the line and
/// the fence is there already.
pub(super) fn wait(this: This, fence: This, value: u64) {
    let always = crate::fence::completed(fence) < value;
    LANE.push_behind(this as usize, always, Job::Wait(fence as usize, value), || {});
}

/// A present on queue `this` of `texture`, in the state the lists recorded so
/// far leave it in.
pub(super) fn present(
    this: This,
    texture: Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
    overlay: Option<(std::sync::Arc<crate::resource::HostTexture>, u32)>,
    shown: super::Shown,
) {
    QUEUED.fetch_add(1, Relaxed);
    STATS[PRESENTS].fetch_add(1, Relaxed);
    LANE.push(this as usize, [Job::Present(texture, overlay, shown)]);
    let began = Instant::now();
    let _waiting = crate::timeline::span("a present waits for the one before it to be sent");
    LANE.wait_presents(frames_most());
    STATS[AT_PRESENT].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
}

/// For the frame-rate line; and for `VICTORY_FRAMELOG`: per frame, ms the
/// thread worked, took lists out of the line, stood for lists being
/// translated; the title's threads waited for room and at presents; and
/// what the thread worked by kind of queue.
pub(super) fn line(frames: f64) -> ([f64; 5], [f64; 3]) {
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Relaxed) as f64).collect();
    let ms = |i: usize| s[i] / 1000.0 / frames;
    tracing::info!(
        "submissions prepared by a thread of ours, per frame (VICTORY_ASYNC_SUBMIT): {:.1} in {:.1} presents, {:.1} in the line \
         when one was added (at most {:.0}); that thread worked {:.1} ms, and {:.2} ms more taking translated lists out of the \
         line (under its lock); threads of the title waited {:.1} ms for room in the \
         line, {:.1} ms at presents, {:.1} ms in {:.1} drains; waits not met at a present {:.2}; {:.1} of the \
         submissions were prepared together with the one before them (VICTORY_JOIN_PARTS)",
        s[RUNS] / frames,
        s[PRESENTS] / frames,
        s[DEPTH] / s[RUNS].max(1.0),
        s[DEEPEST],
        ms(BUSY),
        ms(UNFOLDING),
        ms(ROOM),
        ms(AT_PRESENT),
        ms(DRAINING),
        s[DRAINS] / frames,
        s[FORCED] / frames,
        s[JOINED] / frames
    );
    tracing::info!(
        "that thread stood {:.1} ms a frame with nothing free to run while lists before it were being translated; it worked \
         {:.1} ms for drawing queues (presents with them), {:.1} for compute, {:.1} for copy",
        ms(WAIT_LISTS),
        ms(BUSY_DIRECT),
        ms(BUSY_COMPUTE),
        ms(BUSY_COPY)
    );
    if chunked() {
        tracing::info!(
            "submissions went in chunks as their lists were translated (VICTORY_CHUNKED_SEND): {:.1} chunks a frame before their \
             submission's last",
            s[CHUNKS] / frames
        );
    }
    framelog_parts(&s, frames)
}

/// [`line`]'s numbers for `VICTORY_FRAMELOG`, of the counts `s` (in
/// [`STATS`]'s order, microseconds) over `frames`: ms a frame.
fn framelog_parts(s: &[f64], frames: f64) -> ([f64; 5], [f64; 3]) {
    let ms = |i: usize| s[i] / 1000.0 / frames;
    ([ms(BUSY), ms(UNFOLDING), ms(WAIT_LISTS), ms(ROOM), ms(AT_PRESENT)], [ms(BUSY_DIRECT), ms(BUSY_COMPUTE), ms(BUSY_COPY)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    type Log = Arc<Mutex<Vec<String>>>;

    /// A job of a test: what it stands at, and what it does.
    enum T {
        /// Stands until the fence has the value.
        Wait(usize, u64),
        Run(&'static str, Log),
        /// Runs once the gate is open: a submission that takes long.
        Slow(&'static str, Log, Arc<(Mutex<bool>, Condvar)>),
        Signal(usize, u64, Log),
        Present(&'static str, Log),
        /// Takes others of its kind, waits that are met, and signals along.
        Group(Vec<&'static str>, Log, Vec<(usize, u64)>),
    }

    impl Work for T {
        type Ask = (usize, u64);
        fn ask(&self) -> Option<(usize, u64)> {
            match self {
                &T::Wait(fence, value) => Some((fence, value)),
                _ => None,
            }
        }
        fn met(ask: &(usize, u64)) -> bool {
            crate::fence::completed(ask.0 as This) >= ask.1
        }
        fn shows(&self) -> bool {
            matches!(self, T::Present(..))
        }
        fn runs(&self) -> bool {
            matches!(self, T::Run(..) | T::Slow(..) | T::Group(..))
        }
        fn take_along(&mut self, next: T) -> Result<bool, T> {
            let T::Group(names, _, signals) = self else {
                return Err(next);
            };
            match next {
                T::Group(more, ..) if names.len() < 3 => {
                    names.extend(more);
                    Ok(true)
                }
                T::Wait(f, v) if crate::fence::completed(f as This) >= v || signals.contains(&(f, v)) => Ok(false),
                T::Signal(f, v, _) => {
                    signals.push((f, v));
                    Ok(false)
                }
                other => Err(other),
            }
        }
        fn go(self, forced: bool) {
            match self {
                T::Wait(..) => {
                    if forced {
                        FORCED_HERE.with(|f| f.set(f.get() + 1));
                    }
                }
                T::Run(name, log) | T::Present(name, log) => log.lock().unwrap().push(name.into()),
                T::Slow(name, log, gate) => {
                    let mut open = gate.0.lock().unwrap();
                    while !*open {
                        open = gate.1.wait(open).unwrap();
                    }
                    log.lock().unwrap().push(name.into());
                }
                T::Signal(fence, value, log) => {
                    log.lock().unwrap().push(format!("signal {value}"));
                    crate::fence::set(fence as This, value);
                }
                T::Group(names, log, signals) => {
                    log.lock().unwrap().push(names.join("+"));
                    for (fence, value) in signals {
                        crate::fence::set(fence as This, value);
                    }
                }
            }
        }
        fn mark_now() -> u64 {
            NOW.get()
        }
        fn mark_later() -> u64 {
            LATER.get()
        }
        fn marked(&mut self, mark: u64) {
            let name = match self {
                T::Run(name, _) | T::Slow(name, ..) => name.to_string(),
                T::Group(names, ..) => names.join("+"),
                _ => "?".into(),
            };
            MARKS.with(|m| m.borrow_mut().push((name, mark)));
        }
    }

    thread_local! {
        static FORCED_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// What [`Work::mark_now`] and [`Work::mark_later`] give in a test.
        static NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static LATER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// The marks submissions were done with, by name.
        static MARKS: std::cell::RefCell<Vec<(String, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// (Ported from Belobug/VIctory-Belobug-AMD 673be0e.) A submission is
    /// done with the mark taken when it was put in the line, or, behind a
    /// wait of its queue, at least the one taken when that wait went (what
    /// is behind a wait may be written only before it is met); one taken
    /// along with others, the highest of all.
    #[test]
    fn a_submission_needs_what_was_written_before_it_and_its_queues_waits() {
        both(a_submission_needs_what_was_written_before_it_and_its_queues_waits_either_way);
    }

    fn a_submission_needs_what_was_written_before_it_and_its_queues_waits_either_way(by_queue: bool) {
        let lane = Lane::by(by_queue);
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        NOW.set(5);
        lane.push(1, [run("a")]);
        NOW.set(6);
        lane.push(1, [T::Wait(f, 1), run("b")]);
        look(&lane);
        assert_eq!(MARKS.take(), [("a".to_string(), 5)], "b stands at its wait");
        // The wait is met later; what b reads may have been written just
        // before that.
        LATER.set(9);
        crate::fence::set(f as This, 1);
        look(&lane);
        assert_eq!(MARKS.take(), [("b".to_string(), 9)]);
        // Another queue went past no wait; this one did, for good.
        NOW.set(7);
        lane.push(2, [run("c")]);
        NOW.set(3);
        lane.push(1, [run("d")]);
        look(&lane);
        assert_eq!(MARKS.take(), [("c".to_string(), 7), ("d".to_string(), 9)]);
        // Taken along: a met wait between two parts raises them both.
        let part = |name| T::Group(vec![name], log.clone(), Vec::new());
        NOW.set(10);
        LATER.set(12);
        lane.push(3, [part("x"), T::Wait(f, 1), part("y")]);
        look(&lane);
        assert_eq!(MARKS.take(), [("x+y".to_string(), 12)]);
        // A present is no submission: it is told no mark.
        lane.push(3, [T::Present("present", log.clone())]);
        look(&lane);
        assert!(MARKS.take().is_empty());
        assert_eq!(*log.lock().unwrap(), ["a", "b", "c", "d", "x+y", "present"]);
    }

    fn fence() -> usize {
        let mut f = std::ptr::null();
        assert_eq!(crate::fence::create(std::ptr::null(), 0, 0, &crate::fence::FENCE_IIDS[0], &mut f), super::super::S_OK);
        f as usize
    }

    fn value(f: usize) -> u64 {
        crate::fence::completed(f as This)
    }

    fn look<W: Work>(lane: &Lane<W>) {
        let limit = lane.lock().next;
        lane.look(limit);
    }

    /// Runs a test of the line with its entries in one line, then kept by
    /// queue ([`by_queue`]): what it asserts holds both ways.
    fn both(test: fn(bool)) {
        for by_queue in [false, true] {
            test(by_queue);
        }
    }

    /// A queue's order is kept, a wait for another queue's signal holds only
    /// what is behind it on its own queue, and the oldest goes first.
    #[test]
    fn queues_keep_their_order_and_wait_for_each_others_fences() {
        both(queues_keep_their_order_and_wait_for_each_others_fences_either_way);
    }

    fn queues_keep_their_order_and_wait_for_each_others_fences_either_way(by_queue: bool) {
        let lane = Lane::by(by_queue);
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        // The compute queue waits for what the graphics queue signals later.
        lane.push(2, [T::Wait(f, 1), run("compute")]);
        lane.push(1, [run("draw 1")]);
        lane.push_behind(1, false, T::Signal(f, 1, log.clone()), || panic!("the queue is not empty"));
        lane.push(1, [run("draw 2")]);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["draw 1", "signal 1", "compute", "draw 2"]);
        assert_eq!(value(f), 1);
        // Nothing in the line: a signal is at once.
        let mut done = false;
        lane.push_behind(1, false, T::Signal(f, 2, log.clone()), || done = true);
        assert!(done);
    }

    /// A submission takes what follows it in its queue along, up to what it
    /// cannot take, which stays at its place; the counts come out even.
    #[test]
    fn submissions_take_those_behind_them_along() {
        both(submissions_take_those_behind_them_along_either_way);
    }

    fn submissions_take_those_behind_them_along_either_way(by_queue: bool) {
        let lane = Lane::by(by_queue);
        let log: Log = Default::default();
        let f = fence();
        let part = |name| T::Group(vec![name], log.clone(), Vec::new());
        lane.push(1, [part("a"), T::Wait(f, 0), part("b")]);
        lane.push(2, [part("other queue"), T::Wait(f, 1), part("behind a's signal")]);
        lane.push(1, [T::Signal(f, 1, log.clone()), T::Wait(f, 1), part("c"), part("d")]);
        lane.push(1, [T::Wait(f, 9), part("held"), T::Present("present", log.clone()), part("next frame")]);
        // What came after the look was asked for is not touched.
        let limit = lane.lock().next;
        lane.push(1, [part("later")]);
        lane.look(limit);
        assert_eq!(
            *log.lock().unwrap(),
            ["a+b+c", "other queue+behind a's signal", "d", "held", "present", "next frame"],
            "{:?}",
            lane.lock().len()
        );
        look(&lane);
        assert_eq!(log.lock().unwrap().last().unwrap(), "later");
        let state = lane.lock();
        assert_eq!((state.presents, state.runs, state.len()), (0, 0, 0));
    }

    /// A wait that nothing meets holds its queue until a present, which
    /// comes behind everything given before it and before what comes after.
    #[test]
    fn a_present_goes_behind_everything_before_it_met_or_not() {
        both(a_present_goes_behind_everything_before_it_met_or_not_either_way);
    }

    fn a_present_goes_behind_everything_before_it_met_or_not_either_way(by_queue: bool) {
        FORCED_HERE.set(0);
        let lane = Lane::by(by_queue);
        let log: Log = Default::default();
        let f = fence();
        let run = |name| T::Run(name, log.clone());
        lane.push(2, [T::Wait(f, 9), run("held")]);
        lane.push(1, [run("draw")]);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["draw"], "the wait holds its queue and no other");
        lane.push(1, [T::Present("present", log.clone())]);
        lane.push(1, [run("next frame")]);
        lane.push(2, [T::Wait(f, 10), run("held again")]);
        look(&lane);
        assert_eq!(*log.lock().unwrap(), ["draw", "held", "present", "next frame"]);
        assert_eq!(FORCED_HERE.get(), 1);
        // The second wait is met by a signal of the CPU.
        crate::fence::set(f as This, 10);
        look(&lane);
        assert_eq!(log.lock().unwrap().last().unwrap(), "held again");
        assert_eq!(FORCED_HERE.get(), 1);
        let state = lane.lock();
        assert_eq!((state.presents, state.runs, state.len()), (0, 0, 0));
    }

    /// With the thread: a fence behind a submission is not reached before the
    /// submission has been done, presents hold the title back a frame later,
    /// and a drain comes back when everything was done.
    #[test]
    fn the_title_goes_on_and_is_told_in_order() {
        both(the_title_goes_on_and_is_told_in_order_either_way);
    }

    fn the_title_goes_on_and_is_told_in_order_either_way(by_queue: bool) {
        let lane: &'static Lane<T> = Box::leak(Box::new(Lane::by(by_queue)));
        std::thread::spawn(|| lane.serve());
        let log: Log = Default::default();
        let f = fence();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        lane.push(1, [T::Slow("slow", log.clone(), gate.clone())]);
        lane.push_behind(1, false, T::Signal(f, 1, log.clone()), || panic!("behind the submission"));
        lane.push(1, [T::Present("present 1", log.clone())]);
        // One present may be in the line: this returns with it there.
        lane.wait_presents(1);
        assert_eq!(value(f), 0);
        assert!(log.lock().unwrap().is_empty());
        // A fence behind a submission being done (no longer in the line).
        while lane.lock().running.is_none() {
            std::thread::yield_now();
        }
        lane.push(1, [T::Run("second", log.clone())]);
        lane.push(1, [T::Present("present 2", log.clone())]);
        let opener = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                *gate.0.lock().unwrap() = true;
                gate.1.notify_all();
            })
        };
        lane.wait_presents(1);
        assert!(value(f) == 1, "the first frame was done");
        lane.drain();
        assert_eq!(*log.lock().unwrap(), ["slow", "signal 1", "present 1", "second", "present 2"]);
        opener.join().unwrap();
        // A wait the CPU meets without telling anybody; a drain does not
        // stand at it.
        lane.push(1, [T::Wait(f, 5), T::Run("after the wait", log.clone())]);
        lane.drain();
        assert_eq!(log.lock().unwrap().len(), 5);
        lane.wait_runs(0);
        crate::fence::set(f as This, 5);
        while log.lock().unwrap().len() < 6 {
            std::thread::yield_now();
        }
    }

    /// A job of the counters' tests: a submission whose lists are being
    /// translated until its flag is set (it unfolds into one that runs), a
    /// wait for a flag that is not lists, and a submission.
    enum F {
        Lists(Arc<std::sync::atomic::AtomicBool>, Log),
        Wait(Arc<std::sync::atomic::AtomicBool>),
        Run(Log),
    }

    impl Work for F {
        type Ask = Arc<std::sync::atomic::AtomicBool>;
        fn ask(&self) -> Option<Self::Ask> {
            match self {
                F::Lists(flag, _) | F::Wait(flag) => Some(flag.clone()),
                F::Run(_) => None,
            }
        }
        fn met(ask: &Self::Ask) -> bool {
            ask.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn shows(&self) -> bool {
            false
        }
        fn runs(&self) -> bool {
            matches!(self, F::Lists(..) | F::Run(_))
        }
        fn folded(&self) -> bool {
            matches!(self, F::Lists(..))
        }
        fn unfold(self) -> Vec<F> {
            match self {
                F::Lists(_, log) => vec![F::Run(log)],
                other => vec![other],
            }
        }
        fn go(self, _forced: bool) {
            if let F::Run(log) = self {
                log.lock().unwrap().push("ran".into());
            }
        }
    }

    fn flag(set: bool) -> Arc<std::sync::atomic::AtomicBool> {
        Arc::new(std::sync::atomic::AtomicBool::new(set))
    }

    fn entry(number: u64, what: F) -> Entry<F> {
        Entry { number, queue: 1, what, mark: 0 }
    }

    /// It stands for lists only while one of the submissions it holds is
    /// folded with lists not yet translated: not for a wait of another
    /// kind, a submission that runs, or lists that are done.
    #[test]
    fn it_stands_for_lists_only_while_lists_are_being_translated() {
        let log: Log = Default::default();
        let mut items: VecDeque<Entry<F>> = VecDeque::new();
        assert!(!stands_for_lists(&items), "an empty line");
        items.push_back(entry(1, F::Wait(flag(false))));
        items.push_back(entry(2, F::Run(log.clone())));
        assert!(!stands_for_lists(&items), "a wait that is not lists, and a submission");
        items.push_back(entry(3, F::Lists(flag(true), log.clone())));
        assert!(!stands_for_lists(&items), "lists that are done");
        let translating = flag(false);
        items.push_back(entry(4, F::Lists(translating.clone(), log)));
        assert!(stands_for_lists(&items), "lists being translated, behind others");
        translating.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(!stands_for_lists(&items), "the same lists once they are done");
    }

    /// The thread's stand is counted in [`WAIT_LISTS`] while it waits for
    /// lists, and only then: 50 ms at a wait of another kind add nothing,
    /// 50 ms at lists being translated add most of 50 ms. What it does
    /// is as before: the submission runs once its lists are done.
    #[test]
    fn the_line_counts_the_time_it_stands_for_lists() {
        both(the_line_counts_the_time_it_stands_for_lists_either_way);
    }

    fn the_line_counts_the_time_it_stands_for_lists_either_way(by_queue: bool) {
        // (The chunked send's test folds too: one at a time.)
        let _one = FOLDING.lock().unwrap_or_else(|e| e.into_inner());
        let lane: &'static Lane<F> = Box::leak(Box::new(Lane::by(by_queue)));
        std::thread::spawn(|| lane.serve());
        let log: Log = Default::default();
        let at = |s: &AtomicU64| s.load(Relaxed);
        // (Only this test's jobs fold: no other test adds to it.)
        let before = at(&STATS[WAIT_LISTS]);
        let met = flag(false);
        lane.push(1, [F::Wait(met.clone()), F::Run(log.clone())]);
        std::thread::sleep(Duration::from_millis(50));
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(at(&STATS[WAIT_LISTS]), before, "a wait that is not lists is not counted");
        met.store(true, std::sync::atomic::Ordering::SeqCst);
        lane.wake();
        while log.lock().unwrap().is_empty() {
            std::thread::yield_now();
        }
        let done = flag(false);
        lane.push(2, [F::Lists(done.clone(), log.clone())]);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(log.lock().unwrap().len(), 1, "not run before its lists are done");
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        lane.wake();
        while log.lock().unwrap().len() < 2 {
            std::thread::yield_now();
        }
        let stood = at(&STATS[WAIT_LISTS]) - before;
        assert!((25_000..2_000_000).contains(&stood), "stood {stood} us of the 50 ms for lists");
    }

    /// Tests whose lanes stand for lists being translated, which
    /// [`WAIT_LISTS`] counts: one at a time.
    static FOLDING: Mutex<()> = Mutex::new(());

    /// A job of the chunked send's test: a submission whose lists are
    /// translated each when its flag is set, which goes in chunks
    /// ([`ready_prefix`], as `Job::Lists` with the part) or whole (as
    /// without it); and one list's submission.
    enum C {
        Lists(bool, Vec<(Arc<std::sync::atomic::AtomicBool>, &'static str)>, Log),
        Run(&'static str, Log),
    }

    impl Work for C {
        type Ask = (bool, Vec<Arc<std::sync::atomic::AtomicBool>>);
        fn ask(&self) -> Option<Self::Ask> {
            match self {
                C::Lists(chunked, lists, _) => Some((*chunked, lists.iter().map(|l| l.0.clone()).collect())),
                C::Run(..) => None,
            }
        }
        fn met((chunked, flags): &Self::Ask) -> bool {
            let done = |f: &Arc<std::sync::atomic::AtomicBool>| f.load(std::sync::atomic::Ordering::SeqCst);
            if *chunked { flags.first().is_none_or(done) } else { flags.iter().all(done) }
        }
        fn shows(&self) -> bool {
            false
        }
        fn runs(&self) -> bool {
            true
        }
        fn folded(&self) -> bool {
            matches!(self, C::Lists(..))
        }
        fn unfold(self) -> Vec<C> {
            let C::Lists(chunked, mut lists, log) = self else {
                return vec![self];
            };
            let ready = if chunked {
                ready_prefix(lists.iter().map(|l| l.0.load(std::sync::atomic::Ordering::SeqCst))).max(1)
            } else {
                lists.len()
            };
            let rest = lists.split_off(ready.min(lists.len()));
            let mut jobs: Vec<C> = lists.into_iter().map(|(_, name)| C::Run(name, log.clone())).collect();
            if !rest.is_empty() {
                jobs.push(C::Lists(chunked, rest, log));
            }
            jobs
        }
        fn go(self, _forced: bool) {
            if let C::Run(name, log) = self {
                log.lock().unwrap().push(name.into());
            }
        }
    }

    /// Build plan C3: a submission's lists go in chunks as they are translated, each once every list before it is
    /// (the third, translated first, waits for the second), and in their order. Negative control: whole, nothing goes
    /// until every list is translated, and then in the same order.
    #[test]
    fn chunks_go_in_order_when_lists_finish_out_of_order() {
        // (It stands for lists, which the counters' test counts: one at a time.)
        let _one = FOLDING.lock().unwrap_or_else(|e| e.into_inner());
        for chunked in [true, false] {
            let lane: &'static Lane<C> = Box::leak(Box::new(Lane::by(false)));
            std::thread::spawn(|| lane.serve());
            let log: Log = Default::default();
            let flags = [flag(false), flag(false), flag(false)];
            let lists = vec![(flags[0].clone(), "a"), (flags[1].clone(), "b"), (flags[2].clone(), "c")];
            lane.push(1, [C::Lists(chunked, lists, log.clone()), C::Run("after", log.clone())]);
            let set = |i: usize| {
                flags[i].store(true, std::sync::atomic::Ordering::SeqCst);
                lane.wake();
            };
            let settle = || std::thread::sleep(Duration::from_millis(50));
            let ran = || log.lock().unwrap().clone();
            // The third translated first, then the first.
            set(2);
            settle();
            assert!(ran().is_empty(), "nothing before the first list");
            set(0);
            settle();
            if chunked {
                assert_eq!(ran(), ["a"], "the first chunk goes; the third waits for the second");
            } else {
                assert!(ran().is_empty(), "negative control: whole, it waits for every list");
            }
            set(1);
            while ran().len() < 4 {
                std::thread::yield_now();
            }
            assert_eq!(ran(), ["a", "b", "c", "after"], "in the lists' order, then what came behind");
        }
        assert_eq!(ready_prefix([true, true, false, true]), 2);
        assert_eq!(ready_prefix([false, true]), 0);
        assert_eq!(ready_prefix([true; 3]), 3);
    }

    /// Each list type counts its share of the thread's work in a place of
    /// its own, inside [`STATS`] and apart from every other count; other
    /// types count none.
    #[test]
    fn each_queue_kind_counts_in_a_place_of_its_own() {
        let places = [DIRECT_LISTS, COMPUTE_LISTS, COPY_LISTS].map(|k| busy_by_kind(k).unwrap());
        assert_eq!(places, [BUSY_DIRECT, BUSY_COMPUTE, BUSY_COPY]);
        let others =
            [RUNS, PRESENTS, DEPTH, DEEPEST, ROOM, AT_PRESENT, DRAINING, DRAINS, BUSY, FORCED, JOINED, UNFOLDING, WAIT_LISTS, CHUNKS];
        let mut all: Vec<usize> = others.iter().chain(places.iter()).copied().collect();
        assert!(all.iter().all(|&i| i < STATS.len()));
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), STATS.len(), "every count in a place of its own, and every place a count");
        // Bundles and the video types are not queues of the title's here.
        assert!([1, 4, 5, 6, u32::MAX].iter().all(|&k| busy_by_kind(k).is_none()));
    }

    /// The frame log's numbers are the counts' microseconds as ms a frame,
    /// each from its own count.
    #[test]
    fn the_framelog_parts_are_their_counts_per_frame() {
        let s: Vec<f64> = (0..STATS.len()).map(|i| 1000.0 * (i as f64 + 1.0)).collect();
        let (line, kinds) = framelog_parts(&s, 2.0);
        let per = |i: usize| (i as f64 + 1.0) / 2.0;
        assert_eq!(line, [per(BUSY), per(UNFOLDING), per(WAIT_LISTS), per(ROOM), per(AT_PRESENT)]);
        assert_eq!(kinds, [per(BUSY_DIRECT), per(BUSY_COMPUTE), per(BUSY_COPY)]);
    }

    /// What the random lines' test is made of: a flag a job stands at (a value
    /// the CPU or a signal sets).
    type Flag = Arc<std::sync::atomic::AtomicBool>;

    /// A job of the random lines' test: it stands at flags, puts what it does
    /// in the log, takes others along, and may stand for parts not known yet.
    enum R {
        /// Stands at the flag; a forced one is logged.
        Wait(Flag, Log),
        Run(String, Log),
        /// Takes others of its kind (three at most), met waits and signals
        /// along.
        Group(Vec<String>, Log, Vec<(Flag, String)>),
        Signal(Flag, String, Log),
        Present(String, Log),
        /// Stands for its parts until its flag is set.
        Lists(Flag, Vec<R>, String),
    }

    impl R {
        /// What it is, for the order of a line.
        fn tag(&self) -> String {
            match self {
                R::Wait(..) => "wait".into(),
                R::Run(name, _) | R::Signal(_, name, _) | R::Present(name, _) | R::Lists(_, _, name) => name.clone(),
                R::Group(names, ..) => names.join("+"),
            }
        }
    }

    thread_local! {
        /// The marks the random lines' jobs are given, counted up (every
        /// third one a wait is given is 0, which raises nothing).
        static R_NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static R_LATER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    impl Work for R {
        type Ask = Flag;
        fn ask(&self) -> Option<Flag> {
            match self {
                R::Wait(flag, _) | R::Lists(flag, ..) => Some(flag.clone()),
                _ => None,
            }
        }
        fn met(ask: &Flag) -> bool {
            ask.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn shows(&self) -> bool {
            matches!(self, R::Present(..))
        }
        fn runs(&self) -> bool {
            matches!(self, R::Run(..) | R::Group(..) | R::Lists(..))
        }
        fn folded(&self) -> bool {
            matches!(self, R::Lists(..))
        }
        fn unfold(self) -> Vec<R> {
            match self {
                R::Lists(_, parts, _) => parts,
                other => vec![other],
            }
        }
        fn take_along(&mut self, next: R) -> Result<bool, R> {
            let R::Group(names, _, signals) = self else {
                return Err(next);
            };
            match next {
                R::Group(more, ..) if names.len() < 3 => {
                    names.extend(more);
                    Ok(true)
                }
                R::Wait(flag, _) if R::met(&flag) || signals.iter().any(|(s, _)| Arc::ptr_eq(s, &flag)) => Ok(false),
                R::Signal(flag, name, _) => {
                    signals.push((flag, name));
                    Ok(false)
                }
                other => Err(other),
            }
        }
        fn go(self, forced: bool) {
            match self {
                R::Wait(_, log) => log.lock().unwrap().push(format!("a wait went, forced {forced}")),
                R::Lists(..) => {}
                R::Run(name, log) | R::Present(name, log) => {
                    log.lock().unwrap().push(format!("{name} forced {forced}"));
                }
                R::Signal(flag, name, log) => {
                    log.lock().unwrap().push(name);
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                R::Group(names, log, signals) => {
                    let mut log = log.lock().unwrap();
                    log.push(names.join("+"));
                    for (flag, name) in signals {
                        log.push(name);
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            }
        }
        fn mark_now() -> u64 {
            R_NOW.set(R_NOW.get() + 1);
            R_NOW.get()
        }
        fn mark_later() -> u64 {
            R_LATER.set(R_LATER.get() + 1);
            if R_LATER.get().is_multiple_of(3) { 0 } else { 100 + R_LATER.get() }
        }
        fn marked(&mut self, mark: u64) {
            let (tag, log) = match self {
                R::Run(name, log) => (name.clone(), log),
                R::Group(names, log, _) => (names.join("+"), log),
                _ => return,
            };
            log.lock().unwrap().push(format!("{tag} marked {mark}"));
        }
    }

    /// A job of a random line, before it is made: flags by number.
    #[derive(Clone)]
    enum Planned {
        Wait(usize),
        Run,
        Group,
        Signal(usize),
        Present,
        Lists(usize, Vec<Planned>),
    }

    /// What is done to a random line.
    #[derive(Clone)]
    enum Op {
        Push(usize, Vec<Planned>),
        /// `push_behind`, with `always`.
        Behind(usize, bool, Planned),
        /// The CPU sets a flag.
        Set(usize),
        /// A look at all that is in the line.
        Look,
        /// The limit of a later [`Op::LookUpTo`] is taken.
        Limit,
        LookUpTo,
    }

    /// A small generator of numbers (xorshift).
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }

        /// A job; the part of a submission known late (`nested`) is a
        /// submission or a wait, as `jobs_of` makes them.
        fn job(&mut self, flags: usize, nested: bool) -> Planned {
            match self.below(20) {
                0..=5 => Planned::Run,
                6..=10 => Planned::Group,
                11..=13 => Planned::Wait(self.below(flags as u64) as usize),
                _ if nested => Planned::Run,
                14..=16 => Planned::Signal(self.below(flags as u64) as usize),
                17 => Planned::Present,
                _ => {
                    let parts = (0..1 + self.below(3)).map(|_| self.job(flags, true)).collect();
                    Planned::Lists(self.below(flags as u64) as usize, parts)
                }
            }
        }

        fn ops(&mut self, flags: usize, count: usize) -> Vec<Op> {
            (0..count)
                .map(|_| match self.below(20) {
                    0..=7 => {
                        let queue = 1 + self.below(3) as usize;
                        Op::Push(queue, (0..1 + self.below(4)).map(|_| self.job(flags, false)).collect())
                    }
                    8..=9 => {
                        let queue = 1 + self.below(3) as usize;
                        let flag = self.below(flags as u64) as usize;
                        let job = if self.below(2) == 0 { Planned::Signal(flag) } else { Planned::Wait(flag) };
                        Op::Behind(queue, self.below(2) == 0, job)
                    }
                    10..=12 => Op::Set(self.below(flags as u64) as usize),
                    13..=16 => Op::Look,
                    17 => Op::Limit,
                    _ => Op::LookUpTo,
                })
                .collect()
        }
    }

    /// Does `ops` on a line kept one way: the log of what was done, and what
    /// the line held after each step (presents, submissions, entries).
    fn random_line(ops: &[Op], flags: usize, by_queue: bool) -> (Vec<String>, Vec<(usize, usize, usize)>) {
        R_NOW.set(0);
        R_LATER.set(0);
        let lane: Lane<R> = Lane::by(by_queue);
        let log: Log = Default::default();
        let flags: Vec<Flag> = (0..flags).map(|_| flag(false)).collect();
        let mut named = 0;
        let mut make = |job: &Planned| -> R {
            fn made(job: &Planned, flags: &[Flag], log: &Log, named: &mut usize) -> R {
                *named += 1;
                let name = format!("j{named}");
                match job {
                    Planned::Wait(f) => R::Wait(flags[*f].clone(), log.clone()),
                    Planned::Run => R::Run(name, log.clone()),
                    Planned::Group => R::Group(vec![name], log.clone(), Vec::new()),
                    Planned::Signal(f) => R::Signal(flags[*f].clone(), format!("{name} sets {f}"), log.clone()),
                    Planned::Present => R::Present(name, log.clone()),
                    Planned::Lists(f, parts) => {
                        let parts = parts.iter().map(|p| made(p, flags, log, named)).collect();
                        R::Lists(flags[*f].clone(), parts, name)
                    }
                }
            }
            made(job, &flags, &log, &mut named)
        };
        let mut held = Vec::new();
        let mut limit = 0;
        for op in ops {
            match op {
                Op::Push(queue, jobs) => {
                    let jobs: Vec<R> = jobs.iter().map(&mut make).collect();
                    lane.push(*queue, jobs);
                }
                Op::Behind(queue, always, job) => {
                    let job = make(job);
                    let now = match &job {
                        R::Signal(flag, name, _) => Some((flag.clone(), name.clone())),
                        _ => None,
                    };
                    lane.push_behind(*queue, *always, job, || {
                        if let Some((flag, name)) = now {
                            log.lock().unwrap().push(format!("{name} at once"));
                            flag.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                    });
                }
                Op::Set(f) => flags[*f].store(true, std::sync::atomic::Ordering::SeqCst),
                Op::Look => look(&lane),
                Op::Limit => limit = lane.lock().next,
                Op::LookUpTo => lane.look(limit),
            }
            let state = lane.lock();
            held.push((state.presents, state.runs, state.len()));
        }
        // Everything set, until the line is empty.
        for flag in &flags {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        for _ in 0..64 {
            look(&lane);
        }
        let state = lane.lock();
        held.push((state.presents, state.runs, state.len()));
        assert_eq!((state.presents, state.runs, state.len()), (0, 0, 0), "the line was left empty");
        drop(state);
        let log = log.lock().unwrap().clone();
        (log, held)
    }

    /// Random lines on several queues, with waits met by the CPU and by
    /// signals, submissions that take others along, presents that force
    /// waits, and submissions whose parts are known late, kept by queue
    /// ([`by_queue`]) and in one line: the same is done in the same order,
    /// with the same marks, and the line holds the same after each step.
    #[test]
    fn a_line_kept_by_queue_does_what_one_line_does() {
        for seed in 1..=200u64 {
            let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let flags = 2 + dice.below(5) as usize;
            let count = 40 + dice.below(120) as usize;
            let ops = dice.ops(flags, count);
            let one = random_line(&ops, flags, false);
            let by = random_line(&ops, flags, true);
            assert!(!one.0.is_empty(), "seed {seed}: something was done");
            assert_eq!(one.0, by.0, "seed {seed}: what was done");
            assert_eq!(one.1, by.1, "seed {seed}: what the line held");
        }
    }

    /// The entries in one line, by number, queue and what they are.
    fn order(state: &State<R>) -> Vec<(u64, usize, String)> {
        state.items.iter().map(|e| (e.number, e.queue, e.what.tag())).collect()
    }

    /// Kept by queue and back in one line, a line is what it was, parts of
    /// one entry that share its number with it; and kept by queue, each
    /// queue's entries are its own in the line's order.
    #[test]
    fn a_line_kept_by_queue_and_back_is_the_same_line() {
        let lane: Lane<R> = Lane::by(false);
        let log: Log = Default::default();
        let run = |name: &str| R::Run(name.into(), log.clone());
        let (stands, translated) = (flag(false), flag(true));
        lane.push(1, [run("a")]);
        lane.push(2, [R::Wait(stands.clone(), log.clone()), run("b")]);
        let parts = vec![R::Wait(stands.clone(), log.clone()), run("part 1"), run("part 2")];
        lane.push(1, [R::Lists(translated, parts, "lists".into())]);
        lane.push(3, [run("c")]);
        lane.push(2, [run("d")]);
        lane.push(1, [run("e")]);
        // The lists unfold, their parts stand at the wait.
        look(&lane);
        let mut state = lane.lock();
        let before = order(&state);
        assert_eq!(
            before.iter().map(|(n, q, t)| format!("{n} {q} {t}")).collect::<Vec<_>>(),
            ["1 2 wait", "2 2 b", "3 1 wait", "3 1 part 1", "3 1 part 2", "5 2 d", "6 1 e"]
        );
        state.keep(true);
        assert!(state.items.is_empty() && state.by_queue);
        assert_eq!(state.len(), before.len());
        for (queue, entries) in &state.queues {
            let theirs: Vec<_> = before.iter().filter(|e| e.1 == *queue).cloned().collect();
            let kept: Vec<_> = entries.iter().map(|e| (e.number, e.queue, e.what.tag())).collect();
            assert_eq!(kept, theirs, "queue {queue}");
        }
        state.keep(false);
        assert_eq!(order(&state), before);
        assert_eq!((state.held, state.by_queue), (0, false));
    }
}
