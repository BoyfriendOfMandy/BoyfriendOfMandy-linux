//! The check of every tier 1 class (build plan of 2026-12-06, part A; `VICTORY_ARCH_CHECK=1`, diagnostics builds):
//! whether the title wrote memory the card reads without stating it.
//!
//! A tier 1 copy is fed only where the title states it wrote (`crate::tiers`). A write the title makes with no
//! statement leaves the copy stale, and nothing else would see it. So at each statement the bytes stated are hashed
//! ([`Ledger::stated`]), and at a submission every stated range the submission's lists bound is hashed again
//! ([`Ledger::verify`]): a change since the last statement is a finding, reported once per range with its class,
//! address, size and the frame of its last statement.
//!
//! Why at the submission and not at the statement's next bind: the title may write, bind, then state, all before it
//! submits, which is right (the card reads at the submission); and the fed heap is one buffer every submission reads,
//! so only the ranges a submission's lists bound are hashed, not the heap.

use std::collections::{BTreeMap, HashSet};

use crate::tiers::Class;

/// The check of kept slots: whether a slot the card may still read names memory of a host buffer let go.
pub(crate) mod slots;

/// One statement's record: its end, its bytes' hash, the frame it came in and its class.
#[derive(Clone, Copy, Debug)]
struct Stated {
    end: u64,
    hash: blake3::Hash,
    frame: u64,
    class: Class,
}

/// A change the title made with no statement after it, before a submission that read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) class: Class,
    pub(crate) at: u64,
    pub(crate) len: u64,
    /// The frame of the range's last statement.
    pub(crate) stated_in: u64,
}

/// The statements' hashes, by start.
#[derive(Default)]
pub(crate) struct Ledger {
    stated: BTreeMap<u64, Stated>,
    /// Ranges (by start) reported already.
    reported: HashSet<u64>,
    findings: u64,
}

impl Ledger {
    /// The title stated it wrote `bytes` at `at` (of `class`, in `frame`): any statement it overlaps is replaced.
    pub(crate) fn stated(&mut self, class: Class, at: u64, bytes: &[u8], frame: u64) {
        let end = at + bytes.len() as u64;
        if end <= at {
            return;
        }
        let overlapping: Vec<u64> = self
            .stated
            .range(..end)
            .rev()
            .take_while(|(_, s)| s.end > at)
            .map(|(start, _)| *start)
            .collect();
        for start in overlapping {
            self.stated.remove(&start);
            self.reported.remove(&start);
        }
        self.stated.insert(at, Stated { end, hash: blake3::hash(bytes), frame, class });
    }

    /// A submission read `[at, at + len)`: every statement overlapping it is hashed again (`read` gives a range's bytes
    /// now) and compared; the findings not reported before.
    pub(crate) fn verify(&mut self, at: u64, len: u64, read: impl Fn(u64, u64) -> Vec<u8>) -> Vec<Finding> {
        let end = at.saturating_add(len);
        let mut found = Vec::new();
        let first = self.stated.range(..at).next_back().filter(|(_, s)| s.end > at).map(|(start, _)| *start).unwrap_or(at);
        for (&start, s) in self.stated.range(first..end) {
            if self.reported.contains(&start) {
                continue;
            }
            if blake3::hash(&read(start, s.end - start)) != s.hash {
                found.push(Finding { class: s.class, at: start, len: s.end - start, stated_in: s.frame });
            }
        }
        for f in &found {
            self.reported.insert(f.at);
        }
        self.findings += found.len() as u64;
        found
    }

    /// Findings so far.
    pub(crate) fn findings(&self) -> u64 {
        self.findings
    }
}

/// Whether the check runs: `VICTORY_ARCH_CHECK=1` in a diagnostics build, read once.
pub(crate) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VICTORY_ARCH_CHECK").is_some_and(|v| v == "1"))
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        false
    }
}

#[cfg(all(windows, feature = "diagnostics"))]
fn ledger() -> std::sync::MutexGuard<'static, Ledger> {
    static LEDGER: std::sync::OnceLock<std::sync::Mutex<Ledger>> = std::sync::OnceLock::new();
    LEDGER.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The title stated it wrote `[at, at + len)` of title memory, of `class`, in `frame` ([`Ledger::stated`]; nothing
/// without [`on`]).
#[cfg_attr(not(all(windows, feature = "diagnostics")), allow(unused_variables))]
pub(crate) fn stated(class: Class, at: u64, len: u64, frame: u64) {
    #[cfg(all(windows, feature = "diagnostics"))]
    if on() && len > 0 {
        // SAFETY: title memory the title just stated it wrote.
        let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) };
        ledger().stated(class, at, bytes, frame);
    }
}

