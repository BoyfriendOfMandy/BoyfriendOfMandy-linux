//! The layer's allocator of streamed memory, in place of the title's pager's
//! hand-outs (`VICTORY_PAGER=1`, or `VICTORY_LARP=1` for every part of the
//! redesign; off without them). Adapted from the larp project's `pager.rs`
//! (GPL-3.0, as this program is).
//!
//! **What it replaces.** The title's pager hands streamed resources address
//! ranges in two windows (A for the processor, B for the card) and maps
//! physical pages of its pool under them, through views in window A and the
//! page-mapping copies in window B. Every such view is a section the host
//! cannot write-watch, so the layer guards them: the costliest tracked area
//! of a street frame (`notes/TRACKING-COSTS.md` section 3). Here the
//! resource maps' chunks come from one arena of ordinary title memory,
//! write-watched as any plain reservation of the title's (victory-hle
//! `XMemVirtualAlloc`), and nothing is mapped or unmapped in it: the front
//! end (victory-hle `pager_front`) replaces the pager's two entry points for
//! memory, `xmem_pager_alloc_resource_map` and
//! `xmem_pager_free_resource_map`, and they call this module.
//!
//! **What stays the title's.** In the group's own mode (`VICTORY_PAGER`
//! without `VICTORY_TEXTURES`), unlike larp, the title's own windows, pool
//! and copy queue are kept (its `xmem_pager_init` runs as it was): its mip
//! streaming maps pool pages into its windows through its own queue (pager
//! ops issued by `tex_mip_commit_levels_q` and the drops). So mip levels
//! stay in the title's windows as before, and only the resource maps'
//! chunks (meshes, buffers, loaded textures, the tiny slab's blocks) move
//! to the arena, an address range of its own that no conversion between
//! window A and window B touches.
//!
//! **The full mode** (build plan part A3, `VICTORY_TEXTURES`, as larp): the
//! title's mip streaming is replaced (`crate::mips`, victory-hle
//! `mips_front`) and its levels are the layer's handles, so the pager has no
//! pages to map: its init is replaced, the arena is published as both
//! windows ([`open_full`]: a move from window A to window B is the identity
//! on it), and the title's pool, its view and its copy queue are not made.
//!
//! **The arena.** A reservation of the windows' size in the title's address
//! range (XMem flags 0x21: from 4 GiB to 2^40), made by the front end at the
//! pager's init ([`open`]). Its pages are committed at a hand-out, as many
//! as the title's pager mapped (a block's chunk rounded to 64 KiB, a small
//! page), and decommitted when the block or the emptied small page goes back
//! (one a storage read still writes: when it leaves its rest). So what the
//! process holds of the arena is what is handed out, and the layer is told
//! of each as of any title memory: committed
//! (`crate::watch::title_memory_allocated`), given back
//! (`crate::watch::title_memory_freed`, the texture copy-back's
//! `crate::texback::remapped`) before the pages go. A read of memory given
//! back reads as zeros (the layer reads title memory through the kernel,
//! `crate::host` `read`), where the console's read whatever the next owner
//! wrote.
//!
//! **Textures.** Larp keeps no texture in its arena: mip levels under
//! handles of its own and loaded textures' bytes on the card at their
//! place (its `mips.rs` and `texevents.rs`, with the title's mip functions
//! replaced). Here, in the full mode, the mip levels are under handles too
//! (`crate::mips`); in either mode a texture placed in the arena (a loaded
//! texture's chunk) is the layer's texture at an address, as in any title
//! memory: made from the bytes there and brought up to date at the title's
//! events (`crate::texevents`) or where the write watch says it changed
//! (`crate::resource` `texture_at`, `crate::descriptor::host`). Its release
//! events are its memory's: at a decommit the layer forgets what it noted of
//! the pages and copies no texture back into them (the host's `decommit`
//! below), and a slot that shows a texture whose memory is gone finds it not
//! mapped at its next use (`crate::texture::mapped_bytes`), as a
//! streamed-out texture in the windows.
//!
//! **The shapes**, as the title's pager hands them out:
//! - a chunk of over 61441 bytes gets a block of its own: 64 KiB pages, a
//!   power of two of them, aligned to the block's size, from a buddy
//!   allocator over the arena's pages ([`Buddy`]); the lowest free address
//!   that fits;
//! - a smaller chunk gets 4 KiB slots in a small page (one 64 KiB page of 16
//!   slots); a chunk of the processor (a resource map's virtual chunk) and
//!   one of the card (a physical chunk) never share a page; the first run of
//!   free slots that fits, in the lowest page that has one;
//! - a map with a page count (`small_pages`, the trim of its last virtual
//!   chunk) gives back all of that chunk but its first slots.
//!
//! **The budget.** The title's counter `g_mem_stream_pool_used` is kept as
//! its pager keeps it, under the title's own lock (`g_xmem_pager_lock`,
//! through the title's lock functions): a block adds its chunk's size
//! rounded to 64 KiB at the map's success, a new small page 64 KiB, a small
//! page emptied takes it back. A map whose estimate does not fit under
//! `g_mem_stream_pool_budget` is refused and sets `g_mem_stream_starved`; a
//! new small page is refused when the counter stands at the budget. The
//! peak is kept. The mip streaming's counts go into the same counter, by
//! the title's own code, and in the full mode by the layer's feed of the
//! small ranges the title's buckets held ([`feed`]).
//!
//! **Reads in flight.** The title's pager counts a block's users: a storage
//! read into a block holds it from its enqueue to its batch's poll. Here a
//! block or an emptied small page a read the layer serves still writes
//! (victory-hle `stream_dest`, asked through [`install`]'s function) rests
//! until it does not, and is looked at again before the next block is taken.
//!
//! **Checks.** A wrong hand-out corrupts memory silently. Every hand-out is
//! taken from free space only, so two live ones cannot overlap; every release
//! is checked against what is live there (a block of that shape, or slots all
//! handed out), and one that does not match is refused and said loudly
//! ([`breach`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// The pager's page and a small page's slot.
pub const PAGE: usize = 64 << 10;
const SLOT: usize = 4 << 10;
/// The smallest chunk that gets a block of its own (the title's
/// `xmem_pager_alloc_resource_map`: a chunk of 0 to 61441 bytes gets slots).
const BIG: u64 = 61442;
/// Orders of the buddy allocator: blocks of 1 to 2^MAX_ORDER pages.
const MAX_ORDER: usize = 20;

/// Where the title keeps what the allocator works with: addresses in its
/// mapped image.
#[derive(Clone, Copy, Debug)]
pub struct Title {
    /// `g_xmem_pager_lock` and the title's functions that take and give it
    /// (`fn(&lock)`).
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    /// `g_mem_stream_pool_used`, `g_mem_stream_pool_budget` (eight bytes
    /// each), `g_mem_stream_starved` (a byte), the used count's peak (eight
    /// bytes).
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
}

/// Where the title keeps its lock and counters ([`install`]).
static TITLE: OnceLock<Title> = OnceLock::new();
/// Whether a storage read the layer serves, not finished, writes
/// `[at, at + len)` (victory-hle `stream_dest::in_flight`).
static IN_FLIGHT: OnceLock<fn(usize, usize) -> bool> = OnceLock::new();
/// The arena's start and length (its whole pages), from [`open`].
static ARENA: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

/// Whether `[at, at + len)` lies in the arena (none before [`open`]).
pub fn in_arena(at: usize, len: usize) -> bool {
    let (base, size) = (ARENA[0].load(Relaxed), ARENA[1].load(Relaxed));
    size != 0 && at >= base && at.checked_add(len).is_some_and(|end| end <= base + size)
}

/// Whether the arena is open: the front end placed the group and the
/// pager's init reserved it.
pub fn open_now() -> bool {
    ARENA[1].load(Relaxed) != 0
}

/// The front end replaced the pager's entry points; `title` is where the
/// title keeps its lock and counters, `in_flight` whether a storage read
/// still writes a range. Call before the title runs.
pub fn install(title: Title, in_flight: fn(usize, usize) -> bool) {
    let _ = TITLE.set(title);
    let _ = IN_FLIGHT.set(in_flight);
}

