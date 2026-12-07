//! The copy-back's front end (build plan part A4, `VICTORY_COPYBACK`).
//!
//! **This file re-expresses the title's own functions.** The water's functions below that make the processor's view
//! of a texture the card writes ([`view_init`], [`views_setup`], [`target_create`], [`targets_a_clear`],
//! [`query_item_create`], [`copy_from_texture`], [`free_copy_dest`]) are the title's functions re-expressed in Rust
//! from their decompilation and disassembly, the title's lines in the title's order, with only the lines that name the
//! texture's memory changed. Their source is the larp project's `apps/larp/src/copyback.rs` (GPL-3.0, as this program
//! is), ported under the asset policy's second exception (`docs/asset-policy.md`): Rust only, no byte of the title,
//! hook sites as offset, length and BLAKE3 (victory-loader `copyback`), behind `VICTORY_COPYBACK`.
//!
//! **Readback objects** (victory-gpu `copyback`) are told through the finals group's handlers (victory-gpu `wcheap`:
//! the title's buffer creation, its lock, the lock's close and the release), which the launcher places for them
//! (victory-loader `copyback::needs_finals`).
//!
//! **The texture half** (victory-gpu `copyback::buffers`): on the console the card and the processor share a
//! texture's memory, and the title's readers read it in place two frames or more after the card wrote it. Here the
//! card writes a host texture, so where the title asked for the texture's memory (`tex_cpu_address_of_q`) the
//! functions below ask for the texture's readback buffer, and the readers stand as they are:
//! - `tex_rtgt_cpu_view_init_q`: an ocean region map's processor view;
//! - `tex_water_query_cpu_views_setup_q`: the query's views of the region maps (its fallbacks when a view has no
//!   address);
//! - `tex_water_uav_target_create_cpu_view_q`: a water set A or B target's processor pointer;
//! - `tex_water_targets_a_clear_cpu_q`: set A's ten targets zeroed through their pointers; replaced by nothing, a
//!   buffer is zeros until its first copy;
//! - `tex_water_query_item_create`: a water query item, whose target has its buffer from its making;
//! - the query step's one call of `tex_cpu_address_of_q` (`tex_water_query_readback_step_q`, state 3), aimed at the
//!   layer ([`query_target`]).
//!
//! A buffer is brought up to date at the title's read of it (victory-gpu `copyback::buffers`: the wait for the flights
//! that use the texture, then the copy on the layer's copy queue, waited for on its own fence): the query step's read
//! ([`query_target`]), the query's view setup, and the water's three samplers, detoured as read points
//! ([`region_sampled`], [`set_b_sampled`], [`set_a_sampled`]; larp's diagnostics check, here in every build).
//!
//! A readback item over a texture the card writes gets a block of the layer's (victory-hle `pager_front`'s
//! `readback_dest`, the pager's full mode), which these replace around: `gctx_copy_from_texture_memory_q` records the
//! copy into the item's block in the title's list where the title records its copy;
//! `tex_readback_item_free_copy_dest_q` gives the block back.
//!
//! A buffer the layer cannot make is said and stops the process: there is no memory of the title's behind these
//! addresses to fall back on.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use victory_gpu::copyback::buffers::{self, Case};
use victory_loader::copyback::{self as table, CALLS, Calls, GLOBALS, Globals};
use victory_loader::detour::Hook;

/// The table of the build and where the image is.
struct At {
    c: Calls,
    g: Globals,
    base: usize,
}

static AT: OnceLock<At> = OnceLock::new();

fn at() -> &'static At {
    AT.get().expect("set before the replacements are placed")
}

/// Whether the texture half is in place.
static PLACED: AtomicBool = AtomicBool::new(false);

/// A value of `T` at `at` (title memory, any alignment).
///
/// # Safety
/// `at` is readable for `T`.
unsafe fn get<T: Copy>(at: usize) -> T {
    // SAFETY: by the caller.
    unsafe { (at as *const T).read_unaligned() }
}

/// # Safety
/// `at` is writable for `T`.
unsafe fn put<T>(at: usize, value: T) {
    // SAFETY: by the caller.
    unsafe { (at as *mut T).write_unaligned(value) }
}

/// The layer could not give a texture or an item what the title reads: said, then the process stops.
fn stop(what: &str, why: &str) -> ! {
    tracing::error!("copy-back (VICTORY_COPYBACK): {what}: {why}; stopping");
    std::process::abort()
}

