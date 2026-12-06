//! Buffers of streamed memory on the card: pieces of the layer's own
//! buffers, named by addresses of the layer's (`VICTORY_PAGER=1`, with the
//! layer's allocator in the streaming pager's place, `crate::pager`).
//! Adapted from the larp project's `pieces.rs` (GPL-3.0, as this program is).
//!
//! **What the title does.** A buffer object holds its processor's memory at
//! +0x18 and the address the card reads at +0x38 (for bind & 4 a constant
//! view record made from it). The title's `gbuf_create_resource` is the one
//! writer of both, for the buffers it creates and those placed in a
//! streamed resource. The arena (`crate::pager`) holds the system copy of
//! every streamed buffer: the bytes the storage read wrote, final from the
//! place to the release, and a vertex copy's bytes, written at each fill.
//!
//! **What is done with it.** The front end replaces `gbuf_create_resource`
//! (victory-hle `pager_front`): a buffer whose memory lies in the arena gets
//! a piece here ([`make`]); its +0x18 stays the system copy and its +0x38 is
//! the piece's address, and the title's readers of +0x38 (the root view
//! setters, the ray-tracing geometry, the views and resource objects its
//! callers make) name the piece. Its thirteen readers of +0x18 as an address
//! for a root view are rewritten to read +0x38.
//!
//! - **The address.** A range the front end reserves beside the arena, of
//!   its size, and never backs ([`open`]): a piece's address is a number
//!   under the title's 40 bits, told apart by a range test ([`holds`]); a
//!   processor access through one faults at once. Each [`LARGE`] bytes of it
//!   is a slot: a large buffer's.
//! - **The buffers.** A large buffer holds [`LARGE`] bytes, of which pieces
//!   take the first [`LARGE`] - [`TAIL`] (a read rounded up past a piece at
//!   the end stays inside the buffer). It is made whole, in card memory the
//!   processor maps where the card has that (`Host::mapped_card_buffer`),
//!   else in the PC's memory as the layer's copies of title memory are; never
//!   a reserved (tiled) buffer: larp gives reserved buffers up under Wine
//!   after a session on NVIDIA under Proton ended with the whole PC down in
//!   the driver's address-space mapping paths. A large buffer lives as long
//!   as the process: its host copy object (`Shadow::pieces_buffer`) is what every
//!   bind of an address in its slot is given, and a view made of it never
//!   names a buffer that is gone.
//! - **A piece** is a run of 256-byte units of one: its address is 256 bytes
//!   past the run's start (a constant view's alignment), and those 256
//!   bytes hold the 256 bytes before its system copy, so a read a little
//!   before the address (the ray-tracing input's vertex header) finds what
//!   the console found there. Free space per buffer: a first-fit list of
//!   units.
//! - **Bytes up.** At the making the system copy's bytes are read (through
//!   the kernel: what is not there reads as zeros) and written into the
//!   piece's memory by the making thread, before the title has its address;
//!   a vertex copy's go again at each fill ([`filled`]). Nothing queues: the
//!   card reads a mapped buffer as it is at a submission.
//! - **A piece lives as long as its buffer object**, until the title makes
//!   the object again (its old piece released) or the allocator takes back
//!   memory its system copy lies in ([`released`]: every piece that meets
//!   it, whatever the memory was handed out for). A released piece's units
//!   are free again once the host submissions started before the release
//!   have finished: a list recorded before reads what the units hold by then,
//!   as the console's card reads memory the title has freed. (Larp also ends
//!   a piece at the title's `gbuf_release`, a detour of its write-combined
//!   heap's group: [`ended`] is that integration point, not yet hooked.)
//! - **Several objects over the same bytes** each have a piece of their own,
//!   with the bytes as they are at its making; the compute graph's
//!   constants, the one place the title writes through one object and reads
//!   through another, name their source's piece ([`alias_source`]).
//!
//! **A bind.** `crate::shadow` answers an address of the range with its
//! buffer's host copy object before anything else ([`answer`]): every path
//! that reaches the card through a title address serves pieces with no
//! change, and nothing of it is refreshed, asked about, compared or copied
//! back (the copy is the card's memory only). Shader writes declared into a
//! piece mark it ([`gpu_written`]): the card's bytes are its own from then
//! on, and the processor's reads of it are counted.
//!
//! **Where the layer itself reads memory at an address it was given**, a
//! piece's address is not memory: a read goes to the piece's system copy
//! (`crate::host` `read`, [`readable`]), a map of a resource object at a
//! piece gives the system copy (`crate::resource` `map`), and a write is
//! refused and counted ([`refused`]); none is expected.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

