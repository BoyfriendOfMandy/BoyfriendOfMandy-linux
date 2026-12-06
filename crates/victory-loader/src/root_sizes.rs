//! The sizes of root shader resource views, from the engine's own setters
//! (`VICTORY_ROOT_SIZES=1`, or `VICTORY_LARP=1` for every part of the
//! redesign, or `VICTORY_AB` naming `VICTORY_ROOT_SIZES`; off without them:
//! the title as it is).
//!
//! The title binds a root view by address alone, so the layer takes all
//! that is left of the view's copy from there and brings that up to date
//! for every bind (victory-gpu `draw.rs`, `root_srv_table`). Session T
//! measured about 95 % of those bytes never read. The engine knows each
//! view's size: its two setters of a root shader resource view, one for the
//! graphics recording context and one for the compute one, store the
//! address and the size side by side in that context before the bind
//! (names, offsets and where the size lies from the larp project's table of
//! this build, `larp-game/src/hooks.rs`, GPL-3.0).
//!
//! Neither setter is replaced: each runs as it was, through a detour
//! (`crate::detour`), and the address and size it stored are then read
//! back from the context and handed on (victory-gpu `rootsize`), where the
//! next root shader resource view bind of that kind on that thread takes
//! the size if it binds that very address. The address read back is the one
//! the engine will bind, whatever the setter did to it on the way in.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::detour::Site;

/// One of the engine's setters: where it is, and where in the recording
/// context it stores the view's address (a qword) and its size (a dword).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setter {
    pub site: Site,
    pub address_at: usize,
    pub size_at: usize,
}

/// The graphics setter of build b99f876b74d4a77f03af5f878223b27b (1.0.2.1):
/// three pushes and the frame's allocation are displaced.
pub const GRAPHICS: Setter = Setter {
    site: Site {
        at: 0x4f8_0240,
        len: 7,
        hash: "b5f350944d522a7931d90ccf29586793029e98b63a69dbac975909953924a23d",
        rip_relative: &[],
    },
    address_at: 0xDA40,
    size_at: 0xDA60,
};

/// The compute setter of the same build: one RIP-relative load is displaced.
pub const COMPUTE: Setter = Setter {
    site: Site {
        at: 0x248_ff90,
        len: 7,
        hash: "df8acbc140f53365fac658dd7f983971d0990da53981b530033709ab93164a8c",
        rip_relative: &[3],
    },
    address_at: 0xDAC0,
    size_at: 0xDAE0,
};

/// What to call for each setter as it was: graphics, then compute.
static ORIGINAL: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
/// Where what a setter stored goes: `fn(compute, address, size)`.
static SINK: AtomicUsize = AtomicUsize::new(0);

/// Whether the setters are to be hooked, from the values of `VICTORY_ROOT_SIZES`, `VICTORY_LARP`, `VICTORY_ARCH`
/// (`victory_core::arch::part`: the part's own `1` or `0`, then `VICTORY_LARP=1`, then `VICTORY_ARCH=new`) and
/// `VICTORY_AB`: the part on, or the A/B turning `VICTORY_ROOT_SIZES` (it needs the hooks in place to turn the sizes
/// on and off).
pub fn wanted_from(
    root_sizes: Option<&str>,
    larp: Option<&str>,
    ab: Option<&str>,
    arch: victory_core::arch::Arch,
) -> bool {
    let turned = ab.is_some_and(|ab| ab.split(',').skip(1).any(|s| s.trim() == "VICTORY_ROOT_SIZES"));
    let trimmed = root_sizes.map(str::trim).map(std::ffi::OsStr::new);
    victory_core::arch::part_from(trimmed, larp.map(str::trim) == Some("1"), arch, true) || turned
}

/// Whether the setters are to be hooked (the switches read once).
pub fn wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        wanted_from(
            var("VICTORY_ROOT_SIZES").as_deref(),
            var("VICTORY_LARP").as_deref(),
            var("VICTORY_AB").as_deref(),
            victory_core::arch::arch(),
        )
    })
}

