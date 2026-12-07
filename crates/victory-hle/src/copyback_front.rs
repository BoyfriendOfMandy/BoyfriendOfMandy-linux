//! The copy-back's front end (build plan part A4, `VICTORY_COPYBACK`; adapted from the larp project's
//! `apps/larp/src/copyback.rs`, GPL-3.0, as this program is).
//!
//! The readback objects (victory-gpu `copyback`) are told through the finals group's handlers (victory-gpu `wcheap`:
//! the title's buffer creation, its lock, the lock's close and the release), which the launcher places for them
//! (victory-loader `copyback::needs_finals`). The texture half's hooks (victory-loader `copyback`'s table: the ocean's
//! region maps, the water sets and query items, the readback items over textures the card writes) are not ported:
//! their group is not placed, and those textures go the tracked path's way (victory-gpu `texback`).

/// The launcher's install of the part, `finals_placed`: whether the finals group, through which the readback objects
/// are told, is in place. Says which half is on.
pub fn installed(finals_placed: bool) {
    if finals_placed {
        tracing::info!(
            "copy-back (VICTORY_COPYBACK): the readback rings' buffers are the card's from their creation and copied \
             back at the title's read locks; the texture half is not ported (those textures as before)"
        );
    } else {
        tracing::warn!(
            "copy-back (VICTORY_COPYBACK): the finals group, which tells the readback objects, is not in place; they \
             go the tracked path's way, as before"
        );
    }
}
