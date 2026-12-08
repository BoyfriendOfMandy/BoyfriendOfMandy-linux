//! Streamed mip levels on the card under handles (build plan part A3, `VICTORY_TEXTURES`). Ported from the larp
//! project's `crates/larp-gpu/src/mips.rs` (GPL-3.0, as this program is), adapted to this tree's textures.
//!
//! The title's mip streaming kept the address of a range of its memory in a texture's memory field (+0x18) and in a
//! job entry, read the levels' bytes into that range, and made its views at the address. Its functions that did so
//! are replaced whole (victory-hle `mips_front`, re-expressions of the title's functions) and ask this module for a
//! handle where they asked the pager for a range: the levels' bytes pass through a buffer of this module's for the
//! time of their read, are detiled on the processor, and are copied into a host texture ahead of the next submission
//! ([`drain`]); the title's views of the texture are views of that host texture.
//!
//! A mip handle is one range of the title's: a level set the title loads whole into a range of its own
//! ([`Kind::Whole`]: one handle per load), or a texture's in-place memory from its first in-place residency to its
//! release ([`Kind::InPlace`]: the handle stays while its level set changes under it, [`set_levels`]). A piece of a
//! range is named by its offset from the value the title's memory field held for the range; nothing is added to a
//! handle.
//!
//! **Handles.** Bit 62 ([`HANDLE`]), a generation of 16 bits and an index of 24 bits (bits 24-39 and 0-23). An index
//! goes back to the end of a queue at its handle's release and its generation moves on (never to 0), so a handle used
//! after its release names no record (counted), and generation 0 names none ever.
//!
//! **The texture.** Each handle has one host texture of the full description its views are of: the console resource
//! object the layer makes at the handle (`crate::resource::texture_at`, through the registry `crate::texevents`
//! `Hosted`), whose host copy is never read from title memory (there is none at a handle,
//! `crate::resource::texture_memory`). larp makes a texture per change of a handle's level set and copies the levels
//! it keeps on the card; here the levels of every change go into the handle's one texture, at their own subresources:
//! the title moves a view's first level only after the levels' reads have landed (its swap-in follows
//! `tex_mip_release_ready_q`, which asks [`reads_pending`]), and the uploads that hold them run ahead of every list
//! submitted after they landed. So no copy on the card, no exchange of textures and no slot made again.
//!
//! **Changes.** A handle's level set changes only through a change: the hand-out's (the levels from `first`), or one
//! [`set_levels`] opens. A read of the change ([`read_into`]) gets a buffer of the read's size; when all its bytes
//! have landed ([`landed`]), the levels of the change whose bytes lie whole in it (by the class layout's offsets,
//! slice after slice) are detiled and their uploads queued, on the thread that landed the last bytes. A change is
//! complete when it was [`issued`] and all its buffers are detiled; the changes of a handle complete in the order they
//! were opened.
//!
//! **Completion.** A buffer's bytes land in pieces (a read is cut into requests that finish on several workers in any
//! order): each request that names memory in a buffer says so when it ends, with the bytes of its destination, and
//! the buffer is complete when every byte of it has landed. A byte two requests bring counts once, and is said.
//!
//! **Memory.** What holds a buffer's memory is the buffer (until every byte has landed) and each storage request that
//! names memory in it, from the request's enqueue ([`enqueued`], a [`Hold`]) to its end ([`finished`], [`ended`]). It
//! is freed with the last of them, so a request still to start or still writing never writes memory that is gone,
//! whatever the handle's fate (a read in flight to a handle released meanwhile lands in memory that is still there,
//! and is dropped).
//!
//! **Release.** The record goes, and its registry entry with it; the console object made at the handle goes once the
//! frames and submissions that may name it are behind ([`drain`], `crate::slotfree::Queue`).
//!
//! **The stream pool's counter.** Small whole handles (a rounded size that is not a multiple of 64 KiB: the title's
//! own test) are fed into the title's stream-pool counter at their size by the layer (`crate::pager::feed`) where the
//! console counted the bucket blocks they lay in: in at the hand-out, out at the release ([`Small`]). The rest is the
//! title's count, by its own `xmem_stream_pool_release`.
//!
//! Left out of larp's: the store of kept textures (a level set found on the card by its content, with no read); the
//! loaded textures' handles (a loaded texture stays in the arena, on the event path, `crate::texevents`); a processor
//! reader's image of any level but the finest of a texture handed out for the reader ([`cpu_image`]).
//!
//! **Premises.** What the design takes from the title and could be wrong is counted and said once per kind, with the
//! counts in the periodic line ([`presented`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use victory_formats::texture::{Dimension, Layout};

/// The bit every handle has set and no address has.
pub const HANDLE: u64 = 1 << 62;

/// Whether `value`, read where the title keeps a texture's memory, is a handle (of this module's making or not).
pub const fn is_handle(value: u64) -> bool {
    value & HANDLE != 0
}

/// Bits of a handle's index, and of its generation above it.
const INDEX_BITS: u32 = 24;
const GENERATION_BITS: u32 = 16;
const RECORD_MASK: u64 = (1 << (INDEX_BITS + GENERATION_BITS)) - 1;

fn handle_of(index: u32, generation: u16) -> u64 {
    HANDLE | u64::from(generation) << INDEX_BITS | u64::from(index)
}

/// The index and generation of `value`, if it has a handle's shape.
fn parts(value: u64) -> Option<(u32, u16)> {
    if !is_handle(value) || value & !(HANDLE | RECORD_MASK) != 0 {
        return None;
    }
    Some(((value & ((1 << INDEX_BITS) - 1)) as u32, (value >> INDEX_BITS) as u16))
}

/// What a handle stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A level set read whole into a range of its own (the title's fresh range): the levels from `first` on, laid out
    /// from offset 0.
    Whole,
    /// A texture's in-place memory: every level at its place in the full layout, per slice, of which the levels from
    /// `first` on are resident.
    InPlace,
}

/// A range the title asks for.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub kind: Kind,
    /// The title's texinfo (its address: a name for what is said).
    pub texinfo: usize,
    /// The class's key (the class table entry's first qword).
    pub class: u64,
    /// The console description of the class's full texture, as the title's `tex_desc_to_d3d_desc_thunk(class + 8,
    /// bind 8, allow swizzle 1)` writes it and as the title's views of the texture carry it.
    pub desc: [u32; 14],
    /// The first title level (of `desc`'s levels) the range will hold when its reads have landed.
    pub first: u32,
    /// The bytes the title asked its allocator for.
    pub size: u64,
    /// The title's processor reads this texture's finest level ([`cpu_image`]): a plain image of level 0 is kept when
    /// it is detiled.
    pub cpu_read: bool,
    /// A whole range whose bytes are the image of the description shifted to start at `first` (width and height
    /// halved `first` times, `first` levels fewer), not a prefix of the full description's image: the title's cube
    /// view of a whole range, whose faces lie one such image apart.
    pub shifted: bool,
    /// What names its content but the first level: for what is said.
    pub content: Option<Content>,
}

/// A mip texture's content but its first level: the hash of its mip file's path and the texinfo's index in that file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Content {
    pub path: u32,
    pub index: u32,
}

/// The words of a resource description that say what a texture is: words 1 and 13 are the filler of its layout
/// (`crate::resource::texture_at`).
pub(crate) fn key_of(desc: &[u32; 14]) -> [u32; 14] {
    let mut key = *desc;
    key[1] = 0;
    key[13] = 0;
    key
}

