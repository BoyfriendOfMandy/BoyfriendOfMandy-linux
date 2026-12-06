//! The described tables' end at the title's list begin and kick (build plan part B1, `VICTORY_TABLES`).
//!
//! The title forgets its cached tables at every list begin and kick (the larp project's
//! `crates/larp-gpu/src/tablefill.rs`, GPL-3.0, as this program is): a table bound after either was filled after it.
//! So does the layer: what describes each root slot's table (`crate::descriptor::stage`) ends at the list's reset and
//! at its close, and so does the note of a fill no bind took on the thread that begins or closes the list
//! (`crate::tablefill::forget_note`). The ranges of host slots made for described tables are the list's dynamic slots,
//! which go back as every table made afresh does (`crate::draw`'s `State::tables_done`).
//!
//! The build plan names larp's `fillclose.rs` for this row. That file does something else: it moves the fills of
//! table constant views from the submitting thread to the list's close on the recording thread, which needs larp's
//! kinds of submission step and its execute-read region of title memory, neither of which this layer has. What the
//! row asks (the cache dropped at list begin and kick) is here instead.

/// The title began a list (its reset): every description of the list's root slots ends, and the calling thread's note.
pub(crate) fn begun(stage: &mut crate::descriptor::stage::Stage) {
    stage.forget();
    crate::tablefill::forget_note();
}

/// The title kicked a list (its close): as [`begun`].
pub(crate) fn kicked(stage: &mut crate::descriptor::stage::Stage) {
    begun(stage);
}

#[cfg(test)]
mod tests {
    use crate::descriptor::stage::Stage;
    use crate::tablefill::{Described, Fill, OnForTest, filled, noted};

    /// A list's begin and its kick end the descriptions of its slots and the thread's note of a fill no bind took.
    #[test]
    fn a_list_begin_or_kick_forgets_the_tables() {
        let _on = OnForTest::set(true);
        let layout = [0u8; 24];
        for end in [super::begun, super::kicked] {
            let mut stage = Stage::default();
            stage.bound(false, 0, 0x1000, Some(Fill { layout: 0x40, serial: 1 }));
            assert_ne!(stage.described(false, 0, 0x1000), Described::None);
            filled(0x2000, layout.as_ptr() as u64);
            end(&mut stage);
            assert_eq!(stage.described(false, 0, 0x1000), Described::None);
            assert_eq!(noted(0x2000), None, "the note is gone");
        }
    }
}