/// The arena `[base, base + len)` was reserved (at the pager's init):
/// hand-outs come from it from now on.
#[cfg(windows)]
pub fn open(base: usize, len: usize) {
    let pages = (len / PAGE) as u32;
    ARENA[0].store(base, Relaxed);
    ARENA[1].store(pages as usize * PAGE, Relaxed);
    *state() = Some(State::new(base, pages, Box::new(Host)));
    tracing::info!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", pages as usize * PAGE),
        "streamed memory (VICTORY_PAGER): the layer's allocator serves the pager's resource maps from this arena; \
         the title's windows and pool stay for its mip streaming"
    );
}

/// The full mode's arena `[base, base + len)` was reserved (at the pager's replaced init, build plan part A3): as
/// [`open`], and it is both of the pager's windows; the title's pool, its view and its copy queue are not made, and the
/// mip levels are the layer's handles (`crate::mips`).
#[cfg(windows)]
pub fn open_full(base: usize, len: usize) {
    FULL.store(true, Relaxed);
    open(base, len);
    tracing::info!(
        "streamed memory (VICTORY_TEXTURES): the pager in its full mode: the arena is both windows, the title's pool \
         is not made, the mip levels are the layer's handles"
    );
}

/// Whether the arena is both of the pager's windows ([`open_full`]).
pub fn full() -> bool {
    FULL.load(Relaxed)
}

static FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The arena of `len` bytes could not be reserved: every map's hand-out is
/// refused from now on, which the title takes as a pool that is full (said).
pub fn not_reserved(len: usize) {
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory (VICTORY_PAGER): the arena could not be reserved; every streamed resource is refused"
    );
}

/// The title's counters, as the allocator reads and writes them under the
/// title's lock (a stand-in in the tests).
pub(crate) trait Counters {
    fn used(&self) -> u64;
    fn set_used(&self, v: u64);
    fn budget(&self) -> u64;
    /// `g_mem_stream_starved` set.
    fn starve(&self);
    /// The peak raised to the used count, if it is above.
    fn peak(&self);
}

/// The system under the arena (a stand-in in the tests).
pub(crate) trait System: Send {
    /// Commits `[at, at + len)` of the reservation; false if the host
    /// refused.
    fn commit(&mut self, at: usize, len: usize) -> bool;
    /// Gives the committed pages `[at, at + len)` back; false if the host
    /// refused.
    fn decommit(&mut self, at: usize, len: usize) -> bool;
    /// Whether a storage read not finished still writes `[at, at + len)`.
    fn written(&self, at: usize, len: usize) -> bool;
    /// The memory `[at, at + len)` was handed out and is given back now
    /// (what lies in it of the layer's ends: the pieces of buffers there).
    fn given_back(&mut self, at: usize, len: usize);
    /// The committed pages `[at, at + len)` are about to be decommitted: what
    /// the layer noted of them goes first (the texture copy-back's
    /// `crate::texback::remapped`, the texture events' `crate::texevents`),
    /// for they are other memory's at their next hand-out.
    fn remapped(&mut self, at: usize, len: usize);
}

/// The title's lock, held while this lives.
struct Locked(&'static Title);

impl Locked {
    fn take() -> Locked {
        let t = TITLE.get().expect("the allocator is installed before the title runs");
        // SAFETY: the title's lock function on its lock, as its pager calls it.
        let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
        lock(t.lock);
        Locked(t)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: as above.
        let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
        unlock(self.0.lock);
    }
}

impl Counters for Locked {
    fn used(&self) -> u64 {
        // SAFETY: the title's counter, eight bytes in its image; written
        // under the lock this holds.
        unsafe { (self.0.used as *const u64).read_volatile() }
    }
    fn set_used(&self, v: u64) {
        // SAFETY: as above.
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }
    fn budget(&self) -> u64 {
        // SAFETY: as above.
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }
    fn starve(&self) {
        // SAFETY: the title's flag, a byte in its image.
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }
    fn peak(&self) {
        let used = self.used();
        // SAFETY: the title's peak, eight bytes in its image.
        unsafe {
            let peak = self.0.peak as *mut u64;
            if peak.read_volatile() < used {
                peak.write_volatile(used);
            }
        }
    }
}

/// The host under the arena: the system's commits and decommits, the
/// layer told of each.
#[cfg(windows)]
struct Host;

#[cfg(windows)]
impl System for Host {
    fn commit(&mut self, at: usize, len: usize) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        let started = std::time::Instant::now();
        // SAFETY: inside the arena's reservation, which is ours.
        let done = unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if done.is_null() {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory (VICTORY_PAGER): the host refused to commit pages of the arena; the hand-out is refused"
            );
            return false;
        }
        crate::watch::title_memory_allocated(at, len);
        // (Build plan part A3: fresh pages, an event of the textures placed there; one load without the part.)
        crate::texevents::written(at, len, crate::texevents::Event::HandedOut);
        true
    }

    fn decommit(&mut self, at: usize, len: usize) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
        // (What the layer noted of the memory went first: `State::decommit`.)
        crate::watch::title_memory_freed(at, len);
        let started = std::time::Instant::now();
        // SAFETY: pages of the arena's reservation that nothing is handed
        // out in and no storage read writes (`State::give`, `State::settle`).
        let done = unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) } != 0;
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if !done {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory (VICTORY_PAGER): the host refused to decommit pages of the arena; they stay committed"
            );
        }
        done
    }

    fn written(&self, at: usize, len: usize) -> bool {
        let Some(f) = IN_FLIGHT.get() else { return false };
        add(IN_FLIGHT_ASKS, 1);
        f(at, len)
    }

    fn given_back(&mut self, at: usize, len: usize) {
        crate::pieces::released(at, len);
    }

    fn remapped(&mut self, at: usize, len: usize) {
        crate::texback::remapped(at, len);
        // (Build plan part A3: the arena gave it back, an event of the textures there; one load without the part.)
        crate::texevents::unmapped(at, len);
    }
}

/// What a block was handed out for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A resource map's virtual chunk: the processor's.
    Cpu,
    /// A physical chunk: the card's.
    Gpu,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    order: u8,
    kind: Kind,
    /// Its first pages that are committed: its chunk's.
    committed: u32,
}

/// A small page: whether it holds the card's chunks, and which of its 16
/// slots are handed out.
#[derive(Clone, Copy, Debug)]
struct Small {
    gpu: bool,
    used: u16,
}

/// The longest run of free slots in a small page's bitmap: its start and
/// length.
fn longest_free(used: u16) -> (u32, u32) {
    let (mut best, mut at, mut run) = ((0, 0), 0, 0);
    for slot in 0..16 {
        if used >> slot & 1 == 0 {
            if run == 0 {
                at = slot;
            }
            run += 1;
            if run > best.1 {
                best = (at, run);
            }
        } else {
            run = 0;
        }
    }
    best
}

/// The first run of `n` free slots (1 to 16) in a small page's bitmap.
fn first_fit(used: u16, n: u32) -> Option<u32> {
    let mask = ((1u32 << n) - 1) as u16;
    (0..=16 - n).find(|&slot| used & (mask << slot) == 0)
}

/// The buddy allocator over the arena's pages: free blocks by order, each
/// at a page aligned to its size.
struct Buddy {
    free: Vec<BTreeSet<u32>>,
}

impl Buddy {
    fn new(pages: u32) -> Buddy {
        let mut free = vec![BTreeSet::new(); MAX_ORDER + 1];
        let mut at = 0u32;
        while at < pages {
            let order = (0..=MAX_ORDER as u32)
                .rev()
                .find(|&k| at.is_multiple_of(1 << k) && at as u64 + (1u64 << k) <= pages as u64)
                .unwrap_or(0);
            free[order as usize].insert(at);
            at += 1 << order;
        }
        Buddy { free }
    }

    /// A block of 2^`order` pages: the lowest free one that fits.
    fn take(&mut self, order: usize) -> Option<u32> {
        let (mut k, at) =
            (order..=MAX_ORDER).filter_map(|k| Some((k, *self.free[k].first()?))).min_by_key(|&(_, at)| at)?;
        self.free[k].remove(&at);
        while k > order {
            k -= 1;
            self.free[k].insert(at + (1 << k));
        }
        Some(at)
    }