/// The console layout (its one plane) of the description `key`; none for a buffer, planes, or a description the
/// layout library does not know.
pub(crate) fn layout_of(key: &[u32; 14]) -> Option<Layout> {
    let desc = crate::resource::desc_of_words(key);
    let texture = crate::resource::texture_layout(&desc)?;
    let [mut plane]: [_; 1] = texture.planes.try_into().ok()?;
    // An XOR mode's addresses take the console's pipes and packers; a handle's range starts block-aligned (the title's
    // allocator hands ranges out on 64 KiB).
    if plane.layout.desc.swizzle.xor() {
        plane.layout.configure_xor(crate::console::current().pipes());
    }
    Some(plane.layout)
}

/// The console layout of the description `key` shifted to start at level `first`, as the title shifts it (the width
/// and the height shifted right by `first`, `first` levels fewer).
fn shifted_layout(key: &[u32; 14], first: u32) -> Option<Layout> {
    let mut k = *key;
    let width = ((u64::from(k[5]) << 32) | u64::from(k[4])) >> (first & 0x3F);
    k[4] = width as u32;
    k[5] = (width >> 32) as u32;
    k[6] >>= first & 0x1F;
    let levels = ((k[7] >> 16) as u16).wrapping_sub(first as u16);
    k[7] = (k[7] & 0xFFFF) | (u32::from(levels) << 16);
    layout_of(&k)
}

/// A change of a handle's level set ([`hand_out`], [`set_levels`]).
struct Change {
    /// Its number in the handle's changes.
    id: u64,
    /// The first title level the handle holds once it is complete.
    first: u32,
    /// The title levels it brings, `[from, to)`: those the handle did not hold before it (none for a drop).
    new: (u32, u32),
    /// Its buffers not yet landed and detiled.
    open: u32,
    issued: bool,
    /// The new levels' pieces detiled from its buffers, (level, slice).
    done: BTreeSet<(u32, u32)>,
}

/// A handle's record.
struct Record {
    range: Range,
    /// `range.desc` as the views' descriptions are compared ([`key_of`]).
    key: [u32; 14],
    /// The full description's layout; none where the layout library does not know it (nothing is uploaded).
    layout: Option<Arc<Layout>>,
    /// The first title level of the last complete change; none before the first.
    shown: Option<u32>,
    /// The first level of the last change opened.
    target: u32,
    /// Changes not complete, oldest first.
    changes: VecDeque<Change>,
    next_change: u64,
    /// With `range.cpu_read`: level 0's slices detiled so far, and the image once they all are.
    cpu_slices: BTreeMap<u32, Vec<u8>>,
    cpu_image: Option<CpuImage>,
}

/// A transient buffer: the destination of one read of a handle.
struct Buffer {
    handle: u64,
    /// The change it was asked for; none: its bytes are dropped (a handle not known, or with no change open).
    change: Option<u64>,
    /// Its place in the range's image (from the value of the memory field).
    offset: u64,
    /// Its bytes: the map's reference, given up when every byte has landed.
    memory: Arc<Memory>,
    /// The pieces said landed: disjoint ranges from its start, start to end, those that meet or touch joined; the
    /// bytes they cover; whether a request into it failed.
    landed: BTreeMap<usize, usize>,
    covered: usize,
    failed: bool,
}

/// A transient buffer's bytes, freed with the last reference to them: the map's, and one per storage request that
/// names memory in them, from the request's enqueue to its end ([`Hold`]).
struct Memory {
    at: *mut u8,
    len: usize,
}

// SAFETY: plain heap memory, written by the storage workers through their requests' destinations (each request its
// own bytes) and read by the detiling once every byte has landed.
unsafe impl Send for Memory {}
// SAFETY: as above.
unsafe impl Sync for Memory {}

impl Memory {
    /// `len` zeroed bytes.
    fn zeroed(len: usize) -> Arc<Memory> {
        let at = Box::into_raw(vec![0u8; len].into_boxed_slice()).cast::<u8>();
        Arc::new(Memory { at, len })
    }

    /// The bytes, to read.
    ///
    /// # Safety
    /// Every byte has landed: no request writes them but one that brings bytes already landed again (said).
    unsafe fn bytes(&self) -> &[u8] {
        // SAFETY: `zeroed`'s allocation, live while `self` is; the caller's.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the box `zeroed` made, freed only here.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.at, self.len)) });
    }
}

/// What a storage request whose destination lies in a transient buffer holds, from its enqueue to its end: the
/// buffer's memory, and the bytes of it the request writes, `[from, from + len)` from its start.
pub struct Hold {
    memory: Arc<Memory>,
    from: usize,
    len: usize,
}

/// An index of handles: its next handle's generation and its record.
struct Slot {
    generation: u16,
    record: Option<Record>,
}

#[derive(Default)]
struct Mips {
    slots: Vec<Slot>,
    free: VecDeque<u32>,
    /// By the address of their bytes.
    buffers: BTreeMap<usize, Buffer>,
}

static MIPS: Mutex<Option<Mips>> = Mutex::new(None);

fn with_mips<R>(f: impl FnOnce(&mut Mips) -> R) -> R {
    let mut g = MIPS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Mips::default))
}

/// Buffers registered and not landed, and holds taken: with none, a request's destination is title memory, with no
/// look at the map ([`destination`]).
static BUFFERS: AtomicU64 = AtomicU64::new(0);
static HOLDING: AtomicU64 = AtomicU64::new(0);

/// A level's slice detiled, tight rows, for its upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// The title level and the slice (array slice or face; 0 for a volume).
    pub(crate) level: u32,
    pub(crate) slice: u32,
    /// The host texture's subresource that holds it (the full description's).
    pub(crate) sub: u32,
    /// The bytes of a row (of blocks for a block format), the rows of a depth slice, the depth slices.
    pub(crate) row_bytes: u32,
    pub(crate) rows: u32,
    pub(crate) depth: u32,
    pub(crate) bytes: Vec<u8>,
}

/// What a drain puts ahead of a submission for the handles ([`drain`]), in the order queued.
pub(crate) enum Op {
    /// Detiled levels into the handle's texture (of the description `key`).
    Upload { handle: u64, key: [u32; 14], pieces: Vec<Piece> },
}

static OPS: Mutex<Vec<Op>> = Mutex::new(Vec::new());

