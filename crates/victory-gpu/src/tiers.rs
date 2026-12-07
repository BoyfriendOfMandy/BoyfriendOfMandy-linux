//! Where each class of the title's card-visible memory lives (build plan of 2026-12-06, part A), on one of three
//! tiers:
//!
//! 1. one copy in the card's memory, fed where the title states it wrote (the fed heap, finals, buffer objects, taken
//!    rings, the pager and pieces, and later textures and readback objects);
//! 2. PC memory the card reads in place (`crate::port`'s regions; later other page arrays);
//! 3. today's tracked path (copies brought up to date by asking what changed).
//!
//! A class's tier follows from the switches that already name it ([`tier_from`]); there is no tier variable. A class
//! held for the whole run (the fed heap, the pager) is never demoted while running: the check reports instead
//! (`crate::check`), and the fallback is the run-level switch. Classes that can be demoted ([`Demotion`]) move one
//! range or object at a time, only down, once ([`Book::demote`]).
//!
//! A line every 300 presents gives the tiers, the bytes each class keeps on tier 1 and 2, and the demotions.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// A class of the title's card-visible memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Class {
    /// The graphics heap (174 MiB of constants and the like).
    GraphicsHeap,
    /// Buffers of the write-combined heap the title writes inside its locks.
    WriteCombined,
    /// Buffer objects the processor writes and the card only reads.
    BufferObjects,
    /// Buffers only the card writes (unordered-access and copy destinations, rings).
    CardRings,
    /// The streaming pager's resource maps and the buffers in them.
    Streamed,
    /// Textures and their mip levels.
    Textures,
    /// Textures and buffers the card writes and the processor reads.
    Readbacks,
    /// Other arrays of physical pages the title maps.
    PageArrays,
}

/// Every class, in the order of the line.
pub(crate) const CLASSES: [Class; 8] = [
    Class::GraphicsHeap,
    Class::WriteCombined,
    Class::BufferObjects,
    Class::CardRings,
    Class::Streamed,
    Class::Textures,
    Class::Readbacks,
    Class::PageArrays,
];

/// How a class may be demoted while the title runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Demotion {
    /// Not at all: held for the run.
    Never,
    /// A range or object from tier 1 to tier 3.
    OneToThree,
    /// An array from tier 2 to tier 3.
    TwoToThree,
}

impl Class {
    /// Its name in the line.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Class::GraphicsHeap => "graphics heap",
            Class::WriteCombined => "write-combined",
            Class::BufferObjects => "buffer objects",
            Class::CardRings => "card rings",
            Class::Streamed => "streamed",
            Class::Textures => "textures",
            Class::Readbacks => "readbacks",
            Class::PageArrays => "page arrays",
        }
    }

    /// The part that puts it on tier 1, if any.
    pub(crate) fn tier1_part(self) -> Option<&'static str> {
        match self {
            Class::GraphicsHeap => Some("VICTORY_HEAP_FEED"),
            Class::WriteCombined => Some("VICTORY_FINALS"),
            Class::BufferObjects => Some("VICTORY_BUFOBJ"),
            Class::CardRings => Some("VICTORY_TAKEN_RINGS"),
            Class::Streamed => Some("VICTORY_PAGER"),
            Class::Textures => Some("VICTORY_TEXTURES"),
            Class::Readbacks => Some("VICTORY_COPYBACK"),
            Class::PageArrays => None,
        }
    }

    /// The switch that puts it on tier 2, if any.
    pub(crate) fn tier2_switch(self) -> Option<&'static str> {
        match self {
            Class::GraphicsHeap => Some("VICTORY_PORT_CONSTANTS"),
            Class::PageArrays => Some("VICTORY_IN_PLACE_PAGES"),
            _ => None,
        }
    }

    /// How it may be demoted while the title runs.
    pub(crate) fn demotion(self) -> Demotion {
        match self {
            Class::WriteCombined | Class::BufferObjects => Demotion::OneToThree,
            Class::PageArrays => Demotion::TwoToThree,
            _ => Demotion::Never,
        }
    }

    fn index(self) -> usize {
        CLASSES.iter().position(|c| *c == self).unwrap_or(0)
    }
}

