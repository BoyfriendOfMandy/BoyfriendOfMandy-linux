//! Indirect executions joined (`VICTORY_INDIRECT_MERGE=1`, off by default):
//! an execution of one record that comes right after another on the same
//! host list is recorded with it, as one `ExecuteIndirect` of more records,
//! when nothing could tell the two apart:
//!
//! - no title call that records into the list came between them (a draw,
//!   a barrier, a copy, a target or viewport set), and the calls between
//!   them that set what the next draw or dispatch binds (pipeline, heaps,
//!   root constants, tables and views, vertex and index buffers: recorded
//!   only at that binding) set what was set
//!   ([`crate::draw::State::rebinds`]);
//! - neither has a count buffer, and each asks for one record (the title's
//!   records with a count are clamped one execution at a time, by a pass
//!   that writes the count the host reads: two would need a pass of their
//!   own that adds the counts);
//! - the same kind and host pipeline;
//! - its record needed no clamp pass of its own (it was placed in an open
//!   batch, or found in a window clamped ahead): a pass recorded for it
//!   would run before the executions held back;
//! - the binding of the run's last execution left the list's epoch
//!   ([`crate::host::HostList::epoch`]) where it found it, and nothing moved
//!   it since: no texture changed state, no twin was written, nothing was
//!   refreshed or copied, so binding again would record the same state;
//! - its record lies right after the run's last in the same scratch buffer,
//!   the run's step apart (a window's step, or a batch's slot). The run is
//!   recorded with a signature of that stride.
//!
//! The run's execution is held back ([`Held`]) until the list records
//! anything else: every title call that may record into the list, the
//! list's close, and the clamp passes and bindings of later executions
//! record it first ([`crate::host::HostList::flush_indirect`]). An
//! execution that joins records nothing: not its binding (as above, the
//! same), not the execution.
//!
//! shortcut: what a binding reads when it is recorded (descriptors copied
//! into host slots, title memory refreshed by address) is for a joined
//! execution as the run's first found it; the title's processor could have
//! written it between the two calls (on the console the card reads it when
//! the commands run, for both).
//!
//! The counters run with the switch off too: the frame line says how many
//! executions could have joined the one before them, and what kept the
//! others apart.
//!
//! `VICTORY_INDIRECT_MERGE=2` (build plan of 2026-12-06, part D1; what
//! `VICTORY_ARCH=new` asks for) joins two kinds of executions the rule
//! above keeps apart ([`verdict_at`]):
//!
//! - executions that differ only in root constants ([`Verdict::Carries`]):
//!   each record carries the user data its execution was bound with, in
//!   front of its arguments, and the run is recorded with a signature that
//!   sets those root constants per record (`super::carry`), one per root
//!   signature and set of parameters, made once. The execution that joins
//!   is bound as one that does not (its binding records root arguments
//!   only, which its record sets again); where the signature cannot be made,
//!   or there is no room left for carried records, the run stays as level 1
//!   keeps it (the run's user data bound again, its execution recorded,
//!   this one's bound again), and that is said once;
//! - executions with a count buffer or more than one record, when their
//!   records are clamped in the open batch ([`Call::slots`]): a batch's pass
//!   clamps each of their records into a slot of its own, and leaves a
//!   record past its execution's count empty (`super::batch::Table::place_counted`),
//!   so the run's execution runs the sum of their counts. A record clamped by
//!   a pass of its own still keeps its execution apart: what clamps it now
//!   comes before the next execution's arguments, and that is the place of
//!   `VICTORY_CLAMP_ONCE=2` (one clamp after the pass that wrote them).
//!
//! shortcut: root views the title moves between two executions keep them
//! apart at level 2 too ([`Verdict::Rebound`]): the root shader resource
//! and unordered access views are bound as one-view tables, which a record
//! cannot set (`crate::pipeline::host::bounded_root_srvs`), and a constant
//! buffer view the card needs on 256 bytes is a copy made per binding.

use windows::Win32::Graphics::Direct3D12::*;