/// What waits for the submission about to start, in order.
pub(crate) fn take() -> Vec<Op> {
    std::mem::take(&mut *OPS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The record of `handle`, or the premise its use breaks: not of a handle's shape or never handed out ([`UNKNOWN`]),
/// released ([`STALE`]).
fn record(m: &mut Mips, handle: u64) -> Result<&mut Record, usize> {
    let (index, generation) = parts(handle).ok_or(UNKNOWN)?;
    let slot = m.slots.get_mut(index as usize).ok_or(UNKNOWN)?;
    if generation == 0 {
        return Err(UNKNOWN);
    }
    if slot.generation != generation {
        return Err(STALE);
    }
    slot.record.as_mut().ok_or(STALE)
}

/// Opens a change of `r` to the levels from `first` on, bringing `new`.
fn open_change(r: &mut Record, first: u32, new: (u32, u32)) {
    let id = r.next_change;
    r.next_change += 1;
    r.target = first;
    r.changes.push_back(Change { id, first, new, open: 0, issued: false, done: BTreeSet::new() });
}

/// A handle for `range`, with the levels from `range.first` being filled: the change is open until [`issued`]. Never
/// 0.
pub fn hand_out(range: &Range) -> u64 {
    add(if range.kind == Kind::Whole { HANDED_WHOLE } else { HANDED_IN_PLACE }, 1);
    let key = key_of(&range.desc);
    let layout = layout_of(&key).map(Arc::new);
    if layout.is_none() {
        premise(PLACE, || {
            format!(
                "the layout library knows no console layout of texinfo {:#x}'s description (class {:#x}): its levels are \
                 not uploaded",
                range.texinfo, range.class
            )
        });
    }
    let levels = layout.as_ref().map_or(0, |l| l.desc.mips);
    let mut record = Record {
        range: *range,
        key,
        layout,
        shown: None,
        target: range.first,
        changes: VecDeque::new(),
        next_change: 0,
        cpu_slices: BTreeMap::new(),
        cpu_image: None,
    };
    open_change(&mut record, range.first, (range.first, levels.max(range.first)));
    let handle = with_mips(|m| insert(m, record));
    crate::texevents::handle_registered(handle, key);
    handle
}

/// `record` under a handle of its own: [`HANDLE`] (no record's) when every index is in use.
fn insert(m: &mut Mips, record: Record) -> u64 {
    let index = match m.free.pop_front() {
        Some(i) => i,
        None if m.slots.len() < 1 << INDEX_BITS => {
            m.slots.push(Slot { generation: 1, record: None });
            m.slots.len() as u32 - 1
        }
        None => {
            premise(UNKNOWN, || "every handle index is in use: a handle of no record is handed out".into());
            return HANDLE;
        }
    };
    let slot = &mut m.slots[index as usize];
    slot.record = Some(record);
    handle_of(index, slot.generation)
}

/// `handle`'s record goes and its index is free: a handle used from now on names no record.
fn free(m: &mut Mips, handle: u64) {
    let Some((index, _)) = parts(handle) else { return };
    let Some(slot) = m.slots.get_mut(index as usize) else { return };
    slot.record = None;
    slot.generation = slot.generation.wrapping_add(1).max(1);
    m.free.push_back(index);
}

/// The in-place handle's level set becomes the levels from `first` on (fewer than it holds: a growth, whose new
/// levels' reads follow; more: a drop, with no read). The change is open until [`issued`]. A change may be opened
/// while an earlier one of the handle still waits for its reads: they complete in the order they were opened.
pub fn set_levels(handle: u64, first: u32) {
    with_mips(|m| match record(m, handle) {
        Err(kind) => premise(kind, || format!("set_levels({handle:#x}, {first})")),
        Ok(r) => {
            let before = r.target;
            add(if first < before { GROWN } else { SHRUNK }, 1);
            open_change(r, first, (first, before.max(first)));
        }
    });
}

/// Whether the front end makes the storage reads of the handle's open change: always here (larp's store of kept
/// textures, which answers some changes with no read, is not ported). Kept so the front end's lines are larp's.
pub fn wants_reads(_handle: u64) -> bool {
    true
}

/// The front end made no read of `len` bytes for a change (counted).
pub fn not_read(len: u64) {
    add(READS_SAVED, 1);
    add(READ_BYTES_SAVED, len);
}

/// The destination of one read of the handle's open change: real memory of `len` bytes, for the bytes the title's
/// memory held from `offset` (from the value of the memory field) on. The title's read is issued with this address;
/// the bytes that land in it are this module's. Never null: for a handle not known, or with no open change, the bytes
/// are dropped when they have landed (counted, said once).
pub fn read_into(handle: u64, offset: u64, len: u64) -> *mut u8 {
    if len == 0 {
        return std::ptr::NonNull::<u8>::dangling().as_ptr();
    }
    add(READS, 1);
    add(READ_BYTES, len);
    with_mips(|m| {
        let change = match record(m, handle) {
            Err(kind) => {
                premise(kind, || format!("read_into({handle:#x}, {offset:#x}, {len:#x})"));
                None
            }
            Ok(r) => {
                if offset.saturating_add(len) > r.range.size {
                    let size = r.range.size;
                    premise(PLACE, || {
                        format!("a read {offset:#x}+{len:#x} of handle {handle:#x} runs past its range of {size:#x} bytes")
                    });
                }
                match r.changes.back_mut().filter(|c| !c.issued) {
                    Some(c) => {
                        c.open += 1;
                        Some(c.id)
                    }
                    None => {
                        premise(NO_CHANGE, || format!("read_into({handle:#x}, {offset:#x}, {len:#x}) with no change open"));
                        None
                    }
                }
            }
        };
        let memory = Memory::zeroed(len as usize);
        let at = memory.at;
        m.buffers.insert(at as usize, Buffer { handle, change, offset, memory, landed: BTreeMap::new(), covered: 0, failed: false });
        BUFFERS.fetch_add(1, Relaxed);
        at
    })
}

/// Every read of the handle's open change has been asked for ([`read_into`]): the change is complete when they have
/// all landed, at once if there is none.
pub fn issued(handle: u64) {
    with_mips(|m| match record(m, handle) {
        Err(kind) => premise(kind, || format!("issued({handle:#x})")),
        Ok(r) => {
            match r.changes.iter_mut().rev().find(|c| !c.issued) {
                Some(c) => c.issued = true,
                None => return premise(NO_CHANGE, || format!("issued({handle:#x}) with no change open")),
            }
            advance(handle, r);
        }
    });
}

/// Whether a read into the handle is still to land (the title's question before it releases or drops:
/// `tex_mip_release_ready_q`, `tex_mip_drop_ready_q` are true when this is false).
pub fn reads_pending(handle: u64) -> bool {
    with_mips(|m| match record(m, handle) {
        Ok(r) => r.changes.iter().any(|c| c.open > 0),
        Err(kind) => {
            premise(kind, || format!("reads_pending({handle:#x})"));
            false
        }
    })
}

/// The handle is the title's no longer. Its texture goes when no frame or submission in flight can name it.
pub fn release(handle: u64) {
    let known = with_mips(|m| {
        let pending = match record(m, handle) {
            Ok(r) => r.changes.iter().any(|c| c.open > 0),
            Err(kind) => {
                premise(kind, || format!("release({handle:#x})"));
                return false;
            }
        };
        if pending {
            premise(UNLANDED, || format!("handle {handle:#x} released with reads still to land (dropped as they land)"));
        }
        add(RELEASED, 1);
        free(m, handle);
        true
    });
    if known && let Some(hosted) = crate::texevents::handle_released(handle) {
        linger(hosted.object());
    }
}

/// Completes `r`'s changes that are complete, oldest first: each only once the one before it is.
fn advance(handle: u64, r: &mut Record) {
    while r.changes.front().is_some_and(|c| c.issued && c.open == 0) {
        let Some(c) = r.changes.pop_front() else { break };
        complete(handle, r, c);
    }
}

/// The change `c` of `handle` is complete: the handle shows its levels from now on (its uploads are queued ahead of
/// every submission that can see the title's view of them). Pieces of its new levels in no read are said.
fn complete(handle: u64, r: &mut Record, c: Change) {
    if let Some(layout) = &r.layout {
        let slices = if layout.desc.dimension == Dimension::Tex3d { 1 } else { layout.slices };
        let missing = (c.new.0..c.new.1.min(layout.desc.mips))
            .flat_map(|level| (0..slices).map(move |slice| (level, slice)))
            .filter(|p| !c.done.contains(p))
            .count();
        if missing > 0 {
            premise(PLACE, || {
                format!(
                    "handle {handle:#x}: {missing} of the (level, slice) pieces of levels {}..{} it brings were in no \
                     read whole: not uploaded",
                    c.new.0, c.new.1
                )
            });
        }
    }
    add(COMPLETED, 1);
    r.shown = Some(c.first);
    crate::texevents::handle_shows(handle, c.first);
}

/// The title's view write for a texture whose memory field is a handle: the arguments of the console's device method
/// 0x230 as the title's view writer built them (`resource` the texture's description, `desc` the view's, with the
/// handle where the address was: words 10 and 11), and the slot. The view is the layer's placed view at the handle
/// (`crate::descriptor::create_placed_srv`), which a draw takes for the handle's texture.
///
/// # Safety
/// `resource` and `desc` are readable for the call; `slot` is a descriptor slot the title owns, or 0.
pub unsafe fn view(resource: *const [u32; 14], desc: *const [u32; 16], slot: u64) {
    if resource.is_null() || desc.is_null() {
        premise(UNKNOWN, || "a view of a handle with no description".into());
        return;
    }
    // SAFETY: the caller's descriptions.
    let (words, view) = unsafe { (resource.read_unaligned(), desc.read_unaligned()) };
    let handle = u64::from(view[10]) | u64::from(view[11]) << 32;
    add(VIEWS, 1);
    let first = crate::resource::first_mip(&view);
    with_mips(|m| match record(m, handle) {
        Err(kind) => premise(kind, || format!("a view of {handle:#x} at slot {slot:#x}")),
        Ok(r) => {
            if key_of(&words) != r.key {
                let (texinfo, class, key) = (r.range.texinfo, r.range.class, r.key);
                premise(OTHER_DESC, || {
                    format!(
                        "a view of handle {handle:#x} (texinfo {texinfo:#x}, class {class:#x}) with description \
                         {words:x?}, not the handle's {key:x?}: shown as the handle's"
                    )
                });
            }
            if let Some(shown) = r.shown
                && first < shown
                && r.changes.iter().any(|c| c.first <= first)
            {
                premise(UNLANDED, || {
                    format!("a view of handle {handle:#x} from level {first}, whose reads have not all landed (shown from {shown})")
                });
            }
        }
    });
    if slot != 0 {
        crate::descriptor::create_placed_srv(std::ptr::null(), &words, &view, slot);
    }
}

/// The handle's registered description, for the layer's texture at it (`crate::resource::texture_at`): none for a
/// handle not known or released; a texture asked of another description is said ([`OTHER_DESC`]) and is the
/// handle's.
pub(crate) fn key_at(handle: u64, asked: &[u32; 14]) -> Option<[u32; 14]> {
    let hosted = crate::texevents::handle_hosted(handle)?;
    if key_of(asked) != hosted.key {
        premise(OTHER_DESC, || format!("a texture asked at handle {handle:#x} with another description than the handle's"));
    }
    Some(hosted.key)
}

/// For `crate::texture::mapped_bytes`: the bytes of `[handle, handle + len)` there are, as for memory: all of a live
/// handle's (its levels are on the card), none of one not known or released.
pub(crate) fn mapped(handle: u64, len: usize) -> u64 {
    if crate::texevents::handle_hosted(handle).is_some() { len as u64 } else { 0 }
}

// ----- Storage requests into the buffers -----

/// Where a storage request's destination `[at, at + len)` lies.
pub enum Destination {
    /// In title memory (none of this module's).
    Title,
    /// Inside a transient buffer ([`read_into`]): written there, in the memory the hold keeps until the request has
    /// ended ([`landed`]).
    Buffer(Hold),
    /// At a handle, or partly inside a buffer: no memory to write (counted, said once).
    Refused,
}

/// Where the storage queue writes a request's bytes, asked when the request is enqueued and kept with it to its end:
/// from then on the request names the memory, so a buffer's memory is held from then on.
pub fn destination(at: usize, len: usize) -> Destination {
    if is_handle(at as u64) {
        premise(OUTSIDE, || format!("a read names {at:#x}+{len:#x}: a handle, as its destination"));
        return Destination::Refused;
    }
    if BUFFERS.load(Relaxed) == 0 {
        return Destination::Title;
    }
    let end = at.saturating_add(len);
    let found = with_mips(|m| {
        let before = m.buffers.range(..=at).next_back().filter(|&(&a, b)| a + b.memory.len > at);
        let after = m.buffers.range(at..end).next().filter(|&(&a, _)| a > at);
        match (before, after) {
            (Some((&a, b)), None) if end <= a + b.memory.len => {
                Some(Destination::Buffer(Hold { memory: b.memory.clone(), from: at - a, len }))
            }
            (None, None) => Some(Destination::Title),
            _ => None,
        }
    });
    found.unwrap_or_else(|| {
        premise(OUTSIDE, || format!("a read into {at:#x}+{len:#x} runs past a mip handle's buffer"));
        Destination::Refused
    })
}

/// Adds `[from, to)` to `landed` (a buffer's pieces landed: disjoint ranges, start to end), joined with those it meets
/// or touches: the bytes it adds to those covered, and whether it meets bytes already landed.
fn cover(landed: &mut BTreeMap<usize, usize>, from: usize, to: usize) -> (usize, bool) {
    let joined: Vec<(usize, usize)> =
        landed.range(..=to).rev().take_while(|&(_, &end)| end >= from).map(|(&s, &e)| (s, e)).collect();
    let (mut start, mut end, mut before, mut twice) = (from, to, 0, false);
    for (s, e) in joined {
        landed.remove(&s);
        twice |= s < to && e > from;
        before += e - s;
        start = start.min(s);
        end = end.max(e);
    }
    landed.insert(start, end);
    (end - start - before, twice)
}

/// What a buffer's change needs for its detiling, once all its bytes have landed.
struct Work {
    id: u64,
    key: [u32; 14],
    layout: Arc<Layout>,
    image: Option<(Option<Layout>, u32)>,
    new: (u32, u32),
    cpu: bool,
}

/// A storage request into `into` ended, `ok` or failed (on the worker, before the status entry after it is written).
/// If that lies in a transient buffer, the bytes it names are landed; the buffer whose every byte has then landed is
/// detiled here and its uploads queued, and the changes this completes are completed here. The request's hold on the
/// buffer's memory goes at the end.
pub fn landed(into: Destination, ok: bool) {
    let Destination::Buffer(hold) = into else { return };
    if hold.len == 0 {
        return;
    }
    let complete = with_mips(|m| {
        let start = hold.memory.at as usize;
        let (from, len) = (hold.from, hold.len);
        let Some(b) = m.buffers.get_mut(&start) else {
            premise(OUTSIDE, || {
                format!("a request of {len:#x} bytes at {from:#x} of a buffer at {start:#x} landed after all its bytes had")
            });
            return None;
        };
        let size = b.memory.len;
        if from + len > size {
            let handle = b.handle;
            premise(OUTSIDE, || {
                format!("a request of {len:#x} bytes at {from:#x} of handle {handle:#x}'s buffer of {size:#x} runs past it")
            });
            return None;
        }
        let (added, twice) = cover(&mut b.landed, from, from + len);
        b.covered += added;
        b.failed |= !ok;
        if twice {
            let handle = b.handle;
            premise(OUTSIDE, || {
                format!(
                    "a request of {len:#x} bytes at {from:#x} of handle {handle:#x}'s buffer of {size:#x} brings bytes that \
                     had landed (requests that overlap): counted once"
                )
            });
        }
        if b.covered < size {
            return None;
        }
        let b = m.buffers.remove(&start)?;
        BUFFERS.fetch_sub(1, Relaxed);
        let handle = b.handle;
        if b.failed {
            premise(UNLANDED, || format!("a read into handle {handle:#x}'s buffer failed: its levels are not uploaded"));
        }
        let Ok(r) = record(m, handle) else {
            add(DROPPED, 1);
            return None;
        };
        let id = b.change?;
        let (key, cpu, shifted) = (r.key, r.range.cpu_read, r.range.shifted);
        let layout = r.layout.clone();
        let c = r.changes.iter_mut().find(|c| c.id == id)?;
        if let (Some(layout), false) = (layout, b.failed) {
            let image = (shifted && c.first > 0).then(|| (shifted_layout(&key, c.first), c.first));
            return Some((b, Work { id, key, layout, image, new: c.new, cpu }));
        }
        // (Nothing to detile: the change goes on without it.)
        c.open -= 1;
        advance(handle, r);
        None
    });
    let Some((b, work)) = complete else { return };
    let handle = b.handle;
    let image = match work.image {
        Some((Some(layout), first)) => Some((layout, first)),
        Some((None, first)) => {
            premise(PLACE, || {
                format!(
                    "the layout library knows no console layout of handle {handle:#x}'s description shifted to level \
                     {first}: its read is detiled by the full one"
                )
            });
            None
        }
        None => None,
    };
    // SAFETY: every byte of it has landed.
    let bytes = unsafe { b.memory.bytes() };
    let d = detile(&work.layout, image.as_ref(), work.new, b.offset, bytes, work.cpu);
    if d.misplaced {
        let (offset, size, l) = (b.offset, b.memory.len, &work.layout);
        premise(PLACE, || {
            format!(
                "a read {offset:#x}+{size:#x} of handle {handle:#x} does not hold whole the levels {}..{} it brings where \
                 the layout puts them (size {:#x}, slice size {:#x}, {} slices, {:?}, thick {}, {} samples): what it does \
                 not hold whole is not uploaded",
                work.new.0, work.new.1, l.size, l.slice_size, l.slices, l.desc.dimension, l.thick, l.desc.samples,
            )
        });
    }
    // The buffer goes here, its bytes detiled: the map's reference to its memory with it, which the memory outlives
    // while a request still holds it.
    drop(b);
    with_mips(|m| {
        let Ok(r) = record(m, handle) else { return };
        let done: Vec<(u32, u32)> = d.pieces.iter().map(|p| (p.level, p.slice)).collect();
        add(DETILED_BYTES, d.pieces.iter().map(|p| p.bytes.len() as u64).sum());
        for (slice, image) in d.cpu {
            r.cpu_slices.insert(slice, image);
        }
        if r.range.cpu_read && r.cpu_image.is_none() {
            r.cpu_image = cpu_image_of(r);
        }
        // Queued under the handles' lock, before a completion it allows.
        if !d.pieces.is_empty() {
            OPS.lock().unwrap_or_else(|e| e.into_inner()).push(Op::Upload { handle, key: work.key, pieces: d.pieces });
        }
        let Some(c) = r.changes.iter_mut().find(|c| c.id == work.id) else { return };
        c.done.extend(done);
        c.open -= 1;
        advance(handle, r);
    });
}

/// The requests in flight whose destinations lie in transient buffers, by destination (several may name one).
static HOLDS: Mutex<BTreeMap<(usize, usize), Vec<Hold>>> = Mutex::new(BTreeMap::new());

/// A storage request naming `[at, at + len)` was enqueued (victory-hle `stream_dest`): if that lies in a transient
/// buffer, its memory is held to the request's end. One relaxed load with no buffer.
pub fn enqueued(at: usize, len: usize) {
    if BUFFERS.load(Relaxed) == 0 || len == 0 {
        return;
    }
    if let Destination::Buffer(hold) = destination(at, len) {
        HOLDING.fetch_add(1, Relaxed);
        HOLDS.lock().unwrap_or_else(|e| e.into_inner()).entry((at, len)).or_default().push(hold);
    }
}

/// The hold of a request that named `[at, at + len)`, if one was taken at its enqueue.
fn unhold(at: usize, len: usize) -> Option<Hold> {
    if HOLDING.load(Relaxed) == 0 {
        return None;
    }
    let mut holds = HOLDS.lock().unwrap_or_else(|e| e.into_inner());
    let list = holds.get_mut(&(at, len))?;
    let hold = list.pop();
    if list.is_empty() {
        holds.remove(&(at, len));
    }
    if hold.is_some() {
        HOLDING.fetch_sub(1, Relaxed);
    }
    hold
}

/// A storage request naming `[at, at + len)` ran (`ok`: its bytes are there) and is ended: landed in its buffer, if it
/// names one ([`landed`]).
pub fn finished(at: usize, len: usize, ok: bool) {
    if let Some(hold) = unhold(at, len) {
        landed(Destination::Buffer(hold), ok);
    }
}

/// A storage request naming `[at, at + len)` was dropped unrun: its hold goes, nothing landed.
pub fn ended(at: usize, len: usize) {
    drop(unhold(at, len));
}

// ----- The detiling -----

/// What a buffer's detiling made.
struct Detiled {
    pieces: Vec<Piece>,
    /// A level the change brings lies partly in the buffer, or none whole.
    misplaced: bool,
    /// Level 0's slices as plain images, for [`cpu_image`].
    cpu: Vec<(u32, Vec<u8>)>,
}

/// Where the layout puts level `level` of slice `slice` in the range's image: `[start, end)`.
fn place(layout: &Layout, level: u32, slice: u32) -> (u64, u64) {
    let m = &layout.mips[level as usize];
    let start = u64::from(slice) * layout.slice_size + m.offset;
    let extent = match m.tail {
        Some(_) => layout.alignment,
        None => u64::from(m.pitch) * u64::from(m.rows) * u64::from(layout.desc.element_bytes),
    };
    (start, start + extent)
}

/// `layout` with the levels `pieces` names of slice `slice` placed where they lie in a buffer that holds the range's
/// image from `offset`, `len` bytes: one slice of the buffer's size, those levels at their offsets in it (the others
/// at 0, never detiled from it). Its detiling of a level reads the level's bytes where the full layout's would read
/// them in the image.
fn relocated(layout: &Layout, slice: u32, offset: u64, len: u64, pieces: &[(u32, u32)], shift: u32) -> Layout {
    let mut r = layout.clone();
    r.slices = 1;
    r.slice_size = len;
    r.size = len;
    for (level, m) in r.mips.iter_mut().enumerate() {
        m.offset = if pieces.contains(&(level as u32 + shift, slice)) { place(layout, level as u32, slice).0 - offset } else { 0 };
    }
    r
}

/// Detiles the levels of `new` whose bytes lie whole in a buffer holding the range's image from `offset` (`bytes`)
/// into pieces of the full description's texture (of `layout`). A buffer that holds the whole image is detiled by the
/// layout as it is. A buffer that holds a part of it is cut by the levels' places, for which the layout's slices must
/// be the title's: one after the other, every level of a slice in it (not 3D, thick or several samples).
///
/// `image`: the layout the range's bytes are in and the title level its level 0 is, where that is not the texture's
/// own ([`Range::shifted`]).
fn detile(layout: &Layout, image: Option<&(Layout, u32)>, new: (u32, u32), offset: u64, bytes: &[u8], cpu: bool) -> Detiled {
    let mut d = Detiled { pieces: Vec::new(), misplaced: false, cpu: Vec::new() };
    let (source, shift) = match image {
        Some((l, shift)) => (l, *shift),
        None => (layout, 0),
    };
    let three_d = source.desc.dimension == Dimension::Tex3d;
    let len = bytes.len() as u64;
    let end = offset + len;
    let whole = offset == 0 && len >= source.size;
    if !whole && (source.thick || three_d || source.desc.samples != 1) {
        d.misplaced = true;
        return d;
    }
    let slices = if three_d { 1 } else { source.slices };
    let mut pieces = Vec::new();
    for level in new.0.max(shift)..new.1.min(source.desc.mips + shift) {
        for slice in 0..slices {
            if whole {
                pieces.push((level, slice));
                continue;
            }
            let (a, b) = place(source, level - shift, slice);
            if a >= offset && b <= end {
                pieces.push((level, slice));
            } else if a < end && b > offset {
                d.misplaced = true;
            }
        }
    }
    if pieces.is_empty() {
        d.misplaced = true;
        return d;
    }
    let levels = layout.desc.mips;
    let slice_set: BTreeSet<u32> = pieces.iter().map(|p| p.1).collect();
    for slice in slice_set {
        // (The title's slice in the layout as it is; the one slice of a relocated one.)
        let (r, in_layout) =
            if whole { (source.clone(), slice) } else { (relocated(source, slice, offset, len, &pieces, shift), 0) };
        for &(level, _) in pieces.iter().filter(|p| p.1 == slice) {
            if level >= levels {
                d.misplaced = true;
                continue;
            }
            let m = &source.mips[(level - shift) as usize];
            let row_bytes = m.width * source.desc.element_bytes;
            let (rows, depth) = (m.height, if three_d { m.depth.max(1) } else { 1 });
            let mut out = vec![0u8; row_bytes as usize * rows as usize * depth as usize];
            let pitch = row_bytes as usize;
            if r.detile(bytes, level - shift, in_layout, &mut out, pitch, pitch * rows as usize).is_err() {
                add(NOT_DETILED, 1);
                d.misplaced = true;
                continue;
            }
            let sub = if three_d { level } else { slice * levels + level };
            if cpu && level == 0 {
                d.cpu.push((slice, out.clone()));
            }
            d.pieces.push(Piece { level, slice, sub, row_bytes, rows, depth, bytes: out });
        }
    }
    d
}

/// A plain image of a texture's level 0: tight rows (of blocks for a block-compressed format), slices in order.
#[derive(Clone, Debug)]
pub struct CpuImage {
    pub bytes: Arc<[u8]>,
    /// The level's width and height in texels, and its depth (a volume's) or slices.
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    /// The bytes of one row (of blocks) in `bytes`, and the rows of a slice.
    pub row_bytes: u32,
    pub rows: u32,
}

/// The plain image of level 0 of `r`, once each of its slices was detiled.
fn cpu_image_of(r: &mut Record) -> Option<CpuImage> {
    let layout = r.layout.clone()?;
    if (r.cpu_slices.len() as u32) < layout.slices {
        return None;
    }
    let m = layout.mips.first()?;
    let slices = std::mem::take(&mut r.cpu_slices);
    let bytes: Vec<u8> = slices.into_values().flatten().collect();
    Some(CpuImage {
        bytes: bytes.into(),
        width: layout.desc.width,
        height: layout.desc.height,
        depth: layout.slices,
        row_bytes: m.width * layout.desc.element_bytes,
        rows: m.height,
    })
}

/// The plain image of level 0 kept for a handle handed out with [`Range::cpu_read`]; none while level 0 has not been
/// detiled for it.
pub fn cpu_image(handle: u64) -> Option<CpuImage> {
    with_mips(|m| match record(m, handle) {
        Ok(r) => r.cpu_image.clone(),
        Err(kind) => {
            premise(kind, || format!("cpu_image({handle:#x})"));
            None
        }
    })
}

// ----- The stream pool's counter -----

/// The title's test at a release: a rounded size that is not a multiple of 64 KiB is a small range.
pub const fn small(size: u32) -> bool {
    size as u16 != 0
}

/// What the release of a whole handle gives back to the title's stream-pool counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given {
    /// A small handle: its bytes were fed out by the layer (as they were fed in at its hand-out).
    Fed(u32),
    /// A handle the title's own count holds: the caller gives its bytes back as the title did.
    Title,
    /// No handle: nothing given (said).
    Nothing,
}

/// The size each small whole handle was fed into the title's stream-pool counter at, until its release.
#[derive(Default)]
pub(crate) struct Small {
    counted: HashMap<u64, u32>,
}

impl Small {
    /// Whole handle `handle` of `size` (rounded) bytes was handed out: a small one is fed in at its size.
    pub(crate) fn handed(&mut self, handle: u64, size: u32, feed: &mut dyn FnMut(i64)) {
        if small(size) {
            self.counted.insert(handle, size);
            feed(i64::from(size));
        }
    }

    /// Whole handle `handle` is given back at `size` (rounded) bytes: a small one is fed out at the bytes it was fed
    /// in at (said if that differs, or if it was not fed in: then at `size`).
    pub(crate) fn given(&mut self, handle: u64, size: u32, feed: &mut dyn FnMut(i64)) -> Given {
        match self.counted.remove(&handle) {
            Some(bytes) => {
                if bytes != size {
                    premise(SMALL_COUNT, || format!("a small handle given back at {size:#x} bytes was counted at {bytes:#x}"));
                }
                feed(-i64::from(bytes));
                Given::Fed(bytes)
            }
            None if small(size) => {
                premise(SMALL_COUNT, || format!("a small handle given back at {size:#x} bytes was not counted"));
                feed(-i64::from(size));
                Given::Fed(size)
            }
            None => Given::Title,
        }
    }
}

static SMALL: Mutex<Option<Small>> = Mutex::new(None);

/// The feed of the title's counter: the pager's, under the title's lock (a stand-in in the tests).
fn feed(bytes: i64) {
    #[cfg(test)]
    if let Some(f) = FEED_IN_TEST.get() {
        return f(bytes);
    }
    crate::pager::feed(bytes);
}

#[cfg(test)]
thread_local! {
    /// [`feed`] for this thread's tests.
    static FEED_IN_TEST: std::cell::Cell<Option<fn(i64)>> = const { std::cell::Cell::new(None) };
}

/// A whole handle for `range`, of `size` (rounded) bytes: [`hand_out`], and a small one fed into the title's
/// stream-pool counter at its size (the residency update's hand-outs).
pub fn hand_out_whole(range: &Range, size: u32) -> u64 {
    let handle = hand_out(range);
    SMALL.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Small::default).handed(handle, size, &mut feed);
    handle
}