/// A class's tier from whether its tier 1 part and its tier 2 switch are on: tier 1 if its part is, else tier 2 if
/// its switch is, else tier 3.
pub(crate) fn tier_from(class: Class, part_on: bool, tier2_on: bool) -> u8 {
    if class.tier1_part().is_some() && part_on {
        1
    } else if class.tier2_switch().is_some() && tier2_on {
        2
    } else {
        3
    }
}

/// A tier 2 switch's value: `VICTORY_PORT_CONSTANTS` is on at `1` as `crate::port` reads it; the build plan's
/// `VICTORY_IN_PLACE_PAGES` is a part ([`crate::switch::part`]).
fn tier2_on(name: &str) -> bool {
    if name == "VICTORY_PORT_CONSTANTS" {
        std::env::var("VICTORY_PORT_CONSTANTS").is_ok_and(|v| v.trim() == "1")
    } else {
        crate::switch::part(name)
    }
}

/// The tier of `class` for this run, read once.
pub(crate) fn tier(class: Class) -> u8 {
    static TIERS: OnceLock<[u8; 8]> = OnceLock::new();
    TIERS.get_or_init(|| {
        CLASSES.map(|c| {
            let part = c.tier1_part().is_some_and(crate::switch::part);
            let two = c.tier2_switch().is_some_and(tier2_on);
            tier_from(c, part, two)
        })
    })[class.index()]
}

/// The demotions made, by class and key (a range's start, an object's address, an array's first page).
#[derive(Default)]
pub(crate) struct Book {
    demoted: HashSet<(Class, u64)>,
    /// Demotions made, by class.
    made: [u64; 8],
    /// Demotions the class's rule refused, by class.
    refused: [u64; 8],
}

impl Book {
    /// Demotes `key` of `class`, whose tier for the run is `tier`, if the class may be demoted from that tier and it
    /// was not already: whether it was demoted now.
    pub(crate) fn demote(&mut self, class: Class, tier: u8, key: u64) -> bool {
        let allowed = match class.demotion() {
            Demotion::Never => false,
            Demotion::OneToThree => tier == 1,
            Demotion::TwoToThree => tier == 2,
        };
        if !allowed {
            self.refused[class.index()] += 1;
            return false;
        }
        if !self.demoted.insert((class, key)) {
            return false;
        }
        self.made[class.index()] += 1;
        true
    }

    /// The tier of `key` of `class`, whose tier for the run is `tier`: 3 once demoted.
    pub(crate) fn tier_of(&self, class: Class, tier: u8, key: u64) -> u8 {
        if self.demoted.contains(&(class, key)) { 3 } else { tier }
    }
}

fn book() -> std::sync::MutexGuard<'static, Book> {
    static BOOK: OnceLock<Mutex<Book>> = OnceLock::new();
    BOOK.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a key of each class was ever demoted: until one is, [`tier_of`] answers without the book's lock (binds ask
/// it, through the address map: `crate::addrmap::tier_now`).
static DEMOTED: [std::sync::atomic::AtomicBool; 8] = [const { std::sync::atomic::AtomicBool::new(false) }; 8];

/// Demotes `key` of `class` for the rest of the run, if its class may be demoted from its tier, saying why once per
/// key: whether it was demoted now.
pub(crate) fn demote(class: Class, key: u64, why: &str) -> bool {
    let now = book().demote(class, tier(class), key);
    if now {
        DEMOTED[class.index()].store(true, std::sync::atomic::Ordering::Release);
        tracing::warn!("{} memory at {key:#x} leaves tier {} for the tracked path: {why}", class.name(), tier(class));
    }
    now
}

/// The tier of `key` of `class` now ([`tier`], or 3 once demoted).
pub(crate) fn tier_of(class: Class, key: u64) -> u8 {
    let tier = tier(class);
    let any = || DEMOTED[class.index()].load(std::sync::atomic::Ordering::Acquire);
    if tier == 3 || class.demotion() == Demotion::Never || !any() {
        return tier;
    }
    book().tier_of(class, tier, key)
}

