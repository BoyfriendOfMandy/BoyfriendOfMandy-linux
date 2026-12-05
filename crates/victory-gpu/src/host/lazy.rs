//! Fewer compares of big copies in the card's memory (`VICTORY_LAZY_COMPARE_MB=<MiB>`,
//! off by default). Upstream f7cc776d and e3985af9 (ballsimulation; the second found
//! in review by Machad3x), as Darner carries them; `notes/TRACKING-COSTS.md` says where
//! this tree's port departs.
//!
//! A copy whose shader writes are declared is compared on the card after
//! every submission, every declared piece. For the constants heap
//! (174 MB) that is 2.2 GB of the card's reads a frame to find about
//! 2.6 MB that shaders wrote. With this switch, of a copy at least that
//! large, a submission compares only:
//!
//! - the pieces found written lately ("hot", for `VICTORY_LAZY_HOT`
//!   compares, 64 by default, after the last time one was found written);
//! - the pieces about to be sent up that were left out of a compare since
//!   their last one ("forced": they are not hashed again when sent, so the
//!   compare still sees what shaders wrote there before);
//! - the next `VICTORY_LAZY_SWEEP` pieces (128 by default) of those left
//!   out, in turn, so a piece written for the first time is found within a
//!   sweep of the copy.
//!
//! The other declared pieces are left out and marked pending; their hashes
//! stay as they were, so what shaders wrote there is found when the sweep
//! or a send reaches them. These compares store the hashes they make
//! (mode 2), so a piece the CPU sent up and nothing wrote is not found
//! again. What is found is fetched and merged as before: a merge takes only
//! the bytes that differ from the CPU's side, so a piece found that nothing
//! wrote costs a fetch and nothing else. Left out: shader bytes in a 4 KiB
//! page that the CPU sends up before the piece's compare are lost.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::shadow::{CardSpan, Shadow};

/// The smallest copy (bytes) taken this way, if on.
pub(super) fn min() -> Option<u64> {
    #[cfg(test)]
    if let Some((min, ..)) = IN_TEST.get() {
        return Some(min);
    }
    static MIN: OnceLock<Option<u64>> = OnceLock::new();
    *MIN.get_or_init(|| {
        let mb = std::env::var("VICTORY_LAZY_COMPARE_MB").ok()?.trim().parse::<u64>().ok().filter(|&mb| mb > 0)?;
        tracing::info!(
            mb,
            hot = hot_life(),
            sweep = sweep_len(),
            "copies in the card's memory this large are compared only where written lately, before a send, and in a sweep \
             (VICTORY_LAZY_COMPARE_MB)"
        );
        Some(mb << 20)
    })
}

#[cfg(test)]
thread_local! {
    /// For this thread's tests: [`min`] in bytes, [`hot_life`], [`sweep_len`] and [`narrow`].
    static IN_TEST: std::cell::Cell<Option<(u64, u8, usize, bool)>> = const { std::cell::Cell::new(None) };
}

fn hot_life() -> u8 {
    #[cfg(test)]
    if let Some((_, hot, ..)) = IN_TEST.get() {
        return hot;
    }
    static N: OnceLock<u8> = OnceLock::new();
    *N.get_or_init(|| std::env::var("VICTORY_LAZY_HOT").ok().and_then(|v| v.trim().parse().ok()).filter(|&n| n > 0).unwrap_or(64))
}

fn sweep_len() -> usize {
    #[cfg(test)]
    if let Some((_, _, sweep, _)) = IN_TEST.get() {
        return sweep;
    }
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| std::env::var("VICTORY_LAZY_SWEEP").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(128))
}

/// Whether what flights may write of such a copy counts, for the steps that
/// wait for flights or are done on the card in their order, as only its
/// pieces written lately (`VICTORY_LAZY_NARROW=1`, with
/// `VICTORY_LAZY_COMPARE_MB`). The skinning passes declare the whole
/// constants heap written; every constant read of it then waited or was
/// done on the card (5.5 ms a frame of planning on the submitting thread).
/// A piece written for the first time is read as the title has it until the
/// sweep finds it, as its write-back is late until then anyway.
pub(super) fn narrow() -> bool {
    #[cfg(test)]
    if let Some((.., narrow)) = IN_TEST.get() {
        return narrow;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = min().is_some() && std::env::var_os("VICTORY_LAZY_NARROW").is_some_and(|v| v == "1");
        if on {
            tracing::info!("flights' writes to big card copies count only where written lately (VICTORY_LAZY_NARROW)");
        }
        on
    })
}

