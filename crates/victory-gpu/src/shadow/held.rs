//! The copies the address map answers for, and the permanent ones (build plan of 2026-12-06, parts B2, A6 and B4).
//!
//! A copy registered here ([`hold`]) is named in the map (`crate::addrmap`) by its number, and found again by that
//! number with no lock ([`Table`]). A bind asks the map before anything else ([`map_first`]); the range's tier now
//! decides what it gets ([`answer_by`]): on tier 1 the copy, on tier 2 the title's memory in place, on tier 3 (a class
//! on today's path, or a range demoted since) nothing, and today's path answers. A copy that is not permanent is held
//! here by a weak reference: one let go is not answered for, and today's path makes another.
//!
//! A permanent copy is one its part keeps for the whole process (the fed graphics heap's, the pieces' buffers). It is
//! held here for good too, and its buffer and its key for `HostList::first_use` are marked: under `VICTORY_PERMANENT`
//! a list neither keeps it nor notes its first use, and a reference to its buffer is let go at once instead of
//! retired behind the submissions, since nothing lets the buffer go while the process runs.

use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed};
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, OnceLock, Weak};

use windows::core::Interface;

use super::Shadow;
use crate::addrmap::{self, Entry};
use crate::tiers::{self, Class};

/// A table of values by keys other than 0, each put in once and read with no lock: open addressing over `N` slots, at
/// most three in four of them used so that a search ends soon. A key once in it stays.
pub(crate) struct Table<T, const N: usize> {
    keys: [AtomicU64; N],
    values: [OnceLock<T>; N],
    /// Slots taken.
    taken: AtomicUsize,
}

/// What [`Table::put`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Put {
    /// The key is in it now, with the value.
    New,
    /// The key was in it already: the value was not put.
    There,
    /// No room: the value was not put.
    Full,
}

impl<T, const N: usize> Table<T, N> {
    pub(crate) const fn new() -> Self {
        Table { keys: [const { AtomicU64::new(0) }; N], values: [const { OnceLock::new() }; N], taken: AtomicUsize::new(0) }
    }

    fn first(key: u64) -> usize {
        (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as usize % N
    }

    /// Puts `value` in under `key` (not 0), unless the key is there or there is no room.
    pub(crate) fn put(&self, key: u64, value: T) -> Put {
        debug_assert_ne!(key, 0);
        let mut at = Self::first(key);
        for _ in 0..N {
            match self.keys[at].load(Acquire) {
                k if k == key => return Put::There,
                0 => {
                    if self.taken.fetch_add(1, Relaxed) >= N / 4 * 3 {
                        self.taken.fetch_sub(1, Relaxed);
                        return Put::Full;
                    }
                    match self.keys[at].compare_exchange(0, key, AcqRel, Acquire) {
                        Ok(_) => {
                            let _ = self.values[at].set(value);
                            return Put::New;
                        }
                        Err(k) => {
                            self.taken.fetch_sub(1, Relaxed);
                            if k == key {
                                return Put::There;
                            }
                        }
                    }
                }
                _ => {}
            }
            at = (at + 1) % N;
        }
        Put::Full
    }

    /// The value under `key`, once it is put in.
    pub(crate) fn get(&self, key: u64) -> Option<&T> {
        if key == 0 || self.taken.load(Relaxed) == 0 {
            return None;
        }
        let mut at = Self::first(key);
        for _ in 0..N {
            match self.keys[at].load(Acquire) {
                0 => return None,
                k if k == key => return self.values[at].get(),
                _ => at = (at + 1) % N,
            }
        }
        None
    }
}

/// How the map's answer is taken (part A6), by the tier of the range holding the ask now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Tier 1: the copy, fed where the title states it wrote.
    Copy,
    /// Tier 2: the title's memory, read in place.
    InPlace,
    /// Tier 3: today's path.
    Today,
}

/// What a range on `tier` is answered with.
pub(crate) fn answer_of(tier: u8) -> Answer {
    match tier {
        1 => Answer::Copy,
        2 => Answer::InPlace,
        _ => Answer::Today,
    }
}

