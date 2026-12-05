//! The event census (`VICTORY_EVENT_CHECK`, diagnostics builds): what the write tracking finds written in an
//! area, against what the events the layer already sees would have named there.
//!
//! **Why** (`notes/TRACKING-COSTS.md` section 3; the audit's design "track the layer-made texture areas by the
//! events the layer sees", stage 0). The costliest tracked memory is memory the layer's own code fills: the
//! textures it makes for views the title places at addresses (harness keys `09742b0729f9249a`,
//! `42f7c1c9b6475ede` and two more), 63.8 ms a frame in the harness, 50.5 of it guarding (M, harness, recorder
//! on). The layer learns of most writes there twice: once as an event it handles itself (a storage request done, a
//! view placed or pages mapped under it, what shaders wrote landed), and again by guarding the blocks and asking
//! which were written. If, for an area, the events named every byte the tracking finds, the area could be tracked
//! by its events alone and never guarded or asked. This census is how to know; nothing here decides anything.
//!
//! **How.** A clock orders everything (the caller's: one counter, read by every event and asking). An event is
//! told after its bytes are in memory, with a stamp. An asking takes its stamp before it asks, and then reports
//! the ranges it asked and the bytes it found written. A byte found written is **named** if an event of a writer
//! the layer sees covered it after the asking before that covered the byte (its stamp is higher than that
//! asking's): a tracker driven by events, which copies what events named since a copy's last asking, would have
//! copied it. Of the bytes not named:
//! - **a title store**: a fault of the title's on the guarded block came since (the title's own store, which is
//!   no event source: the design's backstop answers for it);
//! - **left open**: the guards found the block written at the asking before and did not guard it again (a block
//!   the title writes often rests writable), so they tell it as written whatever happened;
//! - **forgotten**: the census forgot the events kept for it ([`EVENTS_MOST`]);
//! - **none seen**: nothing explains it. Such bytes wait [`WAIT_FRAMES`] presents for an event that covers them
//!   late (**named late**: an event told just after the asking found its bytes, a race of microseconds), and are
//!   counted **never** if none comes. "Never" is the whole question: 0 for an area over long runs says its
//!   writers are all on the list.
//!
//! Bytes the census never saw asked before (its start, or memory first asked now) are **first takes**: nothing to
//! compare.
//!
//! This file is pure (no title memory is read here) and tested on any host; victory-gpu `event_check` feeds it.

use std::collections::BTreeMap;

use crate::flush::Spans;

/// Who changed title memory, as the layer is told of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Writer {
    /// A storage request done: its bytes, at every address that shows its pages.
    Storage,
    /// The kernel wrote title memory for a read the runtime made (the title's file reads, and storage reads to
    /// plain addresses, which are told as storage after).
    FileRead,
    /// What an address shows changed: a view placed, pages mapped or unmapped under it, the other views of a
    /// view split, memory given to the title or freed.
    Remap,
    /// A view the runtime kept in its books alone was made a mapping, at its first touch (the title's store or
    /// read, or ours): everything guarded of it counts as written.
    MadeReal,
    /// What shaders wrote, put into title memory by the layer.
    Landing,
    /// A copy into title memory the layer runs on the processor: the title's buffer copies at submission, values
    /// its lists ask written, textures shaders wrote tiled back.
    LayerCopy,
    /// The title's own store, seen as a fault on a guarded block. No event source.
    TitleStore,
}

/// The writers that are event sources, in the order the counts and the line give them.
pub const NAMED: [Writer; 6] =
    [Writer::Storage, Writer::FileRead, Writer::Remap, Writer::MadeReal, Writer::Landing, Writer::LayerCopy];

impl Writer {
    /// Its place in [`NAMED`]; `None` for the title's stores.
    pub fn named(self) -> Option<usize> {
        NAMED.iter().position(|&w| w == self)
    }

    /// Its place in [`Window::events`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The names of [`NAMED`] in the line, and of the title's stores after them.
const WORDS: [&str; 7] = ["storage", "file reads", "remaps", "views made real", "landings", "layer copies", "title stores"];

/// What one area saw in a window, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Bytes the tracking found written (each asking that found a byte counts it).
    pub found: u64,
    /// Of them, named by an event since the asking before, by writer ([`NAMED`]).
    pub named: [u64; 6],
    /// Not named: a title store faulted there since; the guards left the block open at the asking before;
    /// the events kept were forgotten; nothing seen.
    pub stored: u64,
    pub open: u64,
    pub forgot: u64,
    pub unseen: u64,
    /// Of the bytes nothing explained: named by an event within [`WAIT_FRAMES`] presents after, by writer; and
    /// none came by then. Each byte once however often it was found; what is neither was still waiting at the
    /// window's end, or not followed ([`WAITING_MOST`]).
    pub late: [u64; 6],
    pub never: u64,
    /// Bytes found that the census had never seen asked: nothing to compare.
    pub first: u64,
}