impl At {
    fn f(&self, rva: usize) -> usize {
        self.base + rva
    }
    fn g(&self, rva: usize) -> usize {
        self.base + rva
    }
    /// # Safety
    /// `rva` is a title function of no argument.
    unsafe fn call0(&self, rva: usize) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn() -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f()
    }
    /// # Safety
    /// `rva` is a title function of this argument.
    unsafe fn call1(&self, rva: usize, a: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a)
    }
    /// `d3dx_format_bits_per_element_q(format) -> bits`.
    fn bits(&self, format: u8) -> u32 {
        // SAFETY: the title's function of one argument.
        unsafe { self.call1(self.c.bits_per_element, u64::from(format)) as u32 }
    }
    /// The calling thread's id as the title keeps it in its thread-local block (`+0x1438`, set when `+0x1440` is 1),
    /// made at the first ask as the title makes it: the flag set, then the thread id.
    fn thread_id(&self) -> u64 {
        let g = &self.g;
        // SAFETY: the thread's block of the title's and its fields; the title's function of no argument.
        unsafe {
            let block = victory_loader::title_block();
            if get::<u8>(block + g.tls_thread_id_set) != 1 {
                put::<u8>(block + g.tls_thread_id_set, 1);
                let id = self.call0(self.c.thread_id);
                put::<u64>(block + g.tls_thread_id, id);
            }
            get::<u64>(block + g.tls_thread_id)
        }
    }
}

/// The readback buffer of the texture whose resource object is `resource`, where the title asked for the texture's
/// memory.
fn buffer_of(resource: usize, case: Case) -> u64 {
    match buffers::texture_buffer(resource, case) {
        Ok(address) => address as u64,
        Err(why) => stop(&format!("no readback buffer for a texture the processor reads by address ({case:?})"), why),
    }
}

/// In place of `tex_rtgt_cpu_view_init_q(view, rtgt, _)` 0x141FE2E30: the view of an ocean region map (rtgt +8 the
/// texture, +0x12 its level << 1) is +0 the rtgt, +8 the texture's readback buffer, +0x10 bytes per texel, +0x14 and
/// +0x18 the level's width and height.
extern "system" fn view_init(view: u64, rtgt: u64, _c: u64) -> u64 {
    let t = at();
    let (view, rtgt) = (view as usize, rtgt as usize);
    let id = t.thread_id();
    if rtgt == 0 || id == u64::MAX {
        return id;
    }
    // SAFETY: the title's view, rtgt and texture, as the title reads them.
    unsafe {
        let texture = get::<usize>(rtgt + 8);
        put::<u64>(view, rtgt as u64);
        put::<u32>(view + 0x10, t.bits(get::<u8>(texture + 0x3F)) >> 3);
        let level = (get::<u8>(rtgt + 0x12) >> 1) & 0xF;
        put::<u32>(view + 0x14, (u32::from(get::<u16>(texture + 0x38)) >> level).max(1));
        put::<u32>(view + 0x18, (u32::from(get::<u16>(texture + 0x3A)) >> level).max(1));
        let address = buffer_of(get::<usize>(texture + 0x20), Case::RegionMap);
        put::<u64>(view + 8, address);
        address
    }
}

