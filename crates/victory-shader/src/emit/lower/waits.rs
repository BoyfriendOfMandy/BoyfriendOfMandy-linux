//! Bounds on the wait loops the translation adds that had none (`VICTORY_BOUNDED_WAITS`): the
//! half-meet's wait for the other half of its console wave ([`Lower::half_meet_at`]) and the
//! compare-exchange loops of an LDS subtract and of an LDS float minimum or maximum
//! ([`Lower::cas_loop`]). A child module of the lowering so it shares its state.

use super::{Bin, Lower, Tag, Term, V, pred};

#[cfg(test)]
thread_local! {
    /// A test's choice for [`bounded_waits`], for its thread only.
    pub(in crate::emit) static TEST_BOUNDED_WAITS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Iterations of a bounded wait loop ([`bounded_waits`]) after which it is left: a poll of the
/// other half's count in a half-meet, an attempt of a compare-exchange.
///
/// Why this size (D, derived from the code; the times A, assumed):
/// - A half-meet's poll is a branch, one group-shared load, one wave read and a compare: at
///   least about 20 card cycles, about 10 ns (A), so 2^20 polls are at least about 10 ms of
///   waiting. Between two meets the other half runs the same code, in the wave-wide form whose
///   branches around the meets both halves take together (`emit::widen`, the only form with
///   half-meets), so it is behind by scheduling and memory latency: microseconds (A). At the
///   boat no program takes over 0.90 ms of card time in a whole frame (M, the audit's evidence
///   J): a wait that reached the bound would already be a frame lost to one thread group. At a
///   few hundred ns a poll (A, as [`super::MEETING_POLLS`] assumes with its fence) the bound is
///   about 0.3 s: under the two seconds after which Windows resets a card that does not answer
///   (its default), so a dispatch whose partner never comes ends instead of losing the device.
/// - A compare-exchange attempt fails only when another write landed on the same dword between
///   this lane's read and its exchange; each failure is one more update by another lane. A
///   thread group has at most 1,024 threads, and every lane's update is one attempt when no
///   other lane writes the dword: 2^20 failures in a row would need over 1,000 updates by every
///   other thread of the group, all landing during this one lane's update.
pub(super) const WAIT_BOUND: u32 = 1 << 20;

/// `VICTORY_BOUNDED_WAITS=1` (off by default): the translation's wait loops that had no bound
/// are left after [`WAIT_BOUND`] iterations. Off, they are emitted as before, byte for byte.
///
/// What, and why: the independent audit of 2026-12-05 (section 4.3, item 2; its slice 04,
/// section 3.4) found three loops in emitted code with no bound: the half-meet's wait
/// (`s/emit/lower.rs:6547` then, [`Lower::half_meet_at`]) and the compare-exchange loops of the
/// LDS subtract and the float minimum and maximum (`s/emit/lower.rs:8169-8212` then,
/// [`Lower::cas_loop`]). A half whose partner never arrives (lanes cut out at the loop limit,
/// `LOOP_LIMIT`, leave the program) waits for ever: a dispatch that never ends, a device loss
/// or the card held until Windows resets it. A compare-exchange loop has no partner: it ends
/// once no other write lands between its read and its exchange, which takes a few attempts
/// (D); its bound is so that no loop the translation adds is without one.
///
/// What a loop does at the bound, the safest the code allows:
/// - the half-meet goes on as if the other half had arrived, as a pair meeting does after
///   [`super::MEETING_POLLS`] polls: what it reads of the other half's group-shared memory may be
///   stale, in that thread group of that dispatch only. Waiting longer cannot help a half that
///   is gone, and a barrier cannot stand in (the meet exists because not every thread of the
///   group arrives).
/// - a compare-exchange loop leaves without writing: that lane's subtract, minimum or maximum
///   is lost, and its returned value is the last one it read. Every other lane's update stays:
///   the dword holds what a sequence of whole updates left, never a torn one. Writing anyway (a
///   plain store or an exchange) would undo other lanes' updates instead.
///
/// In the normal case the bound is never reached (see [`WAIT_BOUND`]), so results cannot
/// change: the loop leaves where it left before, on the same condition. The cost when on (D):
/// a compare and an OR per poll or attempt, and a counter (a phi and an add) per compare-exchange
/// attempt; an uncontended compare-exchange makes one attempt. Size: the waits' share of card
/// time was not measured (A: small; the polls already counted, `lds_tally`).
///
/// Part of the translation: the shader cache keys on its value, so turning it on translates
/// every program again (a preload, then a second start, before frame times count).
pub(super) fn bounded_waits() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_BOUNDED_WAITS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_value(std::env::var_os("VICTORY_BOUNDED_WAITS").as_deref()))
}

/// [`bounded_waits`] for the switch's value: on for `1` alone. Pure, for testing.
pub(super) fn switch_value(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

impl Lower<'_> {
    /// The condition a wait loop's latch in `block` leaves on: `ready`, or with
    /// [`bounded_waits`] also `tries` (the iterations so far, this one counted) at
    /// [`WAIT_BOUND`]. Without the switch nothing is emitted and `ready` is the condition, as
    /// before.
    pub(super) fn wait_leaves(&mut self, block: usize, ready: V, tries: V) -> V {
        if !bounded_waits() {
            return ready;
        }
        let bound = self.s.m.i32(WAIT_BOUND);
        let spent = self.s.m.cmp(block, pred::IUGE, tries, bound);
        self.s.m.tag(spent, Tag::Counter);
        self.s.m.bin(block, Bin::Or, ready, spent)
    }

    /// An atomic update of the LDS dword at `p` as a compare-exchange loop: `update` of the
    /// value read gives the value to write (made in the loop's block, [`Self::cur`]); the old
    /// value returns, as the atomic gives it. The loop repeats while another lane's write landed
    /// between the read and the exchange; with [`bounded_waits`] at most [`WAIT_BOUND`] times.
    /// The code after it is in a new block ([`Self::cur`]).
    pub(super) fn cas_loop(&mut self, p: V, update: impl FnOnce(&mut Self, V) -> V) -> V {
        let pre = self.cur;
        let init = self.s.m.load(pre, p);
        let (lp, exit) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(pre, Term::Br(lp));
        let i32t = self.s.t.i32;
        let old = self.s.m.phi(lp, i32t);
        self.cur = lp;
        let new = update(self, old);
        let prev = self.s.m.cmpxchg(lp, p, old, new);
        let done = self.s.m.cmp(lp, pred::EQ, prev, old);
        self.s.m.set_phi(old, vec![(init, pre), (prev, lp)]);
        let leave = if bounded_waits() {
            let tries = self.s.m.phi(lp, i32t);
            let one = self.s.m.i32(1);
            let tried = self.s.m.bin(lp, Bin::Add, tries, one);
            self.s.m.tag(tried, Tag::Counter);
            let zero = self.s.m.i32(0);
            self.s.m.set_phi(tries, vec![(zero, pre), (tried, lp)]);
            self.wait_leaves(lp, done, tried)
        } else {
            done
        };
        self.s.m.terminate(lp, Term::CondBr(leave, exit, lp));
        self.cur = exit;
        old
    }
}
