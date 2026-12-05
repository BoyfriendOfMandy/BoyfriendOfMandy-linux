//! `VICTORY_ASK_GROUP=check` ([`check`]): whether one write-watch asking for
//! the submissions queued together in the line ([`super::behind`]) would have
//! told each of them what its own asking tells it. Only counted: every
//! submission asks, and refreshes, as without the switch.

use std::sync::{Mutex, OnceLock};

use crate::watch::Peeked;

/// Whether the line checks one asking for the submissions queued together
/// against the asking each makes of its own (`VICTORY_ASK_GROUP=check`; off
/// by default). Stage 4a of the submitting stage's restructure (design 2,
/// 2026-12-05): its change 3, "one asking for the submissions that are queued
/// together", leans on the console's rule that the title does not write
/// memory a list reads before that list's fence, harder than the layer does
/// now; the check counts where it would not hold, before anything uses it.
/// The audit's section 4.5 (`g/queue/behind.rs:322-445`; `g/host.rs:8642`,
/// `11061-11209`): an asking and a refresh per submission, where its better
/// structure asks and refreshes once.
///
/// What it does. When the line takes a submission (with those taken along)
/// and no group is under way, the submissions behind it whose lists are
/// known make a group with it, up to the first thing that stands at
/// something (a wait, a memory value, lists being translated or cut at their
/// waits) or shows a frame ([`super::behind`]'s `group_behind`). The write
/// watch is asked about the ranges the later ones' own askings will ask about
/// (`crate::host::asked_spans`), without resetting anything
/// (`crate::watch::peek`): what one asking for the group, made with the
/// first's, would find. When the line takes each of them, before its own
/// asking, the watch is asked so again, and the journal for what askings
/// found since ([`compare`]). A range whose page was written in between
/// counts: one asking for the group would have left that submission the
/// bytes from before the write. Pages written before the first and still
/// written, or found since, are counted apart: the watch keeps one bit a
/// page, so whether they were written again is not known.
///
/// Read in the frame-rate line ([`line`]): per frame and since the start.
/// The design's proof for stage 4b (one asking used): no range written in
/// between over a long run.
///
/// Size of what 4b may save: the submissions' askings, 4.9 ms a frame at the
/// boat (M, session J line 377), less one asking a group. Of the check: two
/// looks at the kernel's watch for each later submission of a group, and a
/// walk of their lists' steps under the line's lock when a group begins (A,
/// not measured: a fraction of a millisecond a frame).
///
/// What it does not see: a write after the line takes a submission and
/// before its own asking (its card steps planned, flights looked at: J:377's
/// "plan", 3.6 ms a frame over all submissions), and memory not asked of the
/// kernel (view memory the guards or the host's scan answer for, memory only
/// the GPU uses, memory whose owner tells its writes: counted as not looked
/// at). A difference may be the title's write or a flight's landing (title
/// memory written by a copy-back): 4b would have to see both.
pub(super) fn check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("VICTORY_ASK_GROUP").ok();
        let on = value.as_deref().is_some_and(|v| v.trim() == "check");
        if !on && value.is_some() {
            tracing::warn!(value, "VICTORY_ASK_GROUP: only its check is built (=check); each submission asks for itself");
        }
        on
    })
}

/// Of one range of a later submission of a group: the pages surely written
/// after the group's first was taken, and those written before it that may
/// have been written again (the watch cannot tell).
#[derive(Debug, Default, PartialEq)]
struct Verdict {
    after: Vec<usize>,
    maybe: Vec<usize>,
}

/// `then`: what the watch said of a range when the group's first submission
/// was taken (pages written since last asked about); `now`: what it says when
/// the submission whose range it is is taken, with the pages an asking found
/// written in between (`found_since`: numbered after the latest asking then).
///
/// A page written now and not then was written in between. So was one
/// written now that an asking found in between (that asking made it clean),
/// and one not written then that an asking found in between. A page written
/// then and written now with no asking between, or found in between, was
/// written before: whether again too, one bit a page cannot tell.
fn compare(then: &Peeked, now: &Peeked) -> Verdict {
    let was = |page: usize| then.written.binary_search(&page).is_ok();
    let found = |page: usize| now.found_since.binary_search(&page).is_ok();
    let mut verdict = Verdict::default();
    for &page in &now.written {
        if !was(page) || found(page) {
            verdict.after.push(page);
        } else {
            verdict.maybe.push(page);
        }
    }
    for &page in now.found_since.iter().filter(|&&p| now.written.binary_search(&p).is_err()) {
        if was(page) {
            verdict.maybe.push(page);
        } else {
            verdict.after.push(page);
        }
    }
    verdict.after.sort_unstable();
    verdict.maybe.sort_unstable();
    verdict
}