/// A submission read `[at, at + len)` of title memory ([`Ledger::verify`]; nothing without [`on`]): each finding is
/// said once and counted in the frame log (`crate::tiers::Count::CheckFindings`).
#[cfg_attr(not(all(windows, feature = "diagnostics")), allow(unused_variables))]
pub(crate) fn read_by_submission(at: u64, len: u64) {
    #[cfg(all(windows, feature = "diagnostics"))]
    if on() && len > 0 {
        // SAFETY: stated title memory, which the title keeps while its buffers live.
        let read = |at: u64, len: u64| unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) }.to_vec();
        let found = ledger().verify(at, len, read);
        for f in &found {
            tracing::warn!(
                "check (VICTORY_ARCH_CHECK): {} memory at {:#x}, {} bytes, changed with no statement since frame {}: the \
                 card reads a stale copy of it",
                f.class.name(),
                f.at,
                f.len,
                f.stated_in
            );
        }
        crate::tiers::count(crate::tiers::Count::CheckFindings, found.len() as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Title memory for the tests: bytes from address 0x1000.
    struct Memory(RefCell<Vec<u8>>);

    impl Memory {
        fn new() -> Self {
            Memory(RefCell::new(vec![0; 0x1000]))
        }
        fn write(&self, at: u64, bytes: &[u8]) {
            let at = (at - 0x1000) as usize;
            self.0.borrow_mut()[at..at + bytes.len()].copy_from_slice(bytes);
        }
        fn bytes(&self, at: u64, len: u64) -> Vec<u8> {
            let at = (at - 0x1000) as usize;
            self.0.borrow()[at..at + len as usize].to_vec()
        }
    }

    fn state(ledger: &mut Ledger, memory: &Memory, at: u64, len: u64, frame: u64) {
        ledger.stated(Class::GraphicsHeap, at, &memory.bytes(at, len), frame);
    }

    #[test]
    fn a_write_stated_before_the_submission_is_no_finding() {
        let (mut ledger, memory) = (Ledger::default(), Memory::new());
        memory.write(0x1100, &[7; 16]);
        state(&mut ledger, &memory, 0x1100, 16, 1);
        assert!(ledger.verify(0x1100, 16, |a, l| memory.bytes(a, l)).is_empty());
    }

    #[test]
    fn a_write_stated_late_but_before_the_submission_is_no_finding() {
        // Written, bound (recording a list), then stated, then submitted: right, since the card reads at the
        // submission.
        let (mut ledger, memory) = (Ledger::default(), Memory::new());
        state(&mut ledger, &memory, 0x1100, 16, 1);
        memory.write(0x1104, &[9; 4]);
        // (the bind records nothing the check looks at)
        state(&mut ledger, &memory, 0x1100, 16, 2);
        assert!(ledger.verify(0x1100, 16, |a, l| memory.bytes(a, l)).is_empty());
    }

    #[test]
    fn a_write_never_stated_is_found_once() {
        let (mut ledger, memory) = (Ledger::default(), Memory::new());
        state(&mut ledger, &memory, 0x1100, 16, 3);
        memory.write(0x1108, &[5; 2]);
        let found = ledger.verify(0x1000, 0x400, |a, l| memory.bytes(a, l));
        assert_eq!(found, [Finding { class: Class::GraphicsHeap, at: 0x1100, len: 16, stated_in: 3 }]);
        assert!(ledger.verify(0x1100, 16, |a, l| memory.bytes(a, l)).is_empty(), "once per range");
        assert_eq!(ledger.findings(), 1);
        // A new statement of the range starts it again.
        state(&mut ledger, &memory, 0x1100, 16, 4);
        memory.write(0x1100, &[1]);
        assert_eq!(ledger.verify(0x1100, 1, |a, l| memory.bytes(a, l)).len(), 1, "found again after a new statement");
    }

    #[test]
    fn only_what_the_submission_read_is_hashed() {
        let (mut ledger, memory) = (Ledger::default(), Memory::new());
        state(&mut ledger, &memory, 0x1100, 16, 1);
        state(&mut ledger, &memory, 0x1800, 16, 1);
        memory.write(0x1800, &[3]);
        assert!(ledger.verify(0x1100, 16, |a, l| memory.bytes(a, l)).is_empty(), "the changed range was not read");
        assert_eq!(ledger.verify(0x1808, 4, |a, l| memory.bytes(a, l)).len(), 1, "a read inside a stated range");
    }

    #[test]
    fn a_statement_over_others_replaces_them() {
        let (mut ledger, memory) = (Ledger::default(), Memory::new());
        state(&mut ledger, &memory, 0x1100, 16, 1);
        state(&mut ledger, &memory, 0x1110, 16, 1);
        memory.write(0x1104, &[2; 16]);
        state(&mut ledger, &memory, 0x1100, 32, 2);
        assert!(ledger.verify(0x1100, 32, |a, l| memory.bytes(a, l)).is_empty());
        assert_eq!(ledger.stated.len(), 1);
    }

    /// Negative control: without the check nothing is hashed or said (the functions the layer calls return at once).
    #[test]
    fn off_it_does_nothing() {
        assert!(!on() || cfg!(feature = "diagnostics"));
        stated(Class::GraphicsHeap, 0, 0, 0);
        read_by_submission(0, 0);
    }
}
