//! Described tables turned into host slots (build plan part B1, `VICTORY_TABLES`): the part of the larp project's
//! `crates/larp-gpu/src/descriptor/stage.rs` and of its `draw.rs` (`SlotTable`, `State::set_table`, `State::stand`,
//! `State::table_lists`) that the table path needs, adapted to this layer (GPL-3.0, as this program is).
//!
//! In larp a described table's list of host slots is built once per fill and read through by the translated
//! programs, which take a slot from the list for each entry. The programs here read a table at its place in the host
//! view heap (`crate::descriptor::host`: the heap keeps the title's order, and a table made afresh lies in a range of
//! dynamic slots of its own), so a described table becomes such a range: made from the table's records by the first
//! draw or dispatch that reads it (`crate::draw`'s `State::tables`, which makes a table afresh as it always did), found
//! again by every later bind of the same description, and bound with one value, the range's place. A table today's
//! path reads in the title's own slots is made a range too, so that its later binds do nothing per entry
//! (`crate::draw` falls back to today's path when the dynamic slots have no room for it).
//!
//! What this module keeps is, per root slot, what describes the table the title last bound there ([`SlotTable`],
//! larp's), and the key the table's records gave for that description ([`Stage::key`]): a table is not written after
//! its fill, so the key found at the first bind of a fill stands for every later bind of it, and those read nothing
//! of the table. A persistent table's key stands while nothing wrote into it (`crate::tablefill::writes`). The key is
//! the one today's path finds at every bind (`crate::draw`'s record hash), so a described table and the same table
//! read by today's path find the same range in a list. With the check (`VICTORY_ARCH_CHECK=1`) a kept key is found
//! again and compared: a table whose records changed under a kept key had a fill the layer was not told of.
//!
//! The descriptions end where the title forgets its tables: at the list's begin and kick (`crate::fillclose`).

use crate::tablefill::{self, Described, Fill, N};

/// Keys kept per root slot: one per count of slots a stage reads of the table (stages read different lengths of one
/// table).
const KEYS: usize = 4;

/// The view table a root slot has, as the title last bound it there: its address, what describes it, and the keys its
/// records gave since (count of slots read, key).
#[derive(Default)]
struct SlotTable {
    table: u64,
    described: Described,
    /// The frame of its description (for the check), and a persistent table's count of writes the keys stand under.
    frame: u64,
    writes: u64,
    keys: Vec<(u32, u64)>,
    /// The entries its layout names (`crate::tablefill::entries`), read once per description when first asked
    /// ([`Stage::entries`]), and whether they were.
    entries: Vec<u32>,
    read: bool,
}

/// What describes the tables a list's root slots have ([`SlotTable`]): graphics, compute.
#[derive(Default)]
pub(crate) struct Stage {
    slots: [Vec<SlotTable>; 2],
}

impl Stage {
    /// The title binds the view table at `handle` at root slot `slot` (of the compute root if `compute`), `fill` being
    /// the fill the binding thread made of it just before (`crate::tablefill::noted`): the slot takes what describes
    /// it ([`tablefill::at_bind`]).
    pub(crate) fn bound(&mut self, compute: bool, slot: u32, handle: u64, fill: Option<Fill>) {
        self.bound_with(compute, slot, handle, fill, crate::frame::current(), tablefill::unfilled);
    }

    /// [`Stage::bound`] in `frame`, with `unfilled` for what describes a table bound with no fill.
    fn bound_with(
        &mut self,
        compute: bool,
        slot: u32,
        handle: u64,
        fill: Option<Fill>,
        frame: u64,
        unfilled: impl FnOnce(u64) -> Described,
    ) {
        let slots = &mut self.slots[usize::from(compute)];
        let s = slot as usize;
        if slots.len() <= s {
            slots.resize_with(s + 1, SlotTable::default);
        }
        let at = &mut slots[s];
        let was = (at.table, at.described);
        let now = tablefill::at_bind(was, handle, fill, unfilled);
        if now != was {
            (at.table, at.described, at.frame, at.writes, at.read) = (now.0, now.1, frame, 0, false);
            at.keys.clear();
        }
        if fill.is_none() && now.1 == Described::None {
            tablefill::check_bound(handle, now.1);
        }
    }

    /// What describes the table at `table` at root slot `slot`, if the title bound that table there (nothing for
    /// another, or none).
    pub(crate) fn described(&self, compute: bool, slot: u8, table: u64) -> Described {
        self.slots[usize::from(compute)]
            .get(usize::from(slot))
            .filter(|s| s.table == table)
            .map_or(Described::None, |s| s.described)
    }

