//! The check of kept slots (`VICTORY_ARCH_CHECK=1`, diagnostics builds): whether a slot the card may still read
//! names memory of a host buffer that was let go.
//!
//! The GPU page faults of the new architecture's runs were thought to be such slots (a reviewer's hypothesis): the
//! host's views hold no reference to their buffer (`crate::host::references`), so a sweep could destroy a buffer that
//! a slot still names. What the layer does against it: a slot of a host view heap holds the host resource it shows
//! (`HostHeap::kept`), and the one it showed before is retired behind the submissions running
//! (`crate::host::retire_resource`); what lets a host buffer go first counts the references to it (the region sweep
//! of `crate::port`); a permanent copy (`VICTORY_PERMANENT`) is held for the whole process (`crate::shadow::hold`),
//! so lists bind it and slots let it go without holding it. This check tests that while the title runs.
//!
//! What each kept slot names is booked by GPU address ([`Slots`]), with the buffer it holds for it: each slot of a
//! host view heap as it is made (its raw twin shows the same buffer), and each permanent copy's buffer as it is
//! marked. When a host buffer goes ([`gone`]: a copy dropped, a region's placed buffer let go, a scratch chunk freed,
//! a retired reference dropped), a slot that names a part of its memory is a finding if it holds nothing for it and
//! the buffer was let go by its owner or destroyed, or if it holds that very buffer and the buffer was destroyed (a
//! reference not counted). A slot that holds another buffer over the same memory (buffers placed over the same
//! pages of a heap) keeps that memory, and is no finding. Each finding is said once, with the slot's kind, index and
//! range, and counted in the frame log (`crate::tiers::Count::CheckFindings`).
//!
//! Not booked: the table of views (`VICTORY_VIEW_TABLE`) and carried records (`VICTORY_INDIRECT_MERGE=2`). The one
//! holds the title's views (its resources and its own addresses), the other the title's root constants and its
//! executions' arguments in a list's own scratch memory: neither names a host buffer's memory.

use std::collections::{BTreeSet, HashMap, HashSet};

/// The kinds of kept slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// A slot of the host view heap with this number (`HostHeap::id`).
    View(u64),
    /// A permanent copy's buffer (`VICTORY_PERMANENT`), which lists bind and slots let go holding nothing of it.
    Permanent,
}

/// A kept slot: its kind, and its index (a view slot's in its heap, a permanent copy's number).
pub(crate) type Slot = (Kind, u64);

/// The first slot in the order of [`Slot`]s.
const FIRST: Slot = (Kind::View(0), 0);

/// What a slot names: the GPU range `[start, end)`, and the buffer it holds for it (the buffer's interface pointer;
/// 0: none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) holds: usize,
}

/// Why a slot is a finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// It holds nothing of the buffer, which was let go by its owner, or destroyed.
    Unheld { destroyed: bool },
    /// It holds the buffer, and the buffer was destroyed all the same: a reference not counted.
    Uncounted,
}

/// A slot that names memory of a host buffer that went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) slot: Slot,
    pub(crate) named: Named,
    /// The buffer's GPU range.
    pub(crate) buffer: (u64, u64),
    pub(crate) why: Why,
}

/// What each kept slot names, by slot, by the buffer it holds, and (for those that hold nothing for it) by address.
#[derive(Default)]
pub(crate) struct Slots {
    named: HashMap<Slot, Named>,
    /// The slots that hold each buffer, by its interface pointer.
    holding: HashMap<usize, HashSet<Slot>>,
    /// The slots that hold nothing for what they name, by its start.
    unheld: BTreeSet<(u64, Slot)>,
    /// The longest range of those: what overlaps a range starts no further before it.
    longest: u64,
    findings: u64,
}