/// The map first, then today's path: `mapped` is asked only with the map `on`, and `today` only if that gives
/// nothing. With the map off, today's path alone, as before.
pub(crate) fn map_first<T>(on: bool, mapped: impl FnOnce() -> Option<T>, today: impl FnOnce() -> Option<T>) -> Option<T> {
    if on && let Some(found) = mapped() {
        return Some(found);
    }
    today()
}

/// What the map answers for an ask the range `found` holds (its start and entry): on the range's tier now (`tier_of`,
/// [`addrmap::tier_with`]), the copy `copy_of` gives for its handle on tier 1, that copy if it is in place
/// (`in_place`) on tier 2, and nothing (today's path) on tier 3, where nothing holds the ask, or where the handle names
/// no copy alive.
pub(crate) fn answer_by<T>(
    found: Option<(u64, Entry)>,
    tier_of: impl FnOnce(Class, u64) -> u8,
    copy_of: impl FnOnce(u64) -> Option<T>,
    in_place: impl FnOnce(&T) -> bool,
) -> Option<T> {
    let (start, entry) = found?;
    match answer_of(addrmap::tier_with(start, &entry, tier_of)) {
        Answer::Copy => copy_of(entry.host),
        Answer::InPlace => copy_of(entry.host).filter(in_place),
        Answer::Today => None,
    }
}

/// What the table holds of a registered copy: the copy, and for a permanent one a hold on it for the process.
struct Held {
    copy: Weak<Shadow>,
    kept: Option<Arc<Shadow>>,
}

/// Registered copies, by number.
static HELD: Table<Held, 4096> = Table::new();

/// Permanent copies' marks: their buffers' interface pointers, and their keys for `HostList::first_use`
/// ([`list_key`]).
static PERMANENT: Table<(), 8192> = Table::new();

/// The bit that marks an entry's handle as a copy's number registered here ([`Entry::host`]): no resource or GPU
/// address has it.
const HELD_TAG: u64 = 1 << 63;

/// The bit a copy's key for `HostList::first_use` carries ([`list_key`]), above any address.
const LIST_TAG: usize = 1 << 62;

/// The key `HostList::first_use` knows a copy by (a copy only the card uses is kept with the list at its first use:
/// `Shadow::refresh`).
pub(crate) fn list_key(copy: &Arc<Shadow>) -> usize {
    LIST_TAG | Arc::as_ptr(copy) as usize
}

/// Whether permanent copies are marked: with `VICTORY_PERMANENT` on, or while `VICTORY_AB` turns it. Read once.
fn marking() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        #[cfg(feature = "diagnostics")]
        if crate::ab::bit("VICTORY_PERMANENT").is_some() {
            return true;
        }
        crate::switch::part("VICTORY_PERMANENT")
    })
}

/// Whether lists and retirement pass permanent copies by (`VICTORY_PERMANENT`, a part of the build plan); with
/// `VICTORY_AB` naming it (diagnostics builds), on and off while the title runs.
pub(crate) fn permanent_on() -> bool {
    crate::larp_part!("VICTORY_PERMANENT")
}

/// What [`hold`] does for a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// Not registered yet: register it.
    Register,
    /// Registered, but the map no longer names its range (a let-go of memory over it, `in_place_let_go`, took the
    /// range out) and the range is not demoted: name it in the map again.
    NameAgain,
    /// Nothing to do.
    Nothing,
}

/// [`Hold`] for a copy registered already or not (`held`), with the map kept or not, its range named in the map now or
/// not, and demoted or not.
fn hold_action(held: bool, map: bool, named: bool, demoted: bool) -> Hold {
    if !held {
        Hold::Register
    } else if map && !named && !demoted {
        Hold::NameAgain
    } else {
        Hold::Nothing
    }
}

