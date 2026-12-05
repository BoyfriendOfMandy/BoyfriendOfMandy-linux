//! Tests of the root-view reach record (`lower/reach.rs`, `VICTORY_ROOT_REACH`): with the switch
//! on, each load through a root SRV or UAV records, once a host wave, the end of what it read
//! and how far past the view's end; with it off, the programs translate byte for byte as main
//! gave them before the change.

use std::cell::{Cell, RefCell};

use super::super::shader::SLOT_REACH;
use super::reach::{TEST_ROOT_REACH, switch_value};
use super::tests::{INSPECT_OFFSETS, S_ENDPGM, lower_wave, root};
use crate::native::{ResourceType, RootParam, RootType, UsedResource};

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `s_mov_b32 s4, s0`, `s_mov_b32 s5, s1`, `s_mov_b32 s6, -1`, `s_mov_b32 s7, 0x11014fac`: a
/// buffer descriptor in s[4:7] built around the root view in s[0:1], with the record count of
/// all ones the console's code gives it.
const BUILT: [u32; 5] = [0xBE84_0300, 0xBE85_0301, 0xBE86_03C1, 0xBE87_03FF, 0x1101_4FAC];

/// `v_lshlrev_b32 v1, 2, v0`: four bytes a thread.
const BY_THREAD: u32 = 0x3402_0082;

/// `ds_write_b32 v0, v<reg>`: the load's result has an effect.
const fn ds_write(reg: u32) -> [u32; 2] {
    [0xD834_0000, reg << 8]
}

/// The title root parameter of the view in s[0:1].
const SLOT: u8 = 3;

/// The user data the evaluations read: s2 and s3 (root parameter 1) are 7 and 11; dword 4 is
/// the host's word of a root UAV's bias (`USER_VIEW_BIAS`, the first dword past the layout's).
const USER: [u32; 8] = [0, 0, 7, 11, BIAS, 0, 0, 0];

/// The bias the evaluations give a root UAV's view.
const BIAS: u32 = 4;

/// A program of the tests.
struct Case {
    name: &'static str,
    words: Vec<u32>,
    /// The kind of view the root parameter in s[0:1] is, and the parameter's type.
    kind: ResourceType,
    root: RootType,
    /// The title root parameter it is.
    slot: u8,
    /// The console wave sizes it is translated for (64: true).
    waves: &'static [bool],
    /// For lane 0, where the load's read ends past the view's start, if it is recorded.
    end: Option<u32>,
}

fn case(name: &'static str, body: &[u32], kind: ResourceType, end: Option<u32>) -> Case {
    let mut words = BUILT.to_vec();
    words.push(BY_THREAD);
    words.extend_from_slice(body);
    words.push(S_ENDPGM);
    Case { name, words, kind, root: RootType::Descriptor, slot: SLOT, waves: &[false, true], end }
}

/// The bytes of an element of buffer format 56.
fn format_56() -> u32 {
    super::buffer_format(56).expect("a format").0.iter().sum::<u32>() / 8
}