/// A large buffer's bytes, and a slot of the address range.
pub(crate) const LARGE: u64 = 256 << 20;
/// The bytes at the end of every buffer no piece takes.
const TAIL: u64 = 1 << 20;
/// A piece's alignment and unit.
const UNIT: u64 = 256;
/// The bytes before a piece's address that hold the bytes before its
/// system copy.
const PAD: u64 = 256;
/// The units of a large buffer pieces may take.
const UNITS: u32 = ((LARGE - TAIL) / UNIT) as u32;
/// The arena's bytes one entry of the index by system copy stands for.
const REACH: usize = 1 << 16;

/// The reserved range: start and length, whole slots (0 before [`open`]).
static RANGE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// The address range `[base, base + len)` was reserved for pieces (by the
/// front end, beside the arena, before the title runs).
pub fn open(base: usize, len: usize) {
    let slots = len as u64 / LARGE;
    #[cfg(windows)]
    {
        *card::SHADOWS.write().unwrap_or_else(|e| e.into_inner()) = vec![None; slots as usize];
    }
    RANGE[0].store(base as u64, Relaxed);
    RANGE[1].store(slots * LARGE, Relaxed);
    tracing::info!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", slots * LARGE),
        slots,
        "pieces (VICTORY_PAGER): streamed buffers are named on the card by addresses in this range"
    );
}

/// The address range could not be reserved: no buffer gets a piece (said).
pub fn not_reserved(len: usize) {
    tracing::warn!(
        len = format_args!("{len:#x}"),
        "pieces (VICTORY_PAGER): their address range could not be reserved; streamed buffers are served from title \
         memory"
    );
}

/// Whether the range is open (the group placed, the pager's init run).
fn opened() -> bool {
    RANGE[1].load(Relaxed) != 0
}

/// Whether `at` lies in the range of pieces' addresses (none before
/// [`open`]: one load).
#[inline]
pub fn holds(at: u64) -> bool {
    let (base, size) = (RANGE[0].load(Relaxed), RANGE[1].load(Relaxed));
    at.wrapping_sub(base) < size
}

fn slot_address(base: u64, slot: u32) -> u64 {
    base + u64::from(slot) * LARGE
}

/// The classes of buffer objects a piece is counted by: the vtables of a
/// buffer placed in a streamed resource and of a vertex buffer (a vertex
/// copy's, in the arena). Set by the front end before the title runs.
static CLASSES: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

pub fn classes(placed: usize, vertex: usize) {
    CLASSES[0].store(placed, Relaxed);
    CLASSES[1].store(vertex, Relaxed);
}

/// A piece's kind, by its buffer object's class; for the line only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Placed = 0,
    VertexCopy = 1,
    Other = 2,
}

fn kind_of(vtable: usize) -> Kind {
    if vtable != 0 && vtable == CLASSES[0].load(Relaxed) {
        Kind::Placed
    } else if vtable != 0 && vtable == CLASSES[1].load(Relaxed) {
        Kind::VertexCopy
    } else {
        Kind::Other
    }
}

#[derive(Clone, Copy, Debug)]
struct Piece {
    /// Its buffer's slot, its first unit and its units (the pad's too).
    slot: u32,
    first: u32,
    units: u32,
    /// The system copy: the buffer object's memory, and the bytes it uses
    /// (count x stride).
    system: usize,
    used: usize,
    object: usize,
    /// A program was declared to write it.
    written: bool,
}

impl Piece {
    fn meets(&self, a: usize, b: usize) -> bool {
        self.system < b && a < self.system + self.used.max(1)
    }
}

/// The address of the run of units `first..` of the buffer in `slot` that
/// a piece starts at, past its pad.
fn piece_address(base: u64, slot: u32, first: u32) -> u64 {
    slot_address(base, slot) + u64::from(first) * UNIT + PAD
}

/// The units a piece of `used` bytes takes, its pad with them.
fn units_for(used: usize) -> u32 {
    (PAD + used.max(1) as u64).div_ceil(UNIT) as u32
}

/// `n` units from the first free run that has them.
fn take_units(free: &mut BTreeMap<u32, u32>, n: u32) -> Option<u32> {
    let (&first, &len) = free.iter().find(|&(_, &len)| len >= n)?;
    free.remove(&first);
    if len > n {
        free.insert(first + n, len - n);
    }
    Some(first)
}

/// Units `[first, first + n)` free again, joined with their neighbours.
fn give(free: &mut BTreeMap<u32, u32>, mut first: u32, mut n: u32) {
    if let Some((&a, &len)) = free.range(..first).next_back()
        && a + len == first
    {
        free.remove(&a);
        first = a;
        n += len;
    }
    if let Some(&len) = free.get(&(first + n)) {
        free.remove(&(first + n));
        n += len;
    }
    free.insert(first, n);
}