/// In place of `tex_water_query_cpu_views_setup_q(query, slots, a, b, c)` 0x144F41850: the three sampler views filled,
/// then for each of the query's three views the current (slots +0x50) and previous (+0x68) region map views'
/// addresses, sizes and layout, while every view has an address. A view with no address takes its texture's readback
/// buffer, where the title took the texture's memory; each buffer it gives is a read point.
extern "system" fn views_setup(query: u64, slots: u64, a: f32, b: f32, c: f32) -> u64 {
    let t = at();
    let (calls, g) = (&t.c, &t.g);
    let (query, slots) = (query as usize, slots as usize);
    let region_buffer = |resource: usize| {
        let address = buffer_of(resource, Case::RegionMap);
        buffers::read_buffer(address as usize);
        address
    };
    // SAFETY: the title's functions of no argument, its globals, query and slot views, as the title reads and writes
    // them.
    unsafe {
        t.call0(calls.fills[0]);
        let first = get::<u64>(t.g(g.views[0])) != 0;
        t.call0(calls.fills[1]);
        let both = get::<u64>(t.g(g.views[1])) != 0 && first;
        t.call0(calls.fills[2]);
        put::<u32>(query + 0xC, 3);
        let mut ok = get::<u64>(t.g(g.views[2])) != 0 && both;
        let mut k = 0usize;
        loop {
            if !ok || get::<u32>(slots + 8 + 16 * k) == 0 {
                return 0;
            }
            let previous = get::<usize>(slots + 0x68 + 8 * k);
            let current = get::<usize>(slots + 0x50 + 8 * k);
            if current == 0 || previous == 0 {
                return 0;
            }
            let at = query + 32 * k;
            let texture = get::<usize>(get::<usize>(current + 0x10) + 8);
            if texture != 0 {
                put::<u64>(at + 0x28, get::<u64>(t.g(g.region_map_layout)));
                put::<u64>(at + 0x20, u64::from(get::<u16>(texture + 0x3A)) << 32 | u64::from(get::<u16>(texture + 0x38)));
                let mut address = get::<u64>(current + 0x18);
                if address == 0 {
                    address = region_buffer(get::<usize>(texture + 0x20));
                }
                put::<u64>(at + 0x18, address);
            }
            let texture = get::<usize>(get::<usize>(previous + 0x10) + 8);
            let address = if texture == 0 {
                get::<u64>(at + 0x78)
            } else {
                put::<u64>(at + 0x88, get::<u64>(t.g(g.region_map_layout)));
                put::<u64>(at + 0x80, u64::from(get::<u16>(texture + 0x3A)) << 32 | u64::from(get::<u16>(texture + 0x38)));
                let mut address = get::<u64>(previous + 0x18);
                if address == 0 {
                    address = region_buffer(get::<usize>(texture + 0x20));
                }
                put::<u64>(at + 0x78, address);
                address
            };
            ok = address != 0 && get::<u64>(at + 0x18) != 0;
            k += 1;
            if k >= get::<u32>(query + 0xC) as usize {
                break;
            }
        }
        if ok {
            put::<f32>(query + 4, a);
            put::<f32>(query + 8, b);
            put::<f32>(query, c);
            put::<u64>(query + 0xD0, t.g(g.query_sampler) as u64);
            put::<f32>(query + 0xD8, get::<f32>(t.g(g.query_scale)));
        }
        u64::from(ok)
    }
}

/// In place of `tex_water_uav_target_create_cpu_view_q(object, format, width, height, cpu)` 0x142913410: the target
/// made (`tex_water_uav_target_create_q(object, format, width, height, 0, cpu, 0)`), then, unless it has one, its
/// processor pointer (+0x10) is the texture's readback buffer.
extern "system" fn target_create(object: u64, format: u64, width: u64, height: u64, cpu: u64) -> u64 {
    let t = at();
    // SAFETY: the title's function of seven arguments, the arguments as the title passes them on (the fifth a qword 0,
    // the sixth the byte, the seventh a dword 0).
    unsafe {
        let f: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(t.f(t.c.uav_target_create));
        f(object, format, width, height, 0, cpu & 0xFF, 0);
    }
    let object = object as usize;
    // SAFETY: the title's object and its texture, as the title reads them.
    unsafe {
        if get::<u64>(object + 0x10) != 0 {
            return 0;
        }
        if t.thread_id() == u64::MAX {
            return 0;
        }
        let texture = get::<usize>(get::<usize>(object) + 8);
        put::<u64>(object + 0x10, buffer_of(get::<usize>(texture + 0x20), Case::WaterTarget));
    }
    0
}

/// In place of `tex_water_targets_a_clear_cpu_q()` 0x145EBEA10: nothing. The title zeroes set A's ten targets through
/// their processor pointers once, when it has made them; those pointers are readback buffers, zeros until their first
/// copy.
extern "system" fn targets_a_clear() -> u64 {
    0
}

