//! The copy of `VICTORY_OWN_MEMCPY=2` ([`super`]): chosen by the number of
//! bytes, where the copy of before is one `rep movsb` for every copy.
//!
//! Why (the audit of 2026-12, section 4.10, and its slice 07, 3.1; at
//! `apps/victory/src/memcpy.rs:75-124` as it stood): `memcpy` is the layer's
//! second hottest function, 13.7 ms a frame summed over threads at the boat
//! and 29.1 ms in the street (M, the owner's profile), on the wide and relay
//! threads (refresh and landing copies). Were all of the 41 MB a frame copies
//! go through it, that is some 3 GB/s (D): several times less than the
//! processor copies at (A). Three causes fit it, not told apart yet (A, each):
//! - `rep movsb` starts slowly: a short copy pays more for its start than
//!   for its bytes. The tree measured it on the guarded copy: 64-byte copies
//!   at 1.4 GB/s against 4.8 GB/s by vector moves, 256-byte ones at 3.1
//!   against 12.4 (M, `crates/victory-gpu/src/safecopy.rs`, `small_copy`);
//! - on Zen 3 and Zen 4 `rep movsb` is slow into a destination that is not
//!   aligned (glibc's bug 30994, A);
//! - a copy larger than the caches passes through them and pushes out what
//!   the next work reads.
//!
//! So, by the number of bytes (the limits are [`REP_FROM`] and [`STREAM_FROM`]):
//! - up to 256: all of them loaded into registers by a few loads that may
//!   overlap (the first and the last 1 to 128), then stored; no loop
//!   and no start, and right however the two ranges overlap;
//! - up to 4 KiB: AVX2, 128 bytes a step, into an aligned destination;
//! - up to 4 MiB: `rep movsb` as before, into an aligned destination;
//! - from 4 MiB: AVX2 stores that pass the caches (non-temporal), where the
//!   two ranges do not overlap.
//!
//! What it cannot do: tell the kind of memory. A copy from or into card
//! memory the processor maps (write-combined) would want streaming loads, or
//! streaming stores at any size, but nothing in a copy's arguments says
//! which memory it is. That belongs at the call sites that know it.
//!
//! Measured on a cloud Intel Xeon (M: one thread, hot caches, the ignored
//! test below built for Linux and for Windows under Wine; not the owner's
//! Zen 4): copies of 8 to 64 bytes 1.05 to 2.6 times as fast as `rep movsb`,
//! of 100 to 1000 bytes 1.4 to 3.7 times, of 2 KiB 1.2 to 1.6 times, of
//! 4 KiB to 1 MiB alike (0.85 to 1.05), of 8 MiB 1.2 times.
//!
//! Needs AVX2 ([`usable`]); without it the switch keeps the copy of before.
//! Nothing here builds on Windows alone, so the tests below run on Linux too
//! (`rustc --edition 2024 --test` on this file) as well as with the crate's
//! on Windows: every size from 0 to 4 KiB at many alignments of either side,
//! and moves both ways, each byte checked against the source's (never
//! against another copy, which in a process whose `memcpy` is this would be
//! this).

use core::arch::asm;
use core::arch::x86_64::__m256i;

/// From this many bytes a copy whose two ranges do not overlap is
/// `rep movsb`, into an aligned destination. Below it, AVX2 moves: glibc's
/// limit for 32-byte vectors (A: chosen there on other processors). From
/// here the start of `rep movsb` is small beside its bytes.
pub const REP_FROM: usize = 4096;

/// From this many bytes a copy whose two ranges do not overlap is stored
/// past the caches: about a quarter of a Zen 4 core complex's L3, glibc's
/// rule (A). Bytes stored so are not in the caches when read next, which
/// costs a copy whose destination is read soon; under this they stay.
pub const STREAM_FROM: usize = 4 << 20;

/// Whether this processor and the system have AVX2 and keep the 256-bit
/// registers across threads (the copies here use them). Asked of the
/// processor itself (`cpuid`, `xgetbv`), not through the standard library:
/// it is asked on the first copy of the process, which may come before the
/// standard library is set up, and nothing here may copy with `memcpy`.
pub fn usable() -> bool {
    use core::arch::x86_64::{__cpuid, __cpuid_count, _xgetbv};
    // `cpuid` is on every x86-64 processor.
    if __cpuid(0).eax < 7 {
        return false;
    }
    let first = __cpuid(1).ecx;
    // The system saves the extended registers (OSXSAVE), and AVX.
    if first >> 27 & 1 == 0 || first >> 28 & 1 == 0 {
        return false;
    }
    // SAFETY: `xgetbv` is there: the system said so (OSXSAVE).
    let saved = unsafe { _xgetbv(0) };
    // The XMM and YMM halves of the registers are saved.
    if saved & 0b110 != 0b110 {
        return false;
    }
    __cpuid_count(7, 0).ebx >> 5 & 1 != 0
}