/// Releases `handle`, a whole range the title gives back at `size` (rounded) bytes: what that gives back ([`Given`]).
pub fn release_whole(handle: u64, size: u32) -> Given {
    if !is_handle(handle) {
        premise(NOT_HANDLE, || format!("a whole range given back is no handle ({handle:#x})"));
        return Given::Nothing;
    }
    let given =
        SMALL.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Small::default).given(handle, size, &mut feed);
    release(handle);
    given
}

/// Releases an in-place handle (the title counted its pages itself).
pub fn release_in_place(handle: u64) {
    if !is_handle(handle) {
        premise(NOT_HANDLE, || format!("an in-place range given back is no handle ({handle:#x})"));
        return;
    }
    release(handle);
}

/// The in-place handle `handle` holds the levels from entry `first` on ([`set_levels`]; said if it is no handle).
pub fn set_levels_of(handle: u64, first: u32) {
    if is_handle(handle) {
        set_levels(handle, first);
    } else {
        premise(NOT_HANDLE, || format!("an in-place texture's memory is no handle ({handle:#x})"));
    }
}

/// A premise of the front end's that turned out wrong: counted, and said once.
pub fn front_premise(what: impl FnOnce() -> String) {
    premise(FRONT, what);
}

// ----- The mip streaming's decisions, counted (diagnostics builds, larp's `mip_counts`) -----