/// The pieces' books, apart from the card's buffers: what is free in each
/// buffer, the live pieces and their indexes, the space that rests.
#[derive(Default)]
struct Book {
    /// The range's start.
    base: u64,
    /// Each buffer's free units, by slot.
    free: BTreeMap<u32, BTreeMap<u32, u32>>,
    /// Live pieces by address.
    pieces: BTreeMap<u64, Piece>,
    /// By each [`REACH`] bytes of the arena its system copy meets.
    by_system: HashMap<usize, Vec<u64>>,
    /// A buffer object's piece.
    by_object: HashMap<usize, u64>,
    /// Released pieces' units, by the number of the newest submission
    /// begun at the release: (that number, slot, first unit, units).
    resting: VecDeque<(u64, u32, u32, u32)>,
}

impl Book {
    fn new(base: u64) -> Book {
        Book { base, ..Book::default() }
    }

    /// The piece whose units hold `address` (its pad included).
    fn at(&self, address: u64) -> Option<(u64, &Piece)> {
        let (&key, p) = self.pieces.range(..=address.saturating_add(PAD)).next_back()?;
        let start = key - PAD;
        (address >= start && address < start + u64::from(p.units) * UNIT).then_some((key, p))
    }

    /// Where the processor has the bytes of `address`, a piece's address:
    /// its system copy, the pad's too (the bytes before the memory).
    fn system_of(&self, address: u64) -> Option<(usize, bool)> {
        let (key, p) = self.at(address)?;
        Some(((p.system as u64).wrapping_add(address.wrapping_sub(key)) as usize, p.written))
    }

