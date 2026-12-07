//! Build plan part B6: list cuts (`VICTORY_LIST_CUTS`, [`cuts`]): where a long title list is cut as it is written
//! down ([`cut_here`]), and the binding state a part begins with ([`Binding`]). `super::Front` cuts.

use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;

/// Cuts made since the last frame line ([`cuts`]).
pub(super) static CUTS: AtomicU64 = AtomicU64::new(0);

use super::{
    BLEND_FACTOR, CHUNK, COMPUTE_CONSTANTS, GRAPHICS_CONSTANTS, HEAPS, INDEX_BUFFER, Plain, SCISSORS, TARGETS, VERTEX_BUFFERS,
    VIEWPORTS,
};

/// Build plan part B6, list cuts (`VICTORY_LIST_CUTS`, a part of
/// [`crate::switch::part`] that `VICTORY_AB` can turn; it needs
/// `VICTORY_THIN=1`, [`crate::switch::prerequisites`]).
///
/// One title list's calls were translated by one thread of ours, in order:
/// a long list (some draw lists have thousands of calls) kept one thread busy
/// while the others had nothing to do, and the submission waited for it. With
/// the part a long list is cut into parts as it is written down, each a
/// recording of its own on a list of ours of its own, translated by whichever
/// thread is free, beside the others. A cut falls only where the binding
/// state is complete: before a draw or dispatch ([`cut_here`]), once the
/// part has [`CUT_WORDS`] words, and never among queries begun and not ended.
/// The next part begins as the list began (its reset) and then makes the
/// binding state of the cut again from the calls that made it ([`Binding`]):
/// the draw state's snapshot, restored by translating it.
///
/// What a list keeps for itself is started fresh in each part, each part
/// being a host list of its own: its steps and its deferred refreshes and
/// writes (which run in the parts' order, as they ran in the list's), its
/// epoch, its run of indirect executions held back (a cut ends a merge run:
/// [`crate::indirect::merge`]) and its batch of clamped arguments with their
/// scratch (a cut ends a clamp batch: `crate::indirect::batch`), its budget
/// of indirect work, and the sweeps it begins (`crate::host::aside`). The
/// binding state is carried over, as above. The parts go to the queue in
/// order, one after the other, as `crate::list::detach_parts` gives a cut
/// list's parts: each with its own host list, its upload memory and its
/// draw state.
pub(super) fn cuts() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    crate::larp_part!("VICTORY_LIST_CUTS") && *READY.get_or_init(|| crate::switch::prerequisites("VICTORY_LIST_CUTS"))
}

/// The words a part is written to before it may be cut ([`cuts`]): some
/// thousand calls.
pub(super) const CUT_WORDS: usize = 8 * CHUNK;

/// Whether the list is cut before a call `op`, with `since` words in the part
/// being written and `queries` begun and not ended ([`cuts`]): only before a
/// draw or dispatch (its binding state is complete there), once the part is
/// long, and never among open queries.
pub(super) fn cut_here(op: u64, since: usize, queries: u32) -> bool {
    const WORK: [u64; 7] = [
        Plain::DRAW as u64,
        Plain::DRAW_INDEXED as u64,
        Plain::DISPATCH as u64,
        Plain::DISPATCH_X as u64,
        Plain::DISPATCH_MESH as u64,
        Plain::DISPATCH_MESH_X as u64,
        Plain::EXECUTE_INDIRECT as u64,
    ];
    since >= CUT_WORDS && queries == 0 && WORK.contains(&op)
}

/// The binding state written down so far ([`cuts`]): for each thing a call
/// sets (a pipeline, a root argument, a range of root constants, the
/// targets, the heaps, ...), the words of the last call that set it, with
/// when. Made again in that order, the calls leave the state they left: what
/// each thing holds comes from the last call that set it, which is kept, and
/// that comes after every kept call it overwrites.
#[derive(Default)]
pub(super) struct Binding {
    calls: Vec<(u64, u64, Vec<u64>)>,
    next: u64,
}