/// Bytes each class keeps on tier 1 and on tier 2 now ([`held`]).
static HELD: [[AtomicI64; 2]; 8] = [const { [const { AtomicI64::new(0) }; 2] }; 8];

/// `bytes` more (or fewer, below zero) of `class` kept on `tier` (1 or 2; anything else is not counted).
pub(crate) fn held(class: Class, tier: u8, bytes: i64) {
    if let 1 | 2 = tier {
        HELD[class.index()][usize::from(tier - 1)].fetch_add(bytes, Relaxed);
    }
}

/// What the frame log's columns of the build plan count over a window (`crate::framelog`): each is taken (and
/// reset) at the window's end, but the bytes held, which are now.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub(crate) enum Count {
    /// Findings of the check (`crate::check`).
    CheckFindings,
    /// Flights told by the relay's short path (C2).
    RelayShort,
    /// Submissions sent to the host compute queue (D5).
    ComputeSubmits,
    /// Indirect executions joined to the one before (D1).
    IndirectMerged,
    /// Barriers left out (D3).
    BarriersElided,
}

static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// `n` more of `what` in this window.
pub(crate) fn count(what: Count, n: u64) {
    COUNTS[what as usize].fetch_add(n, Relaxed);
}

/// The frame log's values of the build plan for a window: MB on tier 1, MB on tier 2, demotions made since the start,
/// then [`Count`]'s counts over the window (taken).
pub(crate) fn window() -> [u64; 8] {
    let mb = |t: usize| (HELD.iter().map(|c| c[t].load(Relaxed).max(0)).sum::<i64>() as u64) >> 20;
    let demotions = book().made.iter().sum();
    let mut out = [mb(0), mb(1), demotions, 0, 0, 0, 0, 0];
    for (i, c) in COUNTS.iter().enumerate() {
        out[3 + i] = c.swap(0, Relaxed);
    }
    out
}

/// Time the build plan's parts take on the submitting thread, for the frame log's lanes
/// (`scripts/bench/lanes.py`): taken (and reset) at each window's end, in ms.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub(crate) enum Spent {
    /// The fed heap's notes drained ahead of a submission (A1).
    FeedDrain,
    /// Sends through the copy queue, straight ones and staged (A2).
    CopySend,
    /// Binding descriptor tables, by today's path or described at the title's fill (B1), summed over the list threads
    /// (timed only while the frame log is written), so the two can be compared.
    Tables,
}

static SPENT_US: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// `what` took the time since `since`.
pub(crate) fn spent(what: Spent, since: std::time::Instant) {
    SPENT_US[what as usize].fetch_add(since.elapsed().as_micros() as u64, Relaxed);
}

/// [`Spent`]'s times over a window, in ms (taken).
pub(crate) fn window_spent() -> [f64; 3] {
    SPENT_US.each_ref().map(|t| t.swap(0, Relaxed) as f64 / 1000.0)
}

/// Presents between lines.
const LINE_PRESENTS: u64 = 300;

/// The line: each class's tier, the MB it keeps on tiers 1 and 2, and its demotions made and refused.
fn line(tiers: &[u8; 8], held: &[[i64; 2]; 8], made: &[u64; 8], refused: &[u64; 8]) -> String {
    let mut out = String::from("memory tiers (build plan, part A):");
    for (i, c) in CLASSES.iter().enumerate() {
        let mb = |b: i64| b.max(0) as f64 / (1 << 20) as f64;
        out.push_str(&format!(
            " {} {} ({:.1} MB on 1, {:.1} MB on 2, {} demoted, {} refused);",
            c.name(),
            tiers[i],
            mb(held[i][0]),
            mb(held[i][1]),
            made[i],
            refused[i]
        ));
    }
    out.pop();
    out
}