impl Slots {
    /// `slot` names `named` now (`None`, or an empty range: nothing of a host buffer).
    pub(crate) fn name(&mut self, slot: Slot, named: Option<Named>) {
        if let Some(old) = self.named.remove(&slot) {
            if old.holds == 0 {
                self.unheld.remove(&(old.start, slot));
            } else if let Some(slots) = self.holding.get_mut(&old.holds) {
                slots.remove(&slot);
                if slots.is_empty() {
                    self.holding.remove(&old.holds);
                }
            }
        }
        let Some(named) = named.filter(|n| n.end > n.start) else {
            return;
        };
        if named.holds == 0 {
            self.longest = self.longest.max(named.end - named.start);
            self.unheld.insert((named.start, slot));
        } else {
            self.holding.entry(named.holds).or_default().insert(slot);
        }
        self.named.insert(slot, named);
    }

    /// What `slot` names, if anything.
    pub(crate) fn named(&self, slot: Slot) -> Option<Named> {
        self.named.get(&slot).copied()
    }

    /// The host view heap `heap` was released: its slots name nothing any more.
    pub(crate) fn forget_heap(&mut self, heap: u64) {
        let gone: Vec<Slot> = self.named.keys().filter(|slot| slot.0 == Kind::View(heap)).copied().collect();
        for slot in gone {
            self.name(slot, None);
        }
    }

    /// The host buffer `buffer` (its interface pointer), over the GPU range `[start, end)`, goes: let go by its owner
    /// (`owner`), or a reference to it dropped; `destroyed` with it or not. The slots that name a part of it and hold
    /// nothing for it (once it is let go by its owner, or destroyed), and the slots that hold it (once it is
    /// destroyed): each a finding, taken out of the books so that it is said once.
    pub(crate) fn gone(&mut self, buffer: usize, (start, end): (u64, u64), owner: bool, destroyed: bool) -> Vec<Finding> {
        let mut found = Vec::new();
        if end <= start || !(owner || destroyed) {
            return found;
        }
        let from = (start.saturating_sub(self.longest), FIRST);
        for &(at, slot) in self.unheld.range(from..) {
            if at >= end {
                break;
            }
            if let Some(&named) = self.named.get(&slot)
                && named.end > start
            {
                found.push(Finding { slot, named, buffer: (start, end), why: Why::Unheld { destroyed } });
            }
        }
        if destroyed && let Some(slots) = self.holding.get(&buffer) {
            for &slot in slots {
                if let Some(&named) = self.named.get(&slot) {
                    found.push(Finding { slot, named, buffer: (start, end), why: Why::Uncounted });
                }
            }
        }
        for f in &found {
            self.name(f.slot, None);
        }
        self.findings += found.len() as u64;
        found
    }

    /// Findings so far.
    pub(crate) fn findings(&self) -> u64 {
        self.findings
    }
}

/// How a host buffer goes ([`gone`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gone {
    /// Its owner lets it go (a copy dropped, a scratch chunk freed): it is destroyed if that was the last reference.
    LetGo,
    /// A reference to it is dropped (a retired one): it is destroyed if that was the last.
    Dropped,
    /// Its owner destroys it, having counted no other reference to it (the region sweep of `crate::port`).
    Destroyed,
}

/// The books, with the check on ([`super::on`]); `None` without it.
fn books() -> Option<std::sync::MutexGuard<'static, Slots>> {
    static BOOKS: std::sync::OnceLock<std::sync::Mutex<Slots>> = std::sync::OnceLock::new();
    super::on().then(|| BOOKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()))
}

/// A slot's kind and index, as the log names them.
fn slot_name((kind, index): Slot) -> String {
    match kind {
        Kind::View(heap) => format!("view slot {index} of host heap {heap}"),
        Kind::Permanent => format!("the permanent slot of copy {index}"),
    }
}

/// Says each of `found`, and counts it in the frame log.
fn said(found: &[Finding]) {
    for f in found {
        let (how, holds) = match f.why {
            Why::Unheld { destroyed: true } => ("destroyed", "holds nothing of it"),
            Why::Unheld { destroyed: false } => ("let go", "holds nothing of it"),
            Why::Uncounted => ("destroyed", "holds it (a reference not counted)"),
        };
        tracing::warn!(
            "check (VICTORY_ARCH_CHECK): {} names {:#x}..{:#x} of the card's memory, in a host buffer at {:#x}..{:#x} \
             {how} while the slot {holds}: a shader that reads the slot reads memory let go",
            slot_name(f.slot),
            f.named.start,
            f.named.end,
            f.buffer.0,
            f.buffer.1,
        );
    }
    if !found.is_empty() {
        crate::tiers::count(crate::tiers::Count::CheckFindings, found.len() as u64);
    }
}