/// How far executions are joined: `VICTORY_INDIRECT_MERGE=1` by today's rule, `2` (which `VICTORY_ARCH=new` asks
/// for) beyond it ([`verdict_at`]); anything else is off, as before. Both need batches of clamped arguments
/// (`VICTORY_INDIRECT_BATCH` 1 or 2). With `VICTORY_AB` naming the switch (diagnostics builds): the level asked for
/// (at least 1) in its phases on, off in the others.
pub(crate) fn level() -> u8 {
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Some(on) = crate::ab::pick("VICTORY_INDIRECT_MERGE") {
        return if on && prerequisites() { asked().max(1) } else { 0 };
    }
    static LEVEL: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *LEVEL.get_or_init(|| level_from(asked(), prerequisites))
}

/// The level `VICTORY_INDIRECT_MERGE` asks for (`crate::switch::built_level`), read once.
fn asked() -> u8 {
    static ASKED: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| crate::switch::built_level("VICTORY_INDIRECT_MERGE", 2, 0))
}

/// [`level`] of the level asked for, which stands only if `prerequisites` are met.
pub(crate) fn level_from(asked: u8, prerequisites: impl FnOnce() -> bool) -> u8 {
    if asked >= 1 && prerequisites() { asked } else { 0 }
}

/// The prerequisites of joining, said once if missing (`crate::switch::prerequisites`).
fn prerequisites() -> bool {
    static MET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *MET.get_or_init(|| crate::switch::prerequisites("VICTORY_INDIRECT_MERGE"))
}

/// Whether level 2 may come on in this run (asked for, or named by `VICTORY_AB`): batches then take the room
/// carried records need from the start (`super::batch::room`), as a run cannot change it once lists are recorded.
pub(crate) fn wide() -> bool {
    static WIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WIDE.get_or_init(|| {
        #[cfg(all(windows, feature = "diagnostics"))]
        if crate::ab::bit("VICTORY_INDIRECT_MERGE").is_some() {
            return asked() >= 2 && prerequisites();
        }
        level() >= 2
    })
}

/// An indirect execution as the joining weighs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Call {
    /// The list's title calls before it ([`crate::host::HostList::title_calls`]).
    pub(crate) calls: u64,
    /// The title's changes of the binding before it, of root constants and
    /// of the rest ([`crate::draw::State::rebinds`]).
    pub(crate) rebinds: [u64; 2],
    /// PC numbering: 0 draw, 1 indexed draw, 2 dispatch, 10 mesh dispatch.
    pub(crate) kind: u32,
    /// The host pipeline (its object's address).
    pub(crate) pipeline: usize,
    /// One record and no count buffer.
    pub(crate) single: bool,
    /// The records it runs (1 for one record; at level 2 an execution with a count buffer runs its most, those past
    /// the count left empty).
    pub(crate) records: u32,
    /// Its records are slots of the open batch, each clamped by the batch's pass (`super::batch::Table`).
    pub(crate) slots: bool,
    /// Kept alone whatever comes before or after it: structure builders,
    /// and mesh dispatches under `VICTORY_MESH_TEST=scissor` (scissors set
    /// around each).
    pub(crate) alone: bool,
    /// A clamp pass was recorded for its record (its own, a window's or a
    /// batch's that it opened).
    pub(crate) clamped: bool,
    /// The list's epoch before its binding.
    pub(crate) epoch: u64,
    /// The scratch buffer its record is in (the object's address), the
    /// record's offset there, and the bytes from one record to the next
    /// there.
    pub(crate) buffer: usize,
    pub(crate) at: u64,
    pub(crate) step: u32,
}

/// Executions recorded as one, or that could have been: the joining's
/// view of a list's last indirect executions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) kind: u32,
    pub(crate) pipeline: usize,
    /// Every execution of it is one record without a count buffer.
    pub(crate) single: bool,
    /// Every record of it is a slot of a batch ([`Call::slots`]).
    pub(crate) slots: bool,
    /// Its records carry their executions' user data (level 2, [`Verdict::Carries`]).
    pub(crate) carried: bool,
    pub(crate) alone: bool,
    pub(crate) buffer: usize,
    /// The first record's offset, the step between records, and the
    /// records.
    pub(crate) at: u64,
    pub(crate) step: u32,
    pub(crate) records: u32,
    /// The list's title calls, the title's changes of the binding, and the
    /// list's epoch, after the last execution.
    pub(crate) calls: u64,
    pub(crate) rebinds: [u64; 2],
    pub(crate) epoch: u64,
    /// The last execution's binding left the epoch where it found it.
    pub(crate) settled: bool,
}

