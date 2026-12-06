//! The table fill hook group for this build, offset, length and BLAKE3 (build plan part B1, `VICTORY_TABLES`): the
//! two fill functions and the global tables array; by group P4.

use crate::detour::Site;

/// The group's sites, by name, for the test that no two groups placed together write the same bytes
/// (`finals::tests::no_two_groups_placed_together_write_the_same_bytes`). None until part B1 lands.
pub fn sites() -> &'static [(&'static str, Site)] {
    &[]
}