    /// Live pieces whose system copy meets `[a, b)`, by address.
    fn meeting(&self, a: usize, b: usize) -> Vec<u64> {
        let mut found = Vec::new();
        for part in a / REACH..=(b.max(a + 1) - 1) / REACH {
            let Some(there) = self.by_system.get(&part) else { continue };
            found.extend(there.iter().copied().filter(|address| self.pieces.get(address).is_some_and(|p| p.meets(a, b))));
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The first slot with no buffer, if the range has one.
    fn next_slot(&self, slots: u32) -> Option<u32> {
        (0..slots).find(|s| !self.free.contains_key(s))
    }

    /// A buffer is made in `slot`: all its units free.
    fn add_buffer(&mut self, slot: u32) {
        self.free.insert(slot, BTreeMap::from([(0, UNITS)]));
    }

    /// Room for `units` units in a buffer there is: its slot and first unit.
    fn room(&mut self, units: u32) -> Option<(u32, u32)> {
        self.free.iter_mut().find_map(|(&slot, free)| Some((slot, take_units(free, units)?)))
    }

    /// A piece in the room found, of `used` bytes at `system`, for
    /// `object`: its address.
    fn insert(&mut self, (slot, first): (u32, u32), system: usize, used: usize, object: usize) -> u64 {
        let p = Piece { slot, first, units: units_for(used), system, used, object, written: false };
        let address = piece_address(self.base, slot, first);
        for part in system / REACH..=(system + used.max(1) - 1) / REACH {
            self.by_system.entry(part).or_default().push(address);
        }
        self.by_object.insert(object, address);
        self.pieces.insert(address, p);
        address
    }

    /// The piece at `address` is released: its units rest until the
    /// submissions begun by `started` have finished.
    fn release(&mut self, address: u64, started: u64) -> Option<Piece> {
        let p = self.pieces.remove(&address)?;
        for part in p.system / REACH..=(p.system + p.used.max(1) - 1) / REACH {
            if let Some(there) = self.by_system.get_mut(&part) {
                there.retain(|&a| a != address);
                if there.is_empty() {
                    self.by_system.remove(&part);
                }
            }
        }
        if self.by_object.get(&p.object) == Some(&address) {
            self.by_object.remove(&p.object);
        }
        self.resting.push_back((started, p.slot, p.first, p.units));
        Some(p)
    }

    /// What rested for submissions that have now finished (up to
    /// `finished`) is free again; how many.
    fn settle(&mut self, finished: u64) -> u64 {
        let mut n = 0;
        while self.resting.front().is_some_and(|r| r.0 <= finished) {
            let Some((_, slot, first, units)) = self.resting.pop_front() else { break };
            if let Some(free) = self.free.get_mut(&slot) {
                give(free, first, units);
            }
            n += 1;
        }
        n
    }

    /// Live pieces and the bytes they use.
    fn live(&self) -> (usize, u64) {
        (self.pieces.len(), self.pieces.values().map(|p| p.used as u64).sum())
    }
}

// Counts since the last line.
const MADE: usize = 0; // by kind, 3
const MADE_BYTES: usize = 3;
const FILLS: usize = 4;
const FILL_BYTES: usize = 5;
const FILLS_NO_PIECE: usize = 6;
const RELEASED: usize = 7;
const REMADE: usize = 8;
const ENDED: usize = 9;
const SETTLED: usize = 10;
const OVER_LIVE: usize = 11;
const ANSWERS: usize = 12;
const FALLBACK_LARGE: usize = 13;
const FALLBACK_ROOM: usize = 14;
const FALLBACK_BUFFER: usize = 15;
const READS: usize = 16;
const READS_WRITTEN: usize = 17;
const READS_NO_PIECE: usize = 18;
const WRITES_DECLARED: usize = 19;
const REFUSED_WRITES: usize = 20;
const ALIAS_NO_PIECE: usize = 21;
const UNREADABLE: usize = 22;
const BUFFERS_MADE: usize = 23;
const COUNTS: usize = 24;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

fn add(i: usize, n: u64) {
    FRAME[i].fetch_add(n, Relaxed);
}

/// The pieces' part of the line every 300 presents (after the allocator's,
/// `crate::pager`), from the counts `c` and what is held now.
fn line(c: &[u64; COUNTS], live: (usize, u64), buffers: (usize, usize)) -> String {
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    format!(
        "pieces (VICTORY_PAGER), last 300 presents: made {} placed, {} vertex copies, {} other ({:.1} MB uploaded); \
         vertex copies filled {} ({:.1} MB uploaded, {} fills with no piece); released by the allocator {}, made \
         again {}, at their end {}; space free again {}; made over a live piece's bytes {}; binds served by pieces \
         {}; fallbacks to title memory {} (too large {}, no room {}, no buffer {}); reads at a piece's address from \
         its system copy {} ({} of pieces shaders were declared to write, {} with no piece), shader writes \
         declared {}; writes refused {} (expected 0); compute constants with no source piece {}; unreadable bytes \
         {}; now {} pieces using {:.1} MB in {} large buffers ({} in card memory), {} made",
        c[MADE],
        c[MADE + 1],
        c[MADE + 2],
        mb(c[MADE_BYTES]),
        c[FILLS],
        mb(c[FILL_BYTES]),
        c[FILLS_NO_PIECE],
        c[RELEASED],
        c[REMADE],
        c[ENDED],
        c[SETTLED],
        c[OVER_LIVE],
        c[ANSWERS],
        c[FALLBACK_LARGE] + c[FALLBACK_ROOM] + c[FALLBACK_BUFFER],
        c[FALLBACK_LARGE],
        c[FALLBACK_ROOM],
        c[FALLBACK_BUFFER],
        c[READS],
        c[READS_WRITTEN],
        c[READS_NO_PIECE],
        c[WRITES_DECLARED],
        c[REFUSED_WRITES],
        c[ALIAS_NO_PIECE],
        c[UNREADABLE],
        live.0,
        mb(live.1),
        buffers.0,
        buffers.1,
        c[BUFFERS_MADE],
    )
}

#[cfg(windows)]
pub use card::{alias_source, ended, filled, make, system, unmade};
#[cfg(windows)]
pub(crate) use card::{answer, gpu_written, presented_line, readable, refused, released};

/// The card's side: the large buffers, their host copy objects, and what
/// the title and the layer ask of the pieces.
#[cfg(windows)]
mod card {
    use super::*;
    use std::sync::{Arc, Mutex, RwLock};

    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

    use crate::shadow::Shadow;

    /// A large buffer: where the processor writes it, and whether it is in
    /// card memory.
    struct Buffer {
        _resource: ID3D12Resource,
        data: usize,
        in_card: bool,
    }

    struct State {
        book: Book,
        buffers: BTreeMap<u32, Buffer>,
    }

    // SAFETY: D3D12 objects are free-threaded; the mapping is written by the
    // thread that made a piece, in that piece's units only.
    unsafe impl Send for State {}

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    fn state() -> std::sync::MutexGuard<'static, Option<State>> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The host copy object of each slot, read at every bind without the
    /// state's lock.
    pub(super) static SHADOWS: RwLock<Vec<Option<Arc<Shadow>>>> = RwLock::new(Vec::new());

    fn open_state(g: &mut Option<State>) -> &mut State {
        g.get_or_insert_with(|| State { book: Book::new(RANGE[0].load(Relaxed)), buffers: BTreeMap::new() })
    }

    /// A large buffer in `slot`: in card memory the processor maps if the
    /// card has it, else in the PC's memory; whole, never reserved.
    fn new_buffer(st: &mut State, slot: u32) -> bool {
        let Some(host) = crate::host::host() else { return false };
        let (resource, data, in_card) = match host.mapped_card_buffer(LARGE, true) {
            Some((resource, data)) => (resource, data, true),
            None => match host.shared_buffer_own(LARGE) {
                Some((resource, data)) => (resource, data, false),
                None => {
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!(
                            "pieces (VICTORY_PAGER): no buffer for more pieces; buffers made from now on are served \
                             from title memory (said once, counted)"
                        )
                    });
                    return false;
                }
            },
        };
        let start = slot_address(RANGE[0].load(Relaxed), slot);
        crate::host::name(&resource, || format!("pieces {start:#x}+{LARGE:#x}"));
        let shadow = Arc::new(Shadow::pieces_buffer(resource.clone(), data, start, LARGE));
        if let Some(e) = SHADOWS.write().unwrap_or_else(|e| e.into_inner()).get_mut(slot as usize) {
            *e = Some(shadow);
        }
        st.buffers.insert(slot, Buffer { _resource: resource, data: data as usize, in_card });
        st.book.add_buffer(slot);
        add(BUFFERS_MADE, 1);
        tracing::info!(
            slot,
            start = format_args!("{start:#x}"),
            in_card,
            "pieces (VICTORY_PAGER): a large buffer made ({} MiB, {})",
            LARGE >> 20,
            if in_card { "card memory the processor maps" } else { "the PC's memory" }
        );
        true
    }