    /// The key of the records of the described table at root slot `slot`, `n` slots of it, which `find` reads (today's
    /// key, `crate::draw`'s record hash): found at the first bind of its description that reads `n` slots, and kept
    /// for every later one (of a persistent table, while nothing wrote into it). With the check a kept key is found
    /// again and compared.
    pub(crate) fn key(&mut self, compute: bool, slot: u8, n: u32, find: impl FnOnce() -> u64) -> u64 {
        self.key_with(compute, slot, n, find, tablefill::writes)
    }

    /// [`Stage::key`], `writes` giving a persistent table's count of writes.
    fn key_with(&mut self, compute: bool, slot: u8, n: u32, find: impl FnOnce() -> u64, writes: impl FnOnce(u32) -> u64) -> u64 {
        let Some(at) = self.slots[usize::from(compute)].get_mut(usize::from(slot)).filter(|at| at.described != Described::None)
        else {
            return find();
        };
        if let Described::Persistent(i) = at.described {
            let w = writes(i);
            if w != at.writes {
                at.writes = w;
                at.keys.clear();
            }
        }
        if let Some(&(_, key)) = at.keys.iter().find(|k| k.0 == n) {
            tablefill::add(N::KeysKept, 1);
            if tablefill::checking() {
                tablefill::check_kept(at.table, at.frame, key, find());
            }
            return key;
        }
        tablefill::add(N::KeysFound, 1);
        let key = find();
        if at.keys.len() >= KEYS {
            at.keys.remove(0);
        }
        at.keys.push((n, key));
        key
    }

    /// The title slots, from the table's first, that the layout of the described table at root slot `slot` names
    /// (each an entry's index, `crate::tablefill::INDEX`, with its class above): read from the layout once per
    /// description. None for a slot nothing describes, or a layout not read.
    pub(crate) fn entries(&mut self, compute: bool, slot: u8) -> &[u32] {
        self.entries_with(compute, slot, tablefill::entries)
    }

    /// [`Stage::entries`], with `read` reading a description's layout.
    fn entries_with(&mut self, compute: bool, slot: u8, read: impl FnOnce(Described, &mut Vec<u32>) -> Option<u32>) -> &[u32] {
        let Some(at) = self.slots[usize::from(compute)].get_mut(usize::from(slot)) else {
            return &[];
        };
        if !at.read {
            at.read = true;
            at.entries.clear();
            if read(at.described, &mut at.entries).is_none() {
                at.entries.clear();
            }
        }
        &at.entries
    }