    fn give(&mut self, mut at: u32, mut order: usize) {
        while order < MAX_ORDER {
            let buddy = at ^ (1 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
    }

    /// The free pages, by the blocks that hold them.
    #[cfg(test)]
    fn free_pages(&self) -> u64 {
        self.free.iter().enumerate().map(|(k, set)| set.len() as u64 * (1 << k)).sum()
    }
}

/// The order of the block for `bytes`: the power of two of pages that holds
/// them.
fn order_for(bytes: u64) -> usize {
    let pages = bytes.div_ceil(PAGE as u64).max(1);
    pages.next_power_of_two().trailing_zeros() as usize
}

fn round64k(bytes: u64) -> u64 {
    bytes.wrapping_add(0xFFFF) & !0xFFFF
}

/// The slots of a small chunk of `size` bytes; a chunk of no bytes takes
/// one, so that its address is its own.
fn slots_for(size: u64) -> u32 {
    (size.wrapping_add(4095) >> 12).clamp(1, 16) as u32
}

pub(crate) struct State {
    base: usize,
    pages: u32,
    buddy: Buddy,
    /// Live blocks by first page.
    blocks: BTreeMap<u32, Block>,
    /// Small pages by page, and per class (processor 0, card 1) and longest
    /// free run (1 to 16) the pages that have it.
    small: BTreeMap<u32, Small>,
    runs: [[BTreeSet<u32>; 17]; 2],
    /// Blocks given back while a storage read still wrote them (first
    /// page, order and committed pages): free again once it does not
    /// ([`State::settle`]).
    resting: Vec<(u32, usize, u32)>,
    /// What is handed out, by the allocator's own count: blocks of chunks
    /// (their chunks' bytes rounded to 64 KiB), small pages (64 KiB each).
    counted: u64,
    /// Bytes of the arena committed now.
    committed: u64,
    sys: Box<dyn System>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    pub(crate) fn new(base: usize, pages: u32, sys: Box<dyn System>) -> State {
        State {
            base,
            pages,
            buddy: Buddy::new(pages),
            blocks: BTreeMap::new(),
            small: BTreeMap::new(),
            runs: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            resting: Vec::new(),
            counted: 0,
            committed: 0,
            sys,
        }
    }

    fn address(&self, page: u32) -> usize {
        self.base + page as usize * PAGE
    }

    /// The arena page of `address`, if it lies in the arena.
    fn page_of(&self, address: usize) -> Option<u32> {
        let off = address.checked_sub(self.base)?;
        let page = (off / PAGE) as u32;
        (page < self.pages).then_some(page)
    }

    /// Whether a storage read still writes the block of 2^`order` pages at
    /// `page`.
    fn written(&self, page: u32, order: usize) -> bool {
        self.sys.written(self.address(page), PAGE << order)
    }

    /// A block nothing holds any more, its first `committed` pages
    /// committed, goes back to the free ones and its pages to the system,
    /// unless a storage read still writes it: then it rests as it is.
    fn give(&mut self, page: u32, order: usize, committed: u32) {
        if self.written(page, order) {
            self.resting.push((page, order, committed));
            add(RESTED, 1);
        } else {
            self.decommit(page, committed);
            self.buddy.give(page, order);
        }
    }

    /// The resting blocks whose reads are done go back to the free ones.
    fn settle(&mut self) {
        if self.resting.is_empty() {
            return;
        }
        for (page, order, committed) in std::mem::take(&mut self.resting) {
            if self.written(page, order) {
                self.resting.push((page, order, committed));
            } else {
                self.decommit(page, committed);
                self.buddy.give(page, order);
            }
        }
    }

    /// Commits `pages` pages from `page`, which a hand-out takes from the
    /// free ones (none of them committed); false if the host refused.
    fn commit(&mut self, page: u32, pages: u32) -> bool {
        let (at, len) = (self.address(page), pages as usize * PAGE);
        if !self.sys.commit(at, len) {
            add(REFUSED_SYSTEM, 1);
            return false;
        }
        add(COMMITS, 1);
        add(COMMITTED_BYTES, len as u64);
        self.committed += len as u64;
        true
    }

    /// The `pages` committed pages from `page`, of a block that goes back to
    /// the free ones, go back to the system. Refused (said): they stay
    /// committed, and a later hand-out's commit finds them so.
    fn decommit(&mut self, page: u32, pages: u32) {
        let (at, len) = (self.address(page), pages as usize * PAGE);
        // What the layer noted of the memory goes first: the address is
        // other memory's at its next hand-out.
        self.sys.remapped(at, len);
        if self.sys.decommit(at, len) {
            add(DECOMMITS, 1);
            add(DECOMMITTED_BYTES, len as u64);
            self.committed = self.committed.saturating_sub(len as u64);
        }
    }

    /// A block that holds `bytes`, handed out as `kind`: it counts `bytes`
    /// (a multiple of 64 KiB).
    fn block(&mut self, bytes: u64, kind: Kind) -> Option<usize> {
        let order = order_for(bytes);
        if order > MAX_ORDER {
            add(REFUSED_ROOM, 1);
            return None;
        }
        self.settle();
        let Some(page) = self.buddy.take(order) else {
            add(REFUSED_ROOM, 1);
            return None;
        };
        let committed = (round64k(bytes) / PAGE as u64) as u32;
        if !self.commit(page, committed) {
            self.buddy.give(page, order);
            return None;
        }
        self.blocks.insert(page, Block { order: order as u8, kind, committed });
        self.counted += round64k(bytes);
        Some(self.address(page))
    }

    /// Gives back the block at `address` that was handed out as `kind` for
    /// `bytes`: its record, or None (said) if no such block is live.
    fn unblock(&mut self, address: usize, bytes: u64, kind: Kind, what: &str) -> Option<Block> {
        let page = self.page_of(address).filter(|&p| self.address(p) == address);
        let Some((page, b)) = page.and_then(|p| Some((p, *self.blocks.get(&p)?))) else {
            breach(format_args!("{what}: {address:#x}+{bytes:#x} is no block handed out; nothing is given back"));
            return None;
        };
        if b.kind != kind || (PAGE << b.order) < round64k(bytes) as usize {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} does not match the block handed out there ({:?}, {:#x} bytes); \
                 nothing is given back",
                b.kind,
                PAGE << b.order
            ));
            return None;
        }
        self.blocks.remove(&page);
        // What the layer made of the memory ends before it is free again.
        self.sys.given_back(address, PAGE << b.order);
        self.give(page, b.order as usize, b.committed);
        self.counted = self.counted.saturating_sub(round64k(bytes));
        Some(b)
    }

    fn index(&mut self, page: u32, s: Small, on: bool) {
        let run = if s.used == u16::MAX { 0 } else { longest_free(s.used).1 } as usize;
        if run == 0 {
            return;
        }
        let set = &mut self.runs[usize::from(s.gpu)][run];
        if on {
            set.insert(page);
        } else {
            set.remove(&page);
        }
    }

    fn set_small(&mut self, page: u32, s: Small) {
        if let Some(old) = self.small.insert(page, s) {
            self.index(page, old, false);
        }
        self.index(page, s, true);
    }

    /// `n` slots (1 to 16) in a small page of the class, from an existing
    /// page if one has them; a new page adds 64 KiB to the title's count,
    /// unless it stands at the budget.
    fn slots(&mut self, t: &dyn Counters, n: u32, gpu: bool) -> Option<usize> {
        if n <= 15 {
            let found = (n as usize..=16).filter_map(|run| self.runs[usize::from(gpu)][run].first().copied()).min();
            if let Some(page) = found {
                let mut s = self.small[&page];
                let slot = first_fit(s.used, n).expect("a page indexed by its longest free run has it");
                s.used |= (((1u32 << n) - 1) as u16) << slot;
                self.set_small(page, s);
                return Some(self.address(page) + slot as usize * SLOT);
            }
        }
        if t.used() == t.budget() {
            add(REFUSED_BUDGET, 1);
            return None;
        }
        self.settle();
        let Some(page) = self.buddy.take(0) else {
            add(REFUSED_ROOM, 1);
            return None;
        };
        if !self.commit(page, 1) {
            self.buddy.give(page, 0);
            return None;
        }
        t.set_used(t.used() + PAGE as u64);
        self.counted += PAGE as u64;
        self.set_small(page, Small { gpu, used: ((1u32 << n) - 1) as u16 });
        add(SMALL_PAGES, 1);
        Some(self.address(page))
    }

    /// Gives back `n` slots from `address` (the title's
    /// `xmem_pager_free_small`): a page handed out as a one-page block
    /// becomes a small page first, all of its slots handed out; a small page
    /// emptied goes back, and takes 64 KiB from the title's count.
    fn unslot(&mut self, t: &dyn Counters, address: usize, n: u32, what: &str) {
        let Some(page) = self.page_of(address) else {
            breach(format_args!("{what}: {address:#x} is outside the arena; nothing is given back"));
            return;
        };
        let slot = ((address - self.address(page)) / SLOT) as u32;
        if n == 0 || slot + n > 16 || !address.is_multiple_of(SLOT) {
            breach(format_args!("{what}: {n} slots from {address:#x} do not lie in one small page; nothing is given back"));
            return;
        }
        if !self.small.contains_key(&page) {
            match self.blocks.get(&page) {
                Some(b) if b.order == 0 => {
                    let gpu = b.kind == Kind::Gpu;
                    self.blocks.remove(&page);
                    // Its 64 KiB stay counted, as the small page's.
                    self.set_small(page, Small { gpu, used: u16::MAX });
                    add(MADE_SMALL, 1);
                }
                _ => {
                    breach(format_args!(
                        "{what}: {n} slots from {address:#x}, a page that is no small page; nothing is given back"
                    ));
                    return;
                }
            }
        }
        let mut s = self.small[&page];
        let mask = (((1u32 << n) - 1) as u16) << slot;
        if s.used & mask != mask {
            breach(format_args!(
                "{what}: {n} slots from {address:#x}, of which some were not handed out (page {:#06x}); nothing is \
                 given back",
                s.used
            ));
            return;
        }
        s.used &= !mask;
        self.sys.given_back(address, (n as usize) << 12);
        if s.used != 0 {
            self.set_small(page, s);
            return;
        }
        self.index(page, self.small[&page], false);
        self.small.remove(&page);
        self.give(page, 0, 1);
        t.set_used(t.used().wrapping_sub(PAGE as u64));
        self.counted = self.counted.saturating_sub(PAGE as u64);
        add(SMALL_EMPTIED, 1);
    }
}

/// A chunk of a resource map, 24 bytes from +16: `{source, destination,
/// size}`; the virtual chunks first.
///
/// # Safety
/// `map` is a live resource map with at least `i + 1` chunks.
unsafe fn chunk(map: *mut u8, i: usize) -> *mut u64 {
    // SAFETY: by the contract.
    unsafe { map.add(16 + 24 * i).cast::<u64>() }
}

/// In place of `xmem_pager_alloc_resource_map(commands, map)`: every chunk
/// of the map gets its memory (the destination of each written in the map,
/// the map's base the first chunk's), or none does. True if they did. No
/// command is queued: nothing is mapped.
///
/// # Safety
/// `map` is the title's resource map (`virtual_count` at +0,
/// `physical_count` at +1, the base at +8, the chunks from +16), alive and
/// the caller's for the call.
pub unsafe fn alloc_map(map: *mut u8) -> bool {
    let t = Locked::take();
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's hand-out before the arena was opened; it is refused"));
        t.starve();
        return false;
    };
    // SAFETY: by the caller.
    unsafe { alloc_map_in(st, &t, map) }
}