#[cfg(windows)]
use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DIMENSION_BUFFER, ID3D12Resource};

/// The GPU range of `resource`, if it is a buffer.
#[cfg(windows)]
pub(crate) fn range_of(resource: &ID3D12Resource) -> Option<(u64, u64)> {
    // SAFETY: a live resource.
    let (at, desc) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc()) };
    (desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER && at != 0).then(|| (at, at.saturating_add(desc.Width)))
}

/// The interface pointer of `resource`, which names the buffer in the books.
#[cfg(windows)]
fn raw(resource: &ID3D12Resource) -> usize {
    windows::core::Interface::as_raw(resource) as usize
}

/// Slot `index` of the host view heap `heap` shows `resource` now, and holds it (`None`: nothing of the host's). Nothing
/// without the check.
#[cfg(windows)]
pub(crate) fn view(heap: u64, index: u32, resource: Option<&ID3D12Resource>) {
    if let Some(mut books) = books() {
        let named = resource.and_then(|r| {
            let (start, end) = range_of(r)?;
            Some(Named { start, end, holds: raw(r) })
        });
        books.name((Kind::View(heap), u64::from(index)), named);
    }
}

/// Slot `index` of the host view heap `heap` shows `bytes` from `gpu` of `buffer` now (a constant buffer view), and
/// holds `buffer` if `held`: held only where that range lies in the buffer. Nothing without the check.
#[cfg(windows)]
pub(crate) fn constant(heap: u64, index: u32, buffer: &ID3D12Resource, gpu: u64, bytes: u64, held: bool) {
    if let Some(mut books) = books() {
        let end = gpu.saturating_add(bytes);
        let inside = range_of(buffer).is_some_and(|(start, last)| start <= gpu && end <= last);
        let holds = if held && inside { raw(buffer) } else { 0 };
        books.name((Kind::View(heap), u64::from(index)), Some(Named { start: gpu, end, holds }));
    }
}

/// The copy numbered `copy` is permanent (`VICTORY_PERMANENT`): its buffer is named by what passes it by, and held by
/// nothing of theirs. Nothing without the check.
#[cfg(windows)]
pub(crate) fn permanent(copy: u64, buffer: &ID3D12Resource) {
    if let Some(mut books) = books() {
        let named = range_of(buffer).map(|(start, end)| Named { start, end, holds: 0 });
        books.name((Kind::Permanent, copy), named);
    }
}

/// The host view heap `heap` was released ([`Slots::forget_heap`]), what its slots hold kept behind the running
/// submissions (`retired`, `VICTORY_HEAP_RETIRE`) or let go at once. Said when a submission was queued or running
/// (a list among them may read the heap's slots): a finding if what they held was let go at once. Nothing without the
/// check.
pub(crate) fn heap_released(heap: u64, retired: bool) {
    if let Some(mut books) = books() {
        books.forget_heap(heap);
        drop(books);
        #[cfg(windows)]
        if crate::host::submissions_running() {
            let (what, finding) = released_text(heap, retired);
            tracing::warn!("{what}");
            if finding {
                crate::tiers::count(crate::tiers::Count::CheckFindings, 1);
            }
        }
    }
}

/// [`heap_released`]'s line for a heap released while submissions were queued or running, and whether it is a
/// finding (what the heap's slots held let go at once, not kept behind them).
fn released_text(heap: u64, retired: bool) -> (String, bool) {
    let what = if retired {
        "what its slots hold is kept behind them (VICTORY_HEAP_RETIRE)"
    } else {
        "what its slots held is let go at once: a list among them that reads its slots reads memory let go"
    };
    (format!("check (VICTORY_ARCH_CHECK): host heap {heap} released with submissions queued or running; {what}"), !retired)
}