/// The programs: each reads through the root view in s[0:1] once, in the ways the lowering
/// has (a buffer load of dwords, of a 16-bit value, of four dwords through a root UAV, of a
/// typed format; a scalar buffer load; a global load), one of them under an EXEC mask; and
/// two that read through no root view this records (a root constant buffer, a table's view).
fn cases() -> Vec<Case> {
    let mut all = vec![
        // buffer_load_dword v5, v1, s[4:7], 0 offen offset:16
        case("dword", &[0xE030_1010, 0x8001_0501, ds_write(5)[0], ds_write(5)[1]], ResourceType::Srv, Some(16 + 4)),
        // buffer_load_ushort v5, v1, s[4:7], 0 offen offset:6
        case("ushort", &[0xE028_1006, 0x8001_0501, ds_write(5)[0], ds_write(5)[1]], ResourceType::Srv, Some(6 + 2)),
        // buffer_load_dwordx4 v[4:7], v1, s[4:7], 0 offen (a root UAV: its bias added)
        case("uav", &[0xE038_1000, 0x8001_0401, ds_write(7)[0], ds_write(7)[1]], ResourceType::Uav, Some(BIAS + 16)),
        // tbuffer_load_format_xyzw v[4:7], off, s[4:7], 0 format:56
        case("format", &[0xE9C3_0000, 0x8001_0400, ds_write(4)[0], ds_write(4)[1]], ResourceType::Srv, Some(format_56())),
        // s_buffer_load_dwordx2 s[8:9], s[4:7], 0x10; v_mov_b32 v2, s9
        case(
            "scalar",
            &[0xF424_0202, 0xFA00_0010, 0x7E04_0209, ds_write(2)[0], ds_write(2)[1]],
            ResourceType::Srv,
            Some(0x10 + 8),
        ),
        // v_cmp_gt_u32 vcc, s2, v0; s_and_saveexec_b32 s12, vcc_lo; s_cbranch_execz past the
        // load; buffer_load_dword v5, v1, s[4:7], 0 offen offset:16; ds_write_b32 v0, v5;
        // s_mov_b32 exec_lo, s12
        Case {
            waves: &[false],
            ..case(
                "masked",
                &[0x7D88_0002, 0xBE8C_3C6A, 0xBF88_0004, 0xE030_1010, 0x8001_0501, 0xD834_0000, 0x0000_0500, 0xBEFE_030C],
                ResourceType::Srv,
                Some(16 + 4),
            )
        },
        // The same in a console wave of 64: s_and_saveexec_b64 s[12:13], vcc; s_mov_b64 exec,
        // s[12:13].
        Case {
            waves: &[true],
            ..case(
                "masked64",
                &[0x7D88_0002, 0xBE8C_246A, 0xBF88_0004, 0xE030_1010, 0x8001_0501, 0xD834_0000, 0x0000_0500, 0xBEFE_040C],
                ResourceType::Srv,
                Some(16 + 4),
            )
        },
        // The scalar load through a root constant buffer: not recorded.
        case("constants", &[0xF424_0202, 0xFA00_0010, 0x7E04_0209, ds_write(2)[0], ds_write(2)[1]], ResourceType::Cbv, None),
    ];
    all.push(Case {
        name: "global",
        // s_lshl_b32 s6, s2, 2; s_add_u32 s4, s0, s6; s_addc_u32 s5, s1, 0; v_mov_b32 v1, s3;
        // v_lshlrev_b32 v1, 2, v1; global_load_dword v2, v1, s[4:5] offset:12; ds_write_b32 v0, v2
        words: vec![
            0x8F06_8202, 0x8004_0600, 0x8205_8001, 0x7E02_0203, 0x3402_0282, 0xDC30_800C, 0x0204_0001, 0xD834_0000,
            0x0000_0200, S_ENDPGM,
        ],
        kind: ResourceType::Srv,
        root: RootType::Descriptor,
        slot: SLOT,
        waves: &[false, true],
        end: Some((7 << 2) + (11 << 2) + 12 + 4),
    });
    // A table's view (s[0:1] a table pointer): s_mov_b32 s1, 0; s_load_dwordx4 s[4:7], s[0:1], 0;
    // buffer_load_dword v5, v1, s[4:7], 0 offen offset:16. Not recorded.
    let mut table = vec![0xBE81_0380, 0xF408_0100, 0xFA00_0000, BY_THREAD, 0xE030_1010, 0x8001_0501];
    table.extend(ds_write(5));
    table.push(S_ENDPGM);
    all.push(Case {
        name: "table",
        words: table,
        kind: ResourceType::Srv,
        root: RootType::Table,
        slot: SLOT,
        waves: &[false, true],
        end: None,
    });
    all
}

/// The layout and used resources of `c`: its view at s[0:1], two root constants at s[2:3]
/// (root parameter 1).
fn layout(c: &Case) -> (Vec<RootParam>, Vec<UsedResource>) {
    let view = root(c.root, 0, c.slot);
    let used = UsedResource {
        kind: c.kind,
        root: c.root,
        table_offset_dwords: 0,
        lower_bound: 0,
        stride: 0,
        dwords: 4,
        user_data: 0,
        slot: c.slot,
    };
    let constants = RootParam { sgprs: 2, ..root(RootType::Constants, 2, 1) };
    (vec![view, constants], vec![used])
}

/// `c` lowered in a console wave of 64 if `wave64`, with the switch `on`.
fn lowered(c: &Case, wave64: bool, on: bool) -> super::Lowered {
    let was = TEST_ROOT_REACH.replace(Some(on));
    let (l, u) = layout(c);
    let lowered = lower_wave(&c.words, l, u, wave64);
    TEST_ROOT_REACH.set(was);
    lowered.unwrap_or_else(|e| panic!("{}: {e:?}", c.name))
}

