//! Tests of the bounded wait loops (`lower/waits.rs`, `VICTORY_BOUNDED_WAITS`): with the switch
//! on, each wait loop the translation adds without a bound carries a counter and leaves at
//! [`WAIT_BOUND`]; with it off, the programs that have such loops translate byte for byte as
//! main gave them before the change.

use std::cell::{Cell, RefCell};

use super::super::paired_lower_tests::{
    NAMED, ds, emitted_on, k, lds_accesses, lds_subtracts, program, stores, vop1,
};
use super::waits::{TEST_BOUNDED_WAITS, WAIT_BOUND, switch_value};
use super::{Parts, lower};
use crate::native::{ComputeIo, HwStage, NativeProgram, RootParam, RootType, StageIo};
use crate::{io, ir, resource, structure};

/// What a latch's condition compares against with the switch on: the bound, and a counter.
const BOUNDED: &[(i64, bool)] = &[(WAIT_BOUND as i64, true)];

thread_local! {
    /// The latches of the last lowering ([`super::super::bitcode::Module::latches`]).
    static LATCHES: RefCell<Vec<(usize, usize, Vec<(i64, bool)>)>> = const { RefCell::new(Vec::new()) };
    /// The instructions of the last lowering ([`super::super::bitcode::Module::census`]).
    static TOTAL: Cell<u32> = const { Cell::new(0) };
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Runs `f` with the switch `on`, and with the lowering's latches and instruction count noted.
fn with_switch<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = TEST_BOUNDED_WAITS.replace(Some(on));
    super::tests::INSPECT_OFFSETS.set(Some(|m| {
        LATCHES.set(m.latches());
        TOTAL.set(m.census().counts[0]);
    }));
    let r = f();
    assert!(super::tests::INSPECT_OFFSETS.take().is_none(), "lowered");
    TEST_BOUNDED_WAITS.set(was);
    r
}

/// Every lane writes s0 to LDS dword 0, then takes the minimum (`ds_min_f32`) or the maximum
/// (`ds_max_f32`) of it and its thread index's bits as floats, then reads it: a
/// compare-exchange loop on the host (`Lower::lds_float_min_max`).
fn lds_float_min_max(max: bool) -> NativeProgram {
    let mut body = vec![
        vop1(0x01, 5, k(0)), // v_mov_b32 v5, 0
        vop1(0x01, 1, 0),    // v_mov_b32 v1, s0
    ];
    body.extend(ds(0x0D, 0, 5, 1, 0, 0, 0)); // ds_write_b32 v5, v1
    body.extend(ds(if max { 0x13 } else { 0x12 }, 0, 5, 0, 0, 0, 0)); // ds_max_f32 / ds_min_f32 v5, v0
    body.extend(ds(0x36, 4, 5, 0, 0, 0, 0)); // ds_read_b32 v4, v5
    body.extend(stores([4, 0, 0, 0]));
    program(&body, 64, true)
}

/// The program of `lower::tests::half_meet_orders_a_128_thread_lds_region`: a group of two
/// console waves whose LDS write and read sit in a branch that not every lane takes.
fn half_meet_program() -> NativeProgram {
    let words = [
        0x7E02_0281u32,          // v_mov_b32 v1, 1
        0x7D88_0000,             // v_cmp_gt_u32 vcc, s0, v0
        0xBE8C_246A,             // s_and_saveexec_b64 s[12:13], vcc
        0xBF88_0004,             // s_cbranch_execz past the LDS pair
        0x36 << 26 | 0x0D << 18, // ds_write_b32
        1 << 8 | 1,
        0x36 << 26 | 0x36 << 18, // ds_read_b32
        2 << 24 | 1,
        0xBEFE_040C, // s_mov_b64 exec, s[12:13]
        0xBF81_0000, // s_endpgm
    ];
    NativeProgram {
        stage: HwStage::Cs,
        wave64: true,
        vgprs: 16,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 2,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: vec![],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 1 << 15 | 2 << 1,
            threads: [128, 1, 1],
        }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    }
}

