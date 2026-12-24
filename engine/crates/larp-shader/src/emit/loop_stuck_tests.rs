//! `LARP_LOOP_STUCK` (`lower.rs` `stuck_check`): a lane stopped by the iteration limit of a
//! loop that leaves by its own exit marks itself, and the loops around it leave at their
//! next pass. Lowered with no GPU from a small console compute program with two
//! nested loops. The program is from ka1qux / Clancy (7039251a26, 38f648c104;
//! GPL-3.0-or-later).
//!
//! The program (wave32, 64 threads a group): loop O runs 8 passes; on each, loop I runs once,
//! except on the lanes with `(tid & 3) | group == 0`, which never leave it by their own test.
//! Each lane stores `I << 8 | O`.

use super::bitcode::{Ran, WATCHED};
use super::{lower, validator};
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

const EXEC_LO: u32 = 126;
const VCC_LO: u32 = 106;
/// A VGPR as a VOP source operand.
const V: u32 = 256;

const fn s_mov_b32(sdst: u32, src0: u32) -> u32 {
    0xBE80_0300 | sdst << 16 | src0
}

const fn s_and_b32(sdst: u32, src0: u32, src1: u32) -> u32 {
    0x8000_0000 | 0x0E << 23 | sdst << 16 | src1 << 8 | src0
}

/// SOPP; `offset` in dwords from the next instruction.
const fn sopp(op: u32, offset: i16) -> u32 {
    0xBF80_0000 | op << 16 | offset as u16 as u32
}

const fn v_mov_b32(vdst: u32, src0: u32) -> u32 {
    0x7E00_0200 | vdst << 17 | src0
}

const fn vop2(op: u32, vdst: u32, src0: u32, vsrc1: u32) -> u32 {
    op << 25 | vdst << 17 | (vsrc1 & 0xFF) << 9 | src0
}

const fn vopc(op: u32, src0: u32, vsrc1: u32) -> u32 {
    0x7C00_0000 | op << 17 | (vsrc1 & 0xFF) << 9 | src0
}

/// An inline integer constant as a source operand.
const fn k(n: u32) -> u32 {
    128 + n
}

const V_LSHLREV_B32: u32 = 0x1A;
const V_AND_B32: u32 = 0x1B;
const V_OR_B32: u32 = 0x1C;
const V_ADD_NC_U32: u32 = 0x25;
const V_CMP_EQ_U32: u32 = 0xC2;
const V_CMP_GT_U32: u32 = 0xC4;
const S_ENDPGM: u32 = 0x01;
const S_BRANCH: u32 = 0x02;
const S_CBRANCH_EXECZ: u32 = 0x08;
const S_BARRIER: u32 = 0x0A;

/// The program of the module notes. User SGPRs: s0..s3 root constants, s4 the table of the
/// output buffer; s5 the group id.
fn nested_program() -> Vec<u32> {
    nested(false)
}

/// [`nested_program`], with a group barrier in loop O after loop I when `meets`.
fn nested(meets: bool) -> Vec<u32> {
    let mut w = vec![s_mov_b32(21, 5), s_mov_b32(5, k(0))];
    // s_load_dwordx4 s[8:11], s[4:5], 0
    w.extend([0x3D << 26 | 0x02 << 18 | 8 << 6 | 4 >> 1, 125 << 25]);
    w.extend([
        v_mov_b32(1, k(0)),             // v1: loop I's count, over every pass of O
        v_mov_b32(6, k(0)),             // v6: loop O's count
        vop2(V_AND_B32, 2, k(3), V),    // v2 = tid & 3
        vop2(V_OR_B32, 2, 21, V + 2),   // v2 |= group
        s_mov_b32(20, EXEC_LO),         // s20: exec before the loops
        // O's header
        vop2(V_ADD_NC_U32, 6, k(1), V + 6),
        s_mov_b32(22, EXEC_LO), // s22: exec before I
        // I's header
        vop2(V_ADD_NC_U32, 1, k(1), V + 1),
        vopc(V_CMP_EQ_U32, k(0), V + 2), // stays while v2 == 0
        s_and_b32(EXEC_LO, EXEC_LO, VCC_LO),
        sopp(S_CBRANCH_EXECZ, 1), // to I's exit
        sopp(S_BRANCH, -5),       // I's latch, to I's header
        // I's exit
        s_mov_b32(EXEC_LO, 22),
    ]);
    if meets {
        w.push(sopp(S_BARRIER, 0));
    }
    let back = if meets { -13 } else { -12 };
    w.extend([
        vopc(V_CMP_GT_U32, k(8), V + 6), // stays while 8 > v6
        s_and_b32(EXEC_LO, EXEC_LO, VCC_LO),
        sopp(S_CBRANCH_EXECZ, 1), // to O's exit
        sopp(S_BRANCH, back),     // O's latch, to O's header
        // O's exit
        s_mov_b32(EXEC_LO, 20),
        vop2(V_LSHLREV_B32, 4, k(8), V + 1), // v4 = I << 8
        vop2(V_OR_B32, 4, V + 4, V + 6),     // v4 |= O
        v_mov_b32(5, 21),                    // v5 = group
        vop2(V_LSHLREV_B32, 5, k(6), V + 5), // v5 *= 64
    ]);
    w.extend([
        vop2(V_ADD_NC_U32, 5, V + 5, V),     // v5 += tid
        vop2(V_LSHLREV_B32, 5, k(2), V + 5), // v5 *= 4
    ]);
    // buffer_store_dword v4, v5, s[8:11], 0 offen
    w.extend([0xE000_0000 | 0x1C << 18 | 1 << 12, 0x80 << 24 | (8 >> 2) << 16 | 4 << 8 | 5]);
    w.push(sopp(S_ENDPGM, 0));
    w
}

