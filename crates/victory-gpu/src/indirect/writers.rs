//! What wrote the records an open batch clamped (build plan of 2026-12-06,
//! part D2, `VICTORY_CLAMP_ONCE=2`).
//!
//! With `VICTORY_CLAMP_ONCE=1` every dispatch whose programs can store to a
//! buffer ends the open batch (or marks it for the title's next wait,
//! `VICTORY_INDIRECT_BATCH=2`): its writes were not known, so it was taken to
//! write every argument buffer (`crate::draw` `clamp_once`). At level 2 a
//! dispatch whose binding declared all it writes (`crate::elide::Footprint`)
//! leaves the batch open, and the ranges it wrote are kept here. A record is
//! then, for the open batch's pass:
//!
//! - clamped: written (if at all) before the pass: an execution reads it
//!   from the batch, with no pass of its own;
//! - read: so read by an execution;
//! - written: written since the pass (or by work whose writes are not
//!   known): it is clamped again, by a new batch.
//!
//! A new batch starts every record clamped again; a write re-arms what it
//! wrote. Where the title waits after a write over records the batch had
//! clamped (the pass that wrote an argument buffer is done), the new batch is
//! opened there, right after that pass, and covers every record later
//! executions read (`crate::draw` `State::synced_on`). A draw or dispatch of
//! the pass that was dropped (it did not run on the host) leaves what it
//! would have written unknown: every record is taken as written, and the
//! clamp stays at the execution that reads it.

use crate::elide::{Footprint, meet};

/// Where a record (or count) of the open batch stands ([`Writers::state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arg {
    /// Written since the batch's pass: to be clamped again.
    Written,
    /// Clamped by the pass, read by no execution yet.
    Clamped,
    /// Clamped by the pass and read.
    Read,
}

/// What was written since an open batch's pass, and what was read from it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Writers {
    /// Title ranges written since the pass by work whose writes are known.
    written: Vec<(u64, u64)>,
    /// Since the pass, work whose writes are not known was recorded, or a
    /// draw or dispatch was dropped.
    unknown: bool,
    /// The title ranges executions read from the batch.
    read: Vec<(u64, u64)>,
}

impl Writers {
    /// Work of footprint `f` was recorded after the pass.
    pub(crate) fn wrote(&mut self, f: &Footprint) {
        if f.unknown {
            self.unknown = true;
        } else {
            self.written.extend_from_slice(&f.writes);
        }
    }

    /// A draw or dispatch was dropped: what it would have written is not
    /// known.
    pub(crate) fn dropped(&mut self) {
        self.unknown = true;
    }

    /// Where `len` bytes at `at` stand.
    pub(crate) fn state(&self, at: u64, len: u64) -> Arg {
        let range = [(at, at.saturating_add(len))];
        if self.unknown || meet(&self.written, &range) {
            Arg::Written
        } else if meet(&self.read, &range) {
            Arg::Read
        } else {
            Arg::Clamped
        }
    }

    /// `len` bytes at `at` are read from the batch (they are not written,
    /// [`Writers::state`]).
    pub(crate) fn read(&mut self, at: u64, len: u64) {
        self.read.push((at, at.saturating_add(len)));
    }

    /// Whether a record executions read from the batch was written since its
    /// pass: the pass that wrote an argument buffer, after which (at the
    /// title's wait) the next clamp goes.
    pub(crate) fn rearmed(&self) -> bool {
        !self.read.is_empty() && (self.unknown || meet(&self.written, &self.read))
    }

    /// Whether executions read anything from the batch.
    pub(crate) fn was_read(&self) -> bool {
        !self.read.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writes(at: u64, len: u64) -> Footprint {
        let mut f = Footprint::default();
        f.write(at, len);
        f
    }

    /// Written, clamped, read; a new write re-arms what it wrote, and only
    /// that; a new pass clamps everything again.
    #[test]
    fn a_record_goes_from_written_to_clamped_to_read_and_back() {
        // A new batch: its pass clamps every record.
        let mut w = Writers::default();
        assert_eq!(w.state(0x1000, 12), Arg::Clamped);
        assert!(!w.rearmed());
        // Read by an execution.
        w.read(0x1000, 12);
        assert_eq!(w.state(0x1000, 12), Arg::Read);
        assert!(w.was_read());
        // A dispatch writes another buffer: nothing changes.
        w.wrote(&writes(0x8000, 0x100));
        assert_eq!((w.state(0x1000, 12), w.state(0x1020, 12)), (Arg::Read, Arg::Clamped));
        assert!(!w.rearmed());
        // A dispatch writes the record: written, to be clamped again; and
        // the title's next wait folds the next clamp in.
        w.wrote(&writes(0x1004, 4));
        assert_eq!(w.state(0x1000, 12), Arg::Written);
        assert_eq!(w.state(0x100c, 12), Arg::Clamped, "the next record is not");
        assert!(w.rearmed());
        // The next batch: clamped again.
        let w = Writers::default();
        assert_eq!(w.state(0x1000, 12), Arg::Clamped);
    }

    /// Writes not known, and a dropped draw of the pass: every record is
    /// written, and its clamp stays at the execution that reads it.
    #[test]
    fn unknown_writes_and_dropped_draws_take_every_record_as_written() {
        let mut w = Writers::default();
        w.read(0x1000, 12);
        w.wrote(&Footprint::unknown());
        assert_eq!((w.state(0x1000, 12), w.state(0x9000, 4)), (Arg::Written, Arg::Written));
        assert!(w.rearmed());
        let mut w = Writers::default();
        w.dropped();
        assert_eq!(w.state(0x1000, 12), Arg::Written);
        assert!(!w.rearmed(), "nothing was read from it");
        w.read(0x2000, 4);
        assert!(w.rearmed());
    }
}