/// One of the title's mip streaming's decisions, as the front end's counting detours see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A job entry added; refused for the job's pages; refused for its ring.
    Added = 0,
    NoPages = 1,
    NoRing = 2,
    /// A request found eligible, or not.
    Eligible = 3,
    NotEligible = 4,
    /// The budget's caps lowered.
    CapsLowered = 5,
    /// The stream records expired (a pass).
    Expired = 6,
    /// A live stream record released, and one made.
    RecordReleased = 7,
    RecordMade = 8,
    /// An owner's band changed.
    BandChanged = 9,
}

const DECISIONS: usize = 10;
const DECISION_WORDS: [&str; DECISIONS] = [
    "entries added",
    "refused for pages",
    "refused for the ring",
    "requests eligible",
    "not eligible",
    "caps lowered",
    "expiries",
    "records released",
    "records made",
    "bands changed",
];
static DECIDED: [AtomicU64; DECISIONS] = [const { AtomicU64::new(0) }; DECISIONS];

/// The front end's counting detours saw the title decide `what`.
pub fn decided(what: Decision) {
    DECIDED[what as usize].fetch_add(1, Relaxed);
}

/// The decisions counted since the start, for the line (none said while none was counted).
fn decisions() -> String {
    let counts: Vec<String> = DECISION_WORDS
        .iter()
        .zip(&DECIDED)
        .map(|(w, n)| (w, n.load(Relaxed)))
        .filter(|(_, n)| *n > 0)
        .map(|(w, n)| format!("{n} {w}"))
        .collect();
    if counts.is_empty() { String::new() } else { format!("; the title's decisions: {}", counts.join(", ")) }
}

