//! The title's buffer creation, lock, unlock and releases, and the makers of its buffer rings, handed to the layer
//! for the final copy classes (`VICTORY_FINALS=1`, `VICTORY_BUFOBJ=1`, `VICTORY_TAKEN_RINGS=1`, or `VICTORY_LARP=1`
//! for every part of the redesign, or `VICTORY_AB` naming `VICTORY_FINALS` or `VICTORY_BUFOBJ`; off without them:
//! the title as it is).
//!
//! Names, offsets, the bytes the hashes are of, and what each function means: the larp project's table of this
//! build (`larp-game/src/hooks.rs`, GPL-3.0, as this program is), whose front end detours or replaces the same
//! functions (`apps/larp/src/hooks.rs`, `pieces.rs`). larp replaces the creation and the lock whole, for its pager's
//! pieces as well; here both are detoured (`crate::detour`) and run as they were, the layer told before and after.
//! Every other function is detoured as larp detours it. None is changed: each runs as it was, through its detour,
//! with the four argument registers passed on as they came and its return value passed back.
//!
//! What the layer does with what it is told: victory-gpu `wcheap`, `bufobj` and `finals`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::detour::Site;

/// `gbuf_create_resource(buf, init) -> byte`: makes a buffer object's memory (its own allocation when `init` is null
/// or its +0x10 is 0, with `init`'s +0 source copied in), and the resource it wants. Three pushes are displaced.
pub const CREATE: Site = Site {
    at: 0x006_DC20,
    len: 5,
    hash: "d3054988057827112789262b7a10bc61c8c6ed72a3f6ef7ae7f4bfab90de3b1a",
    rip_relative: &[],
};

/// `tex_lock(lock) -> byte`: points the lock at a texture's or a buffer's memory. The ring's write lock ends in it.
/// Three pushes are displaced.
pub const LOCK: Site = Site {
    at: 0x512_1690,
    len: 6,
    hash: "3d55bbeaa91b99fa1f77dc3760e16341f2c05e8b8fa53ad4b9eae157f11b439a",
    rip_relative: &[],
};

/// `tex_unlock(lock)`: the end of every write window; called even when the lock failed (the caller zeroed the lock).
/// The lock kept in a register and the load of its unmap resource are displaced.
pub const UNLOCK: Site = Site {
    at: 0x4E8_ABE0,
    len: 7,
    hash: "e3a91d0ed54a32137e52c2d5aea7e10dd4e5830ca040c096cca8d33219bb0ef7",
    rip_relative: &[],
};

/// `gbuf_release_parts(parts)`: gives a buffer's memory back. A push and the frame's allocation are displaced.
pub const RELEASE_PARTS: Site = Site {
    at: 0x4FA_FE10,
    len: 5,
    hash: "688a4227070969424c75f0a25532a498f39eb0365a47f67325c97781706004ad",
    rip_relative: &[],
};

/// `gbuf_release(buf)`: what a buffer object's destructor calls; it passes the parts' release only memory the
/// buffer allocated, so a buffer on borrowed memory is named here only. A push and the frame's allocation.
pub const BUFFER_RELEASE: Site = Site {
    at: 0x4FA_FDB0,
    len: 5,
    hash: "b07f1ada0565de9768505b456c11e4ba0a1be7f38597cc865dae39e76e67e5bc",
    rip_relative: &[],
};

/// `gbuf_ring_fill(ring, flags, factory) -> byte`: makes a ring's two or three members, synchronously on the calling
/// thread; every buffer ring makes its members here. Three pushes.
pub const RING_FILL: Site = Site {
    at: 0x249_59D0,
    len: 6,
    hash: "63b37a95c5b17c7e2f2f46752825e4c239dfe56453201087e09a2e249c6d3219",
    rip_relative: &[],
};