/// Registers `copy`, of `class`, in the address map on its class's tier for the run (not when that is 3), if the map
/// is kept or permanent copies are marked. `permanent`: its part keeps it for the whole process, so it is held here for
/// good and marked. Once per copy; a copy found while the table is full (said once) is left as it is. A copy registered
/// already whose range the map no longer names (a let-go of memory over it) is named in it again, unless the range was
/// demoted.
pub(crate) fn hold(copy: &Arc<Shadow>, class: Class, permanent: bool) {
    let (map, marks) = (addrmap::kept(), marking());
    if !map && !marks {
        return;
    }
    let tier = tiers::tier(class);
    if tier == 3 {
        return;
    }
    let held = HELD.get(copy.id()).is_some();
    if held {
        let (start, len) = copy.span();
        let host = HELD_TAG | copy.id();
        let named = !map || addrmap::find(start, len).is_some_and(|(_, entry)| entry.host == host);
        let demoted = tiers::tier_of(class, start) != tier;
        if hold_action(true, map, named, demoted) == Hold::NameAgain {
            let entry = Entry { end: start + len, host, offset: copy.offset(start), class, tier };
            addrmap::insert(start, entry);
        }
        return;
    }
    match HELD.put(copy.id(), Held { copy: Arc::downgrade(copy), kept: permanent.then(|| copy.clone()) }) {
        Put::New => {}
        Put::There => return,
        Put::Full => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!("the address map (VICTORY_ADDR_MAP): no room for more copies; binds of the rest take today's path")
            });
            return;
        }
    }
    if permanent && marks {
        PERMANENT.put(copy.buffer.as_raw() as u64, ());
        PERMANENT.put(list_key(copy) as u64, ());
        // (Lists and slots pass its buffer by from now on: the check of kept slots books it, `crate::check::slots`.)
        if crate::check::on() {
            crate::check::slots::permanent(copy.id(), &copy.buffer);
        }
    }
    if map {
        let (start, len) = copy.span();
        let entry = Entry { end: start + len, host: HELD_TAG | copy.id(), offset: copy.offset(start), class, tier };
        addrmap::insert(start, entry);
    }
}

/// The copy the map names by `host`, if it is one registered here ([`hold`]) and alive.
fn copy_of(host: u64) -> Option<Arc<Shadow>> {
    if host & HELD_TAG == 0 {
        return None;
    }
    let held = HELD.get(host & !HELD_TAG)?;
    held.kept.clone().or_else(|| held.copy.upgrade())
}

/// The copy the map has for `[address, address + len)` ([`answer_by`] with the tiers as they are now); `None`:
/// today's path.
pub(crate) fn mapped(address: u64, len: u64) -> Option<Arc<Shadow>> {
    answer_by(addrmap::find(address, len), tiers::tier_of, copy_of, |copy| copy.in_place())
}

/// `copy` goes (the title released its buffer): if it is registered, the map names it no more.
pub(crate) fn let_go(copy: &Shadow) {
    if HELD.get(copy.id()).is_some() {
        let (start, len) = copy.span();
        addrmap::remove(start, start + len);
    }
}

/// Whether `key`, a copy's key for `HostList::first_use` ([`list_key`]), is a permanent copy's that lists pass by now.
/// Other keys (textures, buffers by their addresses) are never.
pub(crate) fn permanent_key(key: usize) -> bool {
    key & (3 << 62) == LIST_TAG && PERMANENT.get(key as u64).is_some()
}