/// What `setter` stored in the context at `context`: the view's address and
/// its size in bytes.
///
/// # Safety
/// `context` is a live recording context of the setter's kind.
pub unsafe fn stored(context: usize, setter: &Setter) -> (u64, u64) {
    // SAFETY: inside the context, by the caller.
    unsafe {
        let address = std::ptr::read_unaligned((context + setter.address_at) as *const u64);
        let size = std::ptr::read_unaligned((context + setter.size_at) as *const u32);
        (address, u64::from(size))
    }
}

/// Runs the setter of `kind` (0 graphics, 1 compute) as it was, then hands
/// on what it stored. All four argument registers pass through untouched.
fn through(kind: usize, setter: &Setter, context: usize, a: u64, b: u64, c: u64) -> u64 {
    // SAFETY: placed with the detour before the first call can reach here;
    // the setter's own signature.
    let original: extern "system" fn(usize, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(ORIGINAL[kind].load(Ordering::Acquire)) };
    let result = original(context, a, b, c);
    let sink = SINK.load(Ordering::Acquire);
    if sink != 0 && context != 0 {
        // SAFETY: set with the detours, a `fn(bool, u64, u64)`.
        let sink: fn(bool, u64, u64) = unsafe { std::mem::transmute(sink) };
        // SAFETY: the setter just wrote that context.
        let (address, size) = unsafe { stored(context, setter) };
        sink(kind == 1, address, size);
    }
    result
}

extern "system" fn graphics(context: usize, a: u64, b: u64, c: u64) -> u64 {
    through(0, &GRAPHICS, context, a, b, c)
}

extern "system" fn compute(context: usize, a: u64, b: u64, c: u64) -> u64 {
    through(1, &COMPUTE, context, a, b, c)
}

