//! How far each program reads each root view (`VICTORY_ROOT_REACH`, diagnostics builds): every
//! load through a root SRV or UAV notes, once a host wave, the furthest byte it read past the
//! view's start in a record of ours (`u<SLOT_REACH>`), which the layer reads about once a second
//! (`victory-gpu`'s `reach.rs`). A child module of the lowering so it shares its state.

use super::super::shader::{REACH_SLOTS, SLOT_REACH};
use super::*;

#[cfg(test)]
thread_local! {
    /// A test's choice for [`root_reach_on`], for its thread only.
    pub(in crate::emit) static TEST_ROOT_REACH: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `VICTORY_ROOT_REACH=1` (diagnostics builds only, off by default): each load through a root
/// view (a buffer load, a typed-format buffer load, a scalar buffer load and `global_load`, through
/// a root SRV or UAV) records, in the program's block of the root UAV `u<SLOT_REACH>`
/// ([`super::super::shader::SLOT_REACH`]), the furthest byte past the view's start any of its
/// lanes read, and by how much any read went past the end of the view the host bound. The layer
/// gives each program its own block and reads them about once a second (`victory-gpu`'s
/// `reach.rs`).
///
/// Why: the independent audit of 2026-12-05 (section 4.2; its slices 01 and 09) found about 9.6
/// MiB a frame of texture bytes copied into window copies that no view may read (M, 5.9 and 3.7
/// MiB a frame, `notes/TRACKING-COSTS.md:95-109`), because a root view has no length and its
/// refresh runs to the end of its window: a 4 MiB cell and 2 MiB of reach (`victory-gpu` `shadow.rs:7652`, `unsized_window`; `draw.rs:2066`,
/// `root_view`). An end per draw was declined: the layer sees no count or stride for a root view
/// (`root_view` and `root_srv_table` get an address only; the console's descriptor has a record
/// count of all ones, `resource.rs:2954`; `global_load` has no descriptor, `lower.rs` `flat`;
/// streams lie megabytes apart at offsets from the program's constants), and a 1 MiB limit once
/// drew meshes without bodies (`draw.rs:2060-2065`). This measures first: how far each (program,
/// root parameter) reads, against the window the layer refreshes, which also answers the
/// audit's open question 9 (does any view read those texture bytes at all).
///
/// The record of a load, emitted after the load (all D, from the code below):
/// - per lane: the end of what it read (an add), whether it counts (a compare of the offset with
///   2 GiB, and with the instruction's lane guard an AND), a select; the view's size as bound
///   (`getDimensions`, one per load) and how far past it the read went (a compare, a subtract,
///   a select): about eight instructions;
/// - per host wave: two wave maximums (`waveActiveOp`, unsigned) and `waveIsFirstLane`; the first
///   lane then reads the program's two dwords of the record (one load, from the card's cache
///   after the first) and adds an atomic maximum only for a value above what is there: once the
///   reach of a program is known, none. So at most two atomics a wave and load instruction, and
///   in the steady state none: one load a wave.
///
/// What is left out, and why:
/// - offsets of 2 GiB and more (negative offsets and the 32-bit sentinels code uses for "none",
///   which the host's bounded views read as zeros): they are not reads past the start;
/// - root constant buffers: their window is 64 KiB at most (`draw.rs` `root_view`);
/// - stores and atomics through a root UAV: the refresh is for what is read;
/// - the ray-tracing node test's reads of its nodes (`image_bvh_intersect_ray`, `intersect.rs`),
///   which a loop over a structure makes, not a stream;
/// - root parameters from 64 on ([`super::super::shader::REACH_SLOTS`]) and programs whose
///   user-data table is spilled (they read their root views as title memory by address);
/// - helper lanes of a pixel program: the host's wave operations leave them out.
///
/// Offsets are the view's as the host binds it: through a root UAV, which begins up to 15 bytes
/// before the title's address (`USER_VIEW_BIAS`), they include those bytes, and so does its
/// size; past its end is past the end either way.
///
/// Part of the translation: the shader cache keys on its value, so turning it on translates
/// every program again (a preload, then a second start, before frame times count). Off, every
/// program translates byte for byte as before (`reach_tests.rs`). Read only in builds with the
/// `diagnostics` feature: elsewhere it is off whatever is set.
pub fn root_reach_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ROOT_REACH.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && switch_value(std::env::var_os("VICTORY_ROOT_REACH").as_deref())
    })
}