// ----- The objects at handles, and the drain -----

/// The console objects made at released handles, waiting until no frame or submission in flight can name them
/// (`crate::slotfree::Queue`'s rule).
static LINGER: Mutex<Option<crate::slotfree::Queue>> = Mutex::new(None);

/// The object made at a released handle (0: none was made) goes once no frame or submission in flight can name it.
fn linger(object: usize) {
    if object == 0 {
        return;
    }
    add(LINGERED, 1);
    LINGER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Default::default)
        .defer(object as u64, crate::frame::current());
}

/// The lingering objects whose wait is over, let go.
#[cfg(windows)]
fn let_go() {
    let (started, finished) = crate::host::submissions();
    let ready = {
        let mut queue = LINGER.lock().unwrap_or_else(|e| e.into_inner());
        let Some(queue) = queue.as_mut().filter(|q| q.len() > 0) else { return };
        queue.ready(crate::frame::current(), started, finished, crate::slotfree::LIMIT)
    };
    for object in ready.slots {
        add(OBJECTS_LET_GO, 1);
        crate::resource::release_object(object as crate::object::This);
    }
}

/// The host copy of `handle`'s console object (both made now if need be).
#[cfg(windows)]
fn texture_of(handle: u64, key: &[u32; 14]) -> Option<Arc<crate::resource::HostTexture>> {
    let object = crate::resource::texture_at(handle, key)?;
    crate::resource::host_copy(object)
}