/// In place of `tex_water_query_item_create(item, layout)` 0x1429260E0: the item's two fields and two plain buffers
/// (+0, +0x18), its target and the target's texture at +0x288, as the title makes them; and the texture's readback
/// buffer, made here so that every dispatch into the target counts for its copy-backs.
extern "system" fn query_item_create(item: u64, layout: u64) -> u64 {
    let t = at();
    let at = item as usize;
    // SAFETY: the title's item in its making; its functions of two and of five arguments (the fifth a dword 0).
    unsafe {
        put::<u32>(at + 0x38, 0);
        put::<u32>(at + 0x30, 2);
        let buffer: extern "system" fn(u64, u64) -> u64 = std::mem::transmute(t.f(t.c.query_item_buffer));
        buffer(item, layout);
        buffer(item + 0x18, layout);
        let create: extern "system" fn(u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(t.f(t.c.uav_target_create_square));
        create(item + 0x278, 0x32, 0x40, 0, 0);
        let texture = get::<usize>(get::<usize>(at + 0x278) + 8);
        put::<u64>(at + 0x288, texture as u64);
        buffer_of(get::<usize>(texture + 0x20), Case::QueryTarget);
        texture as u64
    }
}

/// In place of the call of `tex_cpu_address_of_q(memory, resource)` at 0x141491356 in
/// `tex_water_query_readback_step_q` (state 3): the query target's readback buffer, which the step reads right after:
/// a read point.
extern "system" fn query_target(_memory: u64, resource: u64) -> u64 {
    let address = buffer_of(resource as usize, Case::QueryTarget);
    buffers::read_buffer(address as usize);
    address
}

/// In place of `gctx_copy_from_texture_memory_q(context, item)` 0x140979650: nothing when the item has no copy
/// destination (+0x50); else the context's list (begun if it has none), and in it the copy into the destination. A
/// block of the layer's gets the copy of the item's level (`buffers::item_copy`); any other destination, the title's
/// copy of the texture's memory (`CopyMemoryToMemoryX`, list vt+0x1F0, of the texture's GPU address, item+0x24
/// bytes).
extern "system" fn copy_from_texture(context: u64, item: u64) -> u64 {
    let t = at();
    let g = &t.g;
    let (context, item) = (context as usize, item as usize);
    // SAFETY: the title's context, item and list, as the title reads them; its functions of one argument and the
    // list's method of five.
    unsafe {
        let destination = get::<u64>(item + 0x50);
        if destination == 0 {
            return 0;
        }
        let mut list = get::<usize>(context + g.context_list);
        if list == 0 {
            t.call1(t.c.cmdlist_begin, (context + g.context_begin) as u64);
            list = get::<usize>(context + g.context_list);
        }
        if buffers::item_copy(list, destination as usize) {
            return 0;
        }
        let size = u64::from(get::<u32>(item + 0x24));
        let source = t.call1(t.c.gpu_address, get::<u64>(item + 0x30));
        let destination = get::<u64>(item + 0x50);
        let method: extern "system" fn(usize, u64, u64, u64, u32) -> u64 = std::mem::transmute(get::<usize>(get::<usize>(list) + 0x1F0));
        method(list, destination, source, size, 0);
    }
    0
}

/// In place of `tex_readback_item_free_copy_dest_q(item)` 0x141F79130: the item's copy destination (+0x50), if any,
/// freed and cleared; a block of the layer's goes back to it (`buffers::item_free`), any other to the title's
/// allocator.
extern "system" fn free_copy_dest(item: u64) -> u64 {
    let t = at();
    let item = item as usize;
    // SAFETY: the title's item; the title's function of one argument.
    unsafe {
        let destination = get::<u64>(item + 0x50);
        if destination != 0 {
            if !buffers::item_free(destination as usize) {
                t.call1(t.c.free, destination);
            }
            put::<u64>(item + 0x50, 0);
        }
    }
    0
}

/// For the pager's full mode (`pager_front` `readback_dest`): whether the item's texture (its resource object) is one
/// the card writes, which gets a block, with the texture half in place.
pub(crate) fn card_written(resource: usize) -> bool {
    PLACED.load(Ordering::Acquire) && buffers::card_written(resource)
}

/// Whether an item of a card-written texture was said.
static ITEM_SAID: AtomicBool = AtomicBool::new(false);

/// For the pager's full mode (`pager_front` `readback_dest`): an item over a texture the card writes (its resource
/// object `resource`), the title's `layout` object (the getter) made for the item's description in the plain layout.
/// Its block of the item's level at the item's row pitch (+0x58), as large as the layout says the item is (layout
/// vt+56), is the copy's destination (+0x50) and the processor's source (+0x18); +0x24 the layout's size. The layout's
/// offset of the element at (0, 1, 0) (vt+16) must be the pitch: said once if not. Returns the size.
///
/// # Safety
/// `item` is the title's readback item in its making, `layout` the getter just made for it.
pub(crate) unsafe fn item_block(item: usize, resource: usize, layout: usize) -> u64 {
    if layout == 0 {
        stop("no block for a readback item of a texture the card writes", "the title made no layout for its description");
    }
    // SAFETY: by the caller: the item's fields and the layout's methods.
    unsafe {
        let methods = get::<usize>(layout);
        let size: extern "system" fn(usize) -> u64 = std::mem::transmute(get::<usize>(methods + 56));
        let offset: extern "system" fn(usize, u32, u32, u32, u32) -> u64 = std::mem::transmute(get::<usize>(methods + 16));
        let pitch = get::<u32>(item + 0x58);
        let layout_size = size(layout) & 0xFFFF_FFFF;
        let row = offset(layout, 0, 1, 0, 0);
        if row != u64::from(pitch) {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "copy-back (VICTORY_COPYBACK): a readback item's plain layout has rows {row} bytes apart, its pitch is \
                     {pitch}; its reader finds texels where the block does not hold them"
                );
            }
        }
        let level = get::<u32>(item + 0x40);
        let slice = get::<u32>(item + 0x44);
        let rows = u64::from(get::<u32>(item + 0x24));
        let want = layout_size.max(rows) as u32;
        let block = match buffers::item_block(resource, level, slice, pitch, want) {
            Ok(block) => block as u64,
            Err(why) => stop("no block for a readback item of a texture the card writes", why),
        };
        put::<u64>(item + 0x50, block);
        put::<u64>(item + 0x18, block);
        put::<u32>(item + 0x24, layout_size as u32);
        if !ITEM_SAID.swap(true, Ordering::Relaxed) {
            tracing::debug!(
                "copy-back (VICTORY_COPYBACK): the first readback item of a texture the card writes: {}x{} format {:#x} \
                 level {level}, pitch {pitch}, {layout_size} bytes, in a block of the layer's",
                get::<u16>(item + 8),
                get::<u16>(item + 0xA),
                get::<u8>(item + 0xF),
            );
        }
        layout_size
    }
}