/// `memcpy`: `n` bytes from `src` to `dst`.
///
/// # Safety
/// Both ranges are `n` bytes of valid memory and do not overlap (the same
/// range for both is right too); the processor has AVX2 ([`usable`]).
#[target_feature(enable = "avx,avx2")]
pub unsafe fn copy(dst: *mut u8, src: *const u8, n: usize) {
    // SAFETY (all four): the caller's; each asks no more than this.
    unsafe {
        if n <= 256 {
            up_to_256(dst, src, n);
        } else if n < REP_FROM {
            forward_loop(dst, src, n);
        } else if n < STREAM_FROM {
            rep_movsb_aligned(dst, src, n);
        } else {
            stream(dst, src, n);
        }
    }
}

/// `memmove`: `n` bytes from `src` to `dst`, the two ranges perhaps
/// overlapping.
///
/// # Safety
/// Both ranges are `n` bytes of valid memory; the processor has AVX2
/// ([`usable`]).
#[target_feature(enable = "avx,avx2")]
pub unsafe fn copy_overlapping(dst: *mut u8, src: *const u8, n: usize) {
    // How far the destination begins after the source (wrapped: far, if it
    // begins before it).
    let after = (dst as usize).wrapping_sub(src as usize);
    // SAFETY (all four): the caller's; each asks no more than this.
    unsafe {
        if n <= 256 {
            // All loaded before any is stored.
            up_to_256(dst, src, n);
        } else if after >= n {
            // The destination does not begin inside the source.
            if (src as usize).wrapping_sub(dst as usize) >= n {
                // Nor the source inside the destination: apart.
                copy(dst, src, n);
            } else {
                forward_loop(dst, src, n);
            }
        } else if after != 0 {
            backward_loop(dst, src, n);
        }
    }
}

// Every load and store below is in `asm!`, none by the compiler: a copy the
// compiler made of an array or a loop could be a call of `memcpy`, which is
// this, and would never return (in a build without optimisation a move of an
// array of four vectors is such a call). And each block of it is to the
// compiler one that reads and writes memory.
//
// What a block leaves in a 256-bit register goes to a place of that type,
// never read (`_a` and so on): so the compiler knows the registers' upper
// halves were used, and clears them (`vzeroupper`) before it returns, as the
// code after that, which uses only the lower halves, wants. With `_` in
// their place it does not.
//
// The blocks of more than six vector registers (the loops, and from 129
// bytes), and `rep movsb` (`rdi`, `rsi`), are functions of their own: on
// Windows those registers are the caller's, kept on the stack by the
// function that uses them, which a short copy then need not do.