/// [`alloc_map`] with the title's lock held.
///
/// # Safety
/// As [`alloc_map`].
pub(crate) unsafe fn alloc_map_in(st: &mut State, t: &dyn Counters, map: *mut u8) -> bool {
    // SAFETY: the map's header and chunks, by the contract.
    let (virtuals, physicals) = unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    let count = virtuals + physicals;
    // SAFETY: as above.
    let size = |i: usize| unsafe { chunk(map, i).add(2).read_unaligned() };
    // The title's estimate before any hand-out: blocks by their 64 KiB, the
    // slots of the small chunks (4 KiB each, summed in 32 bits) by the 64
    // KiB pages they would fill together.
    let (mut slots, mut blocks) = (0u32, 0u64);
    for i in 0..count {
        let s = size(i);
        if s.wrapping_add(4095) < 0x10000 {
            slots = slots.wrapping_add((s.wrapping_add(4095) & 0xF000) as u32);
        } else {
            blocks = blocks.wrapping_add(round64k(s));
        }
    }
    let total = blocks.wrapping_add(u64::from(slots.wrapping_add(0xFFFF) & 0xFFFF_0000));
    if t.used().wrapping_add(total) > t.budget() {
        t.starve();
        add(REFUSED_BUDGET, 1);
        return false;
    }
    let mut done = 0;
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        let at = if s < BIG { st.slots(t, slots_for(s), gpu) } else { st.block(round64k(s), if gpu { Kind::Gpu } else { Kind::Cpu }) };
        let Some(at) = at else { break };
        // SAFETY: as above.
        unsafe { chunk(map, i).add(1).write_unaligned(at as u64) };
        done += 1;
    }
    if done < count {
        // What was handed out goes back, the last first; the title's count
        // keeps only what its small pages did.
        for i in (0..done).rev() {
            let s = size(i);
            // SAFETY: as above.
            let at = unsafe { chunk(map, i).add(1).read_unaligned() } as usize;
            if s < BIG {
                st.unslot(t, at, slots_for(s), "a refused map's hand-out back");
            } else {
                let kind = if i >= virtuals { Kind::Gpu } else { Kind::Cpu };
                let _ = st.unblock(at, round64k(s), kind, "a refused map's hand-out back");
            }
        }
        add(REFUSED_MAPS, 1);
        return false;
    }
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        if s >= BIG {
            t.set_used(t.used().wrapping_add(round64k(s)));
            add(if gpu { BLOCKS_GPU } else { BLOCKS_CPU }, 1);
        } else {
            add(if gpu { SLOTS_GPU } else { SLOTS_CPU }, 1);
        }
    }
    t.peak();
    // SAFETY: as above; the title's map takes its first chunk's address as
    // its base (whatever +24 holds when the map is empty).
    unsafe { map.add(8).cast::<u64>().write_unaligned(map.add(24).cast::<u64>().read_unaligned()) };
    true
}

/// In place of `xmem_pager_free_resource_map(commands, map)`: the map's
/// chunks go back, but with a page count at +2 (`small_pages`) the last
/// virtual chunk keeps its first `small_pages` slots (as a small page), and
/// the title's loop then walks one chunk fewer from the first.
///
/// # Safety
/// As [`alloc_map`].
pub unsafe fn free_map(map: *mut u8) {
    let t = Locked::take();
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's release before the arena was opened; nothing is given back"));
        return;
    };
    // SAFETY: by the caller.
    unsafe { free_map_in(st, &t, map) }
}

/// [`free_map`] with the title's lock held.
///
/// # Safety
/// As [`alloc_map`].
pub(crate) unsafe fn free_map_in(st: &mut State, t: &dyn Counters, map: *mut u8) {
    // SAFETY: the map's header, by the contract.
    let (mut virtuals, physicals, kept) =
        unsafe { (usize::from(map.read()), usize::from(map.add(1).read()), map.add(2).cast::<u16>().read_unaligned()) };
    // SAFETY: the map's chunks.
    let field = |i: usize, f: usize| unsafe { chunk(map, i).add(f).read_unaligned() };
    // The first physical chunk, as the header says.
    let first_physical = virtuals;
    if kept != 0 && virtuals != 0 {
        let i = virtuals - 1;
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        trim(st, t, at, size, kept);
        virtuals -= 1;
    } else if kept != 0 {
        breach(format_args!("a map with a page count and no virtual chunk; the count is not read"));
    }
    if kept != 0 && physicals != 0 {
        breach(format_args!(
            "a map with a page count and {physicals} physical chunks: the title's release walks its chunks from the \
             first to one before the last, as here"
        ));
    }
    for i in 0..virtuals + physicals {
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        let gpu = i >= first_physical;
        if size < BIG {
            st.unslot(t, at, slots_for(size), "a map's small chunk");
            add(if gpu { FREED_SLOTS_GPU } else { FREED_SLOTS_CPU }, 1);
            continue;
        }
        let bytes = round64k(size);
        if st.unblock(at, bytes, if gpu { Kind::Gpu } else { Kind::Cpu }, "a map's chunk").is_none() {
            continue;
        }
        t.set_used(t.used().wrapping_sub(bytes));
        add(if gpu { FREED_GPU } else { FREED_CPU }, 1);
    }
}