impl Counts {
    /// Bytes named, all writers.
    pub fn named_all(&self) -> u64 {
        self.named.iter().sum()
    }

    /// Bytes found and not named.
    pub fn not_named(&self) -> u64 {
        self.stored + self.open + self.forgot + self.unseen
    }

    /// Bytes named late, all writers.
    pub fn late_all(&self) -> u64 {
        self.late.iter().sum()
    }

    fn add(&mut self, other: &Counts) {
        self.found += other.found;
        for (a, b) in self.named.iter_mut().zip(other.named) {
            *a += b;
        }
        self.stored += other.stored;
        self.open += other.open;
        self.forgot += other.forgot;
        self.unseen += other.unseen;
        for (a, b) in self.late.iter_mut().zip(other.late) {
            *a += b;
        }
        self.never += other.never;
        self.first += other.first;
    }
}

/// A window of the census: what [`Census::take`] gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// By area (the context key the reports name it by). Memory in no area the census covers is not counted.
    pub areas: BTreeMap<u64, Counts>,
    /// Askings reported, in all memory.
    pub askings: u64,
    /// Events told by writer ([`Writer::index`]), in all memory.
    pub events: [u64; 7],
    /// Times the events kept were forgotten ([`EVENTS_MOST`]), and times the askings kept were
    /// ([`ASKED_MOST`]).
    pub forgot: u64,
}

impl Window {
    /// Every area's counts added up.
    pub fn total(&self) -> Counts {
        let mut total = Counts::default();
        for counts in self.areas.values() {
            total.add(counts);
        }
        total
    }
}

/// Presents a byte nothing explained waits for an event that covers it late.
pub const WAIT_FRAMES: u32 = 2;
/// Ranges that wait at once; past it a range is not followed (neither late nor never).
pub const WAITING_MOST: usize = 1 << 16;
/// Event ranges kept (named and title stores together); past it all are forgotten, and what they covered
/// counts as forgotten until it is asked again.
pub const EVENTS_MOST: usize = 1 << 18;
/// Ranges of askings kept; past it all are forgotten, and what is found next is a first take.
pub const ASKED_MOST: usize = 1 << 20;
/// Ranges of forgotten events kept apart; past it they are one range.
pub const FORGOTTEN_MOST: usize = 1 << 20;

/// The census. Stamps come from the caller's clock: an event's is read after its bytes are in memory, an asking's
/// before it asks. They are compared, never made here.
#[derive(Default)]
pub struct Census {
    /// The newest event of a named writer over each byte, kept until an asking that began after it covers the
    /// byte.
    named: Spans<(u64, Writer)>,
    /// The newest title store over each byte, kept the same way.
    stored: Spans<u64>,
    /// The stamp of the last asking that covered each byte.
    asked: Spans<u64>,
    /// Blocks the guards found written and left open at the last asking that covered them.
    open: Spans<()>,
    /// Bytes whose events were forgotten since the last asking that covered them.
    forgotten: Spans<()>,
    /// Bytes nothing explained, waiting for a late event: the area and the frame they were found in.
    waiting: Spans<(u64, u32)>,
    frame: u32,
    window: Window,
}

/// Puts `value` over `[from, to)` of `spans` but where a newer value (by `stamp`) is there already.
fn put_newer<V: Copy + PartialEq>(spans: &mut Spans<V>, from: u64, to: u64, value: V, stamp: impl Fn(&V) -> u64) {
    let old = spans.take(from, to);
    spans.put(from, to, value);
    for (a, b, v) in old {
        if stamp(&v) > stamp(&value) {
            spans.put(a, b, v);
        }
    }
}

/// Takes out of `[from, to)` of `spans` every value older than `begin` (by `stamp`): an asking that began at
/// `begin` covered those bytes, so those values can explain nothing it or a later asking finds.
fn keep_newer<V: Copy + PartialEq>(spans: &mut Spans<V>, from: u64, to: u64, begin: u64, stamp: impl Fn(&V) -> u64) {
    for (a, b, v) in spans.take(from, to) {
        if stamp(&v) > begin {
            spans.put(a, b, v);
        }
    }
}

