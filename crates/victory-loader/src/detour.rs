//! Detours: a handler of ours runs in place of a title function, which stays
//! callable as it was.
//!
//! ```text
//! function:  jmp relay              ; E9 rel32 over its first instructions,
//!                                   ; traps over what is left of the last
//! relay:     jmp [rip+0]; <handler> ; FF 25 00000000, imm64
//! original:  <the instructions the jump displaced>
//!            jmp [rip+0]; <function + their length>
//! ```
//!
//! Adapted from the larp project's loader (`larp-loader/src/detour.rs`,
//! GPL-3.0, as this program is). The relay and the copy lie in a page of
//! ours within reach of a 32-bit jump of the function (the TLS thunks' page
//! search, `crate::tls`); the handler may lie anywhere. Calling `original`
//! runs the function as it was: from the end of the displaced instructions
//! on, the function's frame and unwind data are its own.
//!
//! As the flush hook (`crate::flush_hook`): a site is an offset, a length and
//! a BLAKE3 hash, never bytes of the title. The bytes the jump displaces are
//! read from the mapped image once their hash matches, so another build is
//! refused, not broken. There is no instruction decoder: the site names how
//! many bytes are whole instructions (five or more, from the disassembly of
//! the one build it is for) and where the 32-bit displacements of
//! RIP-relative operands lie in them, which are re-aimed from the copy.
//! Relative branches and calls cannot be displaced, nor can instructions
//! another branch of the function jumps to.

use std::sync::atomic::AtomicUsize;

/// A title function to detour: its offset in the image, the length of the
/// whole instructions the jump displaces (5 to [`MAX_DISPLACED`]), their
/// BLAKE3 hash (64 lower-case hex characters), and the offsets in them of
/// the 32-bit displacements of RIP-relative operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    pub at: usize,
    pub len: usize,
    pub hash: &'static str,
    pub rip_relative: &'static [usize],
}

/// `jmp [rip+0]`, followed by the address.
const JUMP: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
/// The jump and its address.
pub const JUMP_LEN: usize = JUMP.len() + 8;
/// The most bytes a detour displaces: a five-byte jump can end inside an
/// instruction of up to fifteen.
pub const MAX_DISPLACED: usize = 19;
/// One detour's room in a page: the relay, the copy and the jump back.
pub const SLOT: usize = (JUMP_LEN + MAX_DISPLACED + JUMP_LEN).next_multiple_of(16);
const _: () = assert!(PAGE / SLOT >= 64, "a page holds many slots");
/// A page of ours.
const PAGE: usize = 0x1000;
/// How far from a function a page of an earlier detour may lie to serve it
/// too. A new page lies within 1 GiB, and a 32-bit displacement reaches
/// 2 GiB: the rest is for what the displaced instructions address, elsewhere
/// in the function's image.
const REACH: usize = 0x6000_0000;

/// Why a detour was not placed. The function is as it was.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a detour displaces 5 to {MAX_DISPLACED} bytes, not {0}")]
    Length(usize),
    #[error("a displacement at {0} is not inside the displaced bytes")]
    Displacement(usize),
    #[error("the site lies outside the image")]
    Outside,
    #[error("the site's hash is not 64 lower-case hex characters")]
    NoHash,
    #[error("the title's bytes there are not the ones expected (another build?)")]
    Differs,
    #[error("no free page near the function")]
    NoRoom,
    #[error("{0:#x} is out of reach of a 32-bit displacement")]
    Reach(usize),
    #[error("Windows would not change a page's protection")]
    Protect,
    #[error("a patch puts {0} bytes over {1}: not as many as it replaces")]
    Unlike(usize, usize),
}

/// Bytes of the title rewritten in place (`patch`): where, how many, their
/// BLAKE3 hash, and what goes there instead, as many bytes of ours. Whole
/// instructions over whole instructions of the same length, so that nothing
/// that jumps into the function lands inside one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patch {
    pub at: usize,
    pub len: usize,
    pub hash: &'static str,
    pub new: &'static [u8],
}

/// Whether `patch` can be applied as it is written: some bytes, as many new
/// as old, its hash well formed.
pub fn patch_well_formed(patch: &Patch) -> Result<(), Error> {
    if patch.len == 0 || patch.new.len() != patch.len {
        return Err(Error::Unlike(patch.new.len(), patch.len));
    }
    if !hash_ok(patch.hash) {
        return Err(Error::NoHash);
    }
    Ok(())
}

