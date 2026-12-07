//! The front end of the descriptor tables described at the title's fill (build plan part B1, `VICTORY_TABLES`, or
//! `VICTORY_ARCH=new`; off without them): the handlers the title's two fill functions jump to, and their placing as one
//! group. Adapted from the larp project's `apps/larp/src/hooks.rs` (`descriptor_tables`, `table_filled`; GPL-3.0, as
//! this program is).
//!
//! Where each hook goes and what it displaces is victory-loader `tables`' table (offsets, lengths and hashes of this
//! build); what the layer does with what they hand on is victory-gpu `tablefill`'s. Each fill function runs as it was,
//! then the layer is told the table's address and its layout, on the thread that filled it, for the bind that follows
//! on that thread ([`filled`]). The array of the title's persistent tables is placed with the group, and read by the
//! layer once the title has made them. The group is placed whole where every byte of it matches, or not at all, before
//! the title runs ([`install`]); the log says which, and why not. Without it no table is described, and every table
//! takes the layer's path as before.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use victory_loader::detour::Hook;
use victory_loader::tables as table;

/// The two fill functions as they were (graphics, async compute).
static FILLS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// Where a fill is told: `fn(table, layout)`, victory-gpu `tablefill::filled` (0: nowhere).
static SINK: AtomicUsize = AtomicUsize::new(0);
/// The group is in place.
static PLACED: AtomicBool = AtomicBool::new(false);

/// In place of a descriptor table fill `fn(binding block, layout, table)`: the function fills the table, then the
/// layer is told the table and its layout (victory-gpu `tablefill::filled`). `rax` is passed back as it comes (the
/// function returns nothing).
fn filled<const N: usize>(block: u64, layout: u64, table: u64) -> u64 {
    // SAFETY: placed with the detour before the first call can reach here; the function's own signature, three
    // integer arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 = unsafe { std::mem::transmute(FILLS[N].load(Ordering::Acquire)) };
    let result = original(block, layout, table);
    let sink = SINK.load(Ordering::Acquire);
    if sink != 0 {
        // SAFETY: set before the hooks, a `fn(u64, u64)`.
        let sink: fn(u64, u64) = unsafe { std::mem::transmute(sink) };
        sink(table, layout);
    }
    result
}

extern "system" fn filled_graphics(block: u64, layout: u64, table: u64) -> u64 {
    filled::<0>(block, layout, table)
}

extern "system" fn filled_compute(block: u64, layout: u64, table: u64) -> u64 {
    filled::<1>(block, layout, table)
}

/// Places the group in the image of `size` bytes at `base`, whole or not at all, and tells the layer where the
/// persistent tables are once it is placed. True if placed.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
    SINK.store(victory_gpu::tablefill::filled as fn(u64, u64) as usize, Ordering::Release);
    let handler = |f: *const ()| f as usize;
    let hooks = [
        (
            "descriptor_table_fill",
            Hook::Detour { site: &table::FILL, handler: handler(filled_graphics as *const ()), original: &FILLS[0] },
        ),
        (
            "cctx_descriptor_table_fill_impl",
            Hook::Detour { site: &table::COMPUTE_FILL, handler: handler(filled_compute as *const ()), original: &FILLS[1] },
        ),
    ];
    // SAFETY: by the caller; each handler has its function's signature and runs it as it was.
    match unsafe { victory_loader::detour::place_all(base, size, &hooks) } {
        Ok(()) => {
            let p = table::PERSISTENT;
            victory_gpu::tablefill::persistent_tables(base + p.objects, p.count, base + p.made, p.layout_at, p.table_at);
            PLACED.store(true, Ordering::Release);
            tracing::info!(
                "descriptor tables (VICTORY_TABLES): the title's two table fills hooked; a table a draw binds is described \
                 by its fill, and the persistent tables read once made (build {})",
                table::BUILD
            );
            true
        }
        Err(refused) => {
            tracing::warn!(
                "descriptor tables (VICTORY_TABLES): not placed, nothing of the group is ({refused}); every table takes \
                 the layer's path as before"
            );
            false
        }
    }
}

/// Whether the group is in place.
pub fn placed() -> bool {
    PLACED.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    fn said() -> Vec<String> {
        RAN.with(|r| r.borrow_mut().split_off(0))
    }

    /// A stand-in of a fill function, as the title's: writes the table (here: says it ran), returns what was in
    /// `rax`.
    extern "system" fn stand_in(block: u64, layout: u64, table: u64) -> u64 {
        RAN.with(|r| r.borrow_mut().push(format!("fill {block} {layout:#x} {table:#x}")));
        0x5a5a
    }

    /// Where the test's fills are told.
    fn told(table: u64, layout: u64) {
        RAN.with(|r| r.borrow_mut().push(format!("told {table:#x} {layout:#x}")));
    }

    /// Each handler runs its fill as it was, with the same arguments, returns what it returned, and only then tells
    /// the fill (table, layout); with no sink nothing is told.
    #[test]
    fn a_handler_runs_the_fill_then_tells_it() {
        FILLS[0].store(stand_in as *const () as usize, Ordering::Release);
        FILLS[1].store(stand_in as *const () as usize, Ordering::Release);
        SINK.store(told as fn(u64, u64) as usize, Ordering::Release);
        assert_eq!(filled_graphics(7, 0x40, 0x1000), 0x5a5a);
        assert_eq!(said(), ["fill 7 0x40 0x1000", "told 0x1000 0x40"]);
        assert_eq!(filled_compute(8, 0x80, 0x2000), 0x5a5a);
        assert_eq!(said(), ["fill 8 0x80 0x2000", "told 0x2000 0x80"]);
        SINK.store(0, Ordering::Release);
        assert_eq!(filled_compute(9, 0x80, 0x3000), 0x5a5a);
        assert_eq!(said(), ["fill 9 0x80 0x3000"], "nothing told without a sink");
        assert!(!placed(), "nothing placed by the test");
    }

    /// The layer's own sink notes the fill for the bind of that table on this thread, with the part on (the note is
    /// taken only then: `VICTORY_TABLES=1` or `VICTORY_ARCH=new` for the run).
    #[test]
    fn the_layers_sink_notes_the_fill_for_its_bind() {
        // A layout of no entries.
        let layout = [0u8; 24];
        let at = layout.as_ptr() as u64;
        victory_gpu::tablefill::filled(0x1000, at);
        let on = victory_gpu::tablefill::on();
        assert_eq!(victory_gpu::tablefill::noted(0x1000).map(|f| f.layout), on.then_some(at));
        assert_eq!(victory_gpu::tablefill::noted(0x1000), None, "taken once");
    }
}