impl Run {
    /// A run of `call` alone, which left the list's epoch at `epoch`.
    pub(crate) fn of(call: &Call, epoch: u64) -> Run {
        Run {
            kind: call.kind,
            pipeline: call.pipeline,
            single: call.single,
            slots: call.slots,
            carried: false,
            alone: call.alone,
            buffer: call.buffer,
            at: call.at,
            step: call.step,
            records: call.records.max(1),
            calls: call.calls,
            rebinds: call.rebinds,
            epoch,
            settled: epoch == call.epoch,
        }
    }

    /// `call` (which [`Verdict::Joins`] it) is the run's last execution
    /// now; its binding left the epoch at `epoch` (its call's own when it
    /// was not bound again).
    pub(crate) fn join(&mut self, call: &Call, epoch: u64) {
        self.records += call.records.max(1);
        self.single &= call.single;
        self.slots &= call.slots;
        self.calls = call.calls;
        self.rebinds = call.rebinds;
        self.settled = epoch == call.epoch;
        self.epoch = epoch;
    }

    /// Where the next record of the run would be.
    pub(crate) fn next(&self) -> u64 {
        self.at + u64::from(self.records) * u64::from(self.step)
    }
}

/// Whether an execution joins a list's run, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Joins,
    /// The first indirect execution of the list (since its reset).
    First,
    /// A title call that records into the list came between.
    Between,
    /// It or the run has a count buffer or more than one record.
    Counted,
    /// It or the run is kept alone ([`Call::alone`]).
    Alone,
    /// Another kind of execution, or another pipeline.
    Differs,
    /// A clamp pass was recorded for it.
    Clamped,
    /// The title changed the binding between (pipeline, heaps, tables,
    /// views, buffers).
    Rebound,
    /// The title changed root constants between, and nothing else of the
    /// binding (a signature that sets root constants per record could
    /// join these).
    Constants,
    /// The run's last binding moved the list's epoch, or something moved
    /// it since.
    Unsettled,
    /// Its record is not the one after the run's last in the same buffer,
    /// the run's step apart.
    Apart,
    /// Level 2: it joins, its record carrying its user data (it differs from
    /// the run's in root constants, or the run's records carry theirs).
    Carries,
}

/// The rules (the module's) of level 1: whether `call` joins `run`, the
/// list's run when the call came.
#[cfg(test)]
pub(crate) fn verdict(run: Option<&Run>, call: &Call) -> Verdict {
    verdict_at(1, run, call)
}

/// [`verdict`] at a level of joining ([`level`]; 0 weighs as 1 does, for
/// the frame line). Level 2 lets through executions with more records or a
/// count buffer whose records are a batch's slots (they join as any other,
/// one after the other in the buffer), and executions that differ from the
/// run only in root constants, or join a run whose records carry their
/// user data ([`Verdict::Carries`]): one record each, in a batch's slots,
/// bound in the same buffer (the join places their records itself, one
/// after the other).
pub(crate) fn verdict_at(level: u8, run: Option<&Run>, call: &Call) -> Verdict {
    let Some(run) = run else {
        return Verdict::First;
    };
    let wide = level >= 2;
    // Executions whose records the run can carry, one record each in a batch's slots.
    let carriable = wide && call.single && run.single && call.slots && run.slots;
    let constants = call.rebinds[0] != run.rebinds[0];
    if call.calls != run.calls {
        Verdict::Between
    } else if ((!call.single || !run.single) && !(wide && call.slots && run.slots)) || (run.carried && !call.single) {
        Verdict::Counted
    } else if call.alone || run.alone {
        Verdict::Alone
    } else if call.kind != run.kind || call.pipeline != run.pipeline {
        Verdict::Differs
    } else if call.clamped {
        Verdict::Clamped
    } else if call.rebinds[1] != run.rebinds[1] {
        Verdict::Rebound
    } else if constants && !carriable {
        Verdict::Constants
    } else if !run.settled || call.epoch != run.epoch {
        Verdict::Unsettled
    } else if constants || run.carried {
        // Placed by the join after the run's last carried record: only the
        // buffer has to be the run's.
        if call.buffer == run.buffer { Verdict::Carries } else { Verdict::Apart }
    } else if call.buffer != run.buffer || call.step != run.step || call.at != run.next() {
        Verdict::Apart
    } else {
        Verdict::Joins
    }
}