/// [`half_meet_program`] lowered on a host of 32-lane waves with its branch taken by the whole
/// console wave and the halves meeting on their own (`with_half_meets`): the DXIL, and how many
/// half-meets it made.
fn half_meet_lowered() -> (Vec<u8>, u32) {
    let native = half_meet_program();
    let p = ir::build(&native.code, true, 16).unwrap();
    let branch = p
        .blocks
        .iter()
        .position(|b| b.insts.iter().any(|i| i.name() == "s_cbranch_execz"))
        .unwrap();
    let st = structure::structure_wide(&p, &[branch].into_iter().collect()).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let io = io::raise(&p, &native).unwrap();
    let was = super::TEST_HOST_WAVE.replace(Some(32));
    let lowered = super::with_half_meets(|| {
        lower(&Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: vec![],
            outputs: vec![],
            prims: vec![],
            mesh_stride: 0,
        })
    });
    super::TEST_HOST_WAVE.set(was);
    let lowered = lowered.expect("a meet per console wave");
    (lowered.dxil, lowered.half_meets)
}

/// `native` translated as the shader cache asks (`emit`) on a host of `host` lanes, named for
/// the paired form or not: its DXIL.
fn emitted(native: &NativeProgram, host: u32, named: bool) -> Vec<u8> {
    let (shader, _) = emitted_on(native, if named { NAMED } else { None }, host);
    shader.expect("translated").dxil
}

/// The programs with a wait loop: each with its name.
fn with_waits() -> Vec<(&'static str, NativeProgram)> {
    let returning = lds_accesses()
        .into_iter()
        .find(|c| c.0.starts_with("ds_sub_rtn_u32"))
        .expect("the returning subtract");
    vec![
        ("sub", lds_subtracts(false)),
        ("neg", lds_subtracts(true)),
        ("max", lds_float_min_max(true)),
        ("min", lds_float_min_max(false)),
        ("rtn", returning.1),
    ]
}

/// What main gave before the change, with the switch off (`fnv` of the DXIL), for each program
/// of [`with_waits`] on hosts of 32 and of 64 lanes, named for the paired form and not, then the
/// half-meet's. (The changed functions' old forms are not kept in the tests: their translations
/// before the change stand for them.)
const BEFORE: [u64; 21] = [
    0x25ea_b36d_3445_298c,
    0x2cf6_86c2_c364_c8fd,
    0x2ca9_3e17_17a7_0fd5,
    0x2ca9_3e17_17a7_0fd5,
    0x25ea_b36d_3445_298c,
    0x2cf6_86c2_c364_c8fd,
    0x2ca9_3e17_17a7_0fd5,
    0x2ca9_3e17_17a7_0fd5,
    0x2d63_4849_cb06_7505,
    0x2d63_4849_cb06_7505,
    0xc921_8274_da37_f71b,
    0xc921_8274_da37_f71b,
    0x6305_0d0c_9e0c_1c32,
    0x6305_0d0c_9e0c_1c32,
    0x4863_6fc0_c64e_3b14,
    0x4863_6fc0_c64e_3b14,
    0x5153_7680_479a_6cd2,
    0xb491_031c_9d90_67de,
    0x2a31_e3c8_7c4e_4e8c,
    0x2a31_e3c8_7c4e_4e8c,
    0x46be_a35d_cdee_16a8,
];

/// The DXIL of every program of [`BEFORE`], in its order, with the switch `on`.
fn all_translations(on: bool) -> Vec<Vec<u8>> {
    let was = TEST_BOUNDED_WAITS.replace(Some(on));
    let mut out = Vec::new();
    for (_, native) in with_waits() {
        for (host, named) in [(32, false), (32, true), (64, false), (64, true)] {
            out.push(emitted(&native, host, named));
        }
    }
    out.push(half_meet_lowered().0);
    TEST_BOUNDED_WAITS.set(was);
    out
}

/// Off, every program with a wait loop translates byte for byte as before the change.
#[test]
fn off_translates_exactly_as_before() {
    let got: Vec<u64> = all_translations(false).iter().map(|d| fnv(d)).collect();
    assert_eq!(got, BEFORE);
}