/// A submission behind the first of its group.
struct Member {
    /// Its number in the line.
    number: u64,
    /// The ranges its own asking will ask about, and what the watch said of
    /// each when the group began (`None`: not asked of the kernel).
    ranges: Vec<(usize, usize)>,
    then: Vec<Option<Peeked>>,
}

/// A group under way: the latest asking's number when it began, and its
/// later submissions not taken yet.
struct Group {
    since: u64,
    members: Vec<Member>,
}

/// The places of [`Checker`]'s counts (since the last frame-rate line, and
/// since the start): groups begun, later submissions compared, their ranges
/// compared, and of those ranges:
const GROUPS: usize = 0;
const MEMBERS: usize = 1;
const RANGES: usize = 2;
/// Ranges with a page written in between, and those pages.
const DIFFER: usize = 3;
const PAGES: usize = 4;
/// Ranges with no page written in between, but one written before that may
/// have been written again.
const MAYBE: usize = 5;
/// Ranges not asked of the kernel.
const UNSEEN: usize = 6;
const COUNTS: usize = 7;

/// What the check keeps.
#[derive(Default)]
struct Checker {
    group: Option<Group>,
    counts: [u64; COUNTS],
    total: [u64; COUNTS],
}

/// What the watch says of `ranges` without resetting it, with what askings
/// numbered after `since` found: `crate::watch::peek`, or a test's.
type Peek<'a> = dyn FnMut(&[(usize, usize)], Option<u64>) -> (u64, Vec<Option<Peeked>>) + 'a;

/// Submissions behind the one taken that one asking would serve, by their
/// numbers in the line, with the ranges each asks about.
pub(super) type Behind = Vec<(u64, Vec<(usize, usize)>)>;

impl Checker {
    /// The line takes the submissions numbered `numbers` (one, and those
    /// taken along with it) to prepare now. Those of the group under way are
    /// compared; with none of it left, a group begins with them and `behind`
    /// (the submissions behind them one asking would serve, and the ranges
    /// each asks about).
    fn taken(&mut self, numbers: &[u64], behind: impl FnOnce() -> Behind, peek: &mut Peek) {
        let (since, now) = match &mut self.group {
            Some(group) => {
                let (now, rest): (Vec<Member>, Vec<Member>) =
                    std::mem::take(&mut group.members).into_iter().partition(|m| numbers.contains(&m.number));
                group.members = rest;
                (group.since, now)
            }
            None => (0, Vec::new()),
        };
        if self.group.as_ref().is_some_and(|g| g.members.is_empty()) {
            self.group = None;
        }
        for member in now {
            let (_, seen) = peek(&member.ranges, Some(since));
            self.count(MEMBERS, 1);
            for (then, now) in member.then.iter().zip(&seen) {
                let (Some(then), Some(now)) = (then, now) else {
                    self.count(UNSEEN, 1);
                    continue;
                };
                self.count(RANGES, 1);
                let verdict = compare(then, now);
                if !verdict.after.is_empty() {
                    self.count(DIFFER, 1);
                    self.count(PAGES, verdict.after.len() as u64);
                } else if !verdict.maybe.is_empty() {
                    self.count(MAYBE, 1);
                }
            }
        }
        if self.group.is_some() {
            return;
        }
        let behind = behind();
        if behind.is_empty() {
            return;
        }
        let all: Vec<(usize, usize)> = behind.iter().flat_map(|m| m.1.iter().copied()).collect();
        let (since, mut then) = peek(&all, None);
        let mut members = Vec::with_capacity(behind.len());
        for (number, ranges) in behind {
            let rest = then.split_off(ranges.len().min(then.len()));
            members.push(Member { number, ranges, then: std::mem::replace(&mut then, rest) });
        }
        self.group = Some(Group { since, members });
        self.count(GROUPS, 1);
    }

    fn count(&mut self, what: usize, n: u64) {
        self.counts[what] += n;
        self.total[what] += n;
    }
}

static CHECKER: Mutex<Option<Checker>> = Mutex::new(None);

/// [`Checker::taken`] of the line's thread, with the watch's look.
pub(super) fn taken(numbers: &[u64], behind: impl FnOnce() -> Behind) {
    let mut checker = CHECKER.lock().unwrap_or_else(|e| e.into_inner());
    checker.get_or_insert_with(Checker::default).taken(numbers, behind, &mut crate::watch::peek);
}