/// A texture to upload into: the host texture, the state it is in (and is left in), its pieces.
#[cfg(windows)]
pub(crate) type Item<'a> = (windows::Win32::Graphics::Direct3D12::ID3D12Resource, u32, Vec<&'a Piece>);

/// Records the uploads of `items` into `list`: each texture moved from the state it is in to the copy destination,
/// its pieces copied from one upload buffer (made here), and moved back. The upload buffer, to keep until the list has
/// run; none if there is nothing to copy or the host refused it.
#[cfg(windows)]
pub(crate) fn record_uploads(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
    list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    items: &[Item<'_>],
) -> Option<windows::Win32::Graphics::Direct3D12::ID3D12Resource> {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    const COPY_DEST: u32 = 0x400;
    const PLACEMENT: u64 = 512;
    // Each piece's footprint in the upload buffer, from its start: (item, piece, footprint, rows, row bytes).
    let mut parts = Vec::new();
    let mut total = 0u64;
    for (i, (texture, _, pieces)) in items.iter().enumerate() {
        // SAFETY: a live texture.
        let d = unsafe { texture.GetDesc() };
        for (j, p) in pieces.iter().enumerate() {
            let mut f = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            let (mut rows, mut row_bytes, mut bytes) = (0u32, 0u64, 0u64);
            // SAFETY: outputs for one subresource.
            unsafe {
                device.GetCopyableFootprints(&d, p.sub, 1, 0, Some(&mut f), Some(&mut rows), Some(&mut row_bytes), Some(&mut bytes))
            };
            if bytes == u64::MAX || bytes == 0 {
                premise(PLACE, || format!("subresource {} of a mip handle's texture has no copyable footprint", p.sub));
                continue;
            }
            total = total.next_multiple_of(PLACEMENT);
            f.Offset = total;
            total += bytes;
            parts.push((i, j, f, rows, row_bytes));
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut buffer: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of an upload buffer.
    unsafe {
        device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: total,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut buffer,
            )
            .ok()?;
    }
    let buffer = buffer?;
    crate::hang::made(&buffer, "uploads of mip levels");
    let mut data = std::ptr::null_mut();
    // SAFETY: our upload buffer, `total` bytes, mapped for the writes below.
    unsafe { buffer.Map(0, None, Some(&mut data)).ok()? };
    if data.is_null() {
        return None;
    }
    let data = data.cast::<u8>();
    for &(i, j, f, rows, row_bytes) in &parts {
        let p = items[i].2[j];
        let copy = (p.row_bytes as usize).min(row_bytes as usize);
        for z in 0..f.Footprint.Depth.min(p.depth) as usize {
            for y in 0..rows.min(p.rows) as usize {
                let from = (z * p.rows as usize + y) * p.row_bytes as usize;
                let to = f.Offset as usize + (z * rows as usize + y) * f.Footprint.RowPitch as usize;
                // SAFETY: inside the piece's bytes and the footprint's place in the buffer.
                unsafe { std::ptr::copy_nonoverlapping(p.bytes.as_ptr().add(from), data.add(to), copy) };
            }
        }
    }
    // SAFETY: as above.
    unsafe { buffer.Unmap(0, None) };
    let state = |s: u32| D3D12_RESOURCE_STATES(s as i32);
    let moving = items.iter().filter(|(_, real, _)| *real != COPY_DEST);
    let there: Vec<D3D12_RESOURCE_BARRIER> =
        moving.clone().map(|(texture, real, _)| crate::host::transition(texture, state(*real), state(COPY_DEST))).collect();
    let back: Vec<D3D12_RESOURCE_BARRIER> =
        moving.map(|(texture, real, _)| crate::host::transition(texture, state(COPY_DEST), state(*real))).collect();
    // SAFETY: an open list; the textures and the buffer are live for it (the caller keeps them until it has run).
    unsafe {
        if !there.is_empty() {
            list.ResourceBarrier(&there);
        }
        for &(i, j, f, ..) in &parts {
            let (texture, _, pieces) = &items[i];
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: pieces[j].sub },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: f },
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            add(UPLOADS, 1);
            add(UPLOAD_BYTES, pieces[j].bytes.len() as u64);
        }
        if !back.is_empty() {
            list.ResourceBarrier(&back);
        }
    }
    Some(buffer)
}