/// The bytes `patch` replaces in an image of `size` bytes at `base`, once
/// they are the ones it expects.
///
/// # Safety
/// `size` bytes at `base` are mapped and readable.
pub unsafe fn patched(base: usize, size: usize, patch: &Patch) -> Result<&'static [u8], Error> {
    patch_well_formed(patch)?;
    if patch.at.checked_add(patch.len).is_none_or(|end| end > size) {
        return Err(Error::Outside);
    }
    // SAFETY: inside the mapped image (checked above), by the caller.
    let there = unsafe { std::slice::from_raw_parts((base + patch.at) as *const u8, patch.len) };
    if blake3::hash(there).to_hex().as_str() != patch.hash {
        return Err(Error::Differs);
    }
    Ok(there)
}

/// Writes `patch`'s bytes over the ones it names in the image of `size`
/// bytes at `base`, once their hash matches; on an error nothing changed.
///
/// # Safety
/// `size` bytes at `base` are a mapped image whose code no thread runs yet;
/// the patch's bytes are whole instructions of the one build it is for.
#[cfg(windows)]
pub unsafe fn patch(base: usize, size: usize, patch: &Patch) -> Result<(), Error> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: by the caller.
    unsafe { patched(base, size, patch) }?;
    let at = base + patch.at;
    let _one = crate::console_insn::PATCHING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: bytes of the mapped image (by the caller, no thread runs
    // them), made writable for this and given their protection back.
    unsafe {
        let mut old = 0u32;
        if VirtualProtect(at as *const _, patch.len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err(Error::Protect);
        }
        std::ptr::copy_nonoverlapping(patch.new.as_ptr(), at as *mut u8, patch.len);
        VirtualProtect(at as *const _, patch.len, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, patch.len);
    }
    Ok(())
}

/// Stand-in off Windows: nothing is ever patched.
///
/// # Safety
/// None needed.
#[cfg(not(windows))]
pub unsafe fn patch(_: usize, _: usize, _: &Patch) -> Result<(), Error> {
    Err(Error::Protect)
}

/// Whether `hash` is 64 lower-case hex characters.
pub fn hash_ok(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `site` can be detoured as it is written: its length, its
/// displacements inside the displaced bytes, its hash well formed.
pub fn well_formed(site: &Site) -> Result<(), Error> {
    if !(5..=MAX_DISPLACED).contains(&site.len) {
        return Err(Error::Length(site.len));
    }
    if let Some(&at) = site.rip_relative.iter().find(|&&at| at + 4 > site.len) {
        return Err(Error::Displacement(at));
    }
    if !hash_ok(site.hash) {
        return Err(Error::NoHash);
    }
    Ok(())
}

/// The bytes `site` displaces in an image of `size` bytes at `base`, once
/// they are the ones it expects.
///
/// # Safety
/// `size` bytes at `base` are mapped and readable.
pub unsafe fn displaced(base: usize, size: usize, site: &Site) -> Result<&'static [u8], Error> {
    well_formed(site)?;
    if site.at.checked_add(site.len).is_none_or(|end| end > size) {
        return Err(Error::Outside);
    }
    // SAFETY: inside the mapped image (checked above), by the caller.
    let there = unsafe { std::slice::from_raw_parts((base + site.at) as *const u8, site.len) };
    if blake3::hash(there).to_hex().as_str() != site.hash {
        return Err(Error::Differs);
    }
    Ok(there)
}

/// The code of one slot at `relay`, for the function at `target` whose first
/// bytes are `displaced`: the relay to `handler`, the displaced bytes copied
/// to `relay + JUMP_LEN` with each RIP-relative displacement (at the offsets
/// `rip_relative`) re-aimed at what it addressed from the function, and the
/// jump back to the function past them.
pub fn slot_code(
    target: usize,
    displaced: &[u8],
    rip_relative: &[usize],
    handler: usize,
    relay: usize,
) -> Result<Vec<u8>, Error> {
    let len = displaced.len();
    if !(5..=MAX_DISPLACED).contains(&len) {
        return Err(Error::Length(len));
    }
    let copy = relay + JUMP_LEN;
    let mut code = Vec::with_capacity(SLOT);
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&(handler as u64).to_le_bytes());
    code.extend_from_slice(displaced);
    for &at in rip_relative {
        if at + 4 > len {
            return Err(Error::Displacement(at));
        }
        // The operand is where it was; the instruction is not. (A
        // displacement is relative to the end of its instruction; for an
        // operand at the instruction's end, as in every load the sites name,
        // that is the end of the displacement.)
        let field = JUMP_LEN + at;
        let old = i32::from_le_bytes(code[field..field + 4].try_into().expect("four bytes"));
        let aimed = (target + at + 4).wrapping_add_signed(old as isize);
        let new = i32::try_from(aimed as i64 - (copy + at + 4) as i64).map_err(|_| Error::Reach(aimed))?;
        code[field..field + 4].copy_from_slice(&new.to_le_bytes());
    }
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&((target + len) as u64).to_le_bytes());
    Ok(code)
}