/// Cuts `[from, to)` out of `left` (ranges apart, in order): the bytes cut.
fn cut(left: &mut Vec<(u64, u64)>, from: u64, to: u64) -> u64 {
    let mut cut = 0;
    let mut out = Vec::with_capacity(left.len() + 1);
    for &(a, b) in left.iter() {
        let (c, d) = (a.max(from), b.min(to));
        if c >= d {
            out.push((a, b));
            continue;
        }
        cut += d - c;
        if a < c {
            out.push((a, c));
        }
        if d < b {
            out.push((d, b));
        }
    }
    *left = out;
    cut
}

impl Census {
    pub fn new() -> Census {
        Census::default()
    }

    fn area(&mut self, key: u64) -> &mut Counts {
        self.window.areas.entry(key).or_default()
    }

    /// `writer` changed `[from, to)`, told at `stamp` (after the bytes were there).
    pub fn event(&mut self, from: u64, to: u64, writer: Writer, stamp: u64) {
        if from >= to {
            return;
        }
        self.window.events[writer.index()] += 1;
        match writer.named() {
            Some(w) => {
                // What waited for these bytes was named late.
                for (a, b, (key, _)) in self.waiting.take(from, to) {
                    self.area(key).late[w] += b - a;
                }
                put_newer(&mut self.named, from, to, (stamp, writer), |v| v.0);
            }
            None => put_newer(&mut self.stored, from, to, stamp, |v| *v),
        }
        if self.named.len() + self.stored.len() > EVENTS_MOST {
            self.forget_events();
        }
    }

    /// Every event kept is forgotten: what they covered counts as forgotten until it is asked again.
    fn forget_events(&mut self) {
        let covered: Vec<(u64, u64)> =
            self.named.all().map(|(a, b, _)| (a, b)).chain(self.stored.all().map(|(a, b, _)| (a, b))).collect();
        for (a, b) in covered {
            self.forgotten.put(a, b, ());
        }
        self.named.clear();
        self.stored.clear();
        // Too many apart: one range from the lowest to the highest (what lies between reads as forgotten too
        // until it is asked again, never as unseen).
        if self.forgotten.len() > FORGOTTEN_MOST {
            let low = self.forgotten.all().next().map(|(a, ..)| a);
            let high = self.forgotten.all().last().map(|(_, b, _)| b);
            self.forgotten.clear();
            if let Some((low, high)) = low.zip(high) {
                self.forgotten.put(low, high, ());
            }
        }
        self.window.forgot += 1;
    }

    /// An asking that took its stamp `begin` before it asked: it asked `ranges` (apart), found `found` written
    /// (inside them, each cut by area: `None` where no area the census covers lies), and of what it found the
    /// guards left `left_open` writable.
    pub fn asked(&mut self, begin: u64, ranges: &[(u64, u64)], found: &[(u64, u64, Option<u64>)], left_open: &[(u64, u64)]) {
        self.window.askings += 1;
        for &(from, to, area) in found {
            if let Some(key) = area
                && from < to
            {
                self.judge(from, to, key);
            }
        }
        for &(from, to) in ranges {
            if from >= to {
                continue;
            }
            // Events older than this asking explain nothing found from now on; newer ones (told while it asked)
            // may explain what the next one finds.
            keep_newer(&mut self.named, from, to, begin, |v| v.0);
            keep_newer(&mut self.stored, from, to, begin, |v| *v);
            self.forgotten.take(from, to);
            self.open.take(from, to);
            self.asked.put(from, to, begin);
        }
        for &(from, to) in left_open {
            self.open.put(from, to, ());
        }
        if self.asked.len() > ASKED_MOST {
            self.asked.clear();
            self.open.clear();
            self.window.forgot += 1;
        }
    }

    /// `[from, to)` of area `key` was found written: named, explained otherwise, or waiting.
    fn judge(&mut self, from: u64, to: u64, key: u64) {
        let frame = self.frame;
        let mut counts = Counts { found: to - from, ..Counts::default() };
        let mut first = vec![(from, to)];
        for (c, d, since) in self.asked.pieces(from, to) {
            cut(&mut first, c, d);
            let mut left = vec![(c, d)];
            for (a, b, (stamp, writer)) in self.named.pieces(c, d) {
                if stamp > since
                    && let Some(w) = writer.named()
                {
                    counts.named[w] += cut(&mut left, a, b);
                }
            }
            for (a, b, stamp) in self.stored.pieces(c, d) {
                if stamp > since {
                    counts.stored += cut(&mut left, a, b);
                }
            }
            for (a, b, ()) in self.open.pieces(c, d) {
                counts.open += cut(&mut left, a, b);
            }
            for (a, b, ()) in self.forgotten.pieces(c, d) {
                counts.forgot += cut(&mut left, a, b);
            }
            for (a, b) in left {
                counts.unseen += b - a;
                if self.waiting.len() < WAITING_MOST {
                    self.waiting.put(a, b, (key, frame));
                }
            }
        }
        counts.first = first.iter().map(|&(a, b)| b - a).sum();
        self.area(key).add(&counts);
    }