/// A present: every 300, the line, when any class is off tier 3.
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    let n = PRESENTS.fetch_add(1, Relaxed) + 1;
    if !n.is_multiple_of(LINE_PRESENTS) {
        return;
    }
    let tiers = CLASSES.map(tier);
    if tiers.iter().all(|t| *t == 3) {
        return;
    }
    let held = std::array::from_fn(|i| [HELD[i][0].load(Relaxed), HELD[i][1].load(Relaxed)]);
    let (made, refused) = {
        let b = book();
        (b.made, b.refused)
    };
    tracing::info!("{}", line(&tiers, &held, &made, &refused));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_is_on_tier_1_with_its_part_else_2_with_its_switch_else_3() {
        for c in CLASSES {
            assert_eq!(tier_from(c, false, false), 3, "{c:?}: today's path");
            let one = tier_from(c, true, true);
            assert_eq!(one, if c.tier1_part().is_some() { 1 } else { 2 }, "{c:?}");
            let two = tier_from(c, false, true);
            assert_eq!(two, if c.tier2_switch().is_some() { 2 } else { 3 }, "{c:?}");
        }
        // The fed heap off with the port's switch on: the graphics heap falls to tier 2 by itself.
        assert_eq!(tier_from(Class::GraphicsHeap, false, true), 2);
        // Page arrays have no tier 1.
        assert_eq!(tier_from(Class::PageArrays, true, false), 3);
    }

    #[test]
    fn only_the_classes_the_rule_names_are_demoted_and_only_down() {
        let mut book = Book::default();
        // Held for the run.
        for c in [Class::GraphicsHeap, Class::CardRings, Class::Streamed, Class::Textures, Class::Readbacks] {
            assert!(!book.demote(c, 1, 0x1000), "{c:?}");
            assert_eq!(book.tier_of(c, 1, 0x1000), 1, "{c:?}");
        }
        assert_eq!(book.refused[Class::GraphicsHeap.index()], 1);
        // From tier 1 to 3, once.
        assert!(book.demote(Class::WriteCombined, 1, 0x1000));
        assert!(!book.demote(Class::WriteCombined, 1, 0x1000), "once");
        assert_eq!(book.tier_of(Class::WriteCombined, 1, 0x1000), 3);
        assert_eq!(book.tier_of(Class::WriteCombined, 1, 0x2000), 1, "another range stays");
        assert!(book.demote(Class::BufferObjects, 1, 0x1000));
        // Not from a tier the rule does not name.
        assert!(!book.demote(Class::WriteCombined, 3, 0x3000), "already on 3");
        assert!(!book.demote(Class::PageArrays, 1, 0x1000), "page arrays have no tier 1");
        assert!(book.demote(Class::PageArrays, 2, 0x1000));
        assert_eq!(book.made, [0, 1, 1, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn the_line_names_every_class() {
        let mut held = [[0i64; 2]; 8];
        held[0][0] = 174 << 20;
        held[7][1] = 3 << 19;
        let text = line(&[1, 1, 3, 3, 1, 3, 3, 2], &held, &[0, 2, 0, 0, 0, 0, 0, 0], &[1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(text.starts_with("memory tiers (build plan, part A): graphics heap 1 (174.0 MB on 1, 0.0 MB on 2, 0 demoted, 1 refused);"));
        assert!(text.contains("write-combined 1 (0.0 MB on 1, 0.0 MB on 2, 2 demoted, 0 refused)"));
        assert!(text.ends_with("page arrays 2 (0.0 MB on 1, 1.5 MB on 2, 0 demoted, 0 refused)"), "{text}");
    }

    #[test]
    fn the_times_are_taken_with_the_window() {
        let long_ago = std::time::Instant::now() - std::time::Duration::from_millis(3);
        spent(Spent::CopySend, long_ago);
        let first = window_spent();
        assert!(first[Spent::CopySend as usize] >= 3.0, "{first:?}");
        assert!(window_spent()[Spent::CopySend as usize] < first[Spent::CopySend as usize], "taken");
    }

    #[test]
    fn the_window_takes_the_counts_and_keeps_the_bytes() {
        held(Class::Streamed, 1, 2 << 20);
        held(Class::Streamed, 3, 5 << 20);
        count(Count::IndirectMerged, 4);
        let first = window();
        assert!(first[0] >= 2, "{first:?}");
        assert!(first[6] >= 4, "{first:?}");
        let second = window();
        assert_eq!(second[0], first[0], "bytes are now, not taken");
        held(Class::Streamed, 1, -(2 << 20));
    }
}