/// The bytes written over the function's first `len` bytes at `target`: a
/// five-byte jump to `relay`, and traps over the rest.
pub fn entry_code(target: usize, len: usize, relay: usize) -> Result<Vec<u8>, Error> {
    if !(5..=MAX_DISPLACED).contains(&len) {
        return Err(Error::Length(len));
    }
    let jump = i32::try_from(relay as i64 - (target + 5) as i64).map_err(|_| Error::Reach(relay))?;
    let mut code = vec![0xCC; len];
    code[0] = 0xE9;
    code[1..5].copy_from_slice(&jump.to_le_bytes());
    Ok(code)
}

/// Where the next slot goes among `pages` (start, bytes used) for a function
/// at `target`: the index of a page in reach with room left, if any.
pub fn page_for(pages: &[(usize, usize)], target: usize) -> Option<usize> {
    pages
        .iter()
        .position(|&(page, used)| page.abs_diff(target) <= REACH && used + SLOT <= PAGE)
}

/// Puts `handler` in place of the function `site` names in the image of
/// `size` bytes at `base`, and stores in `original` what to call for the
/// function as it was (same signature), before the first call can reach the
/// handler. On an error the function is as it was.
///
/// # Safety
/// `size` bytes at `base` are a mapped image whose code no thread runs yet;
/// `site` names whole instructions at the start of a function, none a
/// relative branch or a branch's target; `handler` has the function's
/// signature and lives as long as the process.
#[cfg(windows)]
pub unsafe fn detour(
    base: usize,
    size: usize,
    site: &Site,
    handler: usize,
    original: &AtomicUsize,
) -> Result<(), Error> {
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Our pages and how much of each is used.
    static PAGES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

    // SAFETY: by the caller.
    let bytes = unsafe { displaced(base, size, site) }?;
    let target = base + site.at;
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    let index = match page_for(&pages, target) {
        Some(index) => index,
        None => {
            let page = crate::tls::near(target, 0).map_err(|_| Error::NoRoom)?;
            pages.push((page as usize, 0));
            pages.len() - 1
        }
    };
    let (page, used) = pages[index];
    let relay = page + used;
    let code = slot_code(target, bytes, site.rip_relative, handler, relay)?;
    let entry = entry_code(target, site.len, relay)?;
    let _one = crate::console_insn::PATCHING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: our page, executable whenever a slot in it can run; then the
    // function's first bytes (by the caller, no thread runs them), made
    // writable for the jump and given their protection back.
    unsafe {
        let mut old = 0u32;
        if VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err(Error::Protect);
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), relay as *mut u8, code.len());
        VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut old);
        FlushInstructionCache(GetCurrentProcess(), relay as *const _, code.len());
        pages[index].1 = used + SLOT;
        original.store(relay + JUMP_LEN, Ordering::Release);

        if VirtualProtect(target as *const _, site.len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err(Error::Protect);
        }
        std::ptr::copy_nonoverlapping(entry.as_ptr(), target as *mut u8, entry.len());
        VirtualProtect(target as *const _, site.len, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), target as *const _, site.len);
    }
    Ok(())
}

