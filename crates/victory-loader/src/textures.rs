//! The texture and mip hook groups for this build, offset, length and BLAKE3 (build plan part A3,
//! `VICTORY_TEXTURES`): `stream_pager` in full, `streamed`, `mip_counts`, `video_planes`, `view_pool_free`,
//! `stream_band`, `capacities`; by group P1.

use crate::detour::Site;

/// The group's sites, by name, for the test that no two groups placed together write the same bytes
/// (`finals::tests::no_two_groups_placed_together_write_the_same_bytes`). None until part A3 lands.
pub fn sites() -> &'static [(&'static str, Site)] {
    &[]
}