/// The four makers of rings whose members are the GPU's (at most three arguments each): the shallow-water
/// simulation's two rings; the ray-tracing objects' instance rings; the three-member unordered-access ring maker;
/// and the maker of one more ring of three members with one caller.
pub const TAKEN_RINGS: [Site; 4] = [
    // Three pushes and the frame's allocation.
    Site {
        at: 0x5D1_58A0,
        len: 10,
        hash: "e929d9899d06ecbdc1429e144d8bfb36c27d85257e5d0a8e1c9ad44f6973aead",
        rip_relative: &[],
    },
    // Four pushes.
    Site { at: 0x22_C990, len: 8, hash: "e1eb1ca684404cc7b0f3385d7725c2675f6f0af8917f757a7fdd72b02d6777b5", rip_relative: &[] },
    // Three pushes and the frame's allocation.
    Site { at: 0x15E_1170, len: 7, hash: "493c52c88c46613c0026852e1add35d01b5800a61bbfdfd5dbc0b6c09e7794be", rip_relative: &[] },
    Site { at: 0xCB_C970, len: 7, hash: "b23568da02fd5d3d0eee444a41f3293e73635273e806f9b736ec7756e4dbda32", rip_relative: &[] },
];

/// The maker of the rec64 ring, whose members are buffer objects despite their copy-destination bind (no
/// argument). Two pushes and the frame's allocation.
pub const OBJECT_RINGS: [Site; 1] =
    [Site { at: 0xCB_BFE0, len: 6, hash: "80ac496f0659772fff2da8aed9f4614697f5befc9cee8b195f29990487e0fb66", rip_relative: &[] }];

/// Where the layer is told (victory-gpu `wcheap`): plain addresses of the title's objects, read there.
#[derive(Clone, Copy)]
pub struct Sinks {
    /// The creation at `buf` with `init` is about to run (`None`) or returned (`Some(ok)`).
    pub create: unsafe fn(buf: usize, init: usize, done: Option<bool>),
    /// The lock at `lock` succeeded.
    pub locked: unsafe fn(lock: usize),
    /// The unlock of `lock` is about to run.
    pub unlocking: unsafe fn(lock: usize),
    /// The parts at `parts` are about to be given back.
    pub parts_released: unsafe fn(parts: usize),
    /// The buffer object at `buf` is about to be released.
    pub buffer_releasing: unsafe fn(buf: usize),
    /// The ring fill, a maker of taken rings, the rec64 ring's maker begins (`true`) or ends on this thread.
    pub ring_filling: fn(bool),
    pub taken_rings_making: fn(bool),
    pub object_rings_making: fn(bool),
}

static SINKS: OnceLock<Sinks> = OnceLock::new();

/// What to call for each function as it was, by [`Hook`].
static ORIGINAL: [AtomicUsize; HOOKS] = [const { AtomicUsize::new(0) }; HOOKS];

/// The functions hooked, in the order they are placed: the ends first (a release, an unlock, a lock), then the ring
/// fill and the ring makers, the creation last. Without the creation nothing is made final at a creation and nothing
/// is taken; without the ring fill the creation is not placed (a ring member could not be told from a buffer the GPU
/// is given).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Hook {
    ReleaseParts = 0,
    BufferRelease,
    Unlock,
    Lock,
    RingFill,
    Taken0,
    Taken1,
    Taken2,
    Taken3,
    Object0,
    Create,
}

const HOOKS: usize = 11;