/// At most 256 bytes: every byte loaded, by loads that overlap where the
/// size is no multiple of theirs (the first and the last 1, 2, 4, 8, 16, 32
/// or 128), and then stored. So the two ranges may overlap either way.
///
/// # Safety
/// `n` is at most 256; [`copy_overlapping`]'s.
#[inline]
#[target_feature(enable = "avx,avx2")]
unsafe fn up_to_256(dst: *mut u8, src: *const u8, n: usize) {
    debug_assert!(n <= 256);
    let (_a, _b, _c, _d): (__m256i, __m256i, __m256i, __m256i);
    // SAFETY (each block): every load and store lies inside the `n` bytes of
    // its side, and all loads come before the first store.
    unsafe {
        if n > 128 {
            from_129_to_256(dst, src, n);
        } else if n > 64 {
            asm!(
                "vmovdqu {a}, ymmword ptr [{s}]",
                "vmovdqu {b}, ymmword ptr [{s} + 32]",
                "vmovdqu {c}, ymmword ptr [{s} + {n} - 64]",
                "vmovdqu {d}, ymmword ptr [{s} + {n} - 32]",
                "vmovdqu ymmword ptr [{t}], {a}",
                "vmovdqu ymmword ptr [{t} + 32], {b}",
                "vmovdqu ymmword ptr [{t} + {n} - 64], {c}",
                "vmovdqu ymmword ptr [{t} + {n} - 32], {d}",
                s = in(reg) src, t = in(reg) dst, n = in(reg) n,
                a = out(ymm_reg) _a, b = out(ymm_reg) _b, c = out(ymm_reg) _c, d = out(ymm_reg) _d,
                options(nostack, preserves_flags),
            );
        } else if n > 32 {
            asm!(
                "vmovdqu {a}, ymmword ptr [{s}]",
                "vmovdqu {b}, ymmword ptr [{s} + {n} - 32]",
                "vmovdqu ymmword ptr [{t}], {a}",
                "vmovdqu ymmword ptr [{t} + {n} - 32], {b}",
                s = in(reg) src, t = in(reg) dst, n = in(reg) n,
                a = out(ymm_reg) _a, b = out(ymm_reg) _b,
                options(nostack, preserves_flags),
            );
        } else if n > 16 {
            asm!(
                "vmovdqu {a}, xmmword ptr [{s}]",
                "vmovdqu {b}, xmmword ptr [{s} + {n} - 16]",
                "vmovdqu xmmword ptr [{t}], {a}",
                "vmovdqu xmmword ptr [{t} + {n} - 16], {b}",
                s = in(reg) src, t = in(reg) dst, n = in(reg) n,
                a = out(xmm_reg) _, b = out(xmm_reg) _,
                options(nostack, preserves_flags),
            );
        } else if n >= 8 {
            asm!(
                "mov {a}, qword ptr [{s}]",
                "mov {b}, qword ptr [{s} + {n} - 8]",
                "mov qword ptr [{t}], {a}",
                "mov qword ptr [{t} + {n} - 8], {b}",
                s = in(reg) src, t = in(reg) dst, n = in(reg) n,
                a = out(reg) _, b = out(reg) _,
                options(nostack, preserves_flags),
            );
        } else if n >= 4 {
            asm!(
                "mov {a:e}, dword ptr [{s}]",
                "mov {b:e}, dword ptr [{s} + {n} - 4]",
                "mov dword ptr [{t}], {a:e}",
                "mov dword ptr [{t} + {n} - 4], {b:e}",
                s = in(reg) src, t = in(reg) dst, n = in(reg) n,
                a = out(reg) _, b = out(reg) _,
                options(nostack, preserves_flags),
            );
        } else if n >= 2 {
            asm!(
                "movzx {a:e}, word ptr [{s}]",
                "movzx {b:e}, word ptr [{s} + {n} - 2]",
                "mov word ptr [{t}], {a:x}",
                "mov word ptr [{t} + {n} - 2], {b:x}",
                s = in(reg) src, t = in(reg) dst, n = in(reg) n,
                a = out(reg) _, b = out(reg) _,
                options(nostack, preserves_flags),
            );
        } else if n == 1 {
            asm!(
                "movzx {a:e}, byte ptr [{s}]",
                "mov byte ptr [{t}], {a:l}",
                s = in(reg) src, t = in(reg) dst,
                a = out(reg) _,
                options(nostack, preserves_flags),
            );
        }
    }
}

/// 129 to 256 bytes: the first 128 and the last 128 loaded, then stored.
///
/// # Safety
/// [`up_to_256`]'s, and `n` is over 128.
#[inline(never)]
#[target_feature(enable = "avx,avx2")]
unsafe fn from_129_to_256(dst: *mut u8, src: *const u8, n: usize) {
    debug_assert!((129..=256).contains(&n));
    let (_a, _b, _c, _d): (__m256i, __m256i, __m256i, __m256i);
    let (_e, _f, _g, _h): (__m256i, __m256i, __m256i, __m256i);
    // SAFETY: every load and store lies inside the `n` bytes of its side, and
    // all loads come before the first store.
    unsafe {
        asm!(
            "vmovdqu {a}, ymmword ptr [{s}]",
            "vmovdqu {b}, ymmword ptr [{s} + 32]",
            "vmovdqu {c}, ymmword ptr [{s} + 64]",
            "vmovdqu {d}, ymmword ptr [{s} + 96]",
            "vmovdqu {e}, ymmword ptr [{s} + {n} - 128]",
            "vmovdqu {f}, ymmword ptr [{s} + {n} - 96]",
            "vmovdqu {g}, ymmword ptr [{s} + {n} - 64]",
            "vmovdqu {h}, ymmword ptr [{s} + {n} - 32]",
            "vmovdqu ymmword ptr [{t}], {a}",
            "vmovdqu ymmword ptr [{t} + 32], {b}",
            "vmovdqu ymmword ptr [{t} + 64], {c}",
            "vmovdqu ymmword ptr [{t} + 96], {d}",
            "vmovdqu ymmword ptr [{t} + {n} - 128], {e}",
            "vmovdqu ymmword ptr [{t} + {n} - 96], {f}",
            "vmovdqu ymmword ptr [{t} + {n} - 64], {g}",
            "vmovdqu ymmword ptr [{t} + {n} - 32], {h}",
            s = in(reg) src, t = in(reg) dst, n = in(reg) n,
            a = out(ymm_reg) _a, b = out(ymm_reg) _b, c = out(ymm_reg) _c, d = out(ymm_reg) _d,
            e = out(ymm_reg) _e, f = out(ymm_reg) _f, g = out(ymm_reg) _g, h = out(ymm_reg) _h,
            options(nostack, preserves_flags),
        );
    }
}