// ----- The read points -----

/// The samplers as they were.
static REGION_SAMPLE: AtomicUsize = AtomicUsize::new(0);
static SET_B_SAMPLE: AtomicUsize = AtomicUsize::new(0);
static SET_A_SAMPLE: AtomicUsize = AtomicUsize::new(0);

/// In place of `tex_water_region_map_sample_q(query, out, xy)`: the query's views' buffers (the count at query+12, the
/// addresses at +24 and +120, 32 bytes apart) brought up to date, then the sampler as it was.
extern "system" fn region_sampled(query: u64, out: u64, xy: u64, d: u64) -> u64 {
    if query != 0 {
        let q = query as usize;
        // SAFETY: the title's query, which the sampler reads.
        let views = unsafe { get::<u32>(q + 12) }.min(3) as usize;
        for k in 0..views {
            for at in [24, 120] {
                // SAFETY: as above.
                buffers::read_buffer(unsafe { get::<usize>(q + at + 32 * k) });
            }
        }
    }
    // SAFETY: the function as it was; the fourth register is passed as found.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(REGION_SAMPLE.load(Ordering::Acquire)) };
    original(query, out, xy, d)
}

/// In place of `tex_water_set_b_sample_cpu(kind, cells, count, out)`: the ring slot it reads, `(slot + 1) % 3`, as the
/// function picks it (kind 1, both records of the slot; a kind past 1 reads as 2), its targets' buffers brought up to
/// date, then the sampler as it was.
extern "system" fn set_b_sampled(kind: u64, cells: u64, count: u64, out: u64) -> u64 {
    let t = at();
    let b = table::SET_B;
    // SAFETY: the title's globals in its mapped image; the records' pointers are 8-byte fields.
    unsafe {
        let slot = (get::<u32>(t.g(b.slot)) as usize + 1) % 3;
        let (first, stride, records) = b.kinds[(kind as u32).min(2) as usize];
        for r in 0..records {
            let record = t.g(first) + slot * stride + r * b.record;
            for p in b.pointers {
                buffers::read_buffer(get::<usize>(record + p));
            }
        }
    }
    // SAFETY: the function as it was, which takes the four arguments.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(SET_B_SAMPLE.load(Ordering::Acquire)) };
    original(kind, cells, count, out)
}