    /// Writes the processor's bytes `[from, from + len)` (title memory, read
    /// through the kernel: what is not there reads as zeros) at `to`, the
    /// mapped memory of a piece.
    pub(super) fn upload(to: usize, from: usize, len: usize) {
        const STEP: usize = 1 << 20;
        thread_local! {
            static BOUNCE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        BOUNCE.with(|b| {
            let mut b = b.borrow_mut();
            let mut done = 0;
            while done < len {
                let n = (len - done).min(STEP);
                b.resize(n, 0);
                let there = crate::host::read_there((from + done) as *const u8, &mut b[..n]);
                if there < n {
                    add(UNREADABLE, (n - there) as u64);
                }
                // SAFETY: the piece's units, in a mapped buffer of ours that
                // lives as long as the process; no other piece holds them.
                unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (to + done) as *mut u8, n) };
                done += n;
            }
        });
    }

    /// The title creates buffer object `object` (its vtable `vtable`) over `len` bytes of memory at `system`. Memory in the arena
    /// gets a piece: its address, which the object's +0x38 holds from now
    /// on, its bytes on the card before this returns. None for memory
    /// outside the arena, and (counted) where no piece can be made: the
    /// buffer is then served from title memory as any other.
    pub fn make(object: usize, vtable: usize, system: usize, len: usize) -> Option<u64> {
        if !opened() {
            return None;
        }
        let (finished, started) = (crate::host::submissions().1, crate::host::submissions().0);
        if !crate::pager::in_arena(system, len.max(1)) {
            // The object was made before over memory in the arena and not
            // ended since: that piece is not its any more.
            let mut g = state();
            if let Some(st) = g.as_mut()
                && let Some(old) = st.book.by_object.get(&object).copied()
            {
                st.book.release(old, started);
                add(REMADE, 1);
            }
            return None;
        }
        let units = units_for(len);
        if units > UNITS {
            add(FALLBACK_LARGE, 1);
            return None;
        }
        let (address, to) = {
            let mut g = state();
            let st = open_state(&mut g);
            add(SETTLED, st.book.settle(finished));
            if let Some(old) = st.book.by_object.get(&object).copied() {
                st.book.release(old, started);
                add(REMADE, 1);
            }
            if !st.book.meeting(system, system + len.max(1)).is_empty() {
                add(OVER_LIVE, 1);
            }
            let room = match st.book.room(units) {
                Some(room) => room,
                None => {
                    let slots = (RANGE[1].load(Relaxed) / LARGE) as u32;
                    let Some(slot) = st.book.next_slot(slots) else {
                        add(FALLBACK_ROOM, 1);
                        return None;
                    };
                    if !new_buffer(st, slot) {
                        add(FALLBACK_BUFFER, 1);
                        return None;
                    }
                    st.book.room(units)?
                }
            };
            let address = st.book.insert(room, system, len, object);
            let data = st.buffers.get(&room.0)?.data;
            (address, data + (room.1 as u64 * UNIT) as usize)
        };
        upload(to, system - PAD as usize, PAD as usize + len);
        add(MADE + kind_of(vtable) as usize, 1);
        add(MADE_BYTES, len as u64);
        Some(address)
    }

    /// The piece made at `address` was not used after all (the title's
    /// creation failed after it): released at once.
    pub fn unmade(address: u64) {
        let started = crate::host::submissions().0;
        if let Some(st) = state().as_mut() {
            st.book.release(address, started);
        }
    }

    /// The title ends buffer object `object` (`gbuf_release`, before it
    /// runs): its piece is released. Not hooked yet: larp places that detour
    /// with its write-combined heap's group (the port of which is to call
    /// this); without it a piece ends when its object is made again or its
    /// memory is taken back.
    pub fn ended(object: usize) {
        let started = crate::host::submissions().0;
        let mut g = state();
        let Some(st) = g.as_mut() else { return };
        if let Some(address) = st.book.by_object.get(&object).copied() {
            st.book.release(address, started);
            add(ENDED, 1);
        }
    }

    /// The title finished writing a vertex copy whose buffer uses `len`
    /// bytes at `system` (the fills' detours): those bytes of its pieces go
    /// up again.
    pub fn filled(system: usize, len: usize) {
        if !opened() || len == 0 {
            return;
        }
        let found: Vec<(usize, usize, usize)> = {
            let g = state();
            let Some(st) = g.as_ref() else { return };
            let (a, b) = (system, system + len);
            st.book
                .meeting(a, b)
                .into_iter()
                .filter_map(|address| {
                    let p = st.book.pieces.get(&address)?;
                    let data = st.buffers.get(&p.slot)?.data + (u64::from(p.first) * UNIT + PAD) as usize;
                    let from = a.max(p.system);
                    let to = b.min(p.system + p.used);
                    (to > from).then(|| (data + (from - p.system), from, to - from))
                })
                .collect()
        };
        if found.is_empty() {
            add(FILLS_NO_PIECE, 1);
        }
        for (to, from, n) in found {
            upload(to, from, n);
            add(FILLS, 1);
            add(FILL_BYTES, n as u64);
        }
    }

    /// The allocator takes the memory `[system, system + len)` back
    /// (`crate::pager`): the pieces whose system copies meet it are released.
    pub(crate) fn released(system: usize, len: usize) {
        if !opened() {
            return;
        }
        let started = crate::host::submissions().0;
        let mut g = state();
        let Some(st) = g.as_mut() else { return };
        for address in st.book.meeting(system, system + len.max(1)) {
            st.book.release(address, started);
            add(RELEASED, 1);
        }
    }

    /// The host copy object of the buffer that holds `address`, a piece's
    /// address (`crate::shadow`, before anything else); None outside the
    /// range or in a slot with no buffer.
    pub(crate) fn answer(address: u64) -> Option<Arc<Shadow>> {
        if !holds(address) {
            return None;
        }
        let slot = ((address - RANGE[0].load(Relaxed)) / LARGE) as usize;
        let shadow = SHADOWS.read().unwrap_or_else(|e| e.into_inner()).get(slot)?.clone()?;
        add(ANSWERS, 1);
        Some(shadow)
    }

    /// The system copy of a piece's `address`: where the processor has the
    /// bytes the piece was made from (counted, and apart where a program was
    /// declared to write the piece: the card's bytes are not those). Any
    /// other address as it is.
    pub(crate) fn readable(address: u64) -> u64 {
        if !holds(address) {
            return address;
        }
        let found = state().as_ref().and_then(|st| st.book.system_of(address));
        match found {
            Some((system, written)) => {
                add(READS, 1);
                if written {
                    add(READS_WRITTEN, 1);
                }
                system as u64
            }
            None => {
                add(READS_NO_PIECE, 1);
                address
            }
        }
    }

    /// The system copy of a piece's `address`, for the system copy's whole
    /// address: None for an address with no live piece.
    pub fn system(address: u64) -> Option<u64> {
        if !holds(address) {
            return None;
        }
        state().as_ref().and_then(|st| st.book.system_of(address)).map(|(s, _)| s as u64)
    }

    /// Shaders were declared to write `[address, address + len)`, a piece's
    /// address: the piece is the card's from now on.
    pub(crate) fn gpu_written(address: u64, len: u64) {
        let _ = len;
        add(WRITES_DECLARED, 1);
        let mut g = state();
        let Some(st) = g.as_mut() else { return };
        let Some(key) = st.book.at(address).map(|(k, _)| k) else { return };
        if let Some(p) = st.book.pieces.get_mut(&key) {
            p.written = true;
        }
    }

    /// A write the layer would make itself at a piece's address is refused:
    /// counted, the first said.
    pub(crate) fn refused(at: u64, len: u64) {
        add(REFUSED_WRITES, 1);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                len,
                "pieces (VICTORY_PAGER): a write of the layer's own at a piece's address is refused (said once, counted)"
            )
        });
    }

    /// The compute graph's source object `object` asks for `size` bytes over
    /// its buffer: its piece's address, the memory the title's new buffer is
    /// made at. None (counted) for a source with no piece.
    pub fn alias_source(object: usize, size: u64) -> Option<u64> {
        let _ = size;
        if !opened() {
            return None;
        }
        let g = state();
        let found = g.as_ref().and_then(|st| st.book.by_object.get(&object).copied());
        if found.is_none() {
            add(ALIAS_NO_PIECE, 1);
        }
        found
    }

    /// The pieces' line (after the allocator's, every 300 presents).
    pub(crate) fn presented_line() {
        if !opened() {
            return;
        }
        let c: [u64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed));
        let (live, buffers) = state().as_ref().map_or(((0, 0), (0, 0)), |st| {
            (st.book.live(), (st.buffers.len(), st.buffers.values().filter(|b| b.in_card).count()))
        });
        tracing::info!("{}", line(&c, live, buffers));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x20_0000_0000;

    /// A piece of `used` bytes at `system` for `object`, in the first room
    /// there is for `units` units.
    fn put(b: &mut Book, units: u32, system: usize, used: usize, object: usize) -> u64 {
        let room = b.room(units).unwrap();
        b.insert(room, system, used, object)
    }

    fn book_with(buffers: u32) -> Book {
        let mut b = Book::new(BASE);
        for slot in 0..buffers {
            b.add_buffer(slot);
        }
        b
    }

    #[test]
    fn units_are_taken_first_fit_and_joined_again() {
        let mut free = BTreeMap::from([(0, 100)]);
        assert_eq!(take_units(&mut free, 10), Some(0));
        assert_eq!(take_units(&mut free, 20), Some(10));
        assert_eq!(take_units(&mut free, 71), None);
        give(&mut free, 0, 10);
        assert_eq!(take_units(&mut free, 5), Some(0), "the first run that fits");
        give(&mut free, 0, 5);
        give(&mut free, 10, 20);
        assert_eq!(free, BTreeMap::from([(0, 100)]), "joined with both neighbours");
    }

    #[test]
    fn a_piece_starts_past_its_pad_on_256_bytes() {
        assert_eq!(units_for(0), 2, "the pad and one unit for an empty buffer");
        assert_eq!(units_for(256), 2);
        assert_eq!(units_for(257), 3);
        let mut b = book_with(1);
        let a = put(&mut b, units_for(1000), 0x1_0000_1010, 1000, 0xAA);
        assert_eq!(a, BASE + PAD);
        assert_eq!(a % 256, 0, "a constant view's alignment");
        let c = put(&mut b, units_for(10), 0x1_0000_9000, 10, 0xBB);
        assert_eq!(c, BASE + u64::from(units_for(1000)) * UNIT + PAD, "right after the first");
    }

    /// The processor's bytes of a piece's address are its system copy's at
    /// the same offset; the pad stands for the bytes before the memory; an
    /// address past the piece's units is another's or none.
    #[test]
    fn a_pieces_address_reads_its_system_copy_and_the_pad_what_lies_before() {
        let mut b = book_with(1);
        let system = 0x1_0000_1010;
        let a = put(&mut b, units_for(1000), system, 1000, 0xAA);
        assert_eq!(b.system_of(a), Some((system, false)));
        assert_eq!(b.system_of(a + 999), Some((system + 999, false)));
        assert_eq!(b.system_of(a - 32), Some((system - 32, false)), "the vertex header before the buffer");
        assert_eq!(b.system_of(a - PAD), Some((system - PAD as usize, false)));
        let end = a - PAD + u64::from(units_for(1000)) * UNIT;
        assert_eq!(b.system_of(end), None, "past its units: no piece yet");
        assert_eq!(b.system_of(BASE + LARGE - 1), None);
    }

    #[test]
    fn pieces_are_found_by_the_system_memory_they_copy() {
        let mut b = book_with(1);
        let a = put(&mut b, units_for(0x2_0000), 0x1_0001_8000, 0x2_0000, 1);
        let c = put(&mut b, units_for(0x100), 0x1_0004_0000, 0x100, 2);
        assert_eq!(b.meeting(0x1_0002_0000, 0x1_0002_0001), vec![a], "a piece over three index entries");
        assert_eq!(b.meeting(0x1_0001_0000, 0x1_0005_0000), vec![a, c]);
        assert!(b.meeting(0x1_0004_0100, 0x1_0004_0200).is_empty(), "just past the second");
        assert!(b.meeting(0x1_0001_0000, 0x1_0001_8000).is_empty(), "just before the first");
    }

    /// A released piece's units rest until the submissions begun at the
    /// release have finished; then they are free, joined with the rest.
    #[test]
    fn a_released_piece_rests_until_its_submissions_have_finished() {
        let mut b = book_with(1);
        let room = b.room(units_for(1000)).unwrap();
        assert_eq!(room, (0, 0));
        let a = b.insert(room, 0x1_0000_0000, 1000, 7);
        assert!(b.release(a, 10).is_some());
        assert_eq!(b.system_of(a), None, "no longer a piece");
        assert!(b.by_object.is_empty() && b.by_system.is_empty());
        assert_eq!(b.settle(9), 0);
        assert_eq!(b.free[&0].get(&0), None, "its units are not free under submission 10");
        assert_eq!(b.settle(10), 1);
        assert_eq!(b.free[&0], BTreeMap::from([(0, UNITS)]), "all free again, joined");
        assert!(b.release(a, 11).is_none(), "nothing released twice");
    }

    /// The same object made again has one piece: the book keeps the newest
    /// by object, and a piece of another object over the same bytes is a
    /// piece of its own.
    #[test]
    fn an_object_has_its_newest_piece_and_two_objects_two_pieces() {
        let mut b = book_with(1);
        let first = put(&mut b, units_for(64), 0x1_0000_0000, 64, 1);
        let other = put(&mut b, units_for(64), 0x1_0000_0000, 64, 2);
        assert_ne!(first, other);
        assert_eq!(b.meeting(0x1_0000_0000, 0x1_0000_0001), vec![first, other]);
        assert_eq!(b.by_object[&1], first);
        b.release(first, 0);
        let again = put(&mut b, units_for(64), 0x1_0000_0000, 64, 1);
        assert_eq!(b.by_object[&1], again);
        assert_eq!(b.live().0, 2);
    }

    /// No room in the buffers there are: a new buffer is wanted, in the
    /// first slot without one; with every slot taken, none.
    #[test]
    fn a_full_buffer_asks_for_the_next_slot() {
        let mut b = book_with(1);
        assert!(b.room(UNITS).is_some());
        assert_eq!(b.room(2), None);
        assert_eq!(b.next_slot(2), Some(1));
        b.add_buffer(1);
        assert_eq!(b.room(2), Some((1, 0)));
        assert_eq!(b.next_slot(2), None);
        assert_eq!(piece_address(BASE, 1, 0), BASE + LARGE + PAD);
    }

    #[test]
    fn a_piece_never_reaches_a_buffers_tail() {
        let mut b = book_with(1);
        let biggest = (UNITS as usize) * UNIT as usize - PAD as usize;
        assert_eq!(units_for(biggest), UNITS);
        let a = put(&mut b, UNITS, 0x1_0000_0000, biggest, 1);
        assert!(a + biggest as u64 <= BASE + LARGE - TAIL);
        assert!(units_for(biggest + 1) > UNITS, "one byte more is too large");
    }

    #[test]
    fn the_line_counts_what_was_made_and_served() {
        let mut c = [0u64; COUNTS];
        c[MADE] = 5;
        c[MADE_BYTES] = 3 << 20;
        c[ANSWERS] = 900;
        c[FALLBACK_ROOM] = 2;
        c[REFUSED_WRITES] = 1;
        let text = line(&c, (12, 4 << 20), (1, 1));
        assert!(text.contains("made 5 placed, 0 vertex copies, 0 other (3.0 MB uploaded)"), "{text}");
        assert!(text.contains("binds served by pieces 900"), "{text}");
        assert!(text.contains("fallbacks to title memory 2 (too large 0, no room 2"), "{text}");
        assert!(text.contains("writes refused 1 (expected 0)"), "{text}");
        assert!(text.contains("now 12 pieces using 4.0 MB in 1 large buffers (1 in card memory)"), "{text}");
    }

    /// A piece's bytes are read through the kernel: what is committed comes
    /// as it is, what is not as zeros (counted), never a fault.
    #[cfg(windows)]
    #[test]
    fn a_pieces_bytes_are_what_is_there_and_zeros_for_the_rest() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const PAGE: usize = 0x1_0000;
        // SAFETY: a fresh reservation of two 64 KiB pages, the first committed.
        let at = unsafe { VirtualAlloc(std::ptr::null(), 2 * PAGE, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(at, 0);
        // SAFETY: inside the reservation.
        assert!(!unsafe { VirtualAlloc(at as *const _, PAGE, MEM_COMMIT, PAGE_READWRITE) }.is_null());
        // SAFETY: the committed page.
        unsafe { std::ptr::write_bytes(at as *mut u8, 0xAB, PAGE) };
        let mut to = vec![0x55u8; 2 * PAGE];
        let before = FRAME[UNREADABLE].load(Relaxed);
        card::upload(to.as_mut_ptr() as usize, at + PAGE - 256, 512);
        assert!(to[..256].iter().all(|&b| b == 0xAB), "what is committed");
        assert!(to[256..512].iter().all(|&b| b == 0), "zeros where nothing is");
        assert!(to[512..].iter().all(|&b| b == 0x55), "nothing past the piece");
        assert!(FRAME[UNREADABLE].load(Relaxed) >= before + 256);
        // SAFETY: ours.
        unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn the_range_holds_only_its_own_addresses() {
        // Before `open`: nothing.
        assert!(!holds(0) || RANGE[1].load(Relaxed) != 0);
        assert!(!holds(u64::MAX) || RANGE[1].load(Relaxed) != 0);
    }
}