/// Whether `raw`, a host object's interface pointer, is a permanent copy's buffer.
pub(crate) fn permanent_buffer(raw: usize) -> bool {
    raw & (3 << 62) == 0 && PERMANENT.get(raw as u64).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_finds_what_was_put_in_and_takes_no_more_than_its_room() {
        let table: Table<u32, 16> = Table::new();
        assert_eq!(table.get(5), None, "empty");
        assert_eq!(table.put(5, 50), Put::New);
        assert_eq!(table.put(5, 51), Put::There);
        assert_eq!(table.get(5), Some(&50));
        assert_eq!(table.get(6), None);
        // Three in four slots.
        let mut n = 1;
        for key in 100..200 {
            if table.put(key, key as u32) == Put::Full {
                break;
            }
            n += 1;
        }
        assert_eq!(n, 12);
        for key in 100..111 {
            assert_eq!(table.get(key), Some(&(key as u32)), "{key}");
        }
        assert_eq!(table.get(5), Some(&50));
        assert_eq!(table.get(1000), None, "a search in a full table ends");
    }

    #[test]
    fn keys_put_in_from_threads_at_once_are_each_found() {
        let table: Table<u64, 1024> = Table::new();
        std::thread::scope(|s| {
            for t in 0..8u64 {
                let table = &table;
                s.spawn(move || {
                    for i in 0..80u64 {
                        // Every thread puts the shared keys too: each goes in once.
                        let key = if i.is_multiple_of(4) { 1 + i } else { 1_000 * (t + 1) + i };
                        let put = table.put(key, key);
                        assert_ne!(put, Put::Full);
                    }
                });
            }
        });
        for t in 0..8u64 {
            for i in (0..80u64).filter(|i| !i.is_multiple_of(4)) {
                let key = 1_000 * (t + 1) + i;
                assert_eq!(table.get(key), Some(&key));
            }
        }
        for i in (0..80u64).step_by(4) {
            assert_eq!(table.get(1 + i), Some(&(1 + i)));
        }
        assert_eq!(table.taken.load(Relaxed), 8 * 60 + 20, "each key once");
    }

    /// The map is asked first and its answer stands; without one, and with the map off (where it is not even asked),
    /// today's path answers.
    #[test]
    fn the_map_answers_first_and_today_s_path_after() {
        let today_not_asked = || -> Option<u32> { panic!("today's path asked although the map answered") };
        assert_eq!(map_first(true, || Some(1), today_not_asked), Some(1));
        assert_eq!(map_first(true, || None, || Some(2)), Some(2), "nothing in the map: today's path");
        let map_not_asked = || -> Option<u32> { panic!("the map asked with its switch off") };
        assert_eq!(map_first(false, map_not_asked, || Some(3)), Some(3), "off: today's path, as before");
        assert_eq!(map_first::<u32>(false, map_not_asked, || None), None);
    }

    /// A stand-in copy: its name, and whether it is the title's memory in place.
    type StandIn = (u32, bool);

    /// The map's answers for ranges of each tier, with copies by handle as `hold` registers them.
    struct Setup {
        map: addrmap::Pages,
        copies: Table<StandIn, 64>,
    }

    impl Setup {
        fn new() -> Setup {
            let setup = Setup { map: addrmap::Pages::new(), copies: Table::new() };
            let put = |at: u64, end: u64, class, tier, copy: StandIn| {
                let host = HELD_TAG | u64::from(copy.0);
                setup.copies.put(u64::from(copy.0), copy);
                setup.map.insert(at, Entry { end, host, offset: 0, class, tier });
            };
            put(0x1_0000, 0x9_0000, Class::GraphicsHeap, 1, (1, false));
            put(0x10_0000, 0x18_0000, Class::PageArrays, 2, (2, true));
            put(0x20_0000, 0x21_0000, Class::PageArrays, 2, (3, false));
            put(0x30_0000, 0x31_0000, Class::Readbacks, 3, (4, false));
            put(0x40_0000, 0x41_0000, Class::WriteCombined, 1, (5, false));
            // A range another part registered under a handle of its own.
            setup.map.insert(0x50_0000, Entry { end: 0x51_0000, host: 0x7000, offset: 0, class: Class::Textures, tier: 1 });
            setup
        }

        /// The answer for `[at, at + len)`, the classes' tiers for the run as `run` says, demotions as `book` has them.
        fn answer(&self, at: u64, len: u64, run: impl Fn(Class) -> u8, book: &tiers::Book) -> Option<u32> {
            let copy_of = |host: u64| (host & HELD_TAG != 0).then(|| self.copies.get(host & !HELD_TAG).copied()).flatten();
            answer_by(self.map.find(at, len), |c, k| book.tier_of(c, run(c), k), copy_of, |c: &StandIn| c.1).map(|c| c.0)
        }
    }

    /// Each class on the tier it is registered on, as `VICTORY_ARCH=new` puts them.
    fn as_registered(class: Class) -> u8 {
        match class {
            Class::PageArrays => 2,
            Class::Readbacks => 3,
            _ => 1,
        }
    }

    /// Tier 1 gives the copy, tier 2 the memory in place (a copy that is not in place is not taken for it), tier 3 and
    /// what the map does not hold whole fall through to today's path, as does a handle that names no copy here.
    #[test]
    fn the_tier_decides_what_the_map_answers() {
        let setup = Setup::new();
        let book = tiers::Book::default();
        let answer = |at, len| setup.answer(at, len, as_registered, &book);
        assert_eq!(answer(0x1_0000, 0x100), Some(1), "tier 1: the copy");
        assert_eq!(answer(0x8_ff00, 0x100), Some(1));
        assert_eq!(answer(0x8_ff00, 0x101), None, "past its end: today's path");
        assert_eq!(answer(0x10_8000, 1), Some(2), "tier 2: in place");
        assert_eq!(answer(0x20_0000, 1), None, "tier 2, but no memory in place: today's path");
        assert_eq!(answer(0x30_0000, 1), None, "tier 3: today's path");
        assert_eq!(answer(0x50_0000, 1), None, "a handle of another part's: today's path");
        assert_eq!(answer(0x60_0000, 1), None, "nothing held: today's path");
        // A class on today's path for the run takes it, whatever its ranges were registered on.
        assert_eq!(setup.answer(0x1_0000, 1, |_| 3, &book), None);
    }

    /// A range demoted while the title runs is answered by today's path from its next ask on; other ranges, and
    /// classes held for the run, are not.
    #[test]
    fn a_demotion_mid_run_changes_the_next_lookup() {
        let setup = Setup::new();
        let mut book = tiers::Book::default();
        assert_eq!(setup.answer(0x10_8000, 1, as_registered, &book), Some(2));
        assert_eq!(setup.answer(0x40_0000, 1, as_registered, &book), Some(5));
        assert!(book.demote(Class::PageArrays, 2, 0x10_0000));
        assert_eq!(setup.answer(0x10_8000, 1, as_registered, &book), None, "demoted: today's path");
        assert_eq!(setup.answer(0x40_0000, 1, as_registered, &book), Some(5), "another range stays");
        assert!(book.demote(Class::WriteCombined, 1, 0x40_0000));
        assert_eq!(setup.answer(0x40_0000, 1, as_registered, &book), None);
        // The graphics heap is held for the run: a demotion is refused, and it stays on its tier.
        assert!(!book.demote(Class::GraphicsHeap, 1, 0x1_0000));
        assert_eq!(setup.answer(0x1_0000, 1, as_registered, &book), Some(1));
    }

    /// A copy is registered once; registered, it is named in the map again only when the map lost its range (a let-go
    /// of memory over it) and the range is not demoted. The negative controls: named still, demoted, or the map off,
    /// nothing is done.
    #[test]
    fn a_held_copy_whose_range_was_let_go_is_named_again() {
        assert_eq!(hold_action(false, true, false, false), Hold::Register);
        assert_eq!(hold_action(false, false, false, false), Hold::Register, "marks alone register too");
        assert_eq!(hold_action(true, true, false, false), Hold::NameAgain, "the map lost its range");
        assert_eq!(hold_action(true, true, true, false), Hold::Nothing, "named still");
        assert_eq!(hold_action(true, true, false, true), Hold::Nothing, "demoted: today's path from now on");
        assert_eq!(hold_action(true, false, false, false), Hold::Nothing, "the map off");
    }

    /// Only a key with the copy's mark is taken for a copy's key; only a pointer without it for a buffer.
    #[test]
    fn marks_are_told_apart_by_their_tag() {
        // (Keys no permanent copy has: nothing is marked in these tests' process unless a copy was held.)
        assert!(!permanent_key(LIST_TAG | 0x1000));
        assert!(!permanent_buffer(0x1000));
        assert!(!permanent_key(0x1000), "a texture's key is never a copy's");
        assert!(!permanent_buffer(LIST_TAG | 0x1000), "a list key is never a buffer");
        assert!(!permanent_key(1 << 63 | 0x10), "nor are the keys with the top bit (uploads, memory)");
    }

    /// With every switch off (as these tests run unless asked), nothing is held, marked or registered.
    #[test]
    fn off_nothing_is_held() {
        if addrmap::kept() || marking() {
            return;
        }
        assert!(copy_of(HELD_TAG | 1).is_none());
        assert_eq!(HELD.taken.load(Relaxed), 0);
        assert_eq!(PERMANENT.taken.load(Relaxed), 0);
        assert!(mapped(0x1_0000, 1).is_none());
    }
}