impl Binding {
    /// The call `words` (its op word first, then its arguments) was written
    /// down: kept if it sets binding state ([`binding_key`]).
    pub(super) fn noted(&mut self, words: &[u64]) {
        let Some(&first) = words.first() else { return };
        let Some(key) = binding_key(first & 0xffff, &words[1..]) else {
            return;
        };
        self.next += 1;
        match self.calls.iter_mut().find(|c| c.0 == key) {
            Some(call) => {
                call.1 = self.next;
                call.2.clear();
                call.2.extend_from_slice(words);
            }
            None => self.calls.push((key, self.next, words.to_vec())),
        }
    }

    /// The calls that make the state again, in the order they were last
    /// made.
    pub(super) fn replay(&self) -> Vec<u64> {
        let mut calls: Vec<&(u64, u64, Vec<u64>)> = self.calls.iter().collect();
        calls.sort_by_key(|c| c.1);
        calls.into_iter().flat_map(|c| c.2.iter().copied()).collect()
    }

    pub(super) fn clear(&mut self) {
        self.calls.clear();
    }
}

/// What a call of `op` with arguments `w` sets of the binding state, as a key
/// ([`Binding`]); `None` if it sets none.
pub(super) fn binding_key(op: u64, w: &[u64]) -> Option<u64> {
    let arg = |i: usize| w.get(i).copied().unwrap_or(0);
    let kind = |k: u64| k << 56;
    let low = |v: u64| v & 0x00ff_ffff_ffff_ffff;
    let is = |p: Plain| op == p as u64;
    let whole = [Plain::TOPOLOGY, Plain::STENCIL_REF, Plain::DEPTH_BOUNDS, Plain::SET_PIPELINE, Plain::SAMPLE_MASK]
        .into_iter()
        .any(is)
        || [VIEWPORTS, SCISSORS, BLEND_FACTOR, HEAPS, INDEX_BUFFER, TARGETS].contains(&op);
    // One key for what the call sets whole.
    Some(if whole {
        kind(op)
    } else if is(Plain::COMPUTE_TABLE) || is(Plain::COMPUTE_TABLE_FILLED) {
        // A root table, described or not: one key per root slot.
        kind(0x81) | (arg(0) & 0xffff_ffff)
    } else if is(Plain::GRAPHICS_TABLE) || is(Plain::GRAPHICS_TABLE_FILLED) {
        kind(0x82) | (arg(0) & 0xffff_ffff)
    } else if is(Plain::COMPUTE_VIEW) || is(Plain::GRAPHICS_VIEW) {
        kind(op) | (arg(0) & 0xffff_ffff)
    } else if is(Plain::COMPUTE_CONSTANT) || is(Plain::GRAPHICS_CONSTANT) {
        // (slot, value, offset)
        kind(op) | (arg(0) & 0xffff) << 32 | (arg(2) & 0xffff_ffff)
    } else if op == COMPUTE_CONSTANTS || op == GRAPHICS_CONSTANTS {
        // (slot | offset << 32, count)
        kind(op) | low((arg(0) & 0xffff) << 40 | (arg(0) >> 32 & 0xffff) << 16 | (arg(1) & 0xffff))
    } else if op == VERTEX_BUFFERS {
        // (start | count << 32, given)
        kind(op) | low((arg(0) & 0xffff) << 16 | (arg(0) >> 32 & 0xffff))
    } else {
        return None;
    })
}


#[cfg(test)]
mod tests {
    use super::super::{CLOSE, Front, RESET, Recording, held};
    use super::*;
    use std::sync::Arc;

    /// A call's words: its op and length, then its arguments.
    fn call(op: u64, args: &[u64]) -> Vec<u64> {
        let mut w = vec![op | (args.len() as u64) << 16];
        w.extend_from_slice(args);
        w
    }