/// What main gave before the change (`fnv` of the DXIL), for each program of [`cases`] in its
/// order, in each of its wave sizes. (The changed functions' old forms are not kept in the
/// tests: their translations before the change stand for them.)
const BEFORE: [u64; 18] = [
    0x4efe_a671_bb55_c130,
    0x5467_3236_662b_8628,
    0x467e_6dc5_1ecf_1db4,
    0x50fd_7191_4665_4b85,
    0x5557_267e_f0ef_3efc,
    0xfe77_1af2_9373_3f69,
    0x395a_a58e_c72b_455a,
    0x9af0_2c76_94d6_a896,
    0x127c_23ec_6c8e_a0d5,
    0x14cf_75de_5b93_922a,
    0xc238_4363_4f7d_2776,
    0x17a2_989e_faa2_eb87,
    0xc94b_019c_d68e_5a42,
    0x3e02_10a1_415a_8266,
    0xe32a_102d_cc6d_49b7,
    0x0618_f628_8931_b74b,
    0xf74b_c5b3_b815_0d1d,
    0xb2d3_2668_fda6_ce67,
];

/// The DXIL of every program of [`cases`] in each of its wave sizes, with the switch `on`.
fn all_translations(on: bool) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for c in cases() {
        for &wave64 in c.waves {
            out.push(lowered(&c, wave64, on).dxil);
        }
    }
    out
}

/// Off, every program translates byte for byte as before the change.
#[test]
fn off_translates_exactly_as_before() {
    let got: Vec<u64> = all_translations(false).iter().map(|d| fnv(d)).collect();
    assert_eq!(got, BEFORE);
}

/// On, a program that reads through a recorded root view is another one, and the others are as
/// they were; the translations repeat.
#[test]
fn on_changes_only_programs_with_a_recorded_view_and_repeats() {
    let (off, on) = (all_translations(false), all_translations(true));
    let recorded: Vec<bool> = cases().iter().flat_map(|c| c.waves.iter().map(|_| c.end.is_some())).collect();
    for (n, ((a, b), &recorded)) in off.iter().zip(&on).zip(&recorded).enumerate() {
        assert_eq!(a != b, recorded, "translation {n}");
    }
    assert_eq!(on, all_translations(true));
}

thread_local! {
    /// Of the last lowering: the calls of each name ([`counted`]), and the record's atomics
    /// (their byte, and their value evaluated for lane 0, [`evaluated`]).
    static CALLS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static ATOMICS: RefCell<Vec<(Option<u32>, Option<u32>)>> = const { RefCell::new(Vec::new()) };
    /// The view's size the evaluation gives `getDimensions`.
    static SIZE: Cell<u32> = const { Cell::new(0) };
}

/// The calls [`CALLS`] counts, by name.
const COUNTED: [&str; 5] = [
    "dx.op.waveActiveOp.i32",
    "dx.op.waveIsFirstLane",
    "dx.op.getDimensions",
    "dx.op.atomicBinOp.i32",
    "dx.op.rawBufferLoad.f32",
];

/// What a lowered module computes for lane 0 of a group with the user data [`USER`], a view of
/// [`SIZE`] bytes, and wave operations over that lane alone.
fn host(name: &str, args: &[Option<u32>], field: Option<u32>) -> Option<u32> {
    match name {
        "dx.op.waveActiveOp.i32" => {
            // (an unsigned maximum)
            assert_eq!((args[2], args[3]), (Some(3), Some(1)));
            args[1]
        }
        "dx.op.getDimensions" => (field == Some(0)).then(|| SIZE.get()),
        "dx.op.cbufferLoadLegacy.i32" => USER.get(4 * args[2]? as usize + field? as usize).copied(),
        n if n.starts_with("dx.op.threadId") || n.starts_with("dx.op.flattenedThreadId") => Some(0),
        _ => None,
    }
}

fn evaluated(m: &super::super::bitcode::Module) {
    CALLS.set(COUNTED.iter().map(|n| m.call_args(n).count()).collect());
    ATOMICS.set(
        m.call_args("dx.op.atomicBinOp.i32")
            .map(|args| (m.int_value(args[3]).map(|b| b as u32), m.eval(args[6], &host)))
            .collect(),
    );
}