/// The order, each with its site, its handler and whether a failure stops the rest (a ring maker's leaves its rings'
/// members as every other ring's).
fn plan() -> [(Hook, &'static Site, usize, bool); HOOKS] {
    [
        (Hook::ReleaseParts, &RELEASE_PARTS, parts_released as *const () as usize, true),
        (Hook::BufferRelease, &BUFFER_RELEASE, buffer_released as *const () as usize, true),
        (Hook::Unlock, &UNLOCK, unlocked as *const () as usize, true),
        (Hook::Lock, &LOCK, locked as *const () as usize, true),
        (Hook::RingFill, &RING_FILL, ring_filled as *const () as usize, true),
        (Hook::Taken0, &TAKEN_RINGS[0], taken_rings::<{ Hook::Taken0 as usize }> as *const () as usize, false),
        (Hook::Taken1, &TAKEN_RINGS[1], taken_rings::<{ Hook::Taken1 as usize }> as *const () as usize, false),
        (Hook::Taken2, &TAKEN_RINGS[2], taken_rings::<{ Hook::Taken2 as usize }> as *const () as usize, false),
        (Hook::Taken3, &TAKEN_RINGS[3], taken_rings::<{ Hook::Taken3 as usize }> as *const () as usize, false),
        (Hook::Object0, &OBJECT_RINGS[0], object_rings::<{ Hook::Object0 as usize }> as *const () as usize, false),
        (Hook::Create, &CREATE, created as *const () as usize, true),
    ]
}

/// Whether the hooks are to be placed, from the values of `VICTORY_FINALS`, `VICTORY_BUFOBJ`, `VICTORY_TAKEN_RINGS`,
/// `VICTORY_LARP`, `VICTORY_ARCH` and `VICTORY_AB`: any of the three parts on (`victory_core::arch::part`: its own `1`
/// or `0`, then `VICTORY_LARP=1`, then `VICTORY_ARCH=new`; the group serves all three classes), or the A/B turning
/// `VICTORY_FINALS` or `VICTORY_BUFOBJ` (they
/// need the hooks in place to be turned on and off). `VICTORY_TAKEN_RINGS` is read once and is not turned by the
/// A/B: a buffer's copy is the card's only from its creation to its release.
pub fn wanted_from(
    finals: Option<&str>,
    bufobj: Option<&str>,
    taken: Option<&str>,
    larp: Option<&str>,
    ab: Option<&str>,
    arch: victory_core::arch::Arch,
) -> bool {
    let turned = ab.is_some_and(|ab| {
        ab.split(',').skip(1).map(str::trim).any(|s| s == "VICTORY_FINALS" || s == "VICTORY_BUFOBJ")
    });
    let larp = larp.map(str::trim) == Some("1");
    // (Each part by the architecture it follows: the taken rings are left out of `new`, `victory_core::arch::OUT_OF_NEW`.)
    let on = |name: &str, v: Option<&str>| {
        victory_core::arch::part_from(v.map(str::trim).map(std::ffi::OsStr::new), larp, victory_core::arch::arch_for(name, arch), true)
    };
    on("VICTORY_FINALS", finals) || on("VICTORY_BUFOBJ", bufobj) || on("VICTORY_TAKEN_RINGS", taken) || turned
}

/// Whether the hooks are to be placed (the switches read once).
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        wanted_from(
            var("VICTORY_FINALS").as_deref(),
            var("VICTORY_BUFOBJ").as_deref(),
            var("VICTORY_TAKEN_RINGS").as_deref(),
            var("VICTORY_LARP").as_deref(),
            var("VICTORY_AB").as_deref(),
            victory_core::arch::arch(),
        )
    })
}

type Four = extern "system" fn(u64, u64, u64, u64) -> u64;

/// The function `hook` as it was.
fn original(hook: usize) -> Four {
    // SAFETY: placed with the detour before the first call can reach a handler; every hooked function takes at most
    // four integer arguments, passed on in their registers.
    unsafe { std::mem::transmute::<usize, Four>(ORIGINAL[hook].load(Ordering::Acquire)) }
}

/// In place of the creation: told before, run, told after (its result is a byte).
extern "system" fn created(buf: u64, init: u64, c: u64, d: u64) -> u64 {
    let sinks = SINKS.get();
    if let Some(s) = sinks {
        // SAFETY: the buffer and initial data the title passed, alive for this call.
        unsafe { (s.create)(buf as usize, init as usize, None) };
    }
    let result = original(Hook::Create as usize)(buf, init, c, d);
    if let Some(s) = sinks {
        // SAFETY: as above.
        unsafe { (s.create)(buf as usize, init as usize, Some(result & 0xff != 0)) };
    }
    result
}