/// Ahead of a submission (`crate::host`, under the submission lock): the uploads queued since the last drain,
/// recorded into a list of this module's that runs before the submission's lists, every texture left in the state it
/// was in; and the objects of released handles whose wait is over let go. None with nothing queued.
#[cfg(windows)]
pub(crate) fn drain(host: &crate::host::Host) -> Option<windows::Win32::Graphics::Direct3D12::ID3D12CommandList> {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;
    let_go();
    let ops = take();
    if ops.is_empty() {
        return None;
    }
    let mut copies: Vec<Arc<crate::resource::HostTexture>> = Vec::new();
    let mut items: Vec<Item<'_>> = Vec::new();
    for Op::Upload { handle, key, pieces } in &ops {
        let Some(copy) = texture_of(*handle, key) else {
            // Released meanwhile, or the host refused its texture.
            add(NOT_UPLOADED, pieces.len() as u64);
            continue;
        };
        match copies.iter().position(|c| Arc::ptr_eq(c, &copy)) {
            Some(at) => items[at].2.extend(pieces.iter()),
            None => {
                let real = copy.state.load(Relaxed);
                items.push((copy.texture.clone(), real, pieces.iter().collect()));
                copies.push(copy);
            }
        }
    }
    if items.is_empty() {
        return None;
    }
    // SAFETY: plain creation; the list is closed before it goes.
    let (allocator, list) = unsafe {
        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).ok()?;
        let list: ID3D12GraphicsCommandList =
            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).ok()?;
        (allocator, list)
    };
    let buffer = record_uploads(&host.device, &list, &items);
    // SAFETY: the list of ours, recorded above.
    if unsafe { list.Close() }.is_err() || buffer.is_none() {
        return None;
    }
    add(DRAINS, 1);
    let sent: ID3D12CommandList = list.cast().ok()?;
    // What the list names lives until the submissions started by now (this one among them) have finished.
    crate::host::retire((allocator, list, buffer, copies));
    Some(sent)
}

// ----- Premises and counts -----

const UNKNOWN: usize = 0;
const STALE: usize = 1;
const OTHER_DESC: usize = 2;
const OUTSIDE: usize = 3;
const UNLANDED: usize = 4;
const PLACE: usize = 5;
const NO_CHANGE: usize = 6;
const NOT_HANDLE: usize = 7;
const SMALL_COUNT: usize = 8;
const FRONT: usize = 9;
const PREMISES: usize = 10;
const PREMISE_NAMES: [&str; PREMISES] = [
    "a handle not known",
    "a handle used after its release",
    "a view or texture of another description than its handle's",
    "a read's bytes outside its buffer, at a handle, or twice",
    "levels whose reads had not landed (or failed)",
    "a level's place in the layout disagreeing with a read",
    "a read with no change open",
    "a range given back that is no handle",
    "a small handle counted at another size",
    "the front end's",
];

static WRONG: [AtomicU64; PREMISES] = [const { AtomicU64::new(0) }; PREMISES];

/// A premise that turned out wrong: counted, and said once by kind.
fn premise(kind: usize, what: impl FnOnce() -> String) {
    if WRONG[kind].fetch_add(1, Relaxed) == 0 {
        tracing::warn!("mips (VICTORY_TEXTURES): {}: {} (said once; counted in the line)", PREMISE_NAMES[kind], what());
    }
}

const HANDED_WHOLE: usize = 0;
const HANDED_IN_PLACE: usize = 1;
const GROWN: usize = 2;
const SHRUNK: usize = 3;
const RELEASED: usize = 4;
const READS: usize = 5;
const READ_BYTES: usize = 6;
const DETILED_BYTES: usize = 7;
const UPLOADS: usize = 8;
const UPLOAD_BYTES: usize = 9;
const VIEWS: usize = 10;
const COMPLETED: usize = 11;
const DROPPED: usize = 12;
const NOT_DETILED: usize = 13;
const READS_SAVED: usize = 14;
const READ_BYTES_SAVED: usize = 15;
const LINGERED: usize = 16;
const OBJECTS_LET_GO: usize = 17;
const NOT_UPLOADED: usize = 18;
const DRAINS: usize = 19;
const COUNTS: usize = 20;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

fn add(i: usize, n: u64) {
    COUNT[i].fetch_add(n, Relaxed);
}

/// The line every 300 presents once any handle was handed out: handles, reads, uploads, and the premises' counts.
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    if COUNT[HANDED_WHOLE].load(Relaxed) + COUNT[HANDED_IN_PLACE].load(Relaxed) == 0
        || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(300)
    {
        return;
    }
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let wrong: [u64; PREMISES] = std::array::from_fn(|i| WRONG[i].load(Relaxed));
    tracing::info!("{}; {} handles live now{}", line(&c, &wrong), crate::texevents::handles(), decisions());
}

fn line(c: &[u64; COUNTS], wrong: &[u64; PREMISES]) -> String {
    let premises: Vec<String> =
        PREMISE_NAMES.iter().zip(wrong).filter(|(_, n)| **n > 0).map(|(name, n)| format!("{name} {n}")).collect();
    format!(
        "mips (VICTORY_TEXTURES) since the start: handles {} whole, {} in place ({} grown, {} shrunk, {} released, {} \
         changes complete); reads {} ({:.1} MB), detiled {:.1} MB, uploaded {} pieces ({:.1} MB) in {} drains, {} pieces \
         not uploaded; views {}; reads into released handles dropped {}; objects let go {} of {}; premises: {}",
        c[HANDED_WHOLE],
        c[HANDED_IN_PLACE],
        c[GROWN],
        c[SHRUNK],
        c[RELEASED],
        c[COMPLETED],
        c[READS],
        c[READ_BYTES] as f64 / 1e6,
        c[DETILED_BYTES] as f64 / 1e6,
        c[UPLOADS],
        c[UPLOAD_BYTES] as f64 / 1e6,
        c[DRAINS],
        c[NOT_UPLOADED],
        c[VIEWS],
        c[DROPPED],
        c[OBJECTS_LET_GO],
        c[LINGERED],
        if premises.is_empty() { "none".to_owned() } else { premises.join(", ") },
    )
}

#[cfg(test)]
mod tests;