/// The trim of the chunk at `at`, `size` bytes, to its first `kept` slots
/// (the title's release of a map with a page count): the 64 KiB pages past
/// the kept slots' go back (and leave the title's count), and the kept
/// slots' last page becomes a small page whose slots past them go back.
fn trim(st: &mut State, t: &dyn Counters, at: usize, size: u64, kept: u16) {
    add(TRIMS, 1);
    let keep = (u64::from(kept) << 12).wrapping_add(0xFFFF) & 0x1FFF_0000;
    let gone = (size.wrapping_add(4095) & !0xFFFF).wrapping_sub(keep);
    if size >= BIG {
        let Some(b) = st.page_of(at).filter(|&p| st.address(p) == at).and_then(|p| st.blocks.get(&p).copied()) else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return;
        };
        if b.order != 0 || gone != 0 {
            // The title's trim writer trims chunks of at most 64 KiB, which
            // are one page.
            breach(format_args!(
                "a trim of {at:#x}+{size:#x} to {kept} slots, a block of {} pages: not a shape the title makes; the \
                 chunk is kept whole",
                1u32 << b.order
            ));
            return;
        }
        if kept & 0xF != 0 {
            st.unslot(t, at + (usize::from(kept) << 12), 16 - u32::from(kept & 0xF), "a trim");
        }
        return;
    }
    // A chunk of slots: the slots past the kept ones go back. Under 61441
    // bytes the title's own arithmetic would also give back a range of
    // pages that is not there (its 64 KiB rounding of the size is 0 and of
    // the kept slots is not).
    if gone != 0 {
        breach(format_args!(
            "a trim of the small chunk {at:#x}+{size:#x} to {kept} slots, which the title's release would mishandle; \
             its slots past those go back"
        ));
    }
    let n = slots_for(size);
    if u32::from(kept) < n {
        st.unslot(t, at + (usize::from(kept) << 12), n - u32::from(kept), "a trim of a small chunk");
    }
}

// ----- The stream pool's counter, fed by the layer (build plan part A3) -----

/// The layer streams in `bytes` of mip levels in the title's place: added to the title's stream-pool counter, as the
/// title's mip code added them when it was the title's (`g_mem_stream_pool_used`, under the title's lock; the peak
/// kept). With the title's mip streaming replaced (the pager's full mode, `crate::mips`), the title's code no longer
/// counts the small ranges its allocator's buckets held, and its release (`xmem_stream_pool_release`) still takes
/// each off: the layer counts them ([`feed`]).
pub(crate) fn fed_in(t: &dyn Counters, bytes: u64) {
    t.set_used(t.used().wrapping_add(bytes));
    t.peak();
}

/// The layer lets `bytes` of mip levels go in the title's place: taken off the title's counter ([`fed_in`]).
pub(crate) fn fed_out(t: &dyn Counters, bytes: u64) {
    t.set_used(t.used().wrapping_sub(bytes));
}

/// The layer's feed of the title's stream-pool counter, from the replaced mip streaming (`crate::mips::Small`): in
/// (`bytes` above 0, [`fed_in`]) or out ([`fed_out`]), under the title's lock. Nothing before the group is installed.
pub(crate) fn feed(bytes: i64) {
    if TITLE.get().is_none() || bytes == 0 {
        return;
    }
    let t = Locked::take();
    if bytes > 0 { fed_in(&t, bytes.unsigned_abs()) } else { fed_out(&t, bytes.unsigned_abs()) }
}

/// Something the allocator was asked that does not match what it holds:
/// said loudly (the first [`SAID`] of them), counted for the line.
fn breach(what: std::fmt::Arguments) {
    const SAID: u64 = 64;
    let n = BREACHES.fetch_add(1, Relaxed);
    if n < SAID {
        tracing::error!("streamed memory (VICTORY_PAGER): {what} (an invariant of the allocator broken; {} so far)", n + 1);
    } else if n == SAID {
        tracing::error!("streamed memory (VICTORY_PAGER): further broken invariants are counted in the line only");
    }
}

// Counts since the last line.
const BLOCKS_CPU: usize = 0;
const BLOCKS_GPU: usize = 1;
const SLOTS_CPU: usize = 2;
const SLOTS_GPU: usize = 3;
const FREED_CPU: usize = 4;
const FREED_GPU: usize = 5;
const FREED_SLOTS_CPU: usize = 6;
const FREED_SLOTS_GPU: usize = 7;
const SMALL_PAGES: usize = 8;
const SMALL_EMPTIED: usize = 9;
const MADE_SMALL: usize = 10;
const TRIMS: usize = 11;
const REFUSED_BUDGET: usize = 12;
const REFUSED_MAPS: usize = 13;
const REFUSED_ROOM: usize = 14;
const REFUSED_SYSTEM: usize = 15;
const RESTED: usize = 16;
const COMMITS: usize = 17;
const DECOMMITS: usize = 18;
const COMMITTED_BYTES: usize = 19;
const DECOMMITTED_BYTES: usize = 20;
/// Nanoseconds in the system's commits and decommits.
const SYSTEM_NS: usize = 21;
/// Asks whether a storage read writes a block.
const IN_FLIGHT_ASKS: usize = 22;
const COUNTS: usize = 23;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static BREACHES: AtomicU64 = AtomicU64::new(0);
static PRESENTS: AtomicU64 = AtomicU64::new(0);
/// Presents between lines.
const LINE_PRESENTS: u64 = 300;

fn add(i: usize, n: u64) {
    FRAME[i].fetch_add(n, Relaxed);
}

/// What the allocator holds now, for the line: bytes handed out by its
/// own count, bytes committed, blocks resting, small pages.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    counted: u64,
    committed: u64,
    resting: usize,
    small: usize,
    blocks: usize,
}

/// The allocator's line, from the counts `c` over [`LINE_PRESENTS`]
/// presents and what it holds now.
fn line(c: &[u64; COUNTS], now: Now, used: u64, budget: u64, breaches: u64) -> String {
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    format!(
        "streamed memory (VICTORY_PAGER), last {LINE_PRESENTS} presents: arena committed now {:.1} MB ({:.1} MB \
         committed, {:.1} MB decommitted; {} commits, {} decommits, {:.2} ms in them); handed out {} processor \
         blocks, {} card blocks, {} processor slot runs, {} card slot runs ({} new small pages); given back {} \
         processor blocks, {} card blocks, {} processor slot runs, {} card slot runs ({} small pages emptied, {} \
         trims, {} blocks made small pages); refused {} for the budget, {} maps undone, {} for room in the arena, {} \
         by the host; {} blocks rested under a read ({} resting now, {} asks); now {} blocks and {} small pages, \
         {:.1} MB by its count, {:.1} MB by the title's (budget {:.1} MB); broken invariants since the start {}",
        mb(now.committed),
        mb(c[COMMITTED_BYTES]),
        mb(c[DECOMMITTED_BYTES]),
        c[COMMITS],
        c[DECOMMITS],
        c[SYSTEM_NS] as f64 / 1e6,
        c[BLOCKS_CPU],
        c[BLOCKS_GPU],
        c[SLOTS_CPU],
        c[SLOTS_GPU],
        c[SMALL_PAGES],
        c[FREED_CPU],
        c[FREED_GPU],
        c[FREED_SLOTS_CPU],
        c[FREED_SLOTS_GPU],
        c[SMALL_EMPTIED],
        c[TRIMS],
        c[MADE_SMALL],
        c[REFUSED_BUDGET],
        c[REFUSED_MAPS],
        c[REFUSED_ROOM],
        c[REFUSED_SYSTEM],
        c[RESTED],
        now.resting,
        c[IN_FLIGHT_ASKS],
        now.blocks,
        now.small,
        mb(now.counted),
        mb(used),
        mb(budget),
        breaches,
    )
}