/// A run's execution not recorded yet: the signature it is recorded with
/// (of the title's stride for one record, of the run's step for more) and
/// the scratch buffer it reads.
pub(crate) struct Held {
    pub(crate) signature: ID3D12CommandSignature,
    pub(crate) buffer: ID3D12Resource,
    /// At level 2: what the run's records need to carry their user data, or
    /// to be recorded after a join that could not carry it (`super::carry`).
    pub(crate) carry: Option<Box<super::carry::Pending>>,
}

impl Held {
    /// Records the execution of `run`.
    pub(crate) fn record(&self, list: &ID3D12GraphicsCommandList, run: &Run) {
        // SAFETY: an open list with the run's binding set (nothing was
        // recorded since: everything that records records this first); the
        // run's records are in `buffer`, which `self` holds; the signature
        // is cached for the process.
        unsafe { list.ExecuteIndirect(&self.signature, run.records, &self.buffer, run.at, None, 0) };
    }
}

/// Of indirect executions run, by [`Verdict`], then those joined: added by
/// every translating thread at each execution, so striped by thread
/// (`crate::stripes`).
static COUNTS: crate::stripes::Striped<13> = crate::stripes::Striped::new();
const JOINED: usize = 12;

/// An execution ran with `verdict`; `joined` if it was recorded with the
/// run before it (counted for the frame log too, `crate::tiers`).
pub(crate) fn count(verdict: Verdict, joined: bool) {
    COUNTS.add(verdict as usize, 1);
    if joined {
        COUNTS.add(JOINED, 1);
        crate::tiers::count(crate::tiers::Count::IndirectMerged, 1);
    }
}