/// More than 256 bytes, lowest first, 128 a step into a destination aligned
/// to 32 bytes. The first 32 and the last 128 are loaded before anything is
/// stored and stored after the loop, so the destination may begin inside
/// the source (lower): each step stores below what the next one loads.
///
/// # Safety
/// `n` is over 256; the destination does not begin after the source inside
/// it; [`copy_overlapping`]'s.
#[inline(never)]
#[target_feature(enable = "avx,avx2")]
unsafe fn forward_loop(dst: *mut u8, src: *const u8, n: usize) {
    debug_assert!(n > 256);
    // 1 to 32: the destination is aligned from here. The steps go on while
    // they begin before the last 128 bytes (at least one does: `n` is over
    // 256).
    let at = 32 - (dst as usize & 31);
    let (_first, _l0, _l1, _l2, _l3): (__m256i, __m256i, __m256i, __m256i, __m256i);
    let (_a, _b, _c, _d): (__m256i, __m256i, __m256i, __m256i);
    // SAFETY: every load and store lies inside the `n` bytes of its side;
    // the order is right for the overlap allowed (above).
    unsafe {
        asm!(
            "vmovdqu {first}, ymmword ptr [{s}]",
            "vmovdqu {l0}, ymmword ptr [{s} + {n} - 128]",
            "vmovdqu {l1}, ymmword ptr [{s} + {n} - 96]",
            "vmovdqu {l2}, ymmword ptr [{s} + {n} - 64]",
            "vmovdqu {l3}, ymmword ptr [{s} + {n} - 32]",
            "2:",
            "vmovdqu {a}, ymmword ptr [{s} + {at}]",
            "vmovdqu {b}, ymmword ptr [{s} + {at} + 32]",
            "vmovdqu {c}, ymmword ptr [{s} + {at} + 64]",
            "vmovdqu {d}, ymmword ptr [{s} + {at} + 96]",
            "vmovdqu ymmword ptr [{t} + {at}], {a}",
            "vmovdqu ymmword ptr [{t} + {at} + 32], {b}",
            "vmovdqu ymmword ptr [{t} + {at} + 64], {c}",
            "vmovdqu ymmword ptr [{t} + {at} + 96], {d}",
            "add {at}, 128",
            "cmp {at}, {end}",
            "jb 2b",
            "vmovdqu ymmword ptr [{t} + {n} - 128], {l0}",
            "vmovdqu ymmword ptr [{t} + {n} - 96], {l1}",
            "vmovdqu ymmword ptr [{t} + {n} - 64], {l2}",
            "vmovdqu ymmword ptr [{t} + {n} - 32], {l3}",
            "vmovdqu ymmword ptr [{t}], {first}",
            s = in(reg) src, t = in(reg) dst, n = in(reg) n, end = in(reg) n - 128,
            at = inout(reg) at => _,
            first = out(ymm_reg) _first, l0 = out(ymm_reg) _l0, l1 = out(ymm_reg) _l1, l2 = out(ymm_reg) _l2,
            l3 = out(ymm_reg) _l3, a = out(ymm_reg) _a, b = out(ymm_reg) _b, c = out(ymm_reg) _c,
            d = out(ymm_reg) _d,
            options(nostack),
        );
    }
}

/// More than 256 bytes, highest first, 128 a step into a destination
/// aligned to 32 bytes: [`forward_loop`] the other way, for a destination
/// that begins inside the source (higher).
///
/// # Safety
/// `n` is over 256; the source does not begin after the destination inside
/// it; [`copy_overlapping`]'s.
#[inline(never)]
#[target_feature(enable = "avx,avx2")]
unsafe fn backward_loop(dst: *mut u8, src: *const u8, n: usize) {
    debug_assert!(n > 256);
    // The destination's end, down to a multiple of 32 (1 to 32 bytes less).
    // The steps go on while they end past the first 128 bytes (at least one
    // does).
    let end = n - ((dst as usize + n - 1) & 31) - 1;
    let (_last, _f0, _f1, _f2, _f3): (__m256i, __m256i, __m256i, __m256i, __m256i);
    let (_a, _b, _c, _d): (__m256i, __m256i, __m256i, __m256i);
    // SAFETY: as in `forward_loop`, mirrored.
    unsafe {
        asm!(
            "vmovdqu {last}, ymmword ptr [{s} + {n} - 32]",
            "vmovdqu {f0}, ymmword ptr [{s}]",
            "vmovdqu {f1}, ymmword ptr [{s} + 32]",
            "vmovdqu {f2}, ymmword ptr [{s} + 64]",
            "vmovdqu {f3}, ymmword ptr [{s} + 96]",
            "2:",
            "vmovdqu {a}, ymmword ptr [{s} + {end} - 128]",
            "vmovdqu {b}, ymmword ptr [{s} + {end} - 96]",
            "vmovdqu {c}, ymmword ptr [{s} + {end} - 64]",
            "vmovdqu {d}, ymmword ptr [{s} + {end} - 32]",
            "vmovdqu ymmword ptr [{t} + {end} - 128], {a}",
            "vmovdqu ymmword ptr [{t} + {end} - 96], {b}",
            "vmovdqu ymmword ptr [{t} + {end} - 64], {c}",
            "vmovdqu ymmword ptr [{t} + {end} - 32], {d}",
            "sub {end}, 128",
            "cmp {end}, 128",
            "ja 2b",
            "vmovdqu ymmword ptr [{t}], {f0}",
            "vmovdqu ymmword ptr [{t} + 32], {f1}",
            "vmovdqu ymmword ptr [{t} + 64], {f2}",
            "vmovdqu ymmword ptr [{t} + 96], {f3}",
            "vmovdqu ymmword ptr [{t} + {n} - 32], {last}",
            s = in(reg) src, t = in(reg) dst, n = in(reg) n,
            end = inout(reg) end => _,
            last = out(ymm_reg) _last, f0 = out(ymm_reg) _f0, f1 = out(ymm_reg) _f1, f2 = out(ymm_reg) _f2,
            f3 = out(ymm_reg) _f3, a = out(ymm_reg) _a, b = out(ymm_reg) _b, c = out(ymm_reg) _c,
            d = out(ymm_reg) _d,
            options(nostack),
        );
    }
}