/// `c` lowered with the switch `on` and inspected ([`evaluated`]) for a view of `size` bytes.
fn inspected(c: &Case, wave64: bool, on: bool, size: u32) -> (super::Lowered, Vec<usize>, Vec<(Option<u32>, Option<u32>)>) {
    SIZE.set(size);
    INSPECT_OFFSETS.set(Some(evaluated));
    let lowered = lowered(c, wave64, on);
    assert!(INSPECT_OFFSETS.get().is_none(), "{}: inspected", c.name);
    (lowered, CALLS.take(), ATOMICS.take())
}

/// On, every load through a root SRV or UAV carries the record, and no other load does: two
/// unsigned wave maximums, the first lane's test, the view's size, one read of the record and
/// two atomic maximums more than off, through `u<SLOT_REACH>`; none through a root constant
/// buffer or a table's view.
#[test]
fn every_root_view_load_carries_the_record_with_the_wave_reduction() {
    for c in cases() {
        for &wave64 in c.waves {
            let what = format!("{} in a wave of {}", c.name, if wave64 { 64 } else { 32 });
            let (off, calls_off, _) = inspected(&c, wave64, false, 0);
            let (on, calls_on, _) = inspected(&c, wave64, true, 0);
            assert!(!off.root_uavs.contains(&SLOT_REACH), "{what}");
            let more: Vec<usize> = calls_on.iter().zip(&calls_off).map(|(a, b)| a - b).collect();
            if c.end.is_some() {
                assert_eq!(more, [2, 1, 1, 2, 1], "{what}: {COUNTED:?}");
                assert!(on.root_uavs.contains(&SLOT_REACH), "{what}");
                assert!(on.root_srvs.contains(&c.slot) || on.root_uavs.contains(&c.slot), "{what}: through the view");
            } else {
                assert_eq!(more, [0; 5], "{what}");
                assert!(!on.root_uavs.contains(&SLOT_REACH), "{what}");
            }
        }
    }
}

/// The record's two atomics hold, for lane 0, where the read ended past the view's start
/// (dword `2 * slot`), and how far past the view's end it went (dword `2 * slot + 1`): nothing
/// for a view that holds it, the rest for a shorter one (a null view, of no bytes, all of it).
#[test]
fn the_record_holds_the_end_of_the_read_and_what_lay_past_the_view() {
    let at = |k: u32| Some(u32::from(SLOT) * 8 + 4 * k);
    for c in cases() {
        let Some(end) = c.end else { continue };
        for &wave64 in c.waves {
            let what = format!("{} in a wave of {}", c.name, if wave64 { 64 } else { 32 });
            for size in [1 << 20, end, end - 2, 0] {
                let (_, _, atomics) = inspected(&c, wave64, true, size);
                let past = end.saturating_sub(size);
                assert_eq!(atomics, [(at(0), Some(end)), (at(1), Some(past))], "{what}, a view of {size} bytes");
            }
        }
    }
}

/// A root parameter past the record's places is not recorded.
#[test]
fn a_root_parameter_past_the_record_is_left_out() {
    let c = Case { slot: super::super::shader::REACH_SLOTS, ..cases().remove(0) };
    let (off, on) = (lowered(&c, false, false), lowered(&c, false, true));
    assert_eq!(off.dxil, on.dxil);
    let c = Case { slot: super::super::shader::REACH_SLOTS - 1, ..cases().remove(0) };
    assert!(lowered(&c, false, true).root_uavs.contains(&SLOT_REACH));
}

/// The switch is on for `1` alone.
#[test]
fn the_switch_is_on_for_1_alone() {
    use std::ffi::OsStr;
    assert!(switch_value(Some(OsStr::new("1"))));
    for off in [None, Some(OsStr::new("0")), Some(OsStr::new("")), Some(OsStr::new("yes")), Some(OsStr::new(" 1"))] {
        assert!(!switch_value(off), "{off:?}");
    }
}

/// On, every program of [`cases`] passes the DXIL validator (`dxil.dll`, where there is one:
/// Windows with an SDK).
#[cfg(windows)]
#[test]
fn on_every_program_validates() {
    use super::super::validator::Validator;
    let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) else {
        eprintln!("no dxil.dll; validation skipped");
        return;
    };
    for c in cases() {
        for &wave64 in c.waves {
            let mut dxil = lowered(&c, wave64, true).dxil;
            v.validate(&mut dxil).unwrap_or_else(|e| panic!("{} in a wave of {}: {e}", c.name, if wave64 { 64 } else { 32 }));
        }
    }
}