/// [`root_reach_on`] for the switch's value: on for `1` alone. Pure, for testing.
pub(super) fn switch_value(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

impl<'a> Lower<'a> {
    /// With [`root_reach_on`]: the title root parameter of the root view descriptor `src` is built
    /// around, when loads through it are recorded: a root SRV or UAV the host binds as a view,
    /// of a parameter below [`REACH_SLOTS`]. None otherwise, and always with the switch off.
    fn reach_slot(&self, src: &Source) -> Option<u8> {
        if !root_reach_on() {
            return None;
        }
        let Source::Built { address, .. } = src else {
            return None;
        };
        let rp = self.x.native.layout.get(address.param)?;
        // (A spilled program reads its root views as title memory by address: `root_memory`.)
        if rp.root != RootType::Descriptor || rp.slot >= REACH_SLOTS || crate::spill::is_spilled(self.x.native) {
            return None;
        }
        let used = self
            .x
            .native
            .used
            .iter()
            .find(|u| u.root == RootType::Descriptor && u.user_data == rp.user_data)?;
        matches!(used.kind, ResourceType::Srv | ResourceType::Uav).then_some(rp.slot)
    }

    /// With [`root_reach_on`], for a load of `bytes` at byte `off` of the root view `h`, which
    /// descriptor `src` names, by the lanes where `guard` holds (all without one): records how
    /// far the host wave read past the view's start, and how far past the view's end, in the
    /// program's block of [`SLOT_REACH`] (see [`root_reach_on`]). Nothing for any other
    /// descriptor, and nothing at all with the switch off. Called after the load's results are
    /// written: it ends in another block.
    pub(super) fn note_reach(&mut self, src: &Source, h: V, off: V, bytes: u32, guard: Option<V>) {
        let Some(slot) = self.reach_slot(src) else {
            return;
        };
        let (i1t, i32t) = (self.s.t.i1, self.s.t.i32);
        let c = self.cur;
        let size = self.s.m.i32(bytes);
        let end = self.s.m.bin(c, Bin::Add, off, size);
        // A lane that reads, at an offset that is not negative.
        let half = self.s.m.i32(1 << 31);
        let mut counts = self.s.m.cmp(c, pred::IULT, off, half);
        if let Some(g) = guard {
            counts = self.s.m.bin(c, Bin::And, counts, g);
        }
        let zero = self.s.m.i32(0);
        let reach = self.s.m.select(c, counts, end, zero);
        // The view's bytes as the host bound it: reads past them gave zeros.
        let dims = self.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
        let undef = self.s.m.undef(i32t);
        let d = self.s.op(c, "getDimensions", Attr::ReadOnly, dims, 72, &[h, undef]);
        let bound = self.s.m.extract(c, d, 0);
        let outside = self.s.m.cmp(c, pred::IUGT, reach, bound);
        let by = self.s.m.bin(c, Bin::Sub, reach, bound);
        let past = self.s.m.select(c, outside, by, zero);
        // The host wave's, by its first lane.
        let (max, unsigned) = (self.s.m.i8(3), self.s.m.i8(1));
        let wave = |l: &mut Self, x: V| l.s.op(c, "waveActiveOp.i32", Attr::NoUnwind, i32t, 119, &[x, max, unsigned]);
        let (reach, past) = (wave(self, reach), wave(self, past));
        let first = self.s.op(c, "waveIsFirstLane", Attr::NoUnwind, i1t, 110, &[]);
        self.s.flags |= flags::WAVE_OPS;
        let record = self.s.root_uav_handle(SLOT_REACH);
        let at = self.begin_guarded(Some(first));
        // Read first: every wave of a draw reads about as far, and an atomic on one address
        // from all of them would queue at the card's cache.
        let byte = self.s.m.i32(u32::from(slot) * 8);
        let (mask, align) = (self.s.m.i8(3), self.s.m.i32(4));
        let r = self
            .s
            .op(self.cur, "rawBufferLoad.f32", Attr::ReadOnly, self.s.t.res_ret, 139, &[record, byte, undef, mask, align]);
        let umax = self.s.m.i32(7);
        for (k, value) in [(0, reach), (1, past)] {
            let x = self.s.m.extract(self.cur, r, k);
            let was = self.as_int(x);
            let more = self.s.m.cmp(self.cur, pred::IUGT, value, was);
            let at = self.begin_guarded(Some(more));
            let to = self.s.m.i32(u32::from(slot) * 8 + 4 * k);
            self.s
                .op(self.cur, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[record, umax, to, undef, undef, value]);
            self.end_guarded(at, &[]);
        }
        self.end_guarded(at, &[]);
    }
}