/// For the frame-rate line, with the check on.
pub(super) fn line(frames: f64) {
    if !check() {
        return;
    }
    let (c, t) = {
        let mut checker = CHECKER.lock().unwrap_or_else(|e| e.into_inner());
        let checker = checker.get_or_insert_with(Checker::default);
        (std::mem::take(&mut checker.counts), checker.total)
    };
    let per = |what: usize| c[what] as f64 / frames.max(1.0);
    tracing::info!(
        "one write-watch asking for the submissions queued together, checked (VICTORY_ASK_GROUP=check), per frame: \
         {:.1} groups of two or more, {:.1} later submissions compared over {:.1} ranges; {:.2} ranges written between \
         the group's first submission and their own ({:.1} pages of 64 KiB), {:.2} written before and maybe again, \
         {:.1} not asked of the kernel; since the start, of {} ranges: {} written in between, {} maybe",
        per(GROUPS),
        per(MEMBERS),
        per(RANGES),
        per(DIFFER),
        per(PAGES),
        per(MAYBE),
        per(UNSEEN),
        t[RANGES],
        t[DIFFER],
        t[MAYBE],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A seeded xorshift.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// A write watch over pages `0..PAGES_IN` as the kernel and the journal
    /// keep it: a bit a page, reset by an asking, which notes the pages it
    /// found under its number; and what was written when, which neither
    /// keeps.
    struct Watch {
        bit: Vec<bool>,
        noted: Vec<u64>,
        asked: u64,
        clock: u64,
        writes: Vec<Vec<u64>>,
    }

    const PAGES_IN: usize = 24;

    impl Watch {
        fn new() -> Watch {
            Watch { bit: vec![false; PAGES_IN], noted: vec![0; PAGES_IN], asked: 0, clock: 0, writes: vec![Vec::new(); PAGES_IN] }
        }

        fn write(&mut self, page: usize) {
            self.clock += 1;
            self.bit[page] = true;
            self.writes[page].push(self.clock);
        }

        /// An asking of pages `[first, last)` (a submission's, or another
        /// thread's).
        fn ask(&mut self, first: usize, last: usize) {
            self.clock += 1;
            self.asked += 1;
            for page in first..last {
                if std::mem::take(&mut self.bit[page]) {
                    self.noted[page] = self.asked;
                }
            }
        }

        /// What `crate::watch::peek` gives: the latest asking's number, and
        /// of each range the pages written and those found after `since`.
        fn peek(&self, ranges: &[(usize, usize)], since: Option<u64>) -> (u64, Vec<Option<Peeked>>) {
            let seen = ranges
                .iter()
                .map(|&(first, last)| {
                    Some(Peeked {
                        written: (first..last).filter(|&p| self.bit[p]).collect(),
                        found_since: since.map_or_else(Vec::new, |since| (first..last).filter(|&p| self.noted[p] > since).collect()),
                    })
                })
                .collect();
            (self.asked, seen)
        }
    }

    /// Over seeded runs of the title's writes and askings of pages (a
    /// submission's or another thread's) between a group's first submission
    /// and a later one: every page [`compare`] says was written in between
    /// was; every page written in between is said to be, or said to be
    /// written before and maybe again; every such page was written before;
    /// and a page is said to be written in between whenever the watch shows
    /// it (written now and not then, or found by an asking in between and
    /// written now or not then).
    #[test]
    fn what_is_said_written_in_between_was() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let (mut after, mut maybe) = (0, 0);
        for _ in 0..4000 {
            let mut watch = Watch::new();
            let range = |rng: &mut Rng| {
                let first = rng.below(PAGES_IN as u64) as usize;
                (first, first + 1 + rng.below((PAGES_IN - first) as u64) as usize)
            };
            let events = |watch: &mut Watch, rng: &mut Rng| {
                for _ in 0..rng.below(12) {
                    if rng.below(3) == 0 {
                        let (first, last) = range(rng);
                        watch.ask(first, last);
                    } else {
                        watch.write(rng.below(PAGES_IN as u64) as usize);
                    }
                }
            };
            events(&mut watch, &mut rng);
            let whole = [(0, PAGES_IN)];
            let (since, then) = watch.peek(&whole, None);
            let began = watch.clock;
            events(&mut watch, &mut rng);
            let (_, now) = watch.peek(&whole, Some(since));
            let verdict = compare(then[0].as_ref().unwrap(), now[0].as_ref().unwrap());
            for page in 0..PAGES_IN {
                let between = watch.writes[page].iter().any(|&w| w > began);
                let before = watch.writes[page].iter().any(|&w| w <= began);
                let (was, is, found) = (then[0].as_ref().unwrap().written.contains(&page), watch.bit[page], watch.noted[page] > since);
                if (is || found) && (!was || found && is) {
                    assert!(verdict.after.contains(&page), "page {page}: written then {was}, now {is}, found since {found}");
                }
                if verdict.after.contains(&page) {
                    assert!(between, "page {page} said written in between, written at {:?} (began {began})", watch.writes[page]);
                    after += 1;
                } else if between {
                    assert!(verdict.maybe.contains(&page), "page {page} written in between and not said so");
                }
                if verdict.maybe.contains(&page) {
                    assert!(before, "page {page} said written before, written at {:?}", watch.writes[page]);
                    maybe += 1;
                }
            }
        }
        assert!(after > 1000 && maybe > 100, "{after} pages written in between, {maybe} maybe");
    }

    /// A line of three submissions taken one after another (the second and
    /// third make a group with the first), with the title's writes, and
    /// askings, between: each range is counted once, as its pages were
    /// written, and the line is not looked at again while the group is under
    /// way; then a submission with nothing behind it begins no group, and the
    /// next with something behind it begins another.
    #[test]
    fn a_synthetic_line_is_counted() {
        let watch = std::cell::RefCell::new(Watch::new());
        let mut peek = |ranges: &[(usize, usize)], since: Option<u64>| watch.borrow().peek(ranges, since);
        let mut checker = Checker::default();
        // Before: pages 2 and 9 written, not asked about since.
        watch.borrow_mut().write(2);
        watch.borrow_mut().write(9);
        // Submission 1 is taken; 2 (pages 0..4 and 8..12) and 3 (pages 4..8
        // and 16..20) are behind it.
        let behind = || vec![(2, vec![(0, 4), (8, 12)]), (3, vec![(4, 8), (16, 20)])];
        checker.taken(&[1], behind, &mut peek);
        assert_eq!(checker.counts[GROUPS], 1);
        // Its own asking (pages 0..12, a range of 1 that holds some of 2's);
        // then the title writes page 3 (of 2's first range) and 17 (of 3's
        // second), and page 9 again.
        watch.borrow_mut().ask(0, 12);
        watch.borrow_mut().write(3);
        watch.borrow_mut().write(17);
        watch.borrow_mut().write(9);
        // 2 is taken: its first range was written in between (3), and so was
        // its second (9, found by 1's asking and written since).
        checker.taken(&[2], || panic!("a group is still under way"), &mut peek);
        assert_eq!((checker.counts[MEMBERS], checker.counts[RANGES], checker.counts[DIFFER], checker.counts[PAGES]), (1, 2, 2, 2));
        // 2's asking; nothing more is written. 3 is taken: of its ranges the
        // second was written in between (17); its first was not. It is the
        // group's last, so a group may begin with it: nothing is behind.
        watch.borrow_mut().ask(0, 12);
        checker.taken(&[3], Vec::new, &mut peek);
        assert_eq!((checker.counts[MEMBERS], checker.counts[RANGES], checker.counts[DIFFER], checker.counts[PAGES]), (2, 4, 3, 3));
        assert_eq!(checker.counts[MAYBE], 0);
        assert!(checker.group.is_none(), "the group is done");
        // Taken with nothing behind it: no group.
        checker.taken(&[4], Vec::new, &mut peek);
        assert!(checker.group.is_none());
        // Page 20 written before the next group and again after it began,
        // with no asking between: maybe.
        watch.borrow_mut().write(20);
        checker.taken(&[5, 6], || vec![(7, vec![(20, 22)])], &mut peek);
        watch.borrow_mut().write(20);
        // 7 comes taken along with 8, which is no member.
        checker.taken(&[8, 7], Vec::new, &mut peek);
        assert_eq!((checker.counts[GROUPS], checker.counts[MEMBERS], checker.counts[DIFFER], checker.counts[MAYBE]), (2, 3, 3, 1));
        assert!(checker.group.is_none());
        assert_eq!(checker.total, checker.counts);
    }

    /// A range not asked of the kernel (`None` from the look) is counted as
    /// not looked at, not compared.
    #[test]
    fn a_range_not_asked_of_the_kernel_is_not_compared() {
        let mut peek = |ranges: &[(usize, usize)], _: Option<u64>| (0, ranges.iter().map(|_| None).collect());
        let mut checker = Checker::default();
        checker.taken(&[1], || vec![(2, vec![(0, 4)])], &mut peek);
        checker.taken(&[2], Vec::new, &mut peek);
        assert_eq!((checker.counts[RANGES], checker.counts[UNSEEN], checker.counts[DIFFER]), (0, 1, 0));
    }
}