/// At least 64 bytes: the first 64 by AVX2, the rest by `rep movsb` from the
/// first destination byte aligned to 64 on.
///
/// # Safety
/// `n` is at least 64; [`copy`]'s.
#[inline(never)]
#[target_feature(enable = "avx,avx2")]
unsafe fn rep_movsb_aligned(dst: *mut u8, src: *const u8, n: usize) {
    debug_assert!(n >= 64);
    // 1 to 64.
    let skip = 64 - (dst as usize & 63);
    let (_a, _b): (__m256i, __m256i);
    // SAFETY: inside the `n` bytes of each side, which do not overlap; the
    // direction flag is clear, as the ABI guarantees at every call.
    unsafe {
        asm!(
            "vmovdqu {a}, ymmword ptr [rsi]",
            "vmovdqu {b}, ymmword ptr [rsi + 32]",
            "vmovdqu ymmword ptr [rdi], {a}",
            "vmovdqu ymmword ptr [rdi + 32], {b}",
            "add rsi, {skip}",
            "add rdi, {skip}",
            "sub rcx, {skip}",
            "rep movsb",
            inout("rdi") dst => _, inout("rsi") src => _, inout("rcx") n => _,
            skip = in(reg) skip,
            a = out(ymm_reg) _a, b = out(ymm_reg) _b,
            options(nostack),
        );
    }
}