/// Of the title range `[from, to)` of `shadow`: the parts in pieces written
/// lately, as title ranges.
pub(super) fn hot_within(shadow: &Shadow, from: usize, to: usize, out: &mut Vec<(usize, usize)>) {
    let start = shadow.span().0 as usize;
    let len = shadow.span().1 as usize;
    let (lo, hi) = (from.max(start) - start, to.min(start + len).saturating_sub(start));
    if lo >= hi {
        return;
    }
    let (first, last) = (shadow.card_piece_of(lo), shadow.card_piece_of(hi - 1));
    let states = STATES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(state) = states.as_ref().and_then(|s| s.get(&shadow.id())) else {
        return;
    };
    for piece in first..=last {
        if state.hot.get(piece as usize).is_some_and(|&h| h > 0) {
            let (a, b) = piece_offsets(shadow, piece);
            let (a, b) = (a.max(lo) + start, b.min(hi) + start);
            match out.last_mut() {
                // (`out` may hold other ranges already, above this one: the
                // callers sort and join after.)
                Some(last) if last.0 <= a && last.1 >= a => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
    }
}

/// Whether `shadow` is compared this way.
pub(super) fn on(shadow: &Shadow) -> bool {
    min().is_some_and(|min| shadow.span().1 >= min)
}

#[derive(Default)]
struct State {
    /// Per piece: compares left while it counts as written lately.
    hot: Vec<u8>,
    /// Per piece: left out of a compare since it was last compared.
    pending: Vec<bool>,
    /// Per piece: pending and sent up without being hashed again.
    forced: Vec<bool>,
    cursor: usize,
}

impl State {
    fn sized(&mut self, pieces: usize) {
        if self.hot.len() < pieces {
            self.hot.resize(pieces, 0);
            self.pending.resize(pieces, false);
            self.forced.resize(pieces, false);
        }
    }
}

static STATES: Mutex<Option<HashMap<u64, State>>> = Mutex::new(None);

/// Since the last line: pieces compared (hot, forced, swept), left out, found.
static STATS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn with<R>(shadow: &Shadow, f: impl FnOnce(&mut State) -> R) -> R {
    let pieces = pieces_of(shadow);
    let mut states = STATES.lock().unwrap_or_else(|e| e.into_inner());
    let state = states.get_or_insert_with(HashMap::new).entry(shadow.id()).or_default();
    state.sized(pieces);
    f(state)
}

/// How many pieces the copy has (piece 0 holds offset 0).
fn pieces_of(shadow: &Shadow) -> usize {
    let len = shadow.span().1 as usize;
    if len == 0 { 0 } else { shadow.card_piece_of(len - 1) as usize + 1 }
}

/// The offsets of the copy's piece `piece`.
fn piece_offsets(shadow: &Shadow, piece: u32) -> (usize, usize) {
    let full = shadow.card_run(0, usize::MAX);
    shadow.card_piece(&full, piece - full.first)
}

/// Contiguous runs of the sorted, unique `pieces`, as spans of the copy.
fn runs_of(shadow: &Shadow, pieces: &[u32]) -> Vec<CardSpan> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pieces.len() {
        let mut j = i + 1;
        while j < pieces.len() && pieces[j] == pieces[j - 1] + 1 {
            j += 1;
        }
        let lo = piece_offsets(shadow, pieces[i]).0;
        let hi = piece_offsets(shadow, pieces[j - 1]).1;
        if lo < hi {
            out.push(shadow.card_run(lo, hi));
        }
        i = j;
    }
    out
}

/// The hash passes after a send: of `runs`, the pending pieces are left
/// out (and forced into this submission's compare).
pub(super) fn hold_back(shadow: &Shadow, runs: Vec<CardSpan>) -> Vec<CardSpan> {
    let mut kept: Vec<u32> = with(shadow, |state| {
        let mut kept = Vec::new();
        for run in &runs {
            for piece in run.first..run.first + run.pieces {
                let p = piece as usize;
                if state.pending.get(p).copied().unwrap_or(false) {
                    state.forced[p] = true;
                } else {
                    kept.push(piece);
                }
            }
        }
        kept
    });
    kept.sort_unstable();
    kept.dedup();
    runs_of(shadow, &kept)
}

/// Of a declared `span` of the copy: the runs `[i0, i1)` of its pieces (by
/// index in the span) to compare now; the others are marked pending.
pub(super) fn select(shadow: &Shadow, span: &CardSpan) -> Vec<(u32, u32)> {
    with(shadow, |state| {
        let mut out: Vec<(u32, u32)> = Vec::new();
        let (mut now, mut left) = (0u64, 0u64);
        for i in 0..span.pieces {
            let p = (span.first + i) as usize;
            let Some(&hot) = state.hot.get(p) else {
                continue;
            };
            if hot > 0 || state.forced[p] {
                state.pending[p] = false;
                state.forced[p] = false;
                now += 1;
                match out.last_mut() {
                    Some(last) if last.1 == i => last.1 = i + 1,
                    _ => out.push((i, i + 1)),
                }
            } else {
                state.pending[p] = true;
                left += 1;
            }
        }
        STATS[0].fetch_add(now, Ordering::Relaxed);
        STATS[3].fetch_add(left, Ordering::Relaxed);
        out
    })
}

/// After the declared spans: the copy's forced pieces still pending, and the
/// next pending pieces of the sweep, as spans to compare now.
pub(super) fn sweep(shadow: &Shadow) -> Vec<CardSpan> {
    let pieces: Vec<u32> = with(shadow, |state| {
        let n = state.pending.len();
        let mut out = Vec::new();
        for p in 0..n {
            if state.forced[p] {
                state.forced[p] = false;
                state.pending[p] = false;
                out.push(p as u32);
            }
        }
        STATS[1].fetch_add(out.len() as u64, Ordering::Relaxed);
        let (mut taken, mut looked) = (0, 0);
        while taken < sweep_len() && looked < n {
            let p = state.cursor % n.max(1);
            state.cursor = (p + 1) % n.max(1);
            looked += 1;
            if state.pending[p] {
                state.pending[p] = false;
                out.push(p as u32);
                taken += 1;
            }
        }
        STATS[2].fetch_add(taken as u64, Ordering::Relaxed);
        out
    });
    let mut pieces = pieces;
    pieces.sort_unstable();
    pieces.dedup();
    runs_of(shadow, &pieces)
}

/// A compared piece of the copy was found written (`flagged`) or not.
pub(super) fn found(shadow: &Shadow, span: &CardSpan, flagged: impl Fn(u32) -> bool) {
    let life = hot_life();
    let mut hits = 0;
    with(shadow, |state| {
        for i in 0..span.pieces {
            let p = (span.first + i) as usize;
            let Some(hot) = state.hot.get_mut(p) else {
                continue;
            };
            if flagged(i) {
                *hot = life;
                hits += 1;
            } else {
                *hot = hot.saturating_sub(1);
            }
        }
    });
    STATS[4].fetch_add(hits, Ordering::Relaxed);
    log();
}

fn log() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    if last.is_some_and(|t| now.duration_since(t).as_secs() < 5) {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    if first {
        return;
    }
    let [hot, forced, swept, left, found] = std::array::from_fn(|i| STATS[i].swap(0, Ordering::Relaxed));
    let hot_now: usize = STATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(0, |s| s.values().map(|s| s.hot.iter().filter(|&&h| h > 0).count()).sum());
    tracing::info!(
        hot,
        forced,
        swept,
        left,
        found,
        hot_now,
        "lazy compares in the last 5 s (VICTORY_LAZY_COMPARE_MB): pieces compared as written lately, before a send, in the \
         sweep; left out; found written; written lately now"
    );
}

#[cfg(test)]
mod tests {
    use super::{IN_TEST, found, hold_back, hot_within, min, narrow, on, select, sweep};
    use crate::shadow::{CardSpan, Shadow};
    use std::sync::Arc;

    const PIECE: usize = 64 << 10;
    const PIECES: usize = 96;
    const LEN: usize = PIECES * PIECE;
    /// The settings of these tests: copies of 1 MiB and up, a piece written lately for 4 compares, 8 pieces a
    /// sweep.
    const SWEEP: usize = 8;
    const SET: (u64, u8, usize, bool) = (1 << 20, 4, SWEEP, false);

    /// A copy in the card's memory of title memory at `start`, with nothing behind it: only its span and its
    /// pieces are asked for here.
    fn copy(start: u64) -> Arc<Shadow> {
        Shadow::unbacked(start, std::ptr::NonNull::dangling().as_ptr(), LEN as u64, true)
    }

    fn xorshift(state: &mut u64) -> usize {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        (*state >> 11) as usize
    }

    /// What the compare on the card and the landing work on, a piece at a time: of each piece, what shaders
    /// last wrote of it and what the processor last sent up of it. `card`: the copy on the card; `hash`:
    /// what the card's stored hashes are of; `title`: title memory.
    #[derive(Clone, PartialEq, Debug)]
    struct Model {
        card: Vec<(u32, u32)>,
        hash: Vec<(u32, u32)>,
        title: Vec<(u32, u32)>,
        compared: u64,
    }

    impl Model {
        fn new() -> Model {
            Model { card: vec![(0, 0); PIECES], hash: vec![(0, 0); PIECES], title: vec![(0, 0); PIECES], compared: 0 }
        }

        /// One submission, as `Host::submit` and the landing take a copy whose whole span is declared written:
        /// the processor's bytes of `sends` go up and are hashed again (`lazy`: but for the pieces
        /// [`hold_back`] keeps); the shaders write `writes`; the declared span is compared (`lazy`: the pieces
        /// [`select`] and [`sweep`] pick) and each piece found differing from its hash is landed, its hash
        /// stored (mode 2).
        fn submission(&mut self, shadow: &Arc<Shadow>, lazy: bool, sends: &[usize], writes: &[(usize, u32)]) {
            for &p in sends {
                self.title[p].1 += 1;
                self.card[p].1 = self.title[p].1;
            }
            let runs: Vec<CardSpan> = sends.iter().map(|&p| shadow.card_run(p * PIECE, (p + 1) * PIECE)).collect();
            let runs = if lazy { hold_back(shadow, runs) } else { runs };
            for run in runs {
                for p in run.first as usize..(run.first + run.pieces) as usize {
                    self.hash[p] = self.card[p];
                }
            }
            for &(p, value) in writes {
                self.card[p].0 = value;
            }
            let declared = shadow.card_run(0, LEN);
            let mut spans: Vec<CardSpan> = Vec::new();
            if lazy {
                for (i0, i1) in select(shadow, &declared) {
                    let (lo, hi) = (shadow.card_piece(&declared, i0).0, shadow.card_piece(&declared, i1 - 1).1);
                    spans.push(shadow.card_run(lo, hi));
                }
                spans.extend(sweep(shadow));
            } else {
                spans.push(declared);
            }
            for span in spans {
                let flagged: Vec<bool> =
                    (0..span.pieces).map(|i| self.card[(span.first + i) as usize] != self.hash[(span.first + i) as usize]).collect();
                if lazy {
                    found(shadow, &span, |i| flagged[i as usize]);
                }
                for i in 0..span.pieces {
                    let p = (span.first + i) as usize;
                    self.compared += 1;
                    if flagged[i as usize] {
                        // (The merge takes the bytes that differ from the processor's side: the shaders'.)
                        self.title[p].0 = self.card[p].0;
                    }
                    self.hash[p] = self.card[p];
                }
            }
        }

        /// The pieces whose shader bytes title memory does not hold yet.
        fn late(&self) -> Vec<usize> {
            (0..PIECES).filter(|&p| self.title[p].0 != self.card[p].0).collect()
        }
    }

    /// Unset, nothing is taken this way: every copy is compared as before.
    #[test]
    fn off_unless_asked_for() {
        assert!(std::env::var_os("VICTORY_LAZY_COMPARE_MB").is_none(), "the test wants the default");
        let shadow = copy(0x7a10_0000_0000);
        assert_eq!(min(), None);
        assert!(!on(&shadow) && !narrow());
    }

    /// The same sends and shader writes with the switch off and on: title memory ends with the same bytes,
    /// the card's. On the way a piece's shader bytes are late by one sweep of the copy at most, a piece
    /// written again and again lands in its own submission once it is known, and far fewer pieces are
    /// compared.
    #[test]
    fn a_copy_compared_lazily_lands_what_one_compared_whole_lands() {
        IN_TEST.set(Some(SET));
        let (eager_copy, lazy_copy) = (copy(0x7a20_0000_0000), copy(0x7a30_0000_0000));
        assert!(on(&lazy_copy));
        let (mut eager, mut lazy) = (Model::new(), Model::new());
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let within = PIECES.div_ceil(SWEEP) as u32 + 1;
        // Per piece: the submission of its oldest shader write the lazy title does not hold.
        let mut since: Vec<Option<u32>> = vec![None; PIECES];
        // Pieces the shaders write in every submission (the skinning pools), others now and then.
        let steady = [5usize, 6, 40, 77];
        const ROUNDS: u32 = 400;
        for round in 1..=ROUNDS + 2 * within {
            let quiet = round > ROUNDS;
            let mut writes: Vec<(usize, u32)> = Vec::new();
            let mut sends: Vec<usize> = Vec::new();
            if !quiet {
                writes.extend(steady.iter().map(|&p| (p, round)));
                for _ in 0..xorshift(&mut seed) % 3 {
                    writes.push((xorshift(&mut seed) % PIECES, round));
                }
                for _ in 0..xorshift(&mut seed) % 4 {
                    sends.push(xorshift(&mut seed) % PIECES);
                }
                sends.sort_unstable();
                sends.dedup();
            }
            eager.submission(&eager_copy, false, &sends, &writes);
            lazy.submission(&lazy_copy, true, &sends, &writes);
            assert!(eager.late().is_empty(), "round {round}: compared whole, everything lands at once");
            assert_eq!(eager.card, lazy.card, "round {round}");
            for &(p, _) in &writes {
                since[p].get_or_insert(round);
            }
            let late = lazy.late();
            for (p, since) in since.iter_mut().enumerate() {
                if !late.contains(&p) {
                    *since = None;
                } else if let Some(first) = *since {
                    assert!(round - first <= within, "round {round}: piece {p} written in {first} has not landed");
                }
            }
            // Known as written lately after the first sweep: in title memory with its submission.
            if round > within && !quiet {
                assert!(steady.iter().all(|p| !late.contains(p)), "round {round}: {late:?}");
            }
        }
        assert_eq!(lazy.title, eager.title);
        assert_eq!(lazy.title, lazy.card);
        assert!(lazy.compared * 4 < eager.compared, "{} against {}", lazy.compared, eager.compared);
        IN_TEST.set(None);
    }

    /// A piece left out of the compares whose bytes go up keeps its hashes ([`hold_back`]) and is compared
    /// with that submission: what shaders wrote there before is found, not hashed over.
    #[test]
    fn a_send_does_not_hide_what_shaders_wrote_in_a_piece_left_out() {
        IN_TEST.set(Some(SET));
        let shadow = copy(0x7a40_0000_0000);
        let mut model = Model::new();
        // Nothing written: all are left out but the sweep's.
        model.submission(&shadow, true, &[], &[]);
        // Shaders write piece 90, which the sweep (8 a submission from piece 8 on) is far from.
        model.submission(&shadow, true, &[], &[(90, 7)]);
        assert_eq!(model.late(), [90]);
        // The processor's bytes of it go up: found in this submission.
        model.submission(&shadow, true, &[90], &[]);
        assert!(model.late().is_empty());
        assert_eq!(model.title[90], (7, 1));
        IN_TEST.set(None);
    }

    /// What steps wait for with `VICTORY_LAZY_NARROW`: of a flight's declared range, the pieces written
    /// lately, each cut to the range; a piece below a range the list holds already is its own (e3985af9).
    #[test]
    fn steps_wait_for_the_pieces_written_lately_only() {
        IN_TEST.set(Some((SET.0, SET.1, SET.2, true)));
        assert!(narrow());
        let start = 0x7a50_0000_0000usize;
        let shadow = copy(start as u64);
        let whole = shadow.card_run(0, LEN);
        let _ = select(&shadow, &whole);
        found(&shadow, &whole, |i| matches!(i, 3 | 4 | 9));
        let mut out = Vec::new();
        hot_within(&shadow, start, start + LEN, &mut out);
        assert_eq!(out, [(start + 3 * PIECE, start + 5 * PIECE), (start + 9 * PIECE, start + 10 * PIECE)]);
        // Cut to the declared range.
        let mut out = Vec::new();
        hot_within(&shadow, start + 3 * PIECE + 100, start + 4 * PIECE + 8, &mut out);
        assert_eq!(out, [(start + 3 * PIECE + 100, start + 4 * PIECE + 8)]);
        // A range of another flight's above: the pieces below it are not joined onto it.
        let above = (start + 20 * PIECE, start + 30 * PIECE);
        let mut out = vec![above];
        hot_within(&shadow, start, start + LEN, &mut out);
        assert_eq!(out, [above, (start + 3 * PIECE, start + 5 * PIECE), (start + 9 * PIECE, start + 10 * PIECE)]);
        // No longer written lately after `hot` compares that found nothing.
        for _ in 0..SET.1 {
            found(&shadow, &whole, |_| false);
        }
        let mut out = Vec::new();
        hot_within(&shadow, start, start + LEN, &mut out);
        assert!(out.is_empty());
        IN_TEST.set(None);
    }
}
