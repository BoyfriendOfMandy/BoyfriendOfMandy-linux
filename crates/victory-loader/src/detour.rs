//! Detours: a handler of ours in front of a title function that stays
//! callable.
//!
//! ```text
//! function:  jmp relay              ; E9 rel32, over its first instructions
//! relay:     jmp [rip+0]; <hook>    ; FF 25 00000000, imm64
//! original:  <the instructions the jump displaced>
//!            jmp [rip+0]; <function + their length>
//! ```
//!
//! The relay and the copy lie in a page of ours within reach of a 32-bit
//! jump of the function (the TLS thunks' page search, `crate::tls`). Calling
//! the original runs the function as it was.
//!
//! shortcut: there is no instruction decoder. The caller names how many
//! bytes are displaced (whole instructions, five or more) and where in them
//! the RIP-relative displacements lie; the bytes are compared with a hash
//! before anything is written, so another build is left alone. Relative
//! branches and calls cannot be displaced.
//!
//! Ported from larp (gamingwithhomie/larp `crates/larp-loader/src/detour.rs`,
//! GPL-3.0), cut down to the one entry point used here.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const JUMP: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
const JUMP_LEN: usize = JUMP.len() + 8;
const MAX_DISPLACED: usize = 19;
const SLOT: usize = (JUMP_LEN + MAX_DISPLACED + JUMP_LEN).next_multiple_of(16);
const PAGE: usize = 0x1000;
/// How far from a function a page of an earlier detour may lie to serve it
/// too (a new page lies within 1 GiB; a 32-bit displacement reaches 2 GiB).
const REACH: usize = 0x6000_0000;

static PAGES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Puts `hook` in front of the function at `target`, whose first `len`
/// bytes are displaced, and stores in `original` the address that runs the
/// function as it was. `rip_relative`: offsets, inside the displaced bytes,
/// of 32-bit RIP-relative displacements. On an error nothing was written.
///
/// # Safety
/// `target` is the start of a function in mapped code whose first `len`
/// bytes are whole instructions no branch targets and that hold no relative
/// branch; `hook` has the function's signature and lives for the process;
/// no thread runs those bytes yet.
pub unsafe fn detour(
    target: usize,
    len: usize,
    rip_relative: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), &'static str> {
    if !(5..=MAX_DISPLACED).contains(&len) {
        return Err("a detour displaces 5 to 19 bytes");
    }
    if rip_relative.iter().any(|&at| at + 4 > len) {
        return Err("a displacement lies outside the displaced bytes");
    }
    // SAFETY: mapped code, by contract.
    let displaced = unsafe { std::slice::from_raw_parts(target as *const u8, len) }.to_vec();
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    let serves =
        |&(page, used): &(usize, usize)| page.abs_diff(target) <= REACH && used + SLOT <= PAGE;
    let index = match pages.iter().position(serves) {
        Some(index) => index,
        None => {
            let page = crate::tls::near(target, 0).map_err(|_| "no free page near the function")?;
            pages.push((page as usize, 0));
            pages.len() - 1
        }
    };
    let (page, used) = pages[index];
    let relay = page + used;
    let copy = relay + JUMP_LEN;

    let mut code = Vec::with_capacity(SLOT);
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&(hook as u64).to_le_bytes());
    code.extend_from_slice(&displaced);
    for &at in rip_relative {
        let field = JUMP_LEN + at;
        let old = i32::from_le_bytes(code[field..field + 4].try_into().expect("four bytes"));
        let aimed = (target + at + 4).wrapping_add_signed(old as isize);
        let new = i32::try_from(aimed as i64 - (copy + at + 4) as i64)
            .map_err(|_| "operand out of reach")?;
        code[field..field + 4].copy_from_slice(&new.to_le_bytes());
    }
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&((target + len) as u64).to_le_bytes());
    let jump =
        i32::try_from(relay as i64 - (target + 5) as i64).map_err(|_| "relay out of reach")?;

    let _one = crate::console_insn::PATCHING
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // SAFETY: our page, then the function's first bytes (by contract), made
    // writable for the write and given their protection back.
    unsafe {
        let mut old = 0u32;
        if VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("our page cannot be made writable");
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), relay as *mut u8, code.len());
        VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut old);
        FlushInstructionCache(GetCurrentProcess(), relay as *const _, code.len());
        pages[index].1 = used + SLOT;
        original.store(copy, Ordering::Release);

        if VirtualProtect(target as *const _, len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("the title's code cannot be made writable");
        }
        let entry = std::slice::from_raw_parts_mut(target as *mut u8, len);
        entry[0] = 0xE9;
        entry[1..5].copy_from_slice(&jump.to_le_bytes());
        entry[5..].fill(0xCC);
        VirtualProtect(target as *const _, len, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), target as *const _, len);
    }
    Ok(())
}