    /// Every description ends (the title forgets its tables: `crate::fillclose`). The vectors keep their room.
    pub(crate) fn forget(&mut self) {
        for at in self.slots.iter_mut().flatten() {
            (at.table, at.described, at.read) = (0, Described::None, false);
            at.keys.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const FILL: Fill = Fill { layout: 0x40, serial: 1 };

    /// A bind with a fill describes the slot's table; its key is found once and kept for later binds of the same fill,
    /// which read nothing of the table; another fill at the same address is found again; another stage's length its
    /// own key.
    #[test]
    fn a_fill_is_read_once_and_its_key_kept() {
        let mut stage = Stage::default();
        let none = |_| Described::None;
        stage.bound_with(false, 2, 0x1000, Some(FILL), 5, none);
        assert_eq!(stage.described(false, 2, 0x1000), Described::Transient(FILL));
        assert_eq!(stage.described(true, 2, 0x1000), Described::None, "the compute root's slot is another");
        assert_eq!(stage.described(false, 2, 0x2000), Described::None, "another table");
        let reads = Cell::new(0);
        let find = |key: u64| {
            reads.set(reads.get() + 1);
            key
        };
        assert_eq!(stage.key(false, 2, 4, || find(11)), 11);
        assert_eq!(stage.key(false, 2, 4, || find(99)), 11, "kept: the table is not read again");
        stage.bound_with(false, 2, 0x1000, None, 5, none);
        assert_eq!(stage.key(false, 2, 4, || find(99)), 11, "bound again with no fill: the same table");
        assert_eq!(reads.get(), 1);
        assert_eq!(stage.key(false, 2, 8, || find(12)), 12, "another length read");
        assert_eq!(reads.get(), 2);
        // Filled again at the same address: another table.
        stage.bound_with(false, 2, 0x1000, Some(Fill { serial: 2, ..FILL }), 6, none);
        assert_eq!(stage.key(false, 2, 4, || find(13)), 13);
        assert_eq!(reads.get(), 3);
        // Another address with no fill: nothing describes it; and the list's end forgets all.
        stage.bound_with(false, 2, 0x2000, None, 6, none);
        assert_eq!(stage.described(false, 2, 0x2000), Described::None);
        stage.bound_with(true, 0, 0x3000, Some(FILL), 6, none);
        stage.forget();
        assert_eq!(stage.described(true, 0, 0x3000), Described::None);
    }

    /// A persistent table's key stands while its count of writes does, and is found again once it moved.
    #[test]
    fn a_persistent_tables_key_stands_until_it_is_written() {
        let mut stage = Stage::default();
        stage.bound_with(true, 0, 0x5000, None, 1, |_| Described::Persistent(3));
        assert_eq!(stage.described(true, 0, 0x5000), Described::Persistent(3));
        let writes = Cell::new(7);
        let key = |stage: &mut Stage, found: u64| stage.key_with(true, 0, 2, || found, |i| {
            assert_eq!(i, 3);
            writes.get()
        });
        assert_eq!(key(&mut stage, 21), 21);
        assert_eq!(key(&mut stage, 22), 21, "nothing written");
        writes.set(8);
        assert_eq!(key(&mut stage, 23), 23, "written: found again");
    }

    /// A described table's entries are read from its layout once per description: again after another fill; none
    /// where nothing describes the slot.
    #[test]
    fn a_layout_is_read_once_per_description() {
        let mut stage = Stage::default();
        let none = |_| Described::None;
        let reads = Cell::new(0);
        let read = |d: Described, out: &mut Vec<u32>| {
            reads.set(reads.get() + 1);
            out.extend([0, 2 | tablefill::CBV << tablefill::CLASS_SHIFT]);
            (d != Described::None).then_some(4)
        };
        assert!(stage.entries_with(false, 0, read).is_empty(), "never bound");
        stage.bound_with(false, 0, 0x1000, Some(FILL), 1, none);
        assert_eq!(stage.entries_with(false, 0, read), [0, 2 | tablefill::CBV << tablefill::CLASS_SHIFT]);
        assert_eq!(stage.entries_with(false, 0, read).len(), 2);
        assert_eq!(reads.get(), 1, "once");
        stage.bound_with(false, 0, 0x1000, Some(Fill { serial: 9, ..FILL }), 1, none);
        stage.entries_with(false, 0, read);
        assert_eq!(reads.get(), 2, "another fill");
        stage.bound_with(false, 0, 0x2000, None, 1, none);
        assert!(stage.entries_with(false, 0, read).is_empty(), "nothing described");
    }

    /// A fill the layer was not told of (its note missing; the build plan's larp-port negative control): at another
    /// address the table takes today's path (nothing describes it) and the check names it; at the address the slot had,
    /// the slot keeps the description of the fill before and its key, and the check, finding the key again, names it.
    #[test]
    fn a_fill_without_its_note_takes_todays_path_and_the_check_names_it() {
        use tablefill::{Finding, TableCheck};
        let mut stage = Stage::default();
        let mut check = TableCheck::default();
        let none = |_| Described::None;
        // A fill told: described.
        check.filled(0x7_0000);
        stage.bound_with(false, 0, 0x7_0000, Some(FILL), 3, none);
        assert_eq!(stage.key(false, 0, 2, || 41), 41);
        // A fill not told, of a table at another address in the same pages: today's path, and named.
        stage.bound_with(false, 1, 0x7_0400, None, 3, none);
        let described = stage.described(false, 1, 0x7_0400);
        assert_eq!(described, Described::None, "today's path");
        assert_eq!(check.bound(0x7_0400, described), Some(Finding::Unnoted(0x7_0400)));
        // A fill not told, at the address slot 0 has: the description and its key stand (the draw reads the fill
        // before) and the check, which finds the records' key now, names the table.
        stage.bound_with(false, 0, 0x7_0000, None, 4, none);
        assert_eq!(stage.described(false, 0, 0x7_0000), Described::Transient(FILL));
        let now = 42;
        let kept = stage.key(false, 0, 2, || now);
        assert_eq!(kept, 41, "the key of the fill before");
        assert_eq!(check.kept(0x7_0000, 3, kept, now), Some(Finding::Changed { table: 0x7_0000, frame: 3 }));
    }

    /// A slot nothing describes has no key kept: each bind finds it as today's path does.
    #[test]
    fn an_undescribed_table_keeps_no_key() {
        let mut stage = Stage::default();
        stage.bound_with(false, 1, 0x1000, None, 1, |_| Described::None);
        assert_eq!(stage.described(false, 1, 0x1000), Described::None);
        assert_eq!(stage.key(false, 1, 4, || 5), 5);
        assert_eq!(stage.key(false, 1, 4, || 6), 6, "found again");
        assert_eq!(stage.key(false, 9, 4, || 7), 7, "a slot never bound");
    }
}