/// In place of the lock: run, then told if it succeeded (its result is a byte).
extern "system" fn locked(lock: u64, b: u64, c: u64, d: u64) -> u64 {
    let result = original(Hook::Lock as usize)(lock, b, c, d);
    if result & 0xff != 0
        && let Some(s) = SINKS.get()
    {
        // SAFETY: the lock the title passed and its resource, alive for this call.
        unsafe { (s.locked)(lock as usize) };
    }
    result
}

/// In place of the unlock: told, then run.
extern "system" fn unlocked(lock: u64, b: u64, c: u64, d: u64) -> u64 {
    if let Some(s) = SINKS.get() {
        // SAFETY: as above.
        unsafe { (s.unlocking)(lock as usize) };
    }
    original(Hook::Unlock as usize)(lock, b, c, d)
}

/// In place of the parts' release: told, then run.
extern "system" fn parts_released(parts: u64, b: u64, c: u64, d: u64) -> u64 {
    if let Some(s) = SINKS.get() {
        // SAFETY: the record the title passed, alive for this call.
        unsafe { (s.parts_released)(parts as usize) };
    }
    original(Hook::ReleaseParts as usize)(parts, b, c, d)
}

/// In place of a buffer object's release: told, then run.
extern "system" fn buffer_released(buf: u64, b: u64, c: u64, d: u64) -> u64 {
    if let Some(s) = SINKS.get() {
        // SAFETY: the buffer object the title passed, alive for this call.
        unsafe { (s.buffer_releasing)(buf as usize) };
    }
    original(Hook::BufferRelease as usize)(buf, b, c, d)
}

/// Runs `hook` as it was between `tell(true)` and `tell(false)`.
fn around(hook: Hook, tell: Option<fn(bool)>, a: u64, b: u64, c: u64, d: u64) -> u64 {
    if let Some(tell) = tell {
        tell(true);
    }
    let result = original(hook as usize)(a, b, c, d);
    if let Some(tell) = tell {
        tell(false);
    }
    result
}

/// In place of the ring fill: the buffers made while it runs on this thread are ring members.
extern "system" fn ring_filled(a: u64, b: u64, c: u64, d: u64) -> u64 {
    around(Hook::RingFill, SINKS.get().map(|s| s.ring_filling), a, b, c, d)
}

/// In place of taken-ring maker `N` (by [`Hook`]): the ring members made while it runs on this thread are the GPU's.
extern "system" fn taken_rings<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let tell = SINKS.get().map(|s| s.taken_rings_making);
    if let Some(tell) = tell {
        tell(true);
    }
    let result = original(N)(a, b, c, d);
    if let Some(tell) = tell {
        tell(false);
    }
    result
}

/// In place of object-ring maker `N` (by [`Hook`]): the ring members made while it runs on this thread are buffer
/// objects.
extern "system" fn object_rings<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let tell = SINKS.get().map(|s| s.object_rings_making);
    if let Some(tell) = tell {
        tell(true);
    }
    let result = original(N)(a, b, c, d);
    if let Some(tell) = tell {
        tell(false);
    }
    result
}

/// What [`install`] placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Hooks placed, of [`HOOKS`].
    pub hooks: usize,
    /// Whether the creation is among them (without it nothing is final at a creation and nothing is taken).
    pub creation: bool,
}

/// The hooks to place: all of [`plan`], or, when another group owns the title's creation and lock (`elsewhere`: the
/// pager group replaces both whole, victory-hle `pieces_front`, and tells `sinks.create` and `sinks.locked` from its
/// replacements), all but those two.
fn plan_for(elsewhere: bool) -> Vec<(Hook, &'static Site, usize, bool)> {
    plan().into_iter().filter(|(hook, ..)| !elsewhere || !matches!(hook, Hook::Create | Hook::Lock)).collect()
}