/// The title presented: a line every [`LINE_PRESENTS`] presents while the
/// arena is open (the allocator's, then the pieces').
pub(crate) fn presented() {
    // (The build plan's readback objects, part A4, and textures by events, part A3: their lines every 300 presents
    // while there is anything to say.)
    crate::copyback::presented();
    crate::texevents::presented();
    crate::mips::presented();
    crate::slotfree::presented();
    #[cfg(windows)]
    crate::cardmem::presented();
    if !open_now() || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(LINE_PRESENTS) {
        return;
    }
    let c: [u64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed));
    let now = state().as_ref().map_or(Now::default(), |s| Now {
        counted: s.counted,
        committed: s.committed,
        resting: s.resting.len(),
        small: s.small.len(),
        blocks: s.blocks.len(),
    });
    let (used, budget) = TITLE.get().map_or((0, 0), |t| {
        // SAFETY: the title's counters, eight bytes each in its image; read
        // without its lock, for the log.
        unsafe { ((t.used as *const u64).read_volatile(), (t.budget as *const u64).read_volatile()) }
    });
    tracing::info!("{}", line(&c, now, used, budget, BREACHES.load(Relaxed)));
    #[cfg(windows)]
    crate::pieces::presented_line();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Arc;

    /// The title's counters, as a test holds them.
    struct Title {
        used: Cell<u64>,
        budget: Cell<u64>,
        starved: Cell<bool>,
        peak: Cell<u64>,
    }

    impl Title {
        fn with_budget(budget: u64) -> Title {
            Title { used: Cell::new(0), budget: Cell::new(budget), starved: Cell::new(false), peak: Cell::new(0) }
        }
    }

    impl Counters for Title {
        fn used(&self) -> u64 {
            self.used.get()
        }
        fn set_used(&self, v: u64) {
            self.used.set(v)
        }
        fn budget(&self) -> u64 {
            self.budget.get()
        }
        fn starve(&self) {
            self.starved.set(true)
        }
        fn peak(&self) {
            self.peak.set(self.peak.get().max(self.used.get()))
        }
    }

    /// What the system was asked, and what it answers.
    #[derive(Default)]
    struct Log {
        committed: BTreeSet<usize>,
        commits: Vec<(usize, usize)>,
        decommits: Vec<(usize, usize)>,
        given_back: Vec<(usize, usize)>,
        /// What was said remapped, in order with the decommits: (at, len, whether it was decommitted before).
        remapped: Vec<(usize, usize, bool)>,
        /// Ranges a storage read still writes.
        in_flight: Vec<(usize, usize)>,
        /// Commits refused from this many on (none by default).
        refuse_after: Option<usize>,
    }

    struct Fake(Arc<Mutex<Log>>);

    impl System for Fake {
        fn commit(&mut self, at: usize, len: usize) -> bool {
            let mut log = self.0.lock().unwrap();
            if log.refuse_after.is_some_and(|n| log.commits.len() >= n) {
                return false;
            }
            for page in (at..at + len).step_by(PAGE) {
                assert!(log.committed.insert(page), "{page:#x} committed twice");
            }
            log.commits.push((at, len));
            true
        }
        fn decommit(&mut self, at: usize, len: usize) -> bool {
            let mut log = self.0.lock().unwrap();
            for page in (at..at + len).step_by(PAGE) {
                assert!(log.committed.remove(&page), "{page:#x} decommitted but not committed");
            }
            log.decommits.push((at, len));
            true
        }
        fn written(&self, at: usize, len: usize) -> bool {
            self.0.lock().unwrap().in_flight.iter().any(|&(a, n)| a < at + len && at < a + n)
        }
        fn given_back(&mut self, at: usize, len: usize) {
            self.0.lock().unwrap().given_back.push((at, len));
        }
        fn remapped(&mut self, at: usize, len: usize) {
            let mut log = self.0.lock().unwrap();
            let before = log.decommits.iter().any(|&(a, n)| a < at + len && at < a + n);
            log.remapped.push((at, len, before));
        }
    }

    const BASE: usize = 0x10_0000_0000;

    fn arena(pages: u32) -> (State, Arc<Mutex<Log>>) {
        let log = Arc::new(Mutex::new(Log::default()));
        (State::new(BASE, pages, Box::new(Fake(log.clone()))), log)
    }

    /// A resource map: the counts, the page count, the chunks' sizes (the
    /// virtual ones first).
    fn map(virtuals: &[u64], physicals: &[u64], kept: u16) -> Vec<u8> {
        let mut m = vec![0u8; 16 + 24 * (virtuals.len() + physicals.len())];
        m[0] = virtuals.len() as u8;
        m[1] = physicals.len() as u8;
        m[2..4].copy_from_slice(&kept.to_le_bytes());
        for (i, &size) in virtuals.iter().chain(physicals).enumerate() {
            m[16 + 24 * i + 16..16 + 24 * i + 24].copy_from_slice(&size.to_le_bytes());
        }
        m
    }

    fn destinations(m: &[u8]) -> Vec<usize> {
        let n = usize::from(m[0]) + usize::from(m[1]);
        (0..n).map(|i| u64::from_le_bytes(m[16 + 24 * i + 8..16 + 24 * i + 16].try_into().unwrap()) as usize).collect()
    }

    fn alloc(st: &mut State, t: &Title, m: &mut [u8]) -> bool {
        // SAFETY: a map of ours, laid out as the title's.
        unsafe { alloc_map_in(st, t, m.as_mut_ptr()) }
    }

    fn free(st: &mut State, t: &Title, m: &mut [u8]) {
        // SAFETY: as above.
        unsafe { free_map_in(st, t, m.as_mut_ptr()) }
    }

    /// A decommit says the pages remapped first (`crate::texback::remapped` in the host's system), before they go:
    /// every decommitted range, none twice (the plan's row: decommit calls it, with a fake).
    #[test]
    fn a_decommit_says_the_pages_remapped_before_they_go() {
        let (mut st, log) = arena(64);
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[3 * PAGE as u64], &[100], 0);
        assert!(alloc(&mut st, &t, &mut m));
        assert!(log.lock().unwrap().remapped.is_empty(), "nothing at a hand-out");
        free(&mut st, &t, &mut m);
        let log = log.lock().unwrap();
        let said: Vec<(usize, usize)> = log.remapped.iter().map(|&(a, n, _)| (a, n)).collect();
        assert_eq!(said, log.decommits, "every decommitted range, in order");
        assert!(log.remapped.iter().all(|&(_, _, before)| !before), "said before the decommit");
        // Negative control: a block that rests under a read is not decommitted, and not said remapped yet.
        drop(log);
        let (mut st, log) = arena(8);
        let mut m = map(&[2 * PAGE as u64], &[], 0);
        assert!(alloc(&mut st, &t, &mut m));
        log.lock().unwrap().in_flight.push((BASE, 8));
        free(&mut st, &t, &mut m);
        assert!(log.lock().unwrap().remapped.is_empty(), "resting: still committed, nothing said");
    }

    /// The plan's row: the layer feeds the title's stream-pool counter for the levels it streams once the title's mip
    /// code is replaced. A stream-in and its stream-out balance, and so does a stream-in the title's own release takes
    /// off; negative control: with the feed removed, the title's release drifts the counter below what is held.
    #[test]
    fn the_stream_pool_counter_balances_with_the_feed_and_drifts_without_it() {
        let t = Title::with_budget(64 * PAGE as u64);
        let held = 5 * PAGE as u64;
        t.set_used(held);
        // The title's `xmem_stream_pool_release(bytes)`: the counter less the bytes.
        let title_release = |t: &Title, bytes: u64| t.set_used(t.used().wrapping_sub(bytes));
        fed_in(&t, 3 * PAGE as u64);
        assert_eq!(t.used(), held + 3 * PAGE as u64);
        assert_eq!(t.peak.get(), t.used(), "the peak kept");
        fed_out(&t, 3 * PAGE as u64);
        assert_eq!(t.used(), held, "a stream-in and its stream-out balance");
        fed_in(&t, PAGE as u64);
        title_release(&t, PAGE as u64);
        assert_eq!(t.used(), held, "and so does one the title's own release gives back");
        // The feed removed: the level streamed in is not counted, and the title's release still takes it off.
        title_release(&t, PAGE as u64);
        assert_eq!(t.used(), held - PAGE as u64, "it drifts below what is held");
        let empty = Title::with_budget(PAGE as u64);
        title_release(&empty, PAGE as u64);
        assert_eq!(empty.used(), 0u64.wrapping_sub(PAGE as u64), "past zero it wraps, as the title's u64 would");
    }

    #[test]
    fn the_buddy_takes_the_lowest_block_that_fits_and_joins_buddies_again() {
        let mut b = Buddy::new(16);
        assert_eq!(b.free_pages(), 16);
        assert_eq!(b.take(0), Some(0));
        assert_eq!(b.take(1), Some(2), "page 1 is free but a block of two lies on 2");
        assert_eq!(b.take(0), Some(1));
        assert_eq!(b.take(3), Some(8));
        assert_eq!(b.take(3), None, "8 pages left are not one aligned block of 8");
        b.give(1, 0);
        b.give(0, 0);
        b.give(2, 1);
        // Pages 0..4 joined into one block of 4 with 4..8 back to 8.
        assert_eq!(b.take(3), Some(0));
        b.give(0, 3);
        b.give(8, 3);
        assert_eq!(b.take(4), Some(0), "all joined into one block of 16");
        // Negative control: a block whose buddy is taken stays as it is.
        let mut b = Buddy::new(4);
        let (x, y) = (b.take(0).unwrap(), b.take(0).unwrap());
        b.give(x, 0);
        assert_eq!(b.take(1), Some(2), "page 0 cannot join page 1, which is held");
        let _ = y;
    }

    #[test]
    fn an_arena_not_a_power_of_two_is_cut_into_aligned_blocks() {
        let b = Buddy::new(13);
        assert_eq!(b.free_pages(), 13);
        assert!(b.free[3].contains(&0) && b.free[2].contains(&8) && b.free[0].contains(&12));
    }

    #[test]
    fn slot_runs_are_found_first_fit_and_the_longest_counted() {
        assert_eq!(longest_free(0), (0, 16));
        assert_eq!(longest_free(u16::MAX), (0, 0));
        assert_eq!(longest_free(0b0000_0000_1111_0011), (8, 8));
        assert_eq!(first_fit(0b0000_0000_1111_0011, 2), Some(2));
        assert_eq!(first_fit(0b0000_0000_1111_0011, 3), Some(8));
        assert_eq!(first_fit(u16::MAX, 1), None);
        assert_eq!(first_fit(0, 16), Some(0));
    }

    #[test]
    fn sizes_become_orders_slots_and_64k() {
        assert_eq!(order_for(1), 0);
        assert_eq!(order_for(PAGE as u64), 0);
        assert_eq!(order_for(PAGE as u64 + 1), 1);
        assert_eq!(order_for(5 * PAGE as u64), 3);
        assert_eq!(round64k(1), 0x10000);
        assert_eq!(round64k(0x10000), 0x10000);
        assert_eq!(slots_for(0), 1, "a chunk of no bytes has an address of its own");
        assert_eq!(slots_for(4096), 1);
        assert_eq!(slots_for(4097), 2);
        assert_eq!(slots_for(61441), 16);
    }

    /// A map of a big processor chunk and a small card chunk: both handed
    /// out in the arena, apart, committed; the title's count holds the block
    /// and the small page; its release gives all of it back.
    #[test]
    fn a_map_is_handed_out_and_given_back_whole() {
        let (mut st, log) = arena(64);
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[200_000], &[5_000], 0);
        assert!(alloc(&mut st, &t, &mut m));
        let at = destinations(&m);
        assert_eq!(at[0], BASE, "the block: four pages, the lowest that fits");
        assert_eq!(at[1], BASE + 4 * PAGE, "the small page after it");
        assert_eq!(u64::from_le_bytes(m[8..16].try_into().unwrap()), at[0] as u64, "the map's base");
        assert_eq!(t.used(), round64k(200_000) + PAGE as u64);
        assert_eq!(t.peak.get(), t.used());
        assert_eq!(log.lock().unwrap().commits, vec![(BASE, 4 * PAGE), (BASE + 4 * PAGE, PAGE)]);
        free(&mut st, &t, &mut m);
        assert_eq!(t.used(), 0);
        let log = log.lock().unwrap();
        assert!(log.committed.is_empty(), "every page decommitted");
        assert_eq!(log.given_back, vec![(BASE, 4 * PAGE), (BASE + 4 * PAGE, 2 * SLOT)]);
        assert_eq!(st.buddy.free_pages(), 64);
        assert!(st.blocks.is_empty() && st.small.is_empty());
    }

    #[test]
    fn small_chunks_of_one_side_share_a_page_and_the_two_sides_never_do() {
        let (mut st, _log) = arena(16);
        let t = Title::with_budget(16 * PAGE as u64);
        let mut a = map(&[4_000], &[], 0);
        let mut b = map(&[9_000], &[], 0);
        let mut c = map(&[], &[100], 0);
        assert!(alloc(&mut st, &t, &mut a) && alloc(&mut st, &t, &mut b) && alloc(&mut st, &t, &mut c));
        let (a0, b0, c0) = (destinations(&a)[0], destinations(&b)[0], destinations(&c)[0]);
        assert_eq!(b0, a0 + SLOT, "the next free slots of the same page");
        assert_ne!(c0 / PAGE, a0 / PAGE, "the card's chunk in a page of its own");
        assert_eq!(t.used(), 2 * PAGE as u64, "two small pages");
        free(&mut st, &t, &mut a);
        assert_eq!(t.used(), 2 * PAGE as u64, "the page still holds b");
        free(&mut st, &t, &mut b);
        free(&mut st, &t, &mut c);
        assert_eq!(t.used(), 0);
    }

    #[test]
    fn a_map_over_the_budget_is_refused_and_the_title_told() {
        let (mut st, log) = arena(64);
        let t = Title::with_budget(4 * PAGE as u64);
        let mut m = map(&[300_000], &[], 0);
        assert!(!alloc(&mut st, &t, &mut m));
        assert!(t.starved.get());
        assert_eq!(t.used(), 0);
        assert!(log.lock().unwrap().commits.is_empty(), "nothing committed");
        // A new small page where the count stands at the budget: refused.
        let t = Title::with_budget(PAGE as u64);
        t.set_used(PAGE as u64);
        let mut m = map(&[0], &[], 0);
        assert!(!alloc(&mut st, &t, &mut m));
    }

    /// A map whose second chunk finds no room gives its first back: the
    /// title's count and the arena are as before.
    #[test]
    fn a_map_that_cannot_be_handed_out_whole_is_undone() {
        let (mut st, log) = arena(8);
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[4 * PAGE as u64, 8 * PAGE as u64], &[], 0);
        assert!(!alloc(&mut st, &t, &mut m), "8 pages after 4 do not fit in 8");
        assert_eq!(t.used(), 0);
        assert!(log.lock().unwrap().committed.is_empty());
        assert_eq!(st.buddy.free_pages(), 8);
        // The host refusing a commit is the same.
        let (mut st, log) = arena(64);
        log.lock().unwrap().refuse_after = Some(1);
        let mut m = map(&[PAGE as u64 * 2, PAGE as u64 * 2], &[], 0);
        assert!(!alloc(&mut st, &t, &mut m));
        assert!(log.lock().unwrap().committed.is_empty());
        assert_eq!(st.buddy.free_pages(), 64);
    }

    /// A block a storage read still writes rests: it is not handed out again
    /// nor decommitted until the read is done.
    #[test]
    fn a_block_under_a_read_rests_until_the_read_is_done() {
        let (mut st, log) = arena(4);
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[4 * PAGE as u64], &[], 0);
        assert!(alloc(&mut st, &t, &mut m));
        log.lock().unwrap().in_flight.push((BASE + PAGE, 100));
        free(&mut st, &t, &mut m);
        assert_eq!(t.used(), 0, "the title's count leaves at the release");
        assert_eq!(st.resting.len(), 1);
        assert!(log.lock().unwrap().decommits.is_empty(), "still committed: the read writes it");
        let mut again = map(&[4 * PAGE as u64], &[], 0);
        assert!(!alloc(&mut st, &t, &mut again), "not handed out under the read");
        log.lock().unwrap().in_flight.clear();
        assert!(alloc(&mut st, &t, &mut again), "free once the read is done");
        assert_eq!(destinations(&again)[0], BASE);
        assert_eq!(log.lock().unwrap().decommits, vec![(BASE, 4 * PAGE)]);
    }

    /// A map with a page count keeps the first slots of its last virtual
    /// chunk as a small page, and the rest goes back.
    #[test]
    fn a_trimmed_map_keeps_the_first_slots_of_its_last_chunk() {
        let (mut st, log) = arena(16);
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[2 * PAGE as u64, PAGE as u64], &[], 3);
        assert!(alloc(&mut st, &t, &mut m));
        let at = destinations(&m);
        assert_eq!(t.used(), 3 * PAGE as u64);
        free(&mut st, &t, &mut m);
        // The two-page block went back; the one-page block is a small page
        // with its first three slots handed out, still counted.
        assert_eq!(t.used(), PAGE as u64);
        let page = st.page_of(at[1]).unwrap();
        assert_eq!(st.small.get(&page).map(|s| s.used), Some(0b111));
        assert!(log.lock().unwrap().committed.contains(&at[1]));
        // The kept slots given back empty the page.
        st.unslot(&t, at[1], 3, "test");
        assert_eq!(t.used(), 0);
        assert!(log.lock().unwrap().committed.is_empty());
    }

    /// A release that matches nothing handed out is refused and counted;
    /// the arena is as it was.
    #[test]
    fn a_release_of_what_was_never_handed_out_changes_nothing() {
        let (mut st, log) = arena(16);
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[2 * PAGE as u64], &[], 0);
        assert!(alloc(&mut st, &t, &mut m));
        let before = BREACHES.load(Relaxed);
        // Another address, another kind, slots of a page that is a block.
        let mut wrong = map(&[2 * PAGE as u64], &[], 0);
        wrong[16 + 8..16 + 16].copy_from_slice(&((BASE + 8 * PAGE) as u64).to_le_bytes());
        free(&mut st, &t, &mut wrong);
        let mut kind = map(&[], &[2 * PAGE as u64], 0);
        kind[16 + 8..16 + 16].copy_from_slice(&(BASE as u64).to_le_bytes());
        free(&mut st, &t, &mut kind);
        st.unslot(&t, BASE + SLOT, 1, "test");
        assert!(BREACHES.load(Relaxed) >= before + 3);
        assert_eq!(t.used(), 2 * PAGE as u64);
        assert_eq!(log.lock().unwrap().committed.len(), 2, "the block is still there");
        free(&mut st, &t, &mut m);
        assert_eq!(t.used(), 0);
    }

    /// No two live hand-outs meet, over many maps made and released in a
    /// scrambled order (the allocator's one invariant that matters most).
    #[test]
    fn live_hand_outs_never_meet() {
        let (mut st, log) = arena(256);
        let t = Title::with_budget(256 * PAGE as u64);
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut live: Vec<Vec<u8>> = Vec::new();
        for _ in 0..2000 {
            if live.len() > 40 || (next() % 3 == 0 && !live.is_empty()) {
                let i = next() as usize % live.len();
                let mut m = live.swap_remove(i);
                free(&mut st, &t, &mut m);
                continue;
            }
            let sizes = [1 + next() % 200_000, next() % 9_000];
            let mut m = if next() % 2 == 0 { map(&sizes, &[], 0) } else { map(&sizes[..1], &sizes[1..], 0) };
            if alloc(&mut st, &t, &mut m) {
                live.push(m);
            }
            let mut spans: Vec<(usize, usize)> = live
                .iter()
                .flat_map(|m| {
                    let n = usize::from(m[0]) + usize::from(m[1]);
                    (0..n)
                        .map(|i| {
                            let at = u64::from_le_bytes(m[16 + 24 * i + 8..16 + 24 * i + 16].try_into().unwrap()) as usize;
                            let size = u64::from_le_bytes(m[16 + 24 * i + 16..16 + 24 * i + 24].try_into().unwrap());
                            (at, if size < BIG { slots_for(size) as usize * SLOT } else { round64k(size) as usize })
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            spans.sort_unstable();
            for pair in spans.windows(2) {
                assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{pair:x?}");
            }
            assert!(spans.iter().all(|&(at, n)| at >= BASE && at + n <= BASE + 256 * PAGE));
        }
        for mut m in live {
            free(&mut st, &t, &mut m);
        }
        assert_eq!(t.used(), 0);
        assert!(log.lock().unwrap().committed.is_empty());
        assert_eq!(st.buddy.free_pages(), 256);
    }

    /// Whether `[at, at + len)` is all committed (`MEM_COMMIT`) or all not.
    #[cfg(windows)]
    fn committed(at: usize, len: usize) -> Option<bool> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
        // SAFETY: plain data, filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: an out pointer of the right size.
        let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        assert_ne!(n, 0);
        (info.BaseAddress as usize + info.RegionSize >= at + len).then_some(info.State == MEM_COMMIT)
    }

    /// The host under a real reservation: a hand-out's pages are committed
    /// and writable, its release gives them back to the system (reads of
    /// them fault no more than the layer's kernel reads see: zeros), and the
    /// next hand-out finds them zeroed.
    #[cfg(windows)]
    #[test]
    fn the_arenas_pages_are_committed_at_a_hand_out_and_given_back_at_the_release() {
        use windows_sys::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let pages = 16u32;
        // SAFETY: a fresh reservation.
        let base = unsafe { VirtualAlloc(std::ptr::null(), pages as usize * PAGE, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let mut st = State::new(base, pages, Box::new(Host));
        let t = Title::with_budget(64 * PAGE as u64);
        let mut m = map(&[3 * PAGE as u64], &[100], 0);
        assert!(alloc(&mut st, &t, &mut m));
        let at = destinations(&m);
        assert_eq!(committed(at[0], 3 * PAGE), Some(true), "the chunk's pages");
        assert_eq!(committed(at[0] + 3 * PAGE, PAGE), Some(false), "the block's fourth page: no more than the title maps");
        assert_eq!(committed(at[1], PAGE), Some(true), "the small page");
        // SAFETY: committed pages of ours.
        unsafe { std::ptr::write_bytes(at[0] as *mut u8, 0x7F, 3 * PAGE) };
        free(&mut st, &t, &mut m);
        assert_eq!(committed(at[0], 3 * PAGE), Some(false));
        assert_eq!(committed(at[1], PAGE), Some(false));
        assert_eq!(st.committed, 0);
        let mut again = map(&[3 * PAGE as u64], &[], 0);
        assert!(alloc(&mut st, &t, &mut again));
        assert_eq!(destinations(&again)[0], at[0]);
        // SAFETY: committed again, by the hand-out.
        assert!(unsafe { std::slice::from_raw_parts(at[0] as *const u8, 3 * PAGE) }.iter().all(|&b| b == 0), "zeroed");
        free(&mut st, &t, &mut again);
        drop(st);
        // SAFETY: ours, nothing handed out in it any more.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn the_line_says_what_was_committed_and_refused() {
        let mut c = [0u64; COUNTS];
        c[COMMITTED_BYTES] = 3 << 20;
        c[DECOMMITTED_BYTES] = 1 << 20;
        c[REFUSED_BUDGET] = 2;
        c[BLOCKS_CPU] = 7;
        let text = line(&c, Now { committed: 5 << 20, ..Now::default() }, 1 << 20, 2 << 20, 0);
        assert!(text.contains("arena committed now 5.0 MB (3.0 MB committed, 1.0 MB decommitted"), "{text}");
        assert!(text.contains("handed out 7 processor blocks"), "{text}");
        assert!(text.contains("refused 2 for the budget"), "{text}");
        assert!(text.contains("1.0 MB by the title's (budget 2.0 MB)"), "{text}");
    }
}