/// On, each of those programs is another one (its loops bounded); the translations repeat, so
/// [`BEFORE`] can stand for main's.
#[test]
fn on_changes_each_and_translations_repeat() {
    let (off, on) = (all_translations(false), all_translations(true));
    for (n, (a, b)) in off.iter().zip(&on).enumerate() {
        assert_ne!(a, b, "translation {n}");
    }
    assert_eq!(off, all_translations(false));
    assert_eq!(on, all_translations(true));
}

/// A loop's latch ([`super::super::bitcode::Module::latches`]).
type Latch = (usize, usize, Vec<(i64, bool)>);

/// The wait loops a lowering with the switch on bounded that the same lowering with it off left
/// without a bound: each latch of `off` whose condition compares nothing against a constant
/// compares, in `on`, a counter against the bound, and has an exit; every other latch (a loop
/// the translation bounded already) is as it was. Their count.
fn bounded_loops(on: &[Latch], off: &[Latch]) -> usize {
    assert_eq!(on.len(), off.len(), "on {on:?}, off {off:?}");
    let mut loops = 0;
    for ((back, leave, now), (_, _, before)) in on.iter().zip(off) {
        if before.is_empty() {
            assert_eq!(now, BOUNDED, "on {on:?}");
            assert_ne!(back, leave, "the loop has an exit");
            loops += 1;
        } else {
            assert_eq!(now, before, "a loop bounded before");
        }
    }
    loops
}

/// On, the compare-exchange loop of an LDS subtract, of an add of a negation and of a float
/// minimum and maximum (on a host of 64 lanes, and on one of 32, in the paired form where it takes
/// the program: a loop for each console lane of a thread) leaves when its exchange lands or when
/// its counter, a phi from 0 plus 1 an attempt, reaches the bound: four instructions more a loop
/// (the counter's phi and add, the compare, the OR). Off, it leaves when its exchange lands
/// alone, as before.
#[test]
fn compare_exchange_loops_carry_a_counter_and_an_exit() {
    for (name, native) in with_waits() {
        for (host, named) in [(64, false), (32, true)] {
            let on = with_switch(true, || emitted(&native, host, named));
            let (latches_on, total_on) = (LATCHES.take(), TOTAL.get());
            let off = with_switch(false, || emitted(&native, host, named));
            let (latches_off, total_off) = (LATCHES.take(), TOTAL.get());
            let loops = bounded_loops(&latches_on, &latches_off);
            assert!(
                loops >= 1,
                "{name} on a host of {host}: no compare-exchange loop"
            );
            assert_eq!(
                total_on,
                total_off + 4 * loops as u32,
                "{name} on a host of {host}"
            );
            assert_ne!(on, off, "{name} on a host of {host}");
        }
    }
}

/// On, each half-meet's wait for the other half of its console wave leaves when the other half's
/// count has come or when its poll counter reaches the bound: two instructions more (the
/// compare, the OR), on the counter it already kept for the tally. Off, as before.
#[test]
fn the_half_meet_wait_carries_a_counter_and_an_exit() {
    let (on, meets) = with_switch(true, half_meet_lowered);
    let (latches_on, total_on) = (LATCHES.take(), TOTAL.get());
    let (off, _) = with_switch(false, half_meet_lowered);
    let (latches_off, total_off) = (LATCHES.take(), TOTAL.get());
    assert!(meets >= 1, "no half-meet");
    assert_eq!(bounded_loops(&latches_on, &latches_off), meets as usize);
    assert_eq!(total_on, total_off + 2 * meets);
    assert_ne!(on, off);
}

/// The switch is on for `1` alone.
#[test]
fn the_switch_is_on_for_1_alone() {
    use std::ffi::OsStr;
    assert!(switch_value(Some(OsStr::new("1"))));
    for off in [
        None,
        Some(OsStr::new("0")),
        Some(OsStr::new("")),
        Some(OsStr::new("yes")),
        Some(OsStr::new(" 1")),
    ] {
        assert!(!switch_value(off), "{off:?}");
    }
}
