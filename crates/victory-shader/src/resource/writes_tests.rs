//! Tests of the write census (`resource/writes.rs`) on synthetic programs: each kind of store
//! the design names comes out as that kind, a join of different views and a per-lane
//! descriptor come out picked, and loads are not counted.

use super::writes::{View, Write, WriteCensus, WriteKind, WriteTo, view_of, writes};
use super::{Resources, RootIndexedView, Source, Tracer, track};
use crate::ir::Program;
use crate::native::{HwStage, RootParam, RootType};

const S_ENDPGM: u32 = 0xBF81_0000;
/// `v_mov_b32 v0, 0`
const V0_ZERO: u32 = 0x7E00_0280;
/// `buffer_store_dword v0, off, s[8:11], 0`
const STORE_S8: [u32; 2] = [0xE070_0000, 0x8002_0000];

/// A root parameter of `root` in user data `user_data` on (`sgprs` of them), at root
/// signature slot `slot`.
fn param(root: RootType, user_data: u8, sgprs: u32, slot: u8) -> RootParam {
    RootParam {
        root,
        table_offset_dwords: 0,
        sgprs,
        base_register: 0,
        user_data,
        slot,
    }
}

/// `words` as a compute program, traced.
fn traced(words: &[u32], layout: &[RootParam]) -> (Program, Resources) {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let p = crate::ir::build(&code, false, 256).unwrap();
    let lanes = crate::structure::structure(&p).ok();
    let res = track(&p, layout, HwStage::Cs, lanes.as_ref()).unwrap();
    (p, res)
}

/// The writes of `words`, a compute program with the root parameters `layout`.
fn writes_of(words: &[u32], layout: &[RootParam]) -> Vec<Write> {
    let (p, res) = traced(words, layout);
    let lanes = crate::structure::structure(&p).ok();
    writes(&p, layout, HwStage::Cs, lanes.as_ref(), &res).unwrap()
}

/// The kinds, targets and views of `writes`.
fn shapes(writes: &[Write]) -> Vec<(WriteTo, WriteKind, Option<View>)> {
    writes.iter().map(|w| (w.to, w.kind, w.view)).collect()
}

/// A buffer store through the descriptor at `offsets` of the table in s0, one each.
fn table_stores(offsets: &[u32]) -> Vec<u32> {
    let mut w = vec![
        0xBE82_0300, // s_mov_b32 s2, s0
        0xBE83_0380, // s_mov_b32 s3, 0
        V0_ZERO,
    ];
    for &offset in offsets {
        w.extend([0xF408_0201, 0xFA00_0000 | offset]); // s_load_dwordx4 s[8:11], s[2:3], offset
        w.extend(STORE_S8);
    }
    w.push(S_ENDPGM);
    w
}

/// A buffer store through the table entry at s0 + (s1 << 5) + 0x20, and with `two_terms` + (s2 << 5)
/// besides (`resource::tests::TWO_TERM_TABLE_LOAD`, a store in place of its load).
fn indexed_store(two_terms: bool) -> Vec<u32> {
    let mut w = vec![
        0x8F06_8501, // s_lshl_b32 s6, s1, 5
        0x8004_0600, // s_add_u32 s4, s0, s6
        0xBE85_0380, // s_mov_b32 s5, 0
        0x8F07_8502, // s_lshl_b32 s7, s2, 5
        0xF408_0202,
        if two_terms { 0x0E00_0020 } else { 0xFA00_0020 }, // s_load_dwordx4 s[8:11], s[4:5], (s7) offset:32
        V0_ZERO,
    ];
    w.extend(STORE_S8);
    w.push(S_ENDPGM);
    w
}