/// `words` as the console's compute program, lowered.
fn lower_words(words: &[u32]) -> lower::Lowered {
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 8,
        layout: vec![
            RootParam {
                root: RootType::Constants,
                table_offset_dwords: 0,
                sgprs: 4,
                base_register: 0,
                user_data: 0,
                slot: 0,
            },
            RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 4,
                slot: 1,
            },
        ],
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        }],
        // 5 user SGPRs (s0..s4), the group id in s5
        io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1 | 1 << 7, threads: [64, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, &native).expect("io::raise");
    lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    })
    .expect("lower")
}

thread_local! {
    /// For tests on this thread: [`super::loop_stuck`], whatever the environment says.
    pub(super) static STUCK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `words` lowered with `LARP_LOOP_EXIT` and `LARP_LOOP_STUCK` as given: the program, and what
/// its lanes 0 (stuck in loop I) and 1 did, as (loop I's passes, loop O's, blocks run).
fn lowered(words: &[u32], exit: bool, stuck: bool) -> (lower::Lowered, [(i64, i64, usize); 2]) {
    STUCK.set(Some(stuck));
    WATCHED.set(Some((vec![0, 1], Vec::new())));
    let facts = super::TranslatorFacts { loop_exit: exit, ..Default::default() };
    let l = super::with_facts(facts, || lower_words(words));
    STUCK.set(None);
    let (_, ran) = WATCHED.take().expect("lanes");
    let of = |r: &Ran| {
        let stores: Vec<_> = r.calls.iter().filter(|c| c.0.contains("ufferStore")).collect();
        let [(_, args)] = stores[..] else { panic!("one store: {:?}", r.calls) };
        // (the value is the first of the four after the handle and the place)
        (args[4] >> 8, args[4] & 0xFF, r.blocks.expect("ended"))
    };
    let lanes = [of(&ran[0]), of(&ran[1])];
    (l, lanes)
}

fn validates(l: &lower::Lowered) {
    if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        v.validate(&mut l.dxil.clone()).expect("DXIL validation failed");
    }
}

/// The limit of a compute program's loops.
const LIMIT: i64 = 4096;

/// A lane stuck in the inner loop runs to its limit once, then leaves the outer loop as well;
/// without `LARP_LOOP_STUCK` it runs to it again on each of the outer loop's 8 passes. A lane
/// that leaves by itself does the same either way.
#[test]
fn a_stuck_inner_loop_runs_to_its_limit_once() {
    let (on, [stuck, fine]) = lowered(&nested_program(), true, true);
    let (off, [again, same]) = lowered(&nested_program(), true, false);
    assert_eq!((stuck.0, stuck.1), (LIMIT, 1));
    assert_eq!((again.0, again.1), (8 * LIMIT, 8));
    assert_eq!((fine.0, fine.1), (8, 8));
    assert_eq!(fine, same);
    assert!(stuck.2 * 7 < again.2, "{} blocks, {} without", stuck.2, again.2);
    assert_ne!(on.dxil, off.dxil);
    validates(&on);
    validates(&off);
}

/// Without a way out of their own (`LARP_LOOP_EXIT` off, no barrier) the limit ends the
/// program: there is nothing to mark, and the switch changes nothing.
#[test]
fn a_limit_that_ends_the_program_needs_no_mark() {
    let facts = super::TranslatorFacts::default();
    let of = |stuck| {
        STUCK.set(Some(stuck));
        let l = super::with_facts(facts, || lower_words(&nested_program()));
        STUCK.set(None);
        l.dxil
    };
    assert_eq!(of(true), of(false));
}

/// A loop where the group meets leaves by its own count alone: a lane stopped in an earlier
/// loop would otherwise leave it before the others and leave them waiting at its barrier. The
/// loop inside it still leaves at once when it is entered again.
#[test]
fn a_loop_where_the_group_meets_goes_on() {
    for exit in [false, true] {
        let (l, [stuck, fine]) = lowered(&nested(true), exit, true);
        // (a folded limit is tested one pass later than a latch's)
        let first = LIMIT + i64::from(!exit);
        assert_eq!((stuck.0, stuck.1), (first + 7, 8), "loop exit {exit}");
        assert_eq!((fine.0, fine.1), (8, 8));
        validates(&l);
    }
}
