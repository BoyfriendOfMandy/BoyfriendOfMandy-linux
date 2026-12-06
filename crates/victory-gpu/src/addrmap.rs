//! The flat map of title addresses to the copies that live as long as the process (build plan of 2026-12-06, part
//! B2; `VICTORY_ADDR_MAP=1`, or `VICTORY_ARCH=new`): a title address to the host buffer, the offset in it, the class
//! and the tier of the copy that holds it, so a bind finds a tier 1 or tier 2 copy without asking the copies'
//! directory (`crate::shadow`).
//!
//! The parts that make such copies register them here (the pieces and mip levels, the in-place regions, the fed
//! heap's buffer); a bind looks here first. With the switch off every call does nothing and [`lookup`] finds nothing,
//! so the layer works as before.
//!
//! This is the map's type and its plain form: one ordered map under a reader-writer lock. Part B2 replaces its
//! inside with a page-indexed map readers take no lock for, behind the same calls.

use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

use crate::tiers::Class;

/// What a range of title addresses is held by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The range's end (exclusive).
    pub(crate) end: u64,
    /// The host buffer holding it (a handle the registering part understands: a resource's address, or a GPU
    /// address).
    pub(crate) host: u64,
    /// Where the range's start lies in the host buffer.
    pub(crate) offset: u64,
    pub(crate) class: Class,
    pub(crate) tier: u8,
}

/// The ranges, by start; none overlap.
#[derive(Default)]
pub(crate) struct Map {
    ranges: BTreeMap<u64, Entry>,
}

impl Map {
    /// `[at, entry.end)` is held as `entry` says, in place of any range it overlaps.
    pub(crate) fn insert(&mut self, at: u64, entry: Entry) {
        if entry.end <= at {
            return;
        }
        self.remove(at, entry.end);
        self.ranges.insert(at, entry);
    }

    /// Every range overlapping `[at, end)` is no longer held.
    pub(crate) fn remove(&mut self, at: u64, end: u64) {
        let overlapping: Vec<u64> =
            self.ranges.range(..end).rev().take_while(|(_, e)| e.end > at).map(|(start, _)| *start).collect();
        for start in overlapping {
            self.ranges.remove(&start);
        }
    }

    /// The range holding all of `[at, at + len)`, if one does, and where `at` lies in its host buffer.
    pub(crate) fn lookup(&self, at: u64, len: u64) -> Option<(Entry, u64)> {
        let (start, entry) = self.ranges.range(..=at).next_back()?;
        (at.saturating_add(len) <= entry.end).then(|| (*entry, entry.offset + (at - start)))
    }
}

/// Whether the map is used (`VICTORY_ADDR_MAP`, a part of the build plan: `crate::switch::part`), read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::part("VICTORY_ADDR_MAP"))
}

fn map() -> &'static RwLock<Map> {
    static MAP: OnceLock<RwLock<Map>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

/// `[at, entry.end)` is held as `entry` says ([`Map::insert`]; nothing with the switch off).
pub(crate) fn insert(at: u64, entry: Entry) {
    if on() {
        map().write().unwrap_or_else(|e| e.into_inner()).insert(at, entry);
    }
}

/// `[at, end)` is no longer held ([`Map::remove`]; nothing with the switch off).
pub(crate) fn remove(at: u64, end: u64) {
    if on() {
        map().write().unwrap_or_else(|e| e.into_inner()).remove(at, end);
    }
}

/// What holds `[at, at + len)` ([`Map::lookup`]; nothing with the switch off).
pub(crate) fn lookup(at: u64, len: u64) -> Option<(Entry, u64)> {
    if !on() {
        return None;
    }
    map().read().unwrap_or_else(|e| e.into_inner()).lookup(at, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(end: u64, host: u64) -> Entry {
        Entry { end, host, offset: 0x100, class: Class::Streamed, tier: 1 }
    }

    #[test]
    fn a_range_is_found_inside_and_not_past_its_end() {
        let mut map = Map::default();
        map.insert(0x1000, entry(0x2000, 7));
        assert_eq!(map.lookup(0x1000, 0x1000), Some((entry(0x2000, 7), 0x100)));
        assert_eq!(map.lookup(0x1800, 0x10), Some((entry(0x2000, 7), 0x900)));
        assert_eq!(map.lookup(0x1ff0, 0x20), None, "past its end");
        assert_eq!(map.lookup(0xff0, 0x10), None, "before it");
        assert_eq!(map.lookup(0x2000, 1), None);
    }

    #[test]
    fn a_new_range_replaces_what_it_overlaps() {
        let mut map = Map::default();
        map.insert(0x1000, entry(0x2000, 1));
        map.insert(0x3000, entry(0x4000, 2));
        map.insert(0x1800, entry(0x3800, 3));
        assert_eq!(map.lookup(0x1000, 1), None, "the first one went");
        assert_eq!(map.lookup(0x3900, 1), None, "the second one went");
        assert_eq!(map.lookup(0x2000, 1).map(|(e, _)| e.host), Some(3));
        map.remove(0x2000, 0x2001);
        assert_eq!(map.lookup(0x1800, 1), None);
        // An empty range is no range.
        map.insert(0x5000, entry(0x5000, 4));
        assert_eq!(map.lookup(0x5000, 0), None);
    }

    /// With the switch off (as these tests run unless `VICTORY_ARCH=new` or `VICTORY_ADDR_MAP=1`), the layer's calls
    /// change nothing and find nothing.
    #[test]
    fn off_it_finds_nothing() {
        if on() {
            return;
        }
        insert(0x10_0000, entry(0x20_0000, 9));
        assert_eq!(lookup(0x10_0000, 1), None);
    }
}