/// Stores through a table's entries at offsets known at translation are fixed, each with its
/// view; two stores through one view are one view.
#[test]
fn a_store_through_a_tables_entry_is_fixed() {
    let layout = [param(RootType::Table, 0, 1, 3)];
    let w = writes_of(&table_stores(&[0x20, 0x40, 0x20]), &layout);
    let view = |byte_offset| {
        Some(View::Table {
            slot: 3,
            byte_offset,
        })
    };
    assert_eq!(
        shapes(&w),
        [
            (WriteTo::Buffer, WriteKind::Fixed, view(0x20)),
            (WriteTo::Buffer, WriteKind::Fixed, view(0x40)),
            (WriteTo::Buffer, WriteKind::Fixed, view(0x20)),
        ]
    );
    assert_eq!(
        WriteCensus::of(&w),
        WriteCensus {
            buffer: [3, 0, 0, 0],
            image: [0; 4],
            buffer_views: [2, 0]
        }
    );
}

/// A store through a table's entry at an index a root constant gives is root-indexed, with the
/// view the layer can evaluate at bind time; the same index from another table (no constant), or
/// with a second computed term, is picked; so is an entry of the heap itself.
#[test]
fn a_store_at_a_root_constants_index_is_root_indexed() {
    let indexed = [
        param(RootType::Table, 0, 1, 2),
        param(RootType::Constants, 1, 2, 5),
    ];
    let w = writes_of(&indexed_store(false), &indexed);
    let view = RootIndexedView {
        table_slot: 2,
        constant_slot: 5,
        constant_dword: 0,
        byte_offset: 32,
        shift: 5,
    };
    assert_eq!(
        shapes(&w),
        [(
            WriteTo::Buffer,
            WriteKind::RootIndexed,
            Some(View::Indexed(view))
        )]
    );
    assert_eq!(WriteCensus::of(&w).buffer_views, [0, 1]);

    let picked = [(WriteTo::Buffer, WriteKind::Picked, None)];
    assert_eq!(
        shapes(&writes_of(&indexed_store(true), &indexed)),
        picked,
        "two computed terms"
    );
    let no_constant = [
        param(RootType::Table, 0, 1, 2),
        param(RootType::Table, 1, 1, 5),
    ];
    assert_eq!(
        shapes(&writes_of(&indexed_store(false), &no_constant)),
        picked,
        "an index from a table"
    );
    let heap = [
        param(RootType::ResourceHeap, 0, 1, 2),
        param(RootType::Constants, 1, 2, 5),
    ];
    assert_eq!(
        shapes(&writes_of(&indexed_store(false), &heap)),
        picked,
        "the heap itself"
    );
}

/// A buffer descriptor the code builds around a root descriptor's address is that root view:
/// fixed.
#[test]
fn a_store_through_a_root_view_is_fixed() {
    let words = [
        0x8801_FF0B,
        0x0010_0000, // s_or_b32 s1, s11, 0x100000
        0xBE80_030A, // s_mov_b32 s0, s10
        0xBE82_03C1, // s_mov_b32 s2, -1
        0xBE83_03FF,
        0x1101_4FAC, // s_mov_b32 s3, 0x11014fac
        V0_ZERO,
        0xE070_0000,
        0x8000_0000, // buffer_store_dword v0, off, s[0:3], 0
        S_ENDPGM,
    ];
    let w = writes_of(&words, &[param(RootType::Descriptor, 10, 2, 4)]);
    assert_eq!(
        shapes(&w),
        [(
            WriteTo::Buffer,
            WriteKind::Fixed,
            Some(View::Root { slot: 4 })
        )]
    );
    assert_eq!(WriteCensus::of(&w).buffer_views, [1, 0]);
}

/// A global store to an address in root constants names no view: by address.
#[test]
fn a_global_store_is_by_address() {
    let words = [
        0x7E00_0200, // v_mov_b32 v0, s0
        0x7E02_0201, // v_mov_b32 v1, s1
        0x7E04_0285, // v_mov_b32 v2, 5
        0xDC70_8000,
        0x007D_0200, // global_store_dword v[0:1], v2, off
        S_ENDPGM,
    ];
    let w = writes_of(&words, &[param(RootType::Constants, 0, 2, 0)]);
    assert_eq!(shapes(&w), [(WriteTo::Buffer, WriteKind::Address, None)]);
    assert_eq!(WriteCensus::of(&w).buffer, [0, 0, 0, 1]);
}

