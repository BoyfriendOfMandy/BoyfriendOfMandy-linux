//! The fed graphics heap's copy (`crate::heapfeed`, `VICTORY_HEAP_FEED=1`):
//! adapted from the larp project's `shadow.rs` (its fed copy and the heap's
//! title buffer; GPL-3.0, as this program is).
//!
//! One copy of the heap's title buffer, with a buffer in the card's memory
//! that shaders see and a CPU side its statements are taken into, as every
//! copy in the card's memory ([`super::cards`]). What sets it apart is the
//! `fed` flag, which `Shadow::refresh`, `update`, `nothing_new` and
//! `gpu_writes` look at: it is never brought up to date from title memory
//! by the write tracking, and what shaders write in it is never compared,
//! fetched or landed.

use std::sync::{Arc, Mutex};

use super::{Arena, Card, Shadow, buffers_read, card_for, carded, host};

impl Shadow {
    /// Whether this is the fed graphics heap's copy.
    pub(crate) fn fed(&self) -> bool {
        self.fed
    }

    /// Title memory `[from, to)` (title addresses, cut to the copy) into the
    /// CPU side, to go to the card's side ahead of the next submission;
    /// `through`, the check's model of those bytes, takes them first and the
    /// CPU side from it, so both hold the same.
    pub(crate) fn fed_take(&self, from: usize, to: usize, through: Option<&mut [u8]>) {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (from.max(start), to.min(end));
        if from >= to {
            return;
        }
        let n = to - from;
        // SAFETY: inside the mapping of the CPU side (cut to the copy above).
        let at = unsafe { self.data.add(from - start) };
        match through {
            Some(model) if model.len() >= n => {
                // (Pages that are not there read as zeros.)
                crate::host::copy_mapped(model.as_mut_ptr(), from as *const u8, n, false);
                // SAFETY: as above; the model is ours, apart from the mapping.
                unsafe { std::ptr::copy_nonoverlapping(model.as_ptr(), at, n) };
            }
            _ => crate::host::copy_mapped(at, from as *const u8, n, false),
        }
        self.card_changed(from - start, to - start);
    }
}

/// The fed copy of title memory `[start, start + len)`: a buffer in the
/// card's memory that shaders see, and a CPU side, made as [`super::lookup`]
/// makes a big buffer's copy. `None` if no card side can be had (copies in
/// the card's memory off, or no room): the heap is then not fed.
pub(crate) fn fed_copy(start: u64, len: u64) -> Option<Arc<Shadow>> {
    let size = len.next_multiple_of(1 << 16);
    let (staging, data) = host()?.shared_buffer(size)?;
    let (on_card, in_card) = card_for(size)?;
    crate::host::name(&staging, || format!("the fed graphics heap {start:#x}+{len:#x}, the CPU's side"));
    crate::host::name(&on_card, || format!("the fed graphics heap {start:#x}+{len:#x} on the card"));
    let card = Card {
        staging,
        before: std::sync::OnceLock::new(),
        before_lock: Mutex::new(()),
        dirty: Mutex::default(),
        sent: Mutex::default(),
        touched: Default::default(),
        me: std::sync::OnceLock::new(),
        size,
        arena: Arena::No,
        in_card,
    };
    // SAFETY: a live buffer.
    let gpu = unsafe { on_card.GetGPUVirtualAddress() };
    let mut shadow = Shadow::new(on_card, data, gpu, start, len);
    shadow.card = Some(card);
    shadow.fed = true;
    let shadow = Arc::new(shadow);
    carded(&shadow);
    Some(shadow)
}

/// The title buffer, as (start, bytes), that holds `[address, end)` and lies
/// in the heap (`in_heap` of its range): of those that begin at or below
/// `address`, the lowest, and of those the longest (the heap's own title
/// buffer, not one of the hundreds inside it). Asked until the fed copy is
/// made.
pub(crate) fn heap_title_buffer(address: u64, end: u64, in_heap: impl Fn(u64, u64) -> bool) -> Option<(u64, u64)> {
    let map = buffers_read();
    outermost(map.range(..=(address, usize::MAX)).map(|(key, entry)| (key.0, entry.end)), end, in_heap)
}

/// Of `buffers` (start, end), those that end at or after `end` and lie in the
/// heap: the lowest start, and of those the furthest end.
fn outermost(buffers: impl Iterator<Item = (u64, u64)>, end: u64, in_heap: impl Fn(u64, u64) -> bool) -> Option<(u64, u64)> {
    buffers
        .filter(|&(start, stop)| stop >= end && in_heap(start, stop))
        .min_by_key(|&(start, stop)| (start, std::cmp::Reverse(stop)))
        .map(|(start, stop)| (start, stop - start))
}

/// For tests: a fed copy at `data` of title memory `[start, start + len)`
/// with no host buffer behind it (never let go).
#[cfg(test)]
pub(crate) fn fed_unbacked(start: u64, data: *mut u8, len: u64) -> Arc<Shadow> {
    // SAFETY: an interface pointer nothing calls.
    let none = || unsafe { std::mem::transmute::<usize, windows::Win32::Graphics::Direct3D12::ID3D12Resource>(8) };
    let mut shadow = Shadow::new(none(), data, 0, start, len);
    shadow.card = Some(Card {
        staging: none(),
        before: std::sync::OnceLock::new(),
        before_lock: Mutex::new(()),
        dirty: Mutex::default(),
        sent: Mutex::default(),
        touched: Default::default(),
        me: std::sync::OnceLock::new(),
        size: len.next_multiple_of(1 << 16),
        arena: Arena::No,
        in_card: false,
    });
    shadow.fed = true;
    let shadow = Arc::new(shadow);
    std::mem::forget(shadow.clone());
    shadow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heaps_title_buffer_is_the_outermost_in_the_heap() {
        let heap = |start: u64, stop: u64| (0x1000..0x9000).contains(&start) && stop <= 0x9000;
        // The heap's buffer, two inside it, one beside it outside the heap.
        let buffers = [(0x800, 0x9800), (0x1000, 0x8000), (0x2000, 0x3000), (0x2100, 0x2200)];
        assert_eq!(outermost(buffers.iter().copied(), 0x2200, heap), Some((0x1000, 0x7000)));
        // Two that begin at the heap's start: the longer.
        let same = [(0x1000, 0x2000), (0x1000, 0x8000)];
        assert_eq!(outermost(same.iter().copied(), 0x1800, heap), Some((0x1000, 0x7000)));
        // None that reaches the ask's end, or none in the heap (the negative
        // controls).
        assert_eq!(outermost(buffers.iter().copied(), 0x8800, heap), None);
        assert_eq!(outermost(buffers.iter().copied(), 0x2200, |_, _| false), None);
    }
}