/// Hooks the functions of the table in the image of `size` bytes at `base`, each through the bytes its hash names,
/// all checked before any is written, and tells `sinks` what they say. With `creation_and_lock_elsewhere` (the pager
/// group placed: it replaced both), those two are left to it. Says in the log what became of them.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(
    base: usize,
    size: usize,
    sinks: Sinks,
    creation_and_lock_elsewhere: bool,
) -> Result<Placed, crate::detour::Error> {
    let plan = plan_for(creation_and_lock_elsewhere);
    for (_, site, _, _) in &plan {
        // SAFETY: by the caller.
        if let Err(why) = unsafe { crate::detour::displaced(base, size, site) } {
            tracing::warn!(%why, at = format_args!("{:#x}", site.at), "finals: the title's buffer functions not hooked (none is); host copies as before");
            return Err(why);
        }
    }
    let _ = SINKS.set(sinks);
    // (Told from the pager group's replacement when it owns the creation.)
    let mut placed = Placed { hooks: 0, creation: creation_and_lock_elsewhere };
    for (hook, site, handler, needed) in plan {
        // SAFETY: by the caller; the site's bytes were checked above and the handlers take the functions'
        // arguments (at most four integers each).
        match unsafe { crate::detour::detour(base, size, site, handler, &ORIGINAL[hook as usize]) } {
            Ok(()) => {
                placed.hooks += 1;
                placed.creation |= hook == Hook::Create;
            }
            Err(why) if needed => {
                tracing::warn!(%why, ?hook, "finals: a hook of the title's buffer functions not placed; the rest after it neither");
                break;
            }
            Err(why) => tracing::warn!(%why, ?hook, "finals: a ring maker not hooked: its rings' members are as every other ring's"),
        }
    }
    tracing::info!(
        hooks = placed.hooks,
        of = HOOKS,
        creation = placed.creation,
        "finals: the title's buffer creation, lock, unlock, releases and ring makers hooked (larp port)"
    );
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hooks_go_in_only_when_a_switch_or_the_ab_asks() {
        use victory_core::arch::Arch;
        assert!(!wanted_from(None, None, None, None, None, Arch::Old), "off by default: the title as it is");
        for v in ["", "0", "yes", "2"] {
            assert!(!wanted_from(Some(v), Some(v), Some(v), Some(v), None, Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), None, None, None, None, Arch::Old));
        assert!(wanted_from(None, Some(" 1"), None, None, None, Arch::Old));
        assert!(wanted_from(None, None, Some("1"), None, None, Arch::Old));
        assert!(wanted_from(None, None, None, Some("1"), None, Arch::Old), "VICTORY_LARP=1: every part");
        assert!(wanted_from(None, None, None, None, Some("10,VICTORY_FINALS"), Arch::Old));
        assert!(wanted_from(None, None, None, None, Some("10, VICTORY_ROOT_SIZES ,VICTORY_BUFOBJ"), Arch::Old));
        assert!(!wanted_from(None, None, None, None, Some("10,VICTORY_TAKEN_RINGS"), Arch::Old), "not turned by the A/B");
        assert!(!wanted_from(None, None, None, None, Some("VICTORY_FINALS"), Arch::Old), "the first field is the seconds");
        assert!(wanted_from(None, None, None, None, None, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("0"), Some("0"), None, None, None, Arch::New), "the taken rings are out of new (Session X5)");
        assert!(wanted_from(Some("0"), Some("0"), Some("1"), None, None, Arch::New), "on by their own row");
        assert!(
            wanted_from(Some("0"), None, None, Some("1"), None, Arch::Old),
            "VICTORY_LARP=1 with finals 0: the other two classes still want the group"
        );
        assert!(
            !wanted_from(Some("0"), Some("0"), Some("0"), Some("1"), None, Arch::New),
            "all three parts 0: no group, whatever VICTORY_LARP and VICTORY_ARCH say"
        );
    }

    /// Every site can be detoured as written, holds a hash only, and lies apart from the others.
    #[test]
    fn the_sites_are_well_formed_and_apart() {
        let plan = plan();
        assert_eq!(plan.len(), HOOKS);
        for (i, (hook, site, handler, _)) in plan.iter().enumerate() {
            assert_eq!(*hook as usize, i, "the table follows the order");
            assert_eq!(crate::detour::well_formed(site), Ok(()), "{hook:?}");
            assert_ne!(*handler, 0);
            for (other, o, _, _) in &plan[i + 1..] {
                assert!(site.at + site.len <= o.at || o.at + o.len <= site.at, "{hook:?} and {other:?} overlap");
                assert_ne!(site.hash, o.hash, "{hook:?} and {other:?}");
            }
        }
        // The creation goes last, after the ring fill it needs.
        assert_eq!(plan[HOOKS - 1].0, Hook::Create);
        assert!(plan.iter().position(|p| p.0 == Hook::RingFill).unwrap() < HOOKS - 1);
    }

    /// Every group of title hooks that can be placed together (`VICTORY_LARP=1` places them all) writes title code
    /// nowhere another writes: with the pager group placed (it owns the creation, the lock and the root view setters,
    /// so this group and the root sizes leave them) and without it. The flush hook's site is in both.
    #[test]
    fn no_two_groups_placed_together_write_the_same_bytes() {
        fn spans(pager: bool) -> Vec<(usize, usize, String)> {
            let mut v: Vec<(usize, usize, String)> = Vec::new();
            let mut site = |s: &Site, name: String| v.push((s.at, s.at + s.len, name));
            for (hook, s, ..) in plan_for(pager) {
                site(s, format!("finals {hook:?}"));
            }
            for (i, s) in crate::heap_events::TABLE.sites.iter().enumerate() {
                site(s, format!("heap events {i}"));
            }
            site(
                &Site { at: crate::flush_hook::SITES[0].at, len: crate::flush_hook::SITES[0].len, hash: "", rip_relative: &[] },
                "flush hook".into(),
            );
            if pager {
                // (The group's full mode, build plan part A3: its own sites and the readback's destination.)
                for (name, s) in crate::pager::full_sites() {
                    site(s, format!("pager {name}"));
                }
            } else {
                site(&crate::root_sizes::GRAPHICS.site, "root sizes graphics".into());
                site(&crate::root_sizes::COMPUTE.site, "root sizes compute".into());
            }
            // The build plan's groups (parts B1, A3, A4), placed after these; empty until each lands.
            let planned = [("tables", crate::tables::sites()), ("textures", crate::textures::sites()), ("copyback", crate::copyback::sites())];
            for (group, sites) in planned {
                for (name, s) in sites {
                    site(s, format!("{group} {name}"));
                }
            }
            let patches = crate::heap_events::ALIGNMENTS.iter().map(|p| (p, "heap events alignment"));
            let loads = crate::pager::LOADS.iter().filter(|_| pager).map(|p| (p, "pager load"));
            for (p, name) in patches.chain(loads) {
                v.push((p.at, p.at + p.len, format!("{name} {:#x}", p.at)));
            }
            v
        }
        for pager in [false, true] {
            let mut v = spans(pager);
            assert!(v.len() > 30, "the groups' sites are all there ({})", v.len());
            v.sort();
            for pair in v.windows(2) {
                assert!(pair[0].1 <= pair[1].0, "pager {pager}: {} and {} overlap", pair[0].2, pair[1].2);
            }
        }
        // The negative control: with the pager placed and this group not leaving the creation and the lock to it,
        // they meet.
        let mut v: Vec<(usize, usize)> = plan_for(false).iter().map(|(_, s, ..)| (s.at, s.at + s.len)).collect();
        v.extend(crate::pager::sites().iter().map(|(_, s)| (s.at, s.at + s.len)));
        v.sort();
        assert!(v.windows(2).any(|w| w[0].1 > w[1].0));
    }

    /// With the pager group placed (it replaced the creation and the lock whole), those two are left out and the
    /// rest kept in order; without it, the whole plan.
    #[test]
    fn the_creation_and_the_lock_are_left_to_the_pager_group_when_it_owns_them() {
        let all = plan_for(false);
        assert_eq!(all.len(), HOOKS);
        let rest = plan_for(true);
        assert_eq!(rest.len(), HOOKS - 2);
        assert!(rest.iter().all(|(hook, ..)| !matches!(hook, Hook::Create | Hook::Lock)));
        let order: Vec<Hook> = all.iter().map(|p| p.0).filter(|h| !matches!(h, Hook::Create | Hook::Lock)).collect();
        assert_eq!(rest.iter().map(|p| p.0).collect::<Vec<_>>(), order);
    }

    thread_local! {
        static TOLD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn tell(what: String) {
        TOLD.with(|t| t.borrow_mut().push(what));
    }
    unsafe fn create(buf: usize, init: usize, done: Option<bool>) {
        tell(format!("create {buf:#x} {init:#x} {done:?}"));
    }
    unsafe fn lock(lock: usize) {
        tell(format!("lock {lock:#x}"));
    }
    unsafe fn unlock(lock: usize) {
        tell(format!("unlock {lock:#x}"));
    }
    unsafe fn parts(parts: usize) {
        tell(format!("parts {parts:#x}"));
    }
    unsafe fn buffer(buf: usize) {
        tell(format!("buffer {buf:#x}"));
    }
    fn fill(entering: bool) {
        tell(format!("fill {entering}"));
    }
    fn taken(entering: bool) {
        tell(format!("taken {entering}"));
    }
    fn object(entering: bool) {
        tell(format!("object {entering}"));
    }

    /// A stand-in of a title function: returns its first argument plus its fourth, and says it ran.
    extern "system" fn stand_in(a: u64, _: u64, _: u64, d: u64) -> u64 {
        tell(format!("ran {a:#x}"));
        a + d
    }

    /// The handlers run each function as it was, pass its result back, and tell the layer before or after it as the
    /// function's meaning asks: the creation both, the lock after it only if it succeeded, the unlock and the
    /// releases before, the ring makers around.
    #[test]
    fn the_handlers_run_the_functions_and_tell_the_layer_in_order() {
        for o in &ORIGINAL {
            o.store(stand_in as *const () as usize, Ordering::Release);
        }
        let _ = SINKS.set(Sinks {
            create,
            locked: lock,
            unlocking: unlock,
            parts_released: parts,
            buffer_releasing: buffer,
            ring_filling: fill,
            taken_rings_making: taken,
            object_rings_making: object,
        });
        let take = || TOLD.with(|t| std::mem::take(&mut *t.borrow_mut()));
        assert_eq!(created(0x100, 0x200, 0, 1), 0x101);
        assert_eq!(take(), ["create 0x100 0x200 None", "ran 0x100", "create 0x100 0x200 Some(true)"]);
        assert_eq!(created(0x1ff, 0, 0, 1), 0x200, "a result whose byte is 0 is a failure");
        assert_eq!(take(), ["create 0x1ff 0x0 None", "ran 0x1ff", "create 0x1ff 0x0 Some(false)"]);
        assert_eq!(locked(0x301, 0, 0, 0), 0x301);
        assert_eq!(take(), ["ran 0x301", "lock 0x301"]);
        assert_eq!(locked(0x400, 0, 0, 0), 0x400);
        assert_eq!(take(), ["ran 0x400"], "a lock that failed (its byte 0) is not told");
        assert_eq!(unlocked(0x500, 0, 0, 7), 0x507);
        assert_eq!(take(), ["unlock 0x500", "ran 0x500"]);
        parts_released(0x600, 0, 0, 0);
        buffer_released(0x700, 0, 0, 0);
        assert_eq!(take(), ["parts 0x600", "ran 0x600", "buffer 0x700", "ran 0x700"]);
        assert_eq!(ring_filled(1, 2, 3, 4), 5);
        taken_rings::<{ Hook::Taken2 as usize }>(2, 0, 0, 0);
        object_rings::<{ Hook::Object0 as usize }>(3, 0, 0, 0);
        assert_eq!(
            take(),
            ["fill true", "ran 0x1", "fill false", "taken true", "ran 0x2", "taken false", "object true", "ran 0x3", "object false"]
        );
    }
}