/// Stand-in off Windows: nothing is ever placed.
///
/// # Safety
/// None needed.
#[cfg(not(windows))]
pub unsafe fn detour(_: usize, _: usize, _: &Site, _: usize, _: &AtomicUsize) -> Result<(), Error> {
    Err(Error::NoRoom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leak_hash(bytes: &[u8]) -> &'static str {
        Box::leak(blake3::hash(bytes).to_hex().to_string().into_boxed_str())
    }

    #[test]
    fn a_site_is_whole_instructions_of_five_to_nineteen_bytes_with_its_displacements_inside() {
        let hash = leak_hash(b"x");
        let site = |len, rip: &'static [usize]| Site { at: 0, len, hash, rip_relative: rip };
        assert_eq!(well_formed(&site(4, &[])), Err(Error::Length(4)));
        assert_eq!(well_formed(&site(20, &[])), Err(Error::Length(20)));
        assert_eq!(well_formed(&site(7, &[4])), Err(Error::Displacement(4)));
        assert_eq!(well_formed(&site(7, &[3])), Ok(()));
        assert_eq!(well_formed(&site(5, &[])), Ok(()));
        let upper = Site { hash: "B5F350944D522A7931D90CCF29586793029E98B63A69DBAC975909953924A23D", ..site(7, &[]) };
        assert_eq!(well_formed(&upper), Err(Error::NoHash));
        assert_eq!(well_formed(&Site { hash: "", ..site(7, &[]) }), Err(Error::NoHash));
    }

    #[test]
    fn the_displaced_bytes_are_read_only_when_their_hash_matches() {
        let image: Vec<u8> = (0..64u8).collect();
        let base = image.as_ptr() as usize;
        let ok = Site { at: 8, len: 7, hash: leak_hash(&image[8..15]), rip_relative: &[] };
        // SAFETY: the image is ours and readable.
        assert_eq!(unsafe { displaced(base, image.len(), &ok) }, Ok(&image[8..15]));
        let other = Site { hash: leak_hash(&image[9..16]), ..ok };
        // SAFETY: as above.
        assert_eq!(unsafe { displaced(base, image.len(), &other) }, Err(Error::Differs));
        let outside = Site { at: 60, ..ok };
        // SAFETY: as above (the range is checked before anything is read).
        assert_eq!(unsafe { displaced(base, image.len(), &outside) }, Err(Error::Outside));
        let wrapping = Site { at: usize::MAX - 2, ..ok };
        // SAFETY: as above.
        assert_eq!(unsafe { displaced(base, image.len(), &wrapping) }, Err(Error::Outside));
    }

    #[test]
    fn the_slot_relays_to_the_handler_runs_the_copy_and_jumps_back_past_it() {
        let target = 0x1_4000_1000;
        let relay = 0x1_3fff_0000;
        let handler = 0x7ff6_1234_5678;
        let displaced = [0x55, 0x56, 0x57, 0x48, 0x83, 0xEC, 0x40];
        let code = slot_code(target, &displaced, &[], handler, relay).unwrap();
        assert_eq!(code.len(), JUMP_LEN + displaced.len() + JUMP_LEN);
        assert!(code.len() <= SLOT);
        assert_eq!(code[..6], JUMP);
        assert_eq!(u64::from_le_bytes(code[6..14].try_into().unwrap()), handler as u64);
        assert_eq!(code[14..21], displaced);
        assert_eq!(code[21..27], JUMP);
        assert_eq!(u64::from_le_bytes(code[27..35].try_into().unwrap()), (target + 7) as u64);
    }

    #[test]
    fn a_rip_relative_operand_still_addresses_what_it_did_from_the_copy() {
        // mov rax, [rip + disp]: REX.W 8B /0 with ModRM 05, the displacement
        // at offset 3, the instruction 7 bytes long.
        let target: usize = 0x1_4248_ff90;
        let data: usize = 0x1_4600_0010;
        let disp = i32::try_from(data as i64 - (target + 7) as i64).unwrap();
        let mut displaced = vec![0x48, 0x8B, 0x05];
        displaced.extend_from_slice(&disp.to_le_bytes());
        for relay in [target - 0x3000_0000, target + 0x2000_0000, target - 0x10_0000] {
            let code = slot_code(target, &displaced, &[3], 0x1000, relay).unwrap();
            let copy = relay + JUMP_LEN;
            let moved = i32::from_le_bytes(code[JUMP_LEN + 3..JUMP_LEN + 7].try_into().unwrap());
            assert_eq!((copy + 7).wrapping_add_signed(moved as isize), data, "relay {relay:#x}");
            // The rest of the instruction is unchanged.
            assert_eq!(code[JUMP_LEN..JUMP_LEN + 3], displaced[..3]);
        }
        // Without the re-aiming (the negative control), the copy would read
        // somewhere else.
        let relay = target - 0x3000_0000;
        let code = slot_code(target, &displaced, &[], 0x1000, relay).unwrap();
        let kept = i32::from_le_bytes(code[JUMP_LEN + 3..JUMP_LEN + 7].try_into().unwrap());
        assert_ne!((relay + JUMP_LEN + 7).wrapping_add_signed(kept as isize), data);
    }

    #[test]
    fn what_a_32_bit_displacement_cannot_reach_is_refused() {
        let target: usize = 0x1_4000_0000;
        let mut displaced = vec![0x48, 0x8B, 0x05];
        displaced.extend_from_slice(&0x7000_0000i32.to_le_bytes());
        let far = target - 0x7000_0000;
        assert!(matches!(slot_code(target, &displaced, &[3], 0, far), Err(Error::Reach(_))));
        assert!(matches!(entry_code(target, 7, target + 0x9000_0000), Err(Error::Reach(_))));
        assert_eq!(slot_code(target, &displaced[..4], &[], 0, target), Err(Error::Length(4)));
        assert_eq!(slot_code(target, &displaced, &[4], 0, target), Err(Error::Displacement(4)));
    }

    #[test]
    fn the_entry_jumps_to_the_relay_and_traps_over_the_rest() {
        let target = 0x1_4f80_0240;
        for relay in [target - 0x4000_0000, target + 0x10, target + 0x3fff_0000] {
            let code = entry_code(target, 7, relay).unwrap();
            assert_eq!(code.len(), 7);
            assert_eq!(code[0], 0xE9);
            let jump = i32::from_le_bytes(code[1..5].try_into().unwrap());
            assert_eq!((target + 5).wrapping_add_signed(jump as isize), relay);
            assert_eq!(code[5..], [0xCC, 0xCC]);
        }
        assert_eq!(entry_code(target, 5, target).unwrap().len(), 5);
        assert_eq!(entry_code(target, 3, target), Err(Error::Length(3)));
    }

    #[test]
    fn a_patch_puts_as_many_bytes_as_it_replaces() {
        let hash = leak_hash(b"x");
        let patch = |len, new: &'static [u8]| Patch { at: 0, len, hash, new };
        assert_eq!(patch_well_formed(&patch(6, &[1, 2, 3, 4, 5, 6])), Ok(()));
        assert_eq!(patch_well_formed(&patch(6, &[1, 2, 3, 4, 5])), Err(Error::Unlike(5, 6)));
        assert_eq!(patch_well_formed(&patch(0, &[])), Err(Error::Unlike(0, 0)));
        let upper = Patch { hash: "B5F350944D522A7931D90CCF29586793029E98B63A69DBAC975909953924A23D", ..patch(1, &[0]) };
        assert_eq!(patch_well_formed(&upper), Err(Error::NoHash));
    }

    #[test]
    fn the_patched_bytes_are_read_only_when_their_hash_matches() {
        let image: Vec<u8> = (0..64u8).rev().collect();
        let base = image.as_ptr() as usize;
        let ok = Patch { at: 10, len: 6, hash: leak_hash(&image[10..16]), new: &[0; 6] };
        // SAFETY: the image is ours and readable.
        assert_eq!(unsafe { patched(base, image.len(), &ok) }, Ok(&image[10..16]));
        // Another build's bytes (the negative control): refused.
        let other = Patch { at: 11, ..ok };
        // SAFETY: as above.
        assert_eq!(unsafe { patched(base, image.len(), &other) }, Err(Error::Differs));
        let outside = Patch { at: 60, ..ok };
        // SAFETY: as above (the range is checked before anything is read).
        assert_eq!(unsafe { patched(base, image.len(), &outside) }, Err(Error::Outside));
    }

    /// A patch of a function of ours, run: the new instruction runs, and
    /// another build's bytes are left as they are.
    #[cfg(windows)]
    #[test]
    fn a_patched_function_runs_the_new_instruction() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
        };
        // mov eax, 10h; ret
        let code = [0xB8, 0x10, 0, 0, 0, 0xC3];
        // SAFETY: a fresh allocation.
        let page = unsafe { VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(page, 0);
        // SAFETY: our page, writable, then executable.
        unsafe {
            std::ptr::write_bytes(page as *mut u8, 0xCC, PAGE);
            std::ptr::copy_nonoverlapping(code.as_ptr(), (page + 0x40) as *mut u8, code.len());
            let mut old = 0;
            assert_ne!(VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut old), 0);
        }
        // SAFETY: our function, as written.
        let call: extern "system" fn() -> u32 = unsafe { std::mem::transmute(page + 0x40) };
        assert_eq!(call(), 0x10);
        let other = Patch { at: 0x40, len: 5, hash: leak_hash(&[0xB8, 0x20, 0, 0, 0]), new: &[0xB8, 0, 1, 0, 0] };
        // SAFETY: our page; nothing else runs it.
        assert_eq!(unsafe { patch(page, PAGE, &other) }, Err(Error::Differs));
        assert_eq!(call(), 0x10, "another build: left as it is");
        let ours = Patch { hash: leak_hash(&code[..5]), ..other };
        // SAFETY: as above.
        unsafe { patch(page, PAGE, &ours) }.unwrap();
        assert_eq!(call(), 0x100);
        // Done once: the bytes are not the expected ones any more.
        // SAFETY: as above.
        assert_eq!(unsafe { patch(page, PAGE, &ours) }, Err(Error::Differs));
    }

    #[test]
    fn a_page_serves_functions_in_reach_until_it_is_full() {
        let target = 0x1_4000_0000;
        let pages = [(target + REACH + PAGE, 0), (target - PAGE, PAGE - SLOT + 1), (target + 0x1000_0000, 0)];
        assert_eq!(page_for(&pages, target), Some(2), "the first is out of reach, the second full");
        assert_eq!(page_for(&pages[..2], target), None);
        assert_eq!(page_for(&[(target - PAGE, PAGE - SLOT)], target), Some(0), "room for exactly one more");
    }

    /// A detour of a function of ours, run: the handler is called in its
    /// place, calls the function as it was through `original`, and the
    /// function's RIP-relative load, moved into the copy, still reads its
    /// own data.
    #[cfg(windows)]
    #[test]
    fn a_detoured_function_runs_the_handler_which_runs_the_original() {
        use std::sync::atomic::Ordering;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
        };

        static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
        extern "system" fn handler(a: u64) -> u64 {
            // SAFETY: the copy of the function, its signature.
            let original: extern "system" fn(u64) -> u64 =
                unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
            original(a) + 1000
        }

        // The "image": one page of code and data. The function at +0x100:
        //   mov rax, [rip + to the data at +0x800]  ; 7 bytes, displaced
        //   add rax, rcx                             ; 3 bytes
        //   ret
        // padded with traps; the data is 40.
        // SAFETY: a fresh allocation.
        let page = unsafe { VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(page, 0);
        let image = page;
        let f = image + 0x100;
        let data = image + 0x800;
        let disp = i32::try_from(data as i64 - (f + 7) as i64).unwrap();
        let mut code = vec![0x48, 0x8B, 0x05];
        code.extend_from_slice(&disp.to_le_bytes());
        code.extend_from_slice(&[0x48, 0x01, 0xC8, 0xC3]);
        // SAFETY: our page, writable.
        unsafe {
            std::ptr::write_bytes(image as *mut u8, 0xCC, PAGE);
            std::ptr::copy_nonoverlapping(code.as_ptr(), f as *mut u8, code.len());
            std::ptr::write_unaligned(data as *mut u64, 40);
            let mut old = 0;
            assert_ne!(VirtualProtect(image as *const _, PAGE, PAGE_EXECUTE_READ, &mut old), 0);
        }
        // SAFETY: our function, as written.
        let call: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(f) };
        assert_eq!(call(2), 42);

        let site = Site { at: 0x100, len: 7, hash: leak_hash(&code[..7]), rip_relative: &[3] };
        // SAFETY: our page holds the function; nothing else runs it.
        unsafe { detour(image, PAGE, &site, handler as *const () as usize, &ORIGINAL) }.unwrap();
        assert_eq!(call(2), 1042, "the handler ran, and the original through it");
        assert_eq!(call(5), 1045);

        // Another build's bytes are refused, and the function stays as it is.
        let other = Site { hash: leak_hash(&[0u8; 7]), ..site };
        static UNUSED: AtomicUsize = AtomicUsize::new(0);
        // SAFETY: as above.
        assert_eq!(unsafe { detour(image, PAGE, &other, handler as *const () as usize, &UNUSED) }, Err(Error::Differs));
        assert_eq!(UNUSED.load(Ordering::Relaxed), 0);
    }
}