/// Hooks both setters in the image of `size` bytes at `base`, each through
/// the bytes its hash names, both checked before either is written, and
/// sends what they store to `sink(compute, address, size)`. Says in the log
/// what became of them.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize, sink: fn(bool, u64, u64)) -> Result<(), crate::detour::Error> {
    let done = (|| {
        for setter in [&GRAPHICS, &COMPUTE] {
            // SAFETY: by the caller.
            unsafe { crate::detour::displaced(base, size, &setter.site) }?;
        }
        SINK.store(sink as usize, Ordering::Release);
        let hooks = [graphics as *const () as usize, compute as *const () as usize];
        for (kind, setter) in [&GRAPHICS, &COMPUTE].into_iter().enumerate() {
            // SAFETY: by the caller; the site's bytes were checked above and
            // the handlers take the setters' arguments.
            unsafe { crate::detour::detour(base, size, &setter.site, hooks[kind], &ORIGINAL[kind]) }?;
        }
        Ok(())
    })();
    match &done {
        Ok(()) => tracing::info!("root sizes: the engine's two root view setters hooked; their sizes go with the binds"),
        Err(why) => tracing::warn!(%why, "root sizes: the engine's root view setters not hooked; root views as before"),
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_hooks_go_in_only_when_a_switch_or_the_ab_asks() {
        use victory_core::arch::Arch;
        assert!(!wanted_from(None, None, None, Arch::Old), "off by default: the title as it is");
        for v in ["", "0", "yes", "2"] {
            assert!(!wanted_from(Some(v), Some(v), None, Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), None, None, Arch::Old));
        assert!(wanted_from(Some(" 1 "), None, None, Arch::Old));
        assert!(wanted_from(None, Some("1"), None, Arch::Old), "VICTORY_LARP=1: every part");
        assert!(wanted_from(None, None, Some("10,VICTORY_ROOT_SIZES"), Arch::Old));
        assert!(wanted_from(None, None, Some("10, VICTORY_PAGE_ASK ,VICTORY_ROOT_SIZES"), Arch::Old));
        assert!(!wanted_from(None, None, Some("10,VICTORY_ROOT_SIZES_X"), Arch::Old));
        assert!(!wanted_from(None, None, Some("VICTORY_ROOT_SIZES"), Arch::Old), "the first field is the seconds");
        assert!(wanted_from(None, None, None, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("0"), Some("1"), None, Arch::New), "its own 0 wins over both");
        assert!(wanted_from(Some("0"), None, Some("10,VICTORY_ROOT_SIZES"), Arch::Old), "the A/B needs the hooks");
    }

    /// Both sites can be detoured as written, hold hashes only, and name
    /// fields of the context that do not overlap.
    #[test]
    fn the_sites_are_well_formed_and_the_fields_apart() {
        for setter in [GRAPHICS, COMPUTE] {
            assert_eq!(crate::detour::well_formed(&setter.site), Ok(()), "{setter:?}");
            assert!(setter.size_at >= setter.address_at + 8 || setter.address_at >= setter.size_at + 4);
        }
        assert_ne!(GRAPHICS.site.at, COMPUTE.site.at);
        assert_ne!(GRAPHICS.address_at, COMPUTE.address_at);
    }

    #[test]
    fn what_a_setter_stored_is_read_back_from_its_context() {
        let mut context = vec![0u8; 0x10000];
        let at = context.as_mut_ptr() as usize;
        context[GRAPHICS.address_at..GRAPHICS.address_at + 8].copy_from_slice(&0x1_2345_6780u64.to_le_bytes());
        // A qword whose high half is not the size's.
        context[GRAPHICS.size_at..GRAPHICS.size_at + 8].copy_from_slice(&0xdead_0000_0004_0100u64.to_le_bytes());
        // SAFETY: our buffer holds both fields.
        assert_eq!(unsafe { stored(at, &GRAPHICS) }, (0x1_2345_6780, 0x4_0100));
    }

    thread_local! {
        static TOLD: RefCell<Vec<(bool, u64, u64)>> = const { RefCell::new(Vec::new()) };
    }
    fn record(compute: bool, address: u64, size: u64) {
        TOLD.with(|t| t.borrow_mut().push((compute, address, size)));
    }

    /// A stand-in setter, as the engine's: stores a moved address and the
    /// size into the context, and returns the size.
    extern "system" fn stand_in(context: usize, address: u64, size: u64, fourth: u64) -> u64 {
        assert_eq!(fourth, 0x44, "the fourth register passes through");
        let setter = if address & 1 == 1 { &COMPUTE } else { &GRAPHICS };
        // SAFETY: the test's context buffer.
        unsafe {
            std::ptr::write_unaligned((context + setter.address_at) as *mut u64, address + 0x1000_0000);
            std::ptr::write_unaligned((context + setter.size_at) as *mut u32, size as u32);
        }
        size
    }

    /// The hooks run the setter as it was, return what it returned, and hand
    /// on the address it stored (not the one it was given) with its size.
    #[test]
    fn a_hook_runs_the_setter_then_hands_on_what_it_stored() {
        ORIGINAL[0].store(stand_in as *const () as usize, Ordering::Release);
        ORIGINAL[1].store(stand_in as *const () as usize, Ordering::Release);
        SINK.store(record as *const () as usize, Ordering::Release);
        let mut context = vec![0u8; 0x10000];
        let at = context.as_mut_ptr() as usize;
        assert_eq!(graphics(at, 0x2000, 0x300, 0x44), 0x300);
        assert_eq!(compute(at, 0x4001, 0x50, 0x44), 0x50);
        assert_eq!(
            TOLD.with(|t| std::mem::take(&mut *t.borrow_mut())),
            vec![(false, 0x1000_2000, 0x300), (true, 0x1000_4001, 0x50)]
        );
        drop(context);
    }
}