/// The host buffer `buffer` goes, `how` ([`Slots::gone`]): each slot found is said once and counted. Nothing without
/// the check (one load of its switch), or for a resource that is no buffer.
#[cfg(windows)]
#[inline]
pub(crate) fn gone(buffer: &ID3D12Resource, how: Gone) {
    if super::on() {
        gone_checked(buffer, how);
    }
}

/// [`gone`] with the check on.
#[cfg(windows)]
fn gone_checked(buffer: &ID3D12Resource, how: Gone) {
    let Some(range) = range_of(buffer) else {
        return;
    };
    let destroyed = how == Gone::Destroyed || crate::host::references(buffer) == 1;
    let owner = how != Gone::Dropped;
    let found = match books() {
        Some(mut books) => books.gone(raw(buffer), range, owner, destroyed),
        None => return,
    };
    said(&found);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    /// A view slot of heap 1 that holds the buffer `holds` over `[start, end)`.
    fn view_slot(slots: &mut Slots, index: u64, (start, end): (u64, u64), holds: usize) -> Slot {
        let slot = (Kind::View(1), index);
        slots.name(slot, Some(Named { start, end, holds }));
        slot
    }

    /// A permanent copy's buffer, which nothing of what names it holds, destroyed (or let go by its owner): a finding,
    /// said once.
    #[test]
    fn a_buffer_destroyed_while_a_permanent_slot_names_it_is_a_finding() {
        let mut slots = Slots::default();
        let buffer = (0x4_0000_0000, 0x4_0000_0000 + 174 * MIB);
        slots.name((Kind::Permanent, 7), Some(Named { start: buffer.0, end: buffer.1, holds: 0 }));
        let found = slots.gone(0xb0, buffer, false, true);
        assert_eq!(
            found,
            [Finding {
                slot: (Kind::Permanent, 7),
                named: Named { start: buffer.0, end: buffer.1, holds: 0 },
                buffer,
                why: Why::Unheld { destroyed: true },
            }]
        );
        assert!(slots.gone(0xb0, buffer, false, true).is_empty(), "said once");
        assert_eq!(slots.findings(), 1);
        // Let go by its owner and not destroyed (something else holds it still): a finding too.
        slots.name((Kind::Permanent, 8), Some(Named { start: buffer.0, end: buffer.1, holds: 0 }));
        let found = slots.gone(0xb0, (buffer.0 + MIB, buffer.0 + 2 * MIB), true, false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].why, Why::Unheld { destroyed: false });
    }

    /// Negative control: a buffer destroyed that no slot names gives no finding, nor one that ends where a named range
    /// begins or begins where it ends; nor a reference dropped that destroys nothing.
    #[test]
    fn a_buffer_destroyed_that_nothing_names_is_no_finding() {
        let mut slots = Slots::default();
        let named = (0x4_0000_0000, 0x4_0001_0000);
        slots.name((Kind::Permanent, 7), Some(Named { start: named.0, end: named.1, holds: 0 }));
        view_slot(&mut slots, 3, (0x5_0000_0000, 0x5_0000_0100), 0);
        assert!(slots.gone(0xc0, (0x6_0000_0000, 0x6_0010_0000), true, true).is_empty(), "elsewhere");
        assert!(slots.gone(0xc0, (named.0 - 0x1000, named.0), true, true).is_empty(), "just before");
        assert!(slots.gone(0xc0, (named.1, named.1 + 0x1000), true, true).is_empty(), "just after");
        assert!(slots.gone(0xc0, named, false, false).is_empty(), "a reference dropped, nothing destroyed");
        assert_eq!(slots.findings(), 0);
        assert!(slots.named((Kind::Permanent, 7)).is_some(), "still booked");
    }

    /// A view slot holds the buffer it shows: that buffer let go by its owner, or one placed over the same memory
    /// destroyed, is no finding (the slot keeps the memory); the buffer destroyed all the same is one (a reference
    /// not counted). A constant buffer view that holds nothing (`VICTORY_SLOT_HOLDS=0`) is one as soon as its memory
    /// is let go.
    #[test]
    fn a_view_slot_is_a_finding_only_where_it_holds_nothing_or_its_hold_was_not_counted() {
        let mut slots = Slots::default();
        let placed = (0x7_0000_0000, 0x7_0004_0000);
        let held = view_slot(&mut slots, 10, placed, 0xa0);
        assert!(slots.gone(0xa0, placed, true, false).is_empty(), "let go while the slot holds it");
        assert!(slots.gone(0xa1, placed, true, true).is_empty(), "another buffer over the same memory");
        let found = slots.gone(0xa0, placed, false, true);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].slot, found[0].why), (held, Why::Uncounted));
        // A slot that shows something else now names nothing of the old buffer.
        let rewritten = view_slot(&mut slots, 11, placed, 0xa2);
        view_slot(&mut slots, 11, (0x8_0000_0000, 0x8_0000_1000), 0xa3);
        assert!(slots.gone(0xa2, placed, true, true).is_empty(), "rewritten before its buffer went");
        assert_eq!(slots.named(rewritten).map(|n| n.holds), Some(0xa3));
        // A scratch chunk's constants, shown and not held.
        let chunk = (0x9_0000_0000, 0x9_0000_0000 + 4 * MIB);
        let unheld = view_slot(&mut slots, 12, (chunk.0 + 0x300, chunk.0 + 0x400), 0);
        assert!(slots.gone(0xc1, chunk, false, false).is_empty(), "a reference dropped, the chunk kept");
        let found = slots.gone(0xc1, chunk, true, true);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].slot, found[0].why), (unheld, Why::Unheld { destroyed: true }));
        assert_eq!(slots.findings(), 2);
    }

    /// A released heap's slots name nothing any more; another heap's still do.
    #[test]
    fn a_released_heap_s_slots_are_forgotten() {
        let mut slots = Slots::default();
        let range = (0x4_0000_0000, 0x4_0000_1000);
        slots.name((Kind::View(1), 5), Some(Named { start: range.0, end: range.1, holds: 0 }));
        slots.name((Kind::View(2), 5), Some(Named { start: range.0, end: range.1, holds: 0 }));
        slots.forget_heap(1);
        assert_eq!(slots.named((Kind::View(1), 5)), None);
        let found = slots.gone(0xd0, range, true, true);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].slot, (Kind::View(2), 5));
    }

    /// A short range named after a long one is found by its own start, and the long one by a range inside it.
    #[test]
    fn overlaps_are_found_whatever_the_lengths() {
        let mut slots = Slots::default();
        slots.name((Kind::Permanent, 1), Some(Named { start: 0x1000, end: 0x10_0000, holds: 0 }));
        slots.name((Kind::View(1), 2), Some(Named { start: 0x20_0000, end: 0x20_0010, holds: 0 }));
        let found = slots.gone(0xe0, (0x8_0000, 0x8_1000), true, false);
        assert_eq!(found.iter().map(|f| f.slot).collect::<Vec<_>>(), [(Kind::Permanent, 1)]);
        let found = slots.gone(0xe1, (0x20_0008, 0x20_0009), true, false);
        assert_eq!(found.iter().map(|f| f.slot).collect::<Vec<_>>(), [(Kind::View(1), 2)]);
    }

    /// Without the check nothing is booked or said (the functions the layer calls return at once).
    #[test]
    fn off_it_books_nothing() {
        if super::super::on() {
            return;
        }
        assert!(books().is_none());
        heap_released(1, false);
    }

    /// A heap released while submissions run is said either way; it is a finding only when what its slots held was
    /// let go at once (without `VICTORY_HEAP_RETIRE`).
    #[test]
    fn a_heap_released_with_submissions_running_is_a_finding_only_when_let_go_at_once() {
        let (text, finding) = released_text(3, false);
        assert!(finding);
        assert_eq!(
            text,
            "check (VICTORY_ARCH_CHECK): host heap 3 released with submissions queued or running; what its slots held \
             is let go at once: a list among them that reads its slots reads memory let go"
        );
        let (text, finding) = released_text(3, true);
        assert!(!finding, "kept behind them: said, not a finding");
        assert!(text.ends_with("what its slots hold is kept behind them (VICTORY_HEAP_RETIRE)"), "{text}");
    }
}