    /// The cut finder: only before a draw or dispatch, once the part is long, and never among open queries; never
    /// before a call that only sets state (negative control).
    #[test]
    fn a_list_is_cut_only_where_its_state_is_complete() {
        let draw = Plain::DRAW as u64;
        for work in [Plain::DRAW, Plain::DRAW_INDEXED, Plain::DISPATCH, Plain::DISPATCH_X, Plain::EXECUTE_INDIRECT] {
            assert!(cut_here(work as u64, CUT_WORDS, 0));
        }
        assert!(!cut_here(draw, CUT_WORDS - 1, 0), "a short part");
        assert!(!cut_here(draw, CUT_WORDS, 1), "inside an open query");
        for state in [Plain::SET_PIPELINE as u64, Plain::COMPUTE_TABLE as u64, VIEWPORTS, TARGETS, HEAPS, super::super::BARRIER] {
            assert!(!cut_here(state, CUT_WORDS * 4, 0), "op {state}: not where the state is complete");
        }
    }

    /// The draw state's snapshot and its restore: over seeded calls that set the pipeline, root tables, root views,
    /// root constants one at a time and in ranges that overlap, and vertex buffers, the calls the snapshot keeps,
    /// made again in its order, leave the same state as all the calls did.
    #[test]
    fn the_state_made_again_is_the_state_that_was() {
        #[derive(Default, PartialEq, Debug)]
        struct Model {
            pipeline: u64,
            tables: [[u64; 8]; 2],
            views: [[u64; 8]; 2],
            constants: [[[u32; 16]; 8]; 2],
            vertex: [u64; 8],
        }
        fn apply(m: &mut Model, words: &[u64]) {
            let mut i = 0;
            while i < words.len() {
                let (op, len) = (words[i] & 0xffff, (words[i] >> 16) as usize);
                let w = &words[i + 1..i + 1 + len];
                let root = |c: bool| usize::from(!c);
                if op == Plain::SET_PIPELINE as u64 {
                    m.pipeline = w[0];
                } else if op == Plain::COMPUTE_TABLE as u64 || op == Plain::GRAPHICS_TABLE as u64 {
                    m.tables[root(op == Plain::COMPUTE_TABLE as u64)][w[0] as usize] = w[1];
                } else if op == Plain::COMPUTE_VIEW as u64 || op == Plain::GRAPHICS_VIEW as u64 {
                    m.views[root(op == Plain::COMPUTE_VIEW as u64)][w[0] as usize] = w[1];
                } else if op == Plain::COMPUTE_CONSTANT as u64 || op == Plain::GRAPHICS_CONSTANT as u64 {
                    m.constants[root(op == Plain::COMPUTE_CONSTANT as u64)][w[0] as usize][w[2] as usize] = w[1] as u32;
                } else if op == COMPUTE_CONSTANTS || op == GRAPHICS_CONSTANTS {
                    let (slot, offset, count) = ((w[0] & 0xffff) as usize, (w[0] >> 32) as usize, w[1] as usize);
                    for k in 0..count {
                        m.constants[root(op == COMPUTE_CONSTANTS)][slot][offset + k] = w[2 + k] as u32;
                    }
                } else if op == VERTEX_BUFFERS {
                    let (start, count) = ((w[0] & 0xffff) as usize, (w[0] >> 32) as usize);
                    for k in 0..count {
                        m.vertex[start + k] = if w[1] == 0 { 0 } else { w[2 + k] };
                    }
                }
                i += 1 + len;
            }
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut below = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..500 {
            let mut binding = Binding::default();
            let mut all: Vec<u64> = Vec::new();
            for _ in 0..below(60) {
                let compute = below(2) == 0;
                let words = match below(6) {
                    0 => call(Plain::SET_PIPELINE as u64, &[1 + below(5)]),
                    1 => call(if compute { Plain::COMPUTE_TABLE } else { Plain::GRAPHICS_TABLE } as u64, &[below(8), below(1000)]),
                    2 => call(if compute { Plain::COMPUTE_VIEW } else { Plain::GRAPHICS_VIEW } as u64, &[below(8), below(1000)]),
                    3 => call(
                        if compute { Plain::COMPUTE_CONSTANT } else { Plain::GRAPHICS_CONSTANT } as u64,
                        &[below(8), below(1000), below(16)],
                    ),
                    4 => {
                        let (count, offset) = (1 + below(8), below(8));
                        let mut args = vec![below(8) | offset << 32, count];
                        args.extend((0..count).map(|_| below(1000)));
                        call(if compute { COMPUTE_CONSTANTS } else { GRAPHICS_CONSTANTS }, &args)
                    }
                    _ => {
                        let (start, count, given) = (below(4), 1 + below(4), below(4) != 0);
                        let mut args = vec![start | count << 32, u64::from(given)];
                        if given {
                            args.extend((0..count).map(|_| 1 + below(1000)));
                        }
                        call(VERTEX_BUFFERS, &args)
                    }
                };
                binding.noted(&words);
                all.extend_from_slice(&words);
            }
            let (mut was, mut again) = (Model::default(), Model::default());
            apply(&mut was, &all);
            apply(&mut again, &binding.replay());
            assert_eq!(was, again);
        }
        // A call that sets no state is not kept.
        let mut binding = Binding::default();
        binding.noted(&call(Plain::DRAW as u64, &[3, 1, 0, 0]));
        assert!(binding.replay().is_empty());
    }

    /// A cut: the part so far is closed and handed over, a part of its own; the next is a recording of its own, on a
    /// list of ours of its own (so a run of indirect executions held back and a batch of clamped arguments, a host
    /// list's and a draw state's, end there), and begins as the list began, with its reset, then makes the binding
    /// state again. What was written before the cut (a bottom-of-pipe write among it) is in the first part, what
    /// comes after in the next: the parts go to the queue in that order (`submitted`).
    #[test]
    fn a_cut_makes_a_part_that_begins_as_the_list_did() {
        let mut f = Front::default();
        let first = Arc::new(Recording::new(0));
        f.recording = Some(first.clone());
        f.begun_with = 0x5000;
        let pipeline = call(Plain::SET_PIPELINE as u64, &[0x6000]);
        let table = call(Plain::COMPUTE_TABLE as u64, &[2, 0x7000]);
        for words in [&pipeline, &table] {
            f.words.extend_from_slice(words);
            f.binding.noted(words);
        }
        f.words.extend(call(Plain::WRITE32 as u64, &[0x8000, 1, 0, 0]));
        f.cut();
        assert_eq!(f.parts.len(), 1);
        assert!(Arc::ptr_eq(&f.parts[0], &first), "the part so far");
        let next = f.recording.clone().unwrap();
        assert!(!Arc::ptr_eq(&next, &first), "a recording of its own");
        assert_eq!(held(&first.inner).handed, 1, "handed over");
        let mut expected = call(RESET, &[0x5000]);
        expected.extend(&pipeline);
        expected.extend(&table);
        assert_eq!(f.words, expected, "its reset, then the binding state again");
        // What the first part was given ends with its close.
        let given: Vec<u64> = {
            let inner = held(&first.inner);
            inner.chunks.iter().chain(inner.kept.iter()).flatten().copied().collect()
        };
        if !given.is_empty() {
            assert_eq!(given[given.len() - 1] & 0xffff, CLOSE);
            assert!(given.windows(1).any(|w| w[0] & 0xffff == Plain::WRITE32 as u64), "the write before the cut");
        }
        assert!(!f.words.iter().any(|&w| w & 0xffff == Plain::WRITE32 as u64 && w >> 16 == 4), "not in the next part");
        // Both go to the queue, the first part first.
        f.words.clear();
        f.closed = true;
        let mut recordings = f.parts.clone();
        recordings.extend(f.recording.clone());
        assert!(Arc::ptr_eq(&recordings[0], &first) && Arc::ptr_eq(&recordings[1], &next));
        // (Nothing of it is run: the recordings are let go.)
        first.abandoned.store(true, std::sync::atomic::Ordering::Release);
        next.abandoned.store(true, std::sync::atomic::Ordering::Release);
    }
}