/// In place of `tex_water_query_sample_set_a_q(entry, xy, out, out)`: the set A targets whose processor pointers the
/// entry holds brought up to date, then the sampler as it was.
extern "system" fn set_a_sampled(entry: u64, xy: u64, a: u64, b: u64) -> u64 {
    if entry != 0 {
        for p in table::SET_A_POINTERS {
            // SAFETY: the title's query entry, which the function reads.
            buffers::read_buffer(unsafe { get::<usize>(entry as usize + p) });
        }
    }
    // SAFETY: as above.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(SET_A_SAMPLE.load(Ordering::Acquire)) };
    original(entry, xy, a, b)
}

/// The texture half's group: the seven functions replaced, the query step's call aimed at the layer, the three
/// samplers detoured as read points, in victory-loader `copyback::texture_half`'s order.
fn texture_half() -> Vec<(&'static str, Hook<'static>)> {
    let h = |f: *const ()| f as usize;
    let handlers: [usize; 11] = [
        h(query_item_create as *const ()),
        h(view_init as *const ()),
        h(views_setup as *const ()),
        h(target_create as *const ()),
        h(targets_a_clear as *const ()),
        h(copy_from_texture as *const ()),
        h(free_copy_dest as *const ()),
        h(query_target as *const ()),
        h(region_sampled as *const ()),
        h(set_b_sampled as *const ()),
        h(set_a_sampled as *const ()),
    ];
    let originals = [&REGION_SAMPLE, &SET_B_SAMPLE, &SET_A_SAMPLE];
    table::texture_half()
        .into_iter()
        .zip(handlers)
        .enumerate()
        .map(|(i, ((name, site), handler))| {
            let hook = match i {
                0..=6 => Hook::Replace { site, handler },
                7 => Hook::Call { site, handler },
                _ => Hook::Detour { site, handler, original: originals[i - 8] },
            };
            (name, hook)
        })
        .collect()
}

/// The launcher's install of the part: the texture half placed in the image of `size` bytes at `base`, whole or not at
/// all; `finals_placed`: whether the finals group, through which the readback objects are told, is in place. Says
/// which half is on.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize, finals_placed: bool) {
    if finals_placed {
        tracing::info!(
            "copy-back (VICTORY_COPYBACK): the readback rings' buffers are the card's from their creation and copied back \
             at the title's read locks"
        );
    } else {
        tracing::warn!(
            "copy-back (VICTORY_COPYBACK): the finals group, which tells the readback objects, is not in place; they go \
             the tracked path's way, as before"
        );
    }
    let _ = AT.set(At { c: CALLS, g: GLOBALS, base });
    // SAFETY: by the caller; each handler has its function's signature and does what the title's callers rely on.
    match unsafe { victory_loader::detour::place_all(base, size, &texture_half()) } {
        Ok(()) => {
            PLACED.store(true, Ordering::Release);
            tracing::info!(
                "copy-back (VICTORY_COPYBACK): the water's textures and the readback items over textures the card writes \
                 read readback buffers of the layer's, brought up to date at the title's reads on the copy queue (build {})",
                victory_loader::pager::BUILD
            );
        }
        Err(refused) => tracing::warn!(
            "copy-back (VICTORY_COPYBACK): the texture half not placed, nothing of it is ({refused}); those textures go \
             the tracked path's way (texback), as before"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The group is the loader's texture half in its order, each hook of the kind its site is for: the seven
    /// replacements, the call, the three detours.
    #[test]
    fn the_texture_half_is_placed_as_the_table_says() {
        let half = texture_half();
        assert_eq!(half.len(), table::texture_half().len());
        for (i, ((name, hook), (table_name, site))) in half.iter().zip(table::texture_half()).enumerate() {
            assert_eq!(*name, table_name);
            assert_eq!(hook.span(), (site.at, site.len, site.hash), "{name}");
            let kind = match hook {
                Hook::Replace { .. } => 0,
                Hook::Call { .. } => 1,
                Hook::Detour { .. } => 2,
                Hook::Patch(_) => 3,
            };
            assert_eq!(kind, [0, 0, 0, 0, 0, 0, 0, 1, 2, 2, 2][i], "{name}");
            assert_eq!(hook.well_formed(), Ok(()), "{name}");
        }
    }
}
