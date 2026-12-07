//! The table fill hook group for this build (build plan part B1, `VICTORY_TABLES`, or `VICTORY_ARCH=new`; off
//! without them: the title as it is): the build's table, and the switch.
//!
//! The title fills each transient descriptor table whole in one call of one of two functions, and binds it right
//! after on the same thread; its persistent tables (one per global shader block and frame half) are objects it makes
//! once at its init, kept in one array of its image. The layer is told each fill (victory-gpu `tablefill`) so that a
//! table a draw binds is described by the fill that made it, and reads the array once the title has made the tables.
//! What the hooks do is said where their handlers are (victory-hle `tables_front`).
//!
//! Each site is an offset, a length and a BLAKE3 hash of the title's bytes there (never the bytes); the array is a
//! place in the image and the offsets of two fields in its objects. Offsets, lengths and numbers from the larp
//! project's table of this build (`crates/larp-game/src/hooks.rs`, `DescriptorTables`; GPL-3.0, as this program is);
//! the hash is of the bytes that table names. Both functions are detoured (each runs as it was, then the fill is
//! told), placed together or not at all (`crate::detour::place_all`): with one placed, the tables of the other fill
//! would take the layer's path for undescribed tables, which works, but the check would name every one of them.

use std::ffi::OsStr;

use crate::detour::Site;
use victory_core::arch::{Arch, part_from};

/// The build the table is for (1.0.2.1, by the first half of the BLAKE3 of its executable).
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27b";

/// Four pushes (r15, r14, r13, r12).
const FOUR_PUSHES: &str = "e1eb1ca684404cc7b0f3385d7725c2675f6f0af8917f757a7fdd72b02d6777b5";

/// `descriptor_table_fill(binding block, layout, table)` (graphics, and dispatches on a graphics context), detoured:
/// it begins with eight pushes and the frame's allocation, the first four pushes displaced. It returns nothing, and
/// writes every entry the layout names into the table, which nothing writes after.
pub const FILL: Site = Site { at: 0x4D9_EFD0, len: 8, hash: FOUR_PUSHES, rip_relative: &[] };
/// `cctx_descriptor_table_fill_impl(binding block, layout, table)` (async compute), the same.
pub const COMPUTE_FILL: Site = Site { at: 0x4EE_C8E0, len: 8, hash: FOUR_PUSHES, rip_relative: &[] };

/// Where the title keeps its persistent tables, by offset in the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Persistent {
    /// The array of `count` pointers to the table objects (`g_desc_global_tables`): null until the title's init
    /// makes them, and for a block that has no layout.
    pub objects: usize,
    pub count: usize,
    /// The byte the title sets once it has made them all.
    pub made: usize,
    /// In an object: the layout pointer (its low two bits the table's root index) and the table's address.
    pub layout_at: usize,
    pub table_at: usize,
}

pub const PERSISTENT: Persistent =
    Persistent { objects: 0x765_0D90, count: 124, made: 0x765_118C, layout_at: 8, table_at: 0x10 };

/// The group's sites, by name, for the test that no two groups placed together write the same bytes
/// (`finals::tests::no_two_groups_placed_together_write_the_same_bytes`).
pub fn sites() -> &'static [(&'static str, Site)] {
    &[("descriptor_table_fill", FILL), ("cctx_descriptor_table_fill_impl", COMPUTE_FILL)]
}

/// Whether the group is to be placed, from the value of `VICTORY_TABLES` and `VICTORY_ARCH`
/// (`victory_core::arch::part`: the part's own `1` or `0`, then `VICTORY_ARCH=new`; it is no larp part, so
/// `VICTORY_LARP` does not place it). `VICTORY_AB` does not: the descriptions come from the first frame on.
pub fn wanted_from(tables: Option<&str>, arch: Arch) -> bool {
    part_from(tables.map(str::trim).map(OsStr::new), false, arch, false)
}

/// Whether the group is to be placed (the switches read once).
pub fn wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| wanted_from(std::env::var("VICTORY_TABLES").ok().as_deref(), victory_core::arch::arch()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off unless the part asks: no site is wanted with the switches unset (the title as it is); `new` places it,
    /// and the part's own `0` wins.
    #[test]
    fn the_group_goes_in_only_when_the_part_asks() {
        assert!(!wanted_from(None, Arch::Old), "unset: the title as it is");
        for v in ["", "0", "yes", "2"] {
            assert!(!wanted_from(Some(v), Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), Arch::Old));
        assert!(wanted_from(Some(" 1 "), Arch::Old));
        assert!(wanted_from(None, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("0"), Arch::New), "its own 0 wins");
    }

    /// Both sites can be detoured as written, hold hashes only, and lie apart; the array's fields are apart and lie
    /// below the image's end.
    #[test]
    fn the_sites_are_well_formed_and_apart() {
        assert_eq!(sites().len(), 2);
        for (name, site) in sites() {
            assert_eq!(crate::detour::well_formed(site), Ok(()), "{name}");
            assert!(crate::detour::hash_ok(site.hash), "{name}");
        }
        let [(_, a), (_, b)] = [sites()[0], sites()[1]];
        assert!(a.at + a.len <= b.at || b.at + b.len <= a.at);
        let p = PERSISTENT;
        assert!(p.made >= p.objects + 8 * p.count, "the byte lies past the array");
        assert!(p.table_at >= p.layout_at + 8);
    }
}