    /// The title presented: what has waited [`WAIT_FRAMES`] presents for an event was never named.
    pub fn presented(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.waiting.is_empty() {
            return;
        }
        let now = self.frame;
        for (a, b, (key, _)) in self.waiting.take_where(|&(_, found)| now.wrapping_sub(found) >= WAIT_FRAMES) {
            self.area(key).never += b - a;
        }
    }

    /// The window that ends; the next begins empty. (What is kept stays.)
    pub fn take(&mut self) -> Window {
        std::mem::take(&mut self.window)
    }
}

/// Areas a line names; the rest are added up.
pub const LINE_AREAS: usize = 10;

/// The six named counts as the line gives them.
fn six(counts: &[u64; 6]) -> String {
    counts.iter().map(u64::to_string).collect::<Vec<_>>().join("/")
}

/// The log's line on a window: in all, by writer, and by area (those with the most bytes never named first, then
/// the most found; [`LINE_AREAS`] of them). `scope` says what the census covers. Totals of the window, not a
/// frame: the question is whether "never" stays 0.
pub fn line(window: &Window, scope: &str) -> String {
    let t = window.total();
    let events: Vec<String> = WORDS.iter().zip(window.events).map(|(word, n)| format!("{word} {n}")).collect();
    let mut line = format!(
        "bytes the write tracking found written in {scope}, against the events the layer saw, this window \
         (VICTORY_EVENT_CHECK): {} askings; found {}, named {} ({}), not named {} (a title store faulted there \
         {}, left open by the guards {}, events forgotten {}, none seen {}: named within {} frames after {} ({}), \
         never {}), first takes {}; events told: {}",
        window.askings,
        t.found,
        t.named_all(),
        WORDS.iter().zip(t.named).take(6).map(|(word, n)| format!("{word} {n}")).collect::<Vec<_>>().join(", "),
        t.not_named(),
        t.stored,
        t.open,
        t.forgot,
        t.unseen,
        WAIT_FRAMES,
        t.late_all(),
        six(&t.late),
        t.never,
        t.first,
        events.join(", "),
    );
    if window.forgot > 0 {
        line.push_str(&format!(
            "; NOT COMPLETE: what was kept was forgotten {} times (what it covered reads as forgotten, or as first \
             takes)",
            window.forgot
        ));
    }
    let mut areas: Vec<(u64, Counts)> = window.areas.iter().map(|(&k, &c)| (k, c)).filter(|(_, c)| *c != Counts::default()).collect();
    areas.sort_by_key(|&(key, c)| (std::cmp::Reverse(c.never), std::cmp::Reverse(c.found), key));
    line.push_str(
        "; by area (found, named storage/file reads/remaps/made real/landings/layer copies, not named title \
         store/left open/forgotten/none seen, never, first takes):",
    );
    if areas.is_empty() {
        line.push_str(" none");
    }
    for (key, c) in areas.iter().take(LINE_AREAS) {
        line.push_str(&format!(
            " {key:016x} {} {} {}/{}/{}/{} {} {},",
            c.found,
            six(&c.named),
            c.stored,
            c.open,
            c.forgot,
            c.unseen,
            c.never,
            c.first
        ));
    }
    if areas.len() > LINE_AREAS {
        let rest = &areas[LINE_AREAS..];
        line.push_str(&format!(
            " and {} more areas with {} bytes found, {} not named, {} never",
            rest.len(),
            rest.iter().map(|(_, c)| c.found).sum::<u64>(),
            rest.iter().map(|(_, c)| c.not_named()).sum::<u64>(),
            rest.iter().map(|(_, c)| c.never).sum::<u64>()
        ));
    }
    line.trim_end_matches(',').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny xorshift, seeded.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    const STORAGE: Writer = Writer::Storage;
    const REMAP: Writer = Writer::Remap;
    const LANDING: Writer = Writer::Landing;
    const STORE: Writer = Writer::TitleStore;
    const KEY: u64 = 0x0974_2b07_29f9_249a;

    /// `[from, to)` all in area `KEY`.
    fn ours(from: u64, to: u64) -> (u64, u64, Option<u64>) {
        (from, to, Some(KEY))
    }

    /// The cases by hand: the question the census is for.
    #[test]
    fn named_explained_and_never_by_hand() {
        let block = 0x1_0000u64;
        let at = 0x40_0000u64;
        let mut c = Census::new();
        // The first asking: nothing to compare, all of it a first take.
        c.asked(10, &[(at, at + 4 * block)], &[ours(at, at + block)], &[]);
        assert_eq!(c.take().areas[&KEY], Counts { found: block, first: block, ..Counts::default() });
        // A storage request fills the second block, and the guards find it: named, as storage.
        c.event(at + block, at + 2 * block, STORAGE, 11);
        c.asked(12, &[(at, at + 4 * block)], &[ours(at + block, at + 2 * block)], &[]);
        let mut named = [0; 6];
        named[0] = block;
        assert_eq!(c.take().areas[&KEY], Counts { found: block, named, ..Counts::default() });
        // Found again with no event since: the storage event is older than the asking before (12), so it
        // explains nothing; the bytes wait, and an event two presents later is too late: never.
        c.asked(13, &[(at, at + 4 * block)], &[ours(at + block, at + 2 * block)], &[]);
        c.presented();
        c.presented();
        c.event(at + block, at + 2 * block, STORAGE, 14);
        assert_eq!(c.take().areas[&KEY], Counts { found: block, unseen: block, never: block, ..Counts::default() });
        // A title store faulted on the third block: not named, a title store. The fourth block, left open by
        // the guards at that asking, is found again at the next with nothing told: left open, not unseen.
        c.event(at + 2 * block, at + 3 * block, STORE, 15);
        c.asked(16, &[(at, at + 4 * block)], &[ours(at + 2 * block, at + 4 * block)], &[(at + 3 * block, at + 4 * block)]);
        let counts = c.take().areas[&KEY];
        assert_eq!((counts.stored, counts.unseen), (block, block));
        c.asked(17, &[(at, at + 4 * block)], &[ours(at + 3 * block, at + 4 * block)], &[]);
        assert_eq!(c.take().areas[&KEY], Counts { found: block, open: block, ..Counts::default() });
        // A remap and a storage write over the same bytes since: named by the newer, each byte once.
        c.event(at, at + block, STORAGE, 18);
        c.event(at + block / 2, at + block, REMAP, 19);
        c.asked(20, &[(at, at + 4 * block)], &[ours(at, at + block)], &[]);
        let mut named = [0; 6];
        named[0] = block / 2;
        named[2] = block / 2;
        assert_eq!(c.take().areas[&KEY], Counts { found: block, named, ..Counts::default() });
        // A landing told late (after the asking found its bytes, within two presents): named late, as a landing.
        c.asked(21, &[(at, at + 4 * block)], &[ours(at, at + 64)], &[]);
        c.presented();
        c.event(at, at + 4096, LANDING, 22);
        let mut late = [0; 6];
        late[4] = 64;
        assert_eq!(c.take().areas[&KEY], Counts { found: 64, unseen: 64, late, ..Counts::default() });
        // An event told while an asking asked (stamp above the asking's) explains what the next asking finds:
        // the asking does not take it out.
        c.event(at + block, at + 2 * block, STORAGE, 24);
        c.asked(23, &[(at, at + 4 * block)], &[], &[]);
        c.asked(25, &[(at, at + 4 * block)], &[ours(at + block, at + block + 100)], &[]);
        let mut named = [0; 6];
        named[0] = 100;
        assert_eq!(c.take().areas[&KEY], Counts { found: 100, named, ..Counts::default() });
        // Told out of order (an older stamp after a newer): the newer stands.
        c.event(at, at + block, REMAP, 30);
        c.event(at, at + block, STORAGE, 27);
        c.asked(31, &[(at, at + 4 * block)], &[ours(at, at + block)], &[]);
        let mut named = [0; 6];
        named[2] = block;
        assert_eq!(c.take().areas[&KEY], Counts { found: block, named, ..Counts::default() });
        // Bytes in no area the census covers are not counted, but the asking still stands for them: an event
        // older than it does not explain them once an area is there.
        c.event(0x9000_0000, 0x9001_0000, STORAGE, 32);
        c.asked(33, &[(0x9000_0000, 0x9002_0000)], &[(0x9000_0000, 0x9001_0000, None)], &[]);
        let window = c.take();
        assert!(window.areas.is_empty());
        assert_eq!((window.askings, window.events[STORAGE.index()]), (1, 1));
        c.asked(34, &[(0x9000_0000, 0x9002_0000)], &[(0x9000_0000, 0x9001_0000, Some(7))], &[]);
        assert_eq!(c.take().areas[&7].unseen, 0x1_0000);
    }

    /// More events than are kept: all forgotten, and what they covered reads as forgotten (not as never) until
    /// an asking covers it again; the window says so.
    #[test]
    fn forgotten_events_are_not_read_as_never() {
        let mut c = Census::new();
        c.asked(1, &[(0, 1 << 40)], &[], &[]);
        for i in 0..=EVENTS_MOST as u64 {
            c.event(i * 0x2_0000, i * 0x2_0000 + 0x1_0000, STORAGE, 2 + i);
        }
        let stamp = 10 + EVENTS_MOST as u64;
        c.asked(stamp, &[(0, 1 << 40)], &[ours(0x2_0000, 0x3_0000)], &[]);
        c.presented();
        c.presented();
        let window = c.take();
        assert_eq!(window.forgot, 1);
        assert_eq!(window.areas[&KEY], Counts { found: 0x1_0000, forgot: 0x1_0000, ..Counts::default() });
        // Asked again: forgotten no more.
        c.asked(stamp + 1, &[(0, 1 << 40)], &[ours(0x2_0000, 0x3_0000)], &[]);
        assert_eq!(c.take().areas[&KEY].unseen, 0x1_0000);
    }

    /// The census in its plain form: per byte the newest named event, the newest title store, the last asking,
    /// whether left open or forgotten, what waits; every count made a byte at a time.
    struct Plain {
        named: Vec<Option<(u64, Writer)>>,
        stored: Vec<Option<u64>>,
        asked: Vec<Option<u64>>,
        open: Vec<bool>,
        waiting: Vec<Option<(u64, u32)>>,
        frame: u32,
        window: Window,
    }

    impl Plain {
        fn new(n: usize) -> Plain {
            Plain {
                named: vec![None; n],
                stored: vec![None; n],
                asked: vec![None; n],
                open: vec![false; n],
                waiting: vec![None; n],
                frame: 0,
                window: Window::default(),
            }
        }

        fn counts(&mut self, key: u64) -> &mut Counts {
            self.window.areas.entry(key).or_default()
        }

        fn event(&mut self, from: u64, to: u64, writer: Writer, stamp: u64) {
            if from >= to {
                return;
            }
            self.window.events[writer.index()] += 1;
            for at in from as usize..to as usize {
                match writer.named() {
                    Some(w) => {
                        if let Some((key, _)) = self.waiting[at].take() {
                            self.counts(key).late[w] += 1;
                        }
                        if self.named[at].is_none_or(|(s, _)| s <= stamp) {
                            self.named[at] = Some((stamp, writer));
                        }
                    }
                    None => {
                        if self.stored[at].is_none_or(|s| s <= stamp) {
                            self.stored[at] = Some(stamp);
                        }
                    }
                }
            }
        }

        fn asked(&mut self, begin: u64, ranges: &[(u64, u64)], found: &[(u64, u64, Option<u64>)], open: &[(u64, u64)]) {
            self.window.askings += 1;
            let frame = self.frame;
            for &(from, to, area) in found {
                let Some(key) = area else { continue };
                for at in from as usize..to as usize {
                    let since = self.asked[at];
                    let (named, stored, left, waiting) = (self.named[at], self.stored[at], self.open[at], self.waiting[at]);
                    let counts = self.counts(key);
                    counts.found += 1;
                    let Some(since) = since else {
                        counts.first += 1;
                        continue;
                    };
                    match named {
                        Some((s, w)) if s > since => counts.named[w.named().unwrap()] += 1,
                        _ if stored.is_some_and(|s| s > since) => counts.stored += 1,
                        _ if left => counts.open += 1,
                        _ => {
                            counts.unseen += 1;
                            let _ = waiting;
                            self.waiting[at] = Some((key, frame));
                        }
                    }
                }
            }
            for &(from, to) in ranges {
                for at in from as usize..to as usize {
                    if self.named[at].is_some_and(|(s, _)| s <= begin) {
                        self.named[at] = None;
                    }
                    if self.stored[at].is_some_and(|s| s <= begin) {
                        self.stored[at] = None;
                    }
                    self.open[at] = false;
                    self.asked[at] = Some(begin);
                }
            }
            for &(from, to) in open {
                self.open[from as usize..to as usize].fill(true);
            }
        }

        fn presented(&mut self) {
            self.frame += 1;
            for at in 0..self.waiting.len() {
                if let Some((key, found)) = self.waiting[at]
                    && self.frame - found >= WAIT_FRAMES
                {
                    self.waiting[at] = None;
                    self.counts(key).never += 1;
                }
            }
        }
    }

    /// A window without the areas nothing was counted for.
    fn counted(mut window: Window) -> Window {
        window.areas.retain(|_, c| *c != Counts::default());
        window
    }

    /// `[from, to)` by area, from the plain map: in order, without gaps.
    fn area_pieces(area: &[Option<u64>], from: u64, to: u64) -> Vec<(u64, u64, Option<u64>)> {
        let mut out: Vec<(u64, u64, Option<u64>)> = Vec::new();
        for at in from..to {
            let here = area[at as usize];
            match out.last_mut() {
                Some((_, end, a)) if *a == here => *end = at + 1,
                _ => out.push((at, at + 1, here)),
            }
        }
        out
    }

    /// Seeded sessions of events of every writer (stamps told in or a little out of order, as threads tell
    /// them), askings over ranges of a small address space cut into areas (some found written, some of that
    /// left open), presents and window ends: the census counts what the plain form counts, a byte at a time, in
    /// every window. `broken`: the control, a census told of an asking's finding one byte short.
    fn census_against_plain(broken: bool) -> Result<Counts, String> {
        let mut rng = Rng(0x243f_6a88_85a3_08d3);
        let mut all = Counts::default();
        for round in 0..40 {
            const N: u64 = 60_000;
            let mut area: Vec<Option<u64>> = Vec::with_capacity(N as usize);
            while (area.len() as u64) < N {
                let who = match rng.below(4) {
                    0 => None,
                    k => Some(0x4000 + k),
                };
                let len = 1 + rng.below(15_000);
                area.extend(std::iter::repeat_n(who, len.min(N - area.len() as u64) as usize));
            }
            let mut census = Census::new();
            let mut plain = Plain::new(N as usize);
            let spots: Vec<u64> = (0..5).map(|_| rng.below(N - 3000)).collect();
            let mut clock = 1u64;
            for step in 0..500 {
                let spot = spots[rng.below(5) as usize];
                match rng.below(12) {
                    0..=4 => {
                        // A few events, their stamps a little out of the order they are told in (and some equal: the later
                        // told stands, as in the census).
                        for _ in 0..1 + rng.below(3) {
                            let from = spot + rng.below(1500);
                            let to = (from + rng.below(700)).min(N);
                            let writer = [STORAGE, Writer::FileRead, REMAP, Writer::MadeReal, LANDING, Writer::LayerCopy, STORE]
                                [rng.below(7) as usize];
                            clock += 1;
                            let stamp = clock.saturating_sub(rng.below(4));
                            plain.event(from, to, writer, stamp);
                            census.event(from, to, writer, stamp);
                        }
                    }
                    5..=8 => {
                        // An asking of one or two ranges around the spot, some of each found written.
                        clock += 1;
                        let begin = clock.saturating_sub(rng.below(4));
                        let mut ranges = Vec::new();
                        let from = spot + rng.below(500);
                        let to = (from + 1 + rng.below(2000)).min(N);
                        ranges.push((from, to));
                        if rng.below(2) == 0 {
                            let from2 = (to + rng.below(300)).min(N);
                            let to2 = (from2 + rng.below(800)).min(N);
                            if from2 < to2 {
                                ranges.push((from2, to2));
                            }
                        }
                        let mut found = Vec::new();
                        let mut open = Vec::new();
                        for &(a, b) in &ranges {
                            let mut at = a;
                            loop {
                                let c = at + rng.below(300);
                                let d = c + 1 + rng.below(300);
                                if d > b {
                                    break;
                                }
                                found.extend(area_pieces(&area, c, d));
                                if rng.below(4) == 0 {
                                    open.push((c, d));
                                }
                                at = d + 1;
                            }
                        }
                        plain.asked(begin, &ranges, &found, &open);
                        if broken && let Some(last) = found.iter_mut().rev().find(|f| f.2.is_some() && f.1 - f.0 > 1) {
                            last.1 -= 1;
                        }
                        census.asked(begin, &ranges, &found, &open);
                    }
                    9..=10 => {
                        plain.presented();
                        census.presented();
                    }
                    _ => {
                        let (got, want) = (counted(census.take()), counted(std::mem::take(&mut plain.window)));
                        if got != want {
                            return Err(format!("round {round} step {step}: {got:?} is not {want:?}"));
                        }
                        all.add(&got.total());
                    }
                }
            }
            let (got, want) = (counted(census.take()), counted(std::mem::take(&mut plain.window)));
            if got != want {
                return Err(format!("round {round}, the end: {got:?} is not {want:?}"));
            }
            all.add(&got.total());
        }
        Ok(all)
    }

    #[test]
    fn the_census_counts_what_a_byte_at_a_time_counts() {
        let all = census_against_plain(false).unwrap();
        // Every way a byte can be counted came up.
        assert!(all.named.iter().all(|&n| n > 0), "{all:?}");
        assert!(all.late.iter().all(|&n| n > 0), "{all:?}");
        for (what, n) in [("stored", all.stored), ("open", all.open), ("unseen", all.unseen), ("never", all.never), ("first", all.first)] {
            assert!(n > 0, "{what}: {all:?}");
        }
    }

    /// The negative control: a census told one found byte less fails the test above.
    #[test]
    fn a_census_told_a_byte_less_fails_the_test() {
        assert!(census_against_plain(true).is_err());
    }

    /// Writers in the order of the counts: the title's stores are no event source.
    #[test]
    fn the_writers() {
        assert_eq!(NAMED.iter().map(|w| w.named()).collect::<Vec<_>>(), (0..6).map(Some).collect::<Vec<_>>());
        assert_eq!(STORE.named(), None);
        assert_eq!(STORE.index(), 6);
        assert_eq!(NAMED.iter().map(|w| w.index()).collect::<Vec<_>>(), (0..6).collect::<Vec<_>>());
    }

    /// The line as the log has it.
    #[test]
    fn the_line() {
        let mut window = Window::default();
        assert_eq!(
            line(&window, "the layer's texture areas"),
            "bytes the write tracking found written in the layer's texture areas, against the events the layer \
             saw, this window (VICTORY_EVENT_CHECK): 0 askings; found 0, named 0 (storage 0, file reads 0, remaps \
             0, views made real 0, landings 0, layer copies 0), not named 0 (a title store faulted there 0, left \
             open by the guards 0, events forgotten 0, none seen 0: named within 2 frames after 0 (0/0/0/0/0/0), \
             never 0), first takes 0; events told: storage 0, file reads 0, remaps 0, views made real 0, landings \
             0, layer copies 0, title stores 0; by area (found, named storage/file reads/remaps/made real/landings/\
             layer copies, not named title store/left open/forgotten/none seen, never, first takes): none"
        );
        window.askings = 1200;
        window.events = [500, 1, 20, 3, 40, 5, 60];
        window.forgot = 2;
        window.areas.insert(
            0x0974_2b07_29f9_249a,
            Counts { found: 9_000_000, named: [8_000_000, 0, 600_000, 0, 0, 0], stored: 65_536, open: 131_072, forgot: 0, unseen: 203_392, late: [4096, 0, 0, 0, 0, 0], never: 196_608, first: 65_536 },
        );
        window.areas.insert(0x42f7_c1c9_b647_5ede, Counts { found: 65_536, named: [65_536, 0, 0, 0, 0, 0], ..Counts::default() });
        assert_eq!(
            line(&window, "every area"),
            "bytes the write tracking found written in every area, against the events the layer saw, this window \
             (VICTORY_EVENT_CHECK): 1200 askings; found 9065536, named 8665536 (storage 8065536, file reads 0, \
             remaps 600000, views made real 0, landings 0, layer copies 0), not named 400000 (a title store faulted \
             there 65536, left open by the guards 131072, events forgotten 0, none seen 203392: named within 2 \
             frames after 4096 (4096/0/0/0/0/0), never 196608), first takes 65536; events told: storage 500, file \
             reads 1, remaps 20, views made real 3, landings 40, layer copies 5, title stores 60; NOT COMPLETE: what \
             was kept was forgotten 2 times (what it covered reads as forgotten, or as first takes); by area \
             (found, named storage/file reads/remaps/made real/landings/layer copies, not named title store/left \
             open/forgotten/none seen, never, first takes): 09742b0729f9249a 9000000 8000000/0/600000/0/0/0 \
             65536/131072/0/203392 196608 65536, 42f7c1c9b6475ede 65536 65536/0/0/0/0/0 0/0/0/0 0 0"
        );
        // More areas than a line names: the rest added up.
        let mut window = Window::default();
        for key in 0..LINE_AREAS as u64 + 2 {
            window.areas.insert(key + 1, Counts { found: 100, unseen: key, never: key, ..Counts::default() });
        }
        assert!(line(&window, "x").ends_with(" 0000000000000003 100 0/0/0/0/0/0 0/0/0/2 2 0, and 2 more areas with 200 bytes found, 1 not named, 1 never"));
    }
}