/// The frame line of the joining: per frame of the last `frames`.
pub(crate) fn line(frames: f64) {
    let taken = COUNTS.take();
    let [joins, first, between, counted, alone, differs, clamped, rebound, constants, unsettled, apart, carries, joined] =
        std::array::from_fn::<f64, 13, _>(|i| taken[i] as f64 / frames);
    let all =
        joins + first + between + counted + alone + differs + clamped + rebound + constants + unsettled + apart + carries;
    if all == 0.0 {
        return;
    }
    tracing::info!(
        "indirect executions per frame: {all:.0}, {joins:.0} could join the one before them in one execution \
         (VICTORY_INDIRECT_MERGE joins them: now level {}), {carries:.0} could join carrying their root constants \
         (level 2), {joined:.0} joined; of the others {first:.0} first on their list, {between:.0} after a title call \
         that records, {counted:.0} with a count buffer or more records (theirs or the one's before) not in a batch's \
         slots, {alone:.0} kept alone, {differs:.0} of another kind or pipeline, {clamped:.0} clamped by a pass of \
         their own, {rebound:.0} after the title changed their binding, {constants:.0} after it changed root \
         constants only, {unsettled:.0} after a binding that changed the list, {apart:.0} with their record apart",
        level()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAW: u32 = 0;
    const DISPATCH: u32 = 2;

    /// A batched dispatch record in slot `slot` of buffer 0x100, after
    /// `calls` title calls, at epoch 7.
    fn call(calls: u64, slot: u64) -> Call {
        Call {
            calls,
            rebinds: [2, 5],
            kind: DISPATCH,
            pipeline: 0x5000,
            single: true,
            records: 1,
            slots: true,
            alone: false,
            clamped: false,
            epoch: 7,
            buffer: 0x100,
            at: 64 + slot * 32,
            step: 32,
        }
    }

    #[test]
    fn the_next_record_with_nothing_between_joins() {
        let first = call(3, 0);
        let mut run = Run::of(&first, 7);
        assert!(run.settled);
        let second = call(3, 1);
        assert_eq!(verdict(Some(&run), &second), Verdict::Joins);
        run.join(&second, second.epoch);
        assert_eq!((run.records, run.next()), (2, 64 + 2 * 32));
        // The third follows the second.
        assert_eq!(verdict(Some(&run), &call(3, 2)), Verdict::Joins);
        // Not the second again, nor one past the next.
        assert_eq!(verdict(Some(&run), &call(3, 1)), Verdict::Apart);
        assert_eq!(verdict(Some(&run), &call(3, 3)), Verdict::Apart);
    }

    #[test]
    fn the_first_of_a_list_joins_nothing() {
        assert_eq!(verdict(None, &call(0, 0)), Verdict::First);
    }

    #[test]
    fn a_title_call_between_keeps_them_apart() {
        let run = Run::of(&call(3, 0), 7);
        assert_eq!(verdict(Some(&run), &call(4, 1)), Verdict::Between);
    }

    #[test]
    fn counts_and_more_records_keep_them_apart() {
        let run = Run::of(&call(3, 0), 7);
        let counted = Call { single: false, ..call(3, 1) };
        assert_eq!(verdict(Some(&run), &counted), Verdict::Counted);
        // Nor does a single record join a run of a counted one.
        let run = Run::of(&Call { single: false, ..call(3, 0) }, 7);
        assert_eq!(verdict(Some(&run), &call(3, 1)), Verdict::Counted);
    }

    #[test]
    fn executions_kept_alone_join_nothing() {
        let run = Run::of(&call(3, 0), 7);
        assert_eq!(verdict(Some(&run), &Call { alone: true, ..call(3, 1) }), Verdict::Alone);
        let run = Run::of(&Call { alone: true, ..call(3, 0) }, 7);
        assert_eq!(verdict(Some(&run), &call(3, 1)), Verdict::Alone);
    }

    #[test]
    fn another_kind_or_pipeline_keeps_them_apart() {
        let run = Run::of(&call(3, 0), 7);
        assert_eq!(verdict(Some(&run), &Call { kind: DRAW, ..call(3, 1) }), Verdict::Differs);
        assert_eq!(verdict(Some(&run), &Call { pipeline: 0x6000, ..call(3, 1) }), Verdict::Differs);
    }

    #[test]
    fn a_binding_the_title_changed_keeps_them_apart() {
        let run = Run::of(&call(3, 0), 7);
        // Another table or view between: not joined.
        assert_eq!(verdict(Some(&run), &Call { rebinds: [2, 6], ..call(3, 1) }), Verdict::Rebound);
        // Root constants only: what a signature with root constants could join.
        assert_eq!(verdict(Some(&run), &Call { rebinds: [3, 5], ..call(3, 1) }), Verdict::Constants);
        assert_eq!(verdict(Some(&run), &Call { rebinds: [3, 6], ..call(3, 1) }), Verdict::Rebound);
        // A joined execution carries the counts on.
        let mut run = Run::of(&call(3, 0), 7);
        run.join(&call(3, 1), 7);
        assert_eq!(verdict(Some(&run), &call(3, 2)), Verdict::Joins);
    }

    #[test]
    fn a_record_clamped_by_a_pass_of_its_own_does_not_join() {
        let run = Run::of(&call(3, 0), 7);
        assert_eq!(verdict(Some(&run), &Call { clamped: true, ..call(3, 1) }), Verdict::Clamped);
    }

    #[test]
    fn a_binding_that_changed_the_list_keeps_the_next_apart() {
        // Its binding moved the epoch from 7 to 8 (a texture changed state).
        let mut run = Run::of(&call(3, 0), 8);
        assert!(!run.settled);
        assert_eq!(verdict(Some(&run), &Call { epoch: 8, ..call(3, 1) }), Verdict::Unsettled);
        // Settled, but something moved the epoch since.
        run = Run::of(&call(3, 0), 7);
        assert_eq!(verdict(Some(&run), &Call { epoch: 9, ..call(3, 1) }), Verdict::Unsettled);
        // A second execution whose binding settles starts a run the third
        // can join.
        let second = Call { epoch: 8, ..call(3, 1) };
        let mut run = Run::of(&second, 8);
        assert_eq!(verdict(Some(&run), &Call { epoch: 8, ..call(3, 2) }), Verdict::Joins);
        // A joined execution whose binding moved the epoch unsettles the run.
        run.join(&Call { epoch: 8, ..call(3, 2) }, 9);
        assert_eq!(verdict(Some(&run), &Call { epoch: 9, ..call(3, 3) }), Verdict::Unsettled);
    }

    #[test]
    fn records_must_follow_in_the_same_buffer_at_the_same_step() {
        let run = Run::of(&call(3, 0), 7);
        assert_eq!(verdict(Some(&run), &Call { buffer: 0x200, ..call(3, 1) }), Verdict::Apart);
        // A window walked at 48 bytes is not a run of 32-byte slots.
        assert_eq!(verdict(Some(&run), &Call { step: 48, at: 64 + 48, ..call(3, 1) }), Verdict::Apart);
        // The same record again (a batch gives a repeated record its slot).
        assert_eq!(verdict(Some(&run), &call(3, 0)), Verdict::Apart);
    }

    #[test]
    fn the_title_calls_come_first_among_the_reasons() {
        let run = Run::of(&call(3, 0), 8);
        let other = Call { kind: DRAW, clamped: true, single: false, epoch: 9, buffer: 0x200, ..call(4, 5) };
        assert_eq!(verdict(Some(&run), &other), Verdict::Between);
    }

    /// A level stands only with its prerequisites, which are not asked of
    /// one that is off.
    #[test]
    fn a_level_stands_with_its_prerequisites() {
        assert_eq!(level_from(0, || panic!("asked")), 0);
        assert_eq!(level_from(1, || true), 1);
        assert_eq!(level_from(2, || true), 2);
        assert_eq!(level_from(2, || false), 0, "VICTORY_INDIRECT_BATCH=0: off");
    }

    /// The rule before level 2 (its text then), for the equivalence below.
    fn old_verdict(run: Option<&Run>, call: &Call) -> Verdict {
        let Some(run) = run else {
            return Verdict::First;
        };
        if call.calls != run.calls {
            Verdict::Between
        } else if !call.single || !run.single {
            Verdict::Counted
        } else if call.alone || run.alone {
            Verdict::Alone
        } else if call.kind != run.kind || call.pipeline != run.pipeline {
            Verdict::Differs
        } else if call.clamped {
            Verdict::Clamped
        } else if call.rebinds[1] != run.rebinds[1] {
            Verdict::Rebound
        } else if call.rebinds[0] != run.rebinds[0] {
            Verdict::Constants
        } else if !run.settled || call.epoch != run.epoch {
            Verdict::Unsettled
        } else if call.buffer != run.buffer || call.step != run.step || call.at != run.next() {
            Verdict::Apart
        } else {
            Verdict::Joins
        }
    }

    fn xorshift(state: &mut u64) -> u64 {
        let mut x = *state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *state = x;
        x
    }

    /// A call of seeded fields, each of two or three values, so that runs
    /// and calls meet often.
    fn seeded(r: u64) -> Call {
        let bit = |n: u32| r >> n & 1 != 0;
        Call {
            calls: 3 + (r & 1),
            rebinds: [2 + (r >> 1 & 1), 5 + (r >> 2 & 1)],
            kind: if bit(3) { DISPATCH } else { DRAW },
            pipeline: if bit(4) { 0x5000 } else { 0x6000 },
            single: !bit(5),
            records: if bit(5) { 1 + (r >> 20 & 7) as u32 } else { 1 },
            slots: !bit(6),
            alone: bit(7) && bit(8),
            clamped: bit(9) && bit(10),
            epoch: 7 + (r >> 11 & 1),
            buffer: if bit(12) && bit(13) { 0x200 } else { 0x100 },
            at: 64 + (r >> 14 & 3) * 32,
            step: if bit(16) && bit(17) { 48 } else { 32 },
        }
    }

    /// Level 1 (and 0, for the frame line) weighs every run and call as the
    /// rule did before level 2, whatever the fields level 2 added say.
    #[test]
    fn level_1_weighs_as_before() {
        let mut seed = 0x3E26_E5EE_D000_0001u64;
        for _ in 0..20_000 {
            let first = seeded(xorshift(&mut seed));
            let mut run = Run::of(&first, 7 + (xorshift(&mut seed) & 1));
            if xorshift(&mut seed) & 3 == 0 {
                let second = Call { at: run.next(), ..first };
                run.join(&second, second.epoch);
            }
            let call = seeded(xorshift(&mut seed));
            let old = old_verdict(Some(&run), &call);
            assert_eq!(verdict(Some(&run), &call), old, "{run:?} {call:?}");
            assert_eq!(verdict_at(0, Some(&run), &call), old);
        }
        assert_eq!(verdict(None, &call(0, 0)), old_verdict(None, &call(0, 0)));
    }

    /// Level 2: executions that differ only in root constants join,
    /// carrying them, when both are one record in a batch's slots; else
    /// they stay apart as at level 1.
    #[test]
    fn level_2_carries_root_constants_of_single_records_in_slots() {
        let run = Run::of(&call(3, 0), 7);
        let other_constants = Call { rebinds: [3, 5], ..call(3, 1) };
        assert_eq!(verdict_at(1, Some(&run), &other_constants), Verdict::Constants);
        assert_eq!(verdict_at(2, Some(&run), &other_constants), Verdict::Carries);
        // Anywhere in the run's buffer: the join places the record itself.
        let elsewhere = Call { rebinds: [3, 5], at: 4096, ..call(3, 1) };
        assert_eq!(verdict_at(2, Some(&run), &elsewhere), Verdict::Carries);
        // Not in another buffer.
        let other_buffer = Call { rebinds: [3, 5], buffer: 0x200, ..call(3, 1) };
        assert_eq!(verdict_at(2, Some(&run), &other_buffer), Verdict::Apart);
        // Not a record clamped alone, nor one with a count.
        let alone = Call { rebinds: [3, 5], slots: false, ..call(3, 1) };
        assert_eq!(verdict_at(2, Some(&run), &alone), Verdict::Constants);
        let counted = Call { rebinds: [3, 5], single: false, records: 4, ..call(3, 1) };
        assert_eq!(verdict_at(2, Some(&run), &counted), Verdict::Constants);
        // Nor past anything else level 1 keeps apart for.
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 6], ..call(3, 1) }), Verdict::Rebound);
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 5], ..call(4, 1) }), Verdict::Between);
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 5], clamped: true, ..call(3, 1) }), Verdict::Clamped);
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 5], epoch: 9, ..call(3, 1) }), Verdict::Unsettled);
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 5], pipeline: 1, ..call(3, 1) }), Verdict::Differs);
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 5], alone: true, ..call(3, 1) }), Verdict::Alone);
        // A run that carries: the next joins carrying too, its constants the
        // same or not; one with a count does not.
        let mut carried = Run::of(&call(3, 0), 7);
        carried.join(&other_constants, 7);
        carried.carried = true;
        assert_eq!(verdict_at(2, Some(&carried), &Call { rebinds: [3, 5], ..call(3, 2) }), Verdict::Carries);
        assert_eq!(verdict_at(2, Some(&carried), &Call { rebinds: [4, 5], ..call(3, 7) }), Verdict::Carries);
        let counted = Call { rebinds: [3, 5], single: false, records: 2, ..call(3, 2) };
        assert_eq!(verdict_at(2, Some(&carried), &counted), Verdict::Counted);
    }

    /// Level 2: executions with a count buffer or more records join when
    /// their records are a batch's slots, one after the other; the run
    /// takes all their records.
    #[test]
    fn level_2_joins_counted_executions_in_slots() {
        let counted = |calls, slot, records| Call { single: false, records, ..call(calls, slot) };
        let first = counted(3, 0, 4);
        let mut run = Run::of(&first, 7);
        assert_eq!((run.records, run.next()), (4, 64 + 4 * 32));
        assert_eq!(verdict_at(1, Some(&run), &counted(3, 4, 2)), Verdict::Counted);
        assert_eq!(verdict_at(2, Some(&run), &counted(3, 4, 2)), Verdict::Joins);
        run.join(&counted(3, 4, 2), 7);
        assert_eq!((run.records, run.next(), run.single), (6, 64 + 6 * 32, false));
        // A single record after them joins too, and the run counts it.
        assert_eq!(verdict_at(2, Some(&run), &call(3, 6)), Verdict::Joins);
        // Apart, or not in slots: kept apart.
        assert_eq!(verdict_at(2, Some(&run), &counted(3, 7, 2)), Verdict::Apart);
        let alone = Call { slots: false, ..counted(3, 6, 2) };
        assert_eq!(verdict_at(2, Some(&run), &alone), Verdict::Counted);
        let run_alone = Run::of(&Call { slots: false, ..counted(3, 0, 4) }, 7);
        assert_eq!(verdict_at(2, Some(&run_alone), &call(3, 4)), Verdict::Counted);
        // A run with a count does not carry root constants.
        assert_eq!(verdict_at(2, Some(&run), &Call { rebinds: [3, 5], ..call(3, 6) }), Verdict::Constants);
    }
}