/// An image store through a table's entry counts as an image's, fixed.
#[test]
fn an_image_store_is_counted_apart() {
    let words = [
        0xBE82_0300, // s_mov_b32 s2, s0
        0xBE83_0380, // s_mov_b32 s3, 0
        0xF40C_0201,
        0xFA00_0000, // s_load_dwordx8 s[8:15], s[2:3], 0
        0x7E00_0280, // v_mov_b32 v0, 0
        0x7E02_0280, // v_mov_b32 v1, 0
        0xF020_1F08,
        0x0002_0300, // image_store v[3:6], v[0:1], s[8:15] dmask:0xf 2D
        S_ENDPGM,
    ];
    let w = writes_of(&words, &[param(RootType::Table, 0, 1, 1)]);
    let view = Some(View::Table {
        slot: 1,
        byte_offset: 0,
    });
    assert_eq!(shapes(&w), [(WriteTo::Image, WriteKind::Fixed, view)]);
    assert_eq!(
        WriteCensus::of(&w),
        WriteCensus {
            buffer: [0; 4],
            image: [1, 0, 0, 0],
            buffer_views: [0, 0]
        }
    );
}

/// Loads are not counted (`resource::tests::TWO_TERM_TABLE_LOAD`: a buffer load and an LDS
/// write).
#[test]
fn loads_are_not_stores() {
    let layout = [
        param(RootType::Table, 0, 1, 0),
        param(RootType::Constants, 1, 2, 1),
    ];
    assert!(writes_of(&super::tests::TWO_TERM_TABLE_LOAD, &layout).is_empty());
}

/// Paths that join one view name it; paths that join different views, a descriptor each lane
/// has its own of, and one read from the heap are picked; one built around a non-root address
/// and a constant one are by address.
#[test]
fn joins_and_per_lane_descriptors() {
    let layout = [param(RootType::Table, 0, 1, 3)];
    let (p, res) = traced(&table_stores(&[0x20, 0x40]), &layout);
    let lanes = crate::structure::structure(&p).ok();
    let t = Tracer::new(&p, &layout, HwStage::Cs, lanes.as_ref()).unwrap();
    let (a, b) = (
        res.descriptors[0].source.clone(),
        res.descriptors[1].source.clone(),
    );
    let site = res.descriptors[0].site;
    let view = |src: &Source| view_of(&t, &layout, &res, site, src);
    let at = |byte_offset| {
        Ok(View::Table {
            slot: 3,
            byte_offset,
        })
    };
    assert_eq!((view(&a), view(&b)), (at(0x20), at(0x40)));
    let phi = |args: Vec<Source>| Source::Phi { block: 0, args };
    assert_eq!(view(&phi(vec![a.clone(), a.clone()])), at(0x20));
    assert_eq!(
        view(&phi(vec![a.clone(), b.clone()])),
        Err(WriteKind::Picked)
    );
    assert_eq!(view(&phi(vec![])), Err(WriteKind::Picked));
    let scc = crate::ir::Value(0);
    assert_eq!(
        view(&Source::Select {
            scc,
            args: vec![b.clone(), b.clone()]
        }),
        at(0x40)
    );
    let Source::Loaded { load, first } = a else {
        panic!("{a:?}")
    };
    assert_eq!(
        view(&Source::Fetched { load, first }),
        Err(WriteKind::Picked)
    );
    assert_eq!(
        view(&Source::Lanes {
            mask: scc,
            args: vec![a.clone(), a.clone()]
        }),
        Err(WriteKind::Picked)
    );
    assert_eq!(
        view(&Source::LanePhi {
            block: 0,
            args: vec![Some(a.clone())]
        }),
        Err(WriteKind::Picked)
    );
    let unknown_load = Source::Loaded {
        load: (9, 9),
        first: 0,
    };
    assert_eq!(view(&unknown_load), Err(WriteKind::Picked));
    assert_eq!(view(&Source::Constant(vec![0; 4])), Err(WriteKind::Address));
    let built = Source::Built {
        address: res.scalar[0].1,
        bits: 0,
        words: [0, 0],
    };
    assert_eq!(
        view(&built),
        Err(WriteKind::Address),
        "built around a table's address"
    );
}