/// At least 256 bytes: the first 64 by AVX2, then 128 a step stored past
/// the caches from the first destination byte aligned to 64 on (whole
/// lines), then a fence, then the last 128 by AVX2.
///
/// # Safety
/// `n` is at least 256; [`copy`]'s.
#[inline(never)]
#[target_feature(enable = "avx,avx2")]
unsafe fn stream(dst: *mut u8, src: *const u8, n: usize) {
    debug_assert!(n >= 256);
    // 1 to 64: whole lines of the destination from here, as the streaming
    // stores must be at multiples of 32. At least one step: `n` is 256 or
    // more.
    let at = 64 - (dst as usize & 63);
    let (_a, _b, _c, _d): (__m256i, __m256i, __m256i, __m256i);
    // SAFETY: inside the `n` bytes of each side, which do not overlap. The
    // streaming stores are weakly ordered: the fence keeps what is stored
    // after the copy (as a flag that it is done) from being seen before them.
    unsafe {
        asm!(
            "vmovdqu {a}, ymmword ptr [{s}]",
            "vmovdqu {b}, ymmword ptr [{s} + 32]",
            "vmovdqu ymmword ptr [{t}], {a}",
            "vmovdqu ymmword ptr [{t} + 32], {b}",
            "2:",
            "vmovdqu {a}, ymmword ptr [{s} + {at}]",
            "vmovdqu {b}, ymmword ptr [{s} + {at} + 32]",
            "vmovdqu {c}, ymmword ptr [{s} + {at} + 64]",
            "vmovdqu {d}, ymmword ptr [{s} + {at} + 96]",
            "vmovntdq ymmword ptr [{t} + {at}], {a}",
            "vmovntdq ymmword ptr [{t} + {at} + 32], {b}",
            "vmovntdq ymmword ptr [{t} + {at} + 64], {c}",
            "vmovntdq ymmword ptr [{t} + {at} + 96], {d}",
            "add {at}, 128",
            "cmp {at}, {end}",
            "jb 2b",
            "sfence",
            "vmovdqu {a}, ymmword ptr [{s} + {n} - 128]",
            "vmovdqu {b}, ymmword ptr [{s} + {n} - 96]",
            "vmovdqu {c}, ymmword ptr [{s} + {n} - 64]",
            "vmovdqu {d}, ymmword ptr [{s} + {n} - 32]",
            "vmovdqu ymmword ptr [{t} + {n} - 128], {a}",
            "vmovdqu ymmword ptr [{t} + {n} - 96], {b}",
            "vmovdqu ymmword ptr [{t} + {n} - 64], {c}",
            "vmovdqu ymmword ptr [{t} + {n} - 32], {d}",
            s = in(reg) src, t = in(reg) dst, n = in(reg) n, end = in(reg) n - 128,
            at = inout(reg) at => _,
            a = out(ymm_reg) _a, b = out(ymm_reg) _b, c = out(ymm_reg) _c, d = out(ymm_reg) _d,
            options(nostack),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        REP_FROM, STREAM_FROM, backward_loop, copy, copy_overlapping, forward_loop,
        rep_movsb_aligned, stream, up_to_256, usable,
    };

    /// A copy routine under test.
    type Copy = unsafe fn(*mut u8, *const u8, usize);

    /// Bytes that differ from their neighbours, so a copy off by one shows.
    /// What is copied is checked against these, worked out again: never
    /// against another copy (in a process whose `memcpy` is one of these,
    /// that would check them against themselves).
    fn pattern(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed.wrapping_mul(2_654_435_761) | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 7) as u8
            })
            .collect()
    }

    /// Around every destination: this many bytes of [`GUARD_BYTE`].
    const GUARD: usize = 96;
    const GUARD_BYTE: u8 = 0xA5;
    /// What the bytes around a destination must still be.
    const GUARDS: [u8; 512] = [GUARD_BYTE; 512];

    /// Whether `held` is `before` with `before[from..from + n]` put at `to`:
    /// three comparisons, no copy.
    fn moved(held: &[u8], before: &[u8], from: usize, to: usize, n: usize) -> bool {
        held[..to] == before[..to] && held[to..to + n] == before[from..from + n] && held[to + n..] == before[to + n..held.len()]
    }

    /// The first byte of `held` that [`moved`] finds wrong, from `to`.
    fn first_wrong(held: &[u8], before: &[u8], from: usize, to: usize, n: usize) -> Option<isize> {
        let want = |i: usize| if (to..to + n).contains(&i) { before[from + i - to] } else { before[i] };
        (0..held.len()).find(|&i| held[i] != want(i)).map(|i| i as isize - to as isize)
    }

    /// Copies `n` bytes with `routine` from `source` at `from` past a
    /// multiple of 64 to a destination at `to` past one, and checks that the
    /// destination holds the source's bytes and that no byte around it
    /// changed.
    fn check(routine: Copy, name: &str, n: usize, (from, to): (usize, usize), source: &[u8], into: &mut Vec<u8>) {
        let source_at = source.as_ptr().align_offset(64) + from;
        into.clear();
        into.resize(64 + GUARD + 64 + n + GUARD, GUARD_BYTE);
        let at = into.as_ptr().align_offset(64) + GUARD + to;
        // SAFETY: the source holds `source_at + n` bytes, the destination
        // `at + n` and more; they are apart.
        unsafe { routine(into.as_mut_ptr().add(at), source.as_ptr().add(source_at), n) };
        let copied = into[at..at + n] == source[source_at..source_at + n];
        if !copied || into[..at] != GUARDS[..at] || into[at + n..] != GUARDS[..into.len() - at - n] {
            let wrong = (0..into.len()).find(|&i| {
                let want = if (at..at + n).contains(&i) { source[source_at + i - at] } else { GUARD_BYTE };
                into[i] != want
            });
            let wrong = wrong.map(|w| w as isize - at as isize);
            panic!("{name}: n={n}, source +{from}, destination +{to}: byte {wrong:?} (of the copy) wrong");
        }
    }

    /// Every size of `sizes`, each at the alignments `pairs(n)` gives.
    fn sweep(routine: Copy, name: &str, sizes: impl Iterator<Item = usize>, pairs: impl Fn(usize) -> Vec<(usize, usize)>) {
        let source = pattern((8 << 10) + 128, 7);
        let mut into = Vec::new();
        for n in sizes {
            for pair in pairs(n) {
                check(routine, name, n, pair, &source, &mut into);
            }
        }
    }

    /// Source and destination alignments for size `n`: the usual ones in
    /// pairs, and two pairs that turn through all 64 of each side as `n`
    /// goes up.
    fn many(n: usize) -> Vec<(usize, usize)> {
        let usual = [0, 1, 7, 31, 32, 63];
        let mut pairs: Vec<(usize, usize)> = usual.iter().flat_map(|&a| usual.iter().map(move |&b| (a, b))).collect();
        pairs.push((n * 7 % 64, n * 13 % 64));
        pairs.push((n * 29 % 64, (n * 3 + 17) % 64));
        pairs
    }

    /// All 64 by 64 alignments.
    fn all_alignments(_: usize) -> Vec<(usize, usize)> {
        (0..64).flat_map(|a| (0..64).map(move |b| (a, b))).collect()
    }

    /// The sizes around each limit (a change of path), and of a step of the
    /// loops (a step more or less after the destination is aligned).
    fn edges() -> impl Iterator<Item = usize> {
        (0..=40).chain(60..=70).chain(124..=132).chain(250..=262).chain(380..=390).chain(REP_FROM - 3..=REP_FROM + 2)
    }

    #[test]
    fn the_processor_check_agrees_with_the_standard_library() {
        assert_eq!(usable(), std::arch::is_x86_feature_detected!("avx2"));
    }

    #[test]
    fn copies_of_every_size_to_4_kib_at_many_alignments() {
        if !usable() {
            eprintln!("no AVX2: not tested here");
            return;
        }
        // SAFETY (each): as the routine's, which `check` keeps.
        let routines: [(Copy, &str, std::ops::RangeInclusive<usize>); 7] = [
            (|d, s, n| unsafe { copy(d, s, n) }, "copy", 0..=4096),
            (|d, s, n| unsafe { copy_overlapping(d, s, n) }, "copy_overlapping, apart", 0..=4096),
            (|d, s, n| unsafe { up_to_256(d, s, n) }, "up_to_256", 0..=256),
            (|d, s, n| unsafe { forward_loop(d, s, n) }, "forward_loop", 257..=4096),
            (|d, s, n| unsafe { backward_loop(d, s, n) }, "backward_loop, apart", 257..=4096),
            (|d, s, n| unsafe { rep_movsb_aligned(d, s, n) }, "rep_movsb_aligned", 64..=4096),
            (|d, s, n| unsafe { stream(d, s, n) }, "stream", 256..=4096),
        ];
        for (routine, name, sizes) in routines {
            sweep(routine, name, sizes, many);
        }
    }

    #[test]
    fn copies_at_every_alignment_around_each_limit() {
        if !usable() {
            return;
        }
        // SAFETY (each): as the routine's, which `check` keeps.
        sweep(|d, s, n| unsafe { copy(d, s, n) }, "copy", edges(), all_alignments);
        sweep(|d, s, n| unsafe { copy_overlapping(d, s, n) }, "copy_overlapping, apart", edges(), all_alignments);
        sweep(|d, s, n| unsafe { stream(d, s, n) }, "stream", (256..=262).chain(380..=390), all_alignments);
    }

    #[test]
    fn copies_past_the_caches_are_whole() {
        if !usable() {
            return;
        }
        let source = pattern(STREAM_FROM + 4096 + 256, 3);
        let mut into = Vec::new();
        for n in [STREAM_FROM - 1, STREAM_FROM, STREAM_FROM + 1, STREAM_FROM + 63, STREAM_FROM + 127, STREAM_FROM + 4095] {
            for pair in [(0, 0), (1, 0), (0, 1), (33, 7), (63, 63)] {
                // SAFETY: as `copy`'s, which `check` keeps.
                check(|d, s, n| unsafe { copy(d, s, n) }, "copy", n, pair, &source, &mut into);
            }
        }
    }

    /// Room on either side of a move's source, more than any shift.
    const ROOM: usize = 160;

    /// Moves `n` bytes inside `buffer` (which holds `original` from a
    /// multiple of 64 on) from `ROOM + at` to there plus `shift`, and checks
    /// every byte of it against `original`.
    fn check_move(n: usize, at: usize, shift: isize, original: &[u8], buffer: &mut Vec<u8>) {
        buffer.clear();
        buffer.resize(64, 0);
        let base = buffer.as_ptr().align_offset(64);
        buffer.truncate(base);
        buffer.extend_from_slice(&original[..ROOM + at + n + ROOM]);
        let from = base + ROOM + at;
        let to = from.wrapping_add_signed(shift);
        // SAFETY: both ranges lie inside the buffer.
        unsafe { copy_overlapping(buffer.as_mut_ptr().add(to), buffer.as_ptr().add(from), n) };
        let (held, from, to) = (&buffer[base..], from - base, to - base);
        if !moved(held, original, from, to, n) {
            let wrong = first_wrong(held, original, from, to, n);
            panic!("copy_overlapping: n={n}, at +{at}, shift {shift}: byte {wrong:?} (of the destination) wrong");
        }
    }

    #[test]
    fn moves_of_every_size_to_4_kib_both_ways() {
        if !usable() {
            return;
        }
        let original = pattern(4096 + 64 + 2 * ROOM, 11);
        let mut buffer = Vec::new();
        let shifts: [isize; 26] = [0, 1, 2, 3, 4, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 96, 127, 128, 129, 130, 150, 155, 159, 160];
        for n in 0..=4096usize {
            let at = n * 11 % 64;
            for &shift in &shifts {
                check_move(n, at, shift, &original, &mut buffer);
                check_move(n, at, -shift, &original, &mut buffer);
            }
            // The two ranges just overlap, or just do not.
            for d in [n.saturating_sub(1), n, n + 1] {
                let d = d.min(ROOM) as isize;
                check_move(n, at, d, &original, &mut buffer);
                check_move(n, at, -d, &original, &mut buffer);
            }
        }
    }

    #[test]
    fn moves_at_every_alignment_around_each_limit() {
        if !usable() {
            return;
        }
        let original = pattern(4096 + 64 + 2 * ROOM + 64, 12);
        let mut buffer = Vec::new();
        for n in edges() {
            for at in 0..64 {
                for shift in [1isize, 31, 32, 33, 64, 127, 129] {
                    check_move(n, at, shift, &original, &mut buffer);
                    check_move(n, at, -shift, &original, &mut buffer);
                }
            }
        }
    }

    /// Long moves whose ranges overlap: by the loops, never by `rep movsb`
    /// or past the caches.
    #[test]
    fn long_moves_that_overlap() {
        if !usable() {
            return;
        }
        for n in [REP_FROM, REP_FROM + 1, 1 << 20, STREAM_FROM + 3] {
            for shift in [1isize, 63, 64, 4096, -1, -63, -64, -4096] {
                let original = pattern(n + 8192 + 64, 4);
                let mut buffer = original.clone();
                let base = buffer.as_ptr().align_offset(64) + 4096 + 5;
                let to = base.wrapping_add_signed(shift);
                // SAFETY: inside the buffer.
                unsafe { copy_overlapping(buffer.as_mut_ptr().add(to), buffer.as_ptr().add(base), n) };
                if !moved(&buffer, &original, base, to, n) {
                    let wrong = first_wrong(&buffer, &original, base, to, n);
                    panic!("copy_overlapping: n={n}, shift {shift}: byte {wrong:?} (of the destination) wrong");
                }
            }
        }
    }

    /// What the copy costs against `rep movsb` alone (the copy of before),
    /// by size, into a destination aligned and not; and the AVX2 loop alone
    /// past 256 bytes, to set [`REP_FROM`] by. Hot caches, one thread. Run
    /// with `--ignored --nocapture`, built with `-O`.
    #[test]
    #[ignore]
    fn speed_against_rep_movsb() {
        if !usable() {
            return;
        }
        /// # Safety
        /// As `memcpy`'s.
        unsafe fn rep_movsb(dst: *mut u8, src: *const u8, n: usize) {
            // SAFETY: the caller's.
            unsafe {
                core::arch::asm!(
                    "rep movsb",
                    inout("rdi") dst => _,
                    inout("rsi") src => _,
                    inout("rcx") n => _,
                    options(nostack, preserves_flags)
                );
            }
        }
        // SAFETY (both): as the routine's, which the loop below keeps.
        let by_size: Copy = |d, s, n| unsafe { copy(d, s, n) };
        let by_loop: Copy = |d, s, n| unsafe { forward_loop(d, s, n) };
        let source = pattern((8 << 20) + 128, 1);
        let mut into = vec![0u8; (8 << 20) + 128];
        for n in [8usize, 24, 64, 100, 256, 512, 1000, 2048, 4096, 16 << 10, 64 << 10, 1 << 20, 8 << 20] {
            for (from, to) in [(0usize, 0usize), (0, 1), (5, 37)] {
                let times = ((256 << 20) / n.max(64)).min(1 << 20);
                let mut best = [f64::MAX; 3];
                for _ in 0..5 {
                    for (k, routine) in [rep_movsb as Copy, by_size, by_loop].into_iter().enumerate().take(if n > 256 { 3 } else { 2 }) {
                        let started = std::time::Instant::now();
                        for _ in 0..times {
                            // SAFETY: inside both buffers.
                            unsafe { routine(std::hint::black_box(into.as_mut_ptr().add(to)), source.as_ptr().add(from), n) };
                        }
                        best[k] = best[k].min(started.elapsed().as_secs_f64());
                    }
                }
                let rate = |s: f64| (n * times) as f64 / s / 1e9;
                let (old, new) = (rate(best[0]), rate(best[1]));
                let by_loop = if n > 256 { format!(", the loop {:6.1}", rate(best[2])) } else { String::new() };
                println!("{n:>8} B, source +{from:<2} destination +{to:<2}: rep movsb {old:6.1} GB/s, by size {new:6.1}{by_loop}");
            }
        }
    }
}
