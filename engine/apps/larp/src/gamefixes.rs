//! [Vilocity 1.0.9, Voidopcode, `gamefixes.rs`; GPL-3.0-or-later] Small fixes to the title's own code, for stops a console never reaches: each is a few
//! bytes of the retail build, compared before anything is written and placed before the title runs.
//! `LARP_GAME_FIXES=0` leaves them all out.
//!
//! - **A full element pool** (title+0xC32580 takes an element): with no free element, or no storage,
//!   it ran `int3` at +0xC32642. It now leaves by its own way out for "nothing", 0, which every caller
//!   tests for.
//! - **The streaming wait's deadlock check**: `int3` at +0x2279DAA, right before the jump to the
//!   function's normal return. The wait goes on instead; the next frames ask again.
//! - **A child object that is gone**: a composite object calls each of its children through the
//!   child's function table. A child whose memory was cleared has none (freed memory keeps its
//!   contents on the console), and the call read 0x28. Such a child is skipped, in both loops.
//! - **The batch contexts of the frame's jobs**: the title makes a fixed number at boot and runs
//!   `int3` at +0x8F67E7 when a batch finds none free, as it can with few processors. Four times as
//!   many are made.
//! - **A person's object with no model info** (title+0x625430): the model info of the second object
//!   it is given is looked up by the object's model id (+0x9C) and read without a check, where the
//!   first object's is checked; an id with none faulted reading +0x15 (title+0x62569D), about ten
//!   minutes into busy play. That one call now gives an empty model info when there is none: no flag
//!   set, so the code goes on its own way for neither flag.
//! - **The loading screen's first frames** (title+0x4E310F0 uploads the global constants): it takes room in a
//!   ring that another start-up job makes a few hundred milliseconds later, and ran `int3` at +0x31F50 when
//!   it came first, seconds after a start. Until the ring is there the upload is left out, as the function
//!   itself does when nothing changed; what is to be uploaded stays marked.
//! - **An interior with no bounds** (title+0x50E7220 looks through a pool as an object is moved): an entry
//!   being streamed in or out has no bounds yet, and the read through it faulted at +0x50E732E. Such an entry
//!   gives an inside-out box, which the title's own test skips.
//! - **A person or vehicle deleted while it is already going** (title+0x24A5ED0 and +0x2363D20): the title takes
//!   its record away before its place in the pool is free, and both removals use the record without a check: a
//!   write to 0x14 at +0x24A5EEE, reads of 0x6A0 at +0x2363D4C and, of the vehicle it hangs on, at +0x2363D86.
//!   A mod that deletes people and vehicles again and again (F3's No NPCs) gets there. With no record they now
//!   get one that says "already leaving", and the title's own tests for that end the matter.

//! - **A car whose records are in two documents**, as a mod's can be: a document adds a record of its car's wheels
//!   and one of its lamps to the title's lists, and takes them out as it is let go. The title looked for them by the
//!   model's name alone, so the other document's could go and the one that stayed lay in freed memory, where the
//!   next car of that model read its wheels (title+0xFD0890). It now looks for the record itself, in those two
//!   lists and the four others with the same code. For a model in one document nothing changes.
//! - **A job worker going to sleep** (title+0x221C381) looked into the queue it shares, then marked itself idle and
//!   looked into its own queue again. A job put into the shared queue between the two woke nobody, and waited for the
//!   next wake-up. It now marks itself idle first and looks into both.
//!
//! Left out here: its changes of the picture, and its wait at the full queue of render jobs, whose lock
//! call `subrender` replaces.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::run::gi_ultra::BUILD as RETAIL_BUILD;

/// Code changed in place: its offset in the image, its bytes and what replaces them.
struct Patch {
    what: &'static str,
    rva: usize,
    old: &'static [u8],
    new: &'static [u8],
}

/// `xor edi, edi; jmp <the epilogue, which returns rdi>`, then the stop both checks of the pool jump
/// to: it becomes a jump back to the first instruction. Nothing else enters the two bytes after it.
const FULL_POOL: Patch = Patch {
    what: "a full element pool gives nothing",
    rva: 0xC3_263B,
    old: &[0x31, 0xFF, 0xE9, 0xA6, 0, 0, 0, 0xCC, 0x31, 0xFF],
    new: &[0x31, 0xFF, 0xE9, 0xA6, 0, 0, 0, 0xEB, 0xF7, 0xCC],
};
/// `int3; jmp <the normal return>`.
const STREAM_WAIT: Patch = Patch {
    what: "the streaming wait goes on past its deadlock check",
    rva: 0x227_9DAA,
    old: &[0xCC, 0xEB, 0x94],
    new: &[0x90, 0xEB, 0x94],
};
/// The shared queue's look (`mov rcx, [rdi+30h]; test rcx, rcx; je; call <take a job>; test rax, rax; jne`), then
/// `xor eax, eax; xchg [rsi+10h], eax` (idle), as the second first and the look after it. A job found there goes the
/// way of one found by the look at its own queue that follows, which marks the worker busy again.
const WORKER_IDLE: Patch = Patch {
    what: "a job worker is idle before its last look for work",
    rva: 0x221_C381,
    old: &[
        0x48, 0x8B, 0x4F, 0x30, 0x48, 0x85, 0xC9, 0x74, 0x0E, 0xE8, 0x61, 0x16, 0xB8, 0x02, 0x48, 0x85, 0xC0, 0x0F,
        0x85, 0xD2, 0xFE, 0xFF, 0xFF, 0x31, 0xC0, 0x87, 0x46, 0x10,
    ],
    new: &[
        0x31, 0xC0, 0x87, 0x46, 0x10, 0x48, 0x8B, 0x4F, 0x30, 0x48, 0x85, 0xC9, 0x74, 0x0E, 0xE8, 0x5C, 0x16, 0xB8,
        0x02, 0x48, 0x85, 0xC0, 0x0F, 0x85, 0x0D, 0, 0, 0,
    ],
};
const PATCHES: [Patch; 3] = [FULL_POOL, STREAM_WAIT, WORKER_IDLE];

/// Writes all of `patches` at `base`, or none.
///
/// # Safety
/// As [`larp_loader::patch`], for each of them.
unsafe fn all_or_none(base: usize, patches: &[Patch]) -> Result<(), (usize, larp_loader::DetourError)> {
    for (i, p) in patches.iter().enumerate() {
        // SAFETY: the caller's word.
        if let Err(e) = unsafe { larp_loader::patch(base + p.rva, p.old, p.new) } {
            for done in &patches[..i] {
                // SAFETY: as above: the bytes just written, put back.
                let _ = unsafe { larp_loader::patch(base + done.rva, done.new, done.old) };
            }
            return Err((p.rva, e));
        }
    }
    Ok(())
}

/// The title's removals of a document's record from a list of records by model name, one for each list: the same code
/// six times. The fourth is the wheels', the third the lamps'.
const RECORD_REMOVALS: [usize; 6] = [0xED_1640, 0x2E0_ED80, 0x32D_3770, 0x32D_3B00, 0x32D_8650, 0x32D_8910];

/// The removal at `removal` looks for its record instead of the record's name: `mov rax, [rcx+8]` (the name) as
/// `mov rax, rcx`; the `jne` to the search through every entry as `jmp`, since the other search goes by the names'
/// order; in it `cmp [rbx+0x20], rax` (an entry's name) as `cmp [rbx+0x10], rax` (its record).
const fn own_record(removal: usize) -> [Patch; 3] {
    let what = "a document takes its own record of a model out";
    [
        Patch { what, rva: removal + 0x19, old: &[0x48, 0x8B, 0x41, 0x08], new: &[0x48, 0x89, 0xC8, 0x90] },
        Patch { what, rva: removal + 0x26, old: &[0x75, 0x06], new: &[0xEB, 0x06] },
        Patch { what, rva: removal + 0x60, old: &[0x48, 0x39, 0x43, 0x20], new: &[0x48, 0x39, 0x43, 0x10] },
    ]
}

/// `mov rax, [r15]; call [rax+0x28]`: the state handed to each child. The stand-in does the same, or
/// for a child with no table returns 0x2C further on, at the loop's test (+0xDAB11F).
const CHILD_STATE: Patch = Patch {
    what: "a child object that is gone is not called",
    rva: 0xDA_B0EE,
    old: &[0x49, 0x8B, 0x07, 0xFF, 0x50, 0x28],
    // mov rax, [r15]; test rax, rax; jz +3; jmp [rax+0x28]; add qword [rsp], 0x2C; ret
    new: &[0x49, 0x8B, 0x07, 0x48, 0x85, 0xC0, 0x74, 0x03, 0xFF, 0x60, 0x28, 0x48, 0x83, 0x04, 0x24, 0x2C, 0xC3],
};
/// `mov edx, 0x1D458290`: the first of three questions asked of each child. The stand-in does the same,
/// or for a child with no table returns 0x3A further on, at the next child (+0xDAB196).
const CHILD_ASKED: Patch = Patch {
    what: "a child object that is gone is not asked",
    rva: 0xDA_B157,
    old: &[0xBA, 0x90, 0x82, 0x45, 0x1D],
    // cmp qword [rdi], 0; je +6; mov edx, 0x1D458290; ret; add qword [rsp], 0x3A; ret
    new: &[0x48, 0x83, 0x3F, 0, 0x74, 0x06, 0xBA, 0x90, 0x82, 0x45, 0x1D, 0xC3, 0x48, 0x83, 0x04, 0x24, 0x3A, 0xC3],
};
/// Their `new` is a stand-in put elsewhere and called ([`larp_loader::call_stub`]).
const STUBS: [Patch; 2] = [CHILD_STATE, CHILD_ASKED];

/// The one call, by the maker of the batch contexts, of the title's lookup of a pool's size.
const CONTEXTS_ASKED: usize = 0x5AD_A160;
const CONTEXTS_ASKED_OLD: [u8; 5] = [0xE8, 0xDB, 0x4D, 0x5F, 0xFF];
const POOL_SIZE: usize = 0x50C_EF40;
/// 38.5 KB each, made once: 4,096 are 150 MB, and far below the title's 17-bit index.
const MOST_CONTEXTS: u32 = 4096;

/// The title's lookup, as it is.
static LOOKUP: AtomicUsize = AtomicUsize::new(0);

/// The call of the model-info lookup for a person's second object, the only place its answer goes unchecked.
const MODEL_INFO_CALL: usize = 0x62_5698;
const MODEL_INFO_CALL_OLD: [u8; 5] = [0xE8, 0xE3, 0x0B, 0x8D, 0x04];
/// The lookup `(model id) -> model info, or 0`.
const MODEL_INFO_LOOKUP: usize = 0x4EF_6280;
/// The title's lookup, as it is.
static MODEL_INFO: AtomicUsize = AtomicUsize::new(0);
/// What that call gives for an id with no model info. The code after it reads two bytes, +0x15 and +0xA1,
/// for one flag each: none is set, and it keeps nothing of it.
static NO_MODEL_INFO: [u8; 0xA2] = [0; 0xA2];
/// How often an id had none (said in the log at 1, 2, 4, 8, ...).
static NO_MODEL_INFO_GIVEN: AtomicU32 = AtomicU32::new(0);

/// In place of that one call of the lookup.
extern "system" fn model_info_or_none(id: u32) -> usize {
    // SAFETY: the title's lookup (`install`), with the call's own argument.
    let lookup: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(MODEL_INFO.load(Ordering::Acquire)) };
    let found = lookup(id);
    if found != 0 {
        return found;
    }
    let times = NO_MODEL_INFO_GIVEN.fetch_add(1, Ordering::Relaxed).saturating_add(1);
    if times.is_power_of_two() {
        tracing::warn!(id, times, "game fixes: a person's object with no model info, read as one with no flags");
    }
    NO_MODEL_INFO.as_ptr() as usize
}

/// `global constants upload (list, table, buffer)`: `push r14; push rsi; push rdi; push rbp; push rbx; sub rsp, 0x70`.
const UPLOAD: usize = 0x4E3_10F0;
const UPLOAD_OLD: [u8; 10] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x70];
/// The ring's memory and its state, 8 bytes each: the job that makes it writes the state, then the memory.
const RING: [usize; 2] = [0x77A_E318, 0x77A_E348];
/// The title's upload, as it is.
static UPLOAD_OWN: AtomicUsize = AtomicUsize::new(0);
/// Where the image is mapped, for [`RING`].
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The ring was seen made: it stays.
static RING_MADE: AtomicBool = AtomicBool::new(false);

/// Whether the upload takes room in the ring: only with a table and no buffer of the caller's.
fn takes_the_ring(table: usize, buffer: usize) -> bool {
    table != 0 && buffer == 0
}

extern "system" fn upload_once_the_ring_is_made(list: usize, table: usize, buffer: usize) {
    if takes_the_ring(table, buffer) && !RING_MADE.load(Ordering::Acquire) {
        // SAFETY: two aligned words of the title's mapped image ([`install`]).
        let [memory, state] = RING.map(|at| unsafe { &*((BASE.load(Ordering::Acquire) + at) as *const AtomicUsize) });
        // (The memory first: it is written last.)
        if memory.load(Ordering::Acquire) == 0 || state.load(Ordering::Acquire) == 0 {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::info!("game fixes: the loading screen came before its constants' ring: the upload waits for it"));
            return;
        }
        RING_MADE.store(true, Ordering::Release);
    }
    // SAFETY: the title's function (`install`), with the call's own arguments.
    let own: extern "system" fn(usize, usize, usize) = unsafe { std::mem::transmute(UPLOAD_OWN.load(Ordering::Acquire)) };
    own(list, table, buffer)
}

/// The one call of `lea rax, [rcx+0x70]; ret`, an interior's bounds, that no check comes before.
const BOUNDS_CALL: usize = 0x50E_7329;
const BOUNDS_CALL_OLD: [u8; 5] = [0xE8, 0xE2, 0x02, 0, 0];
const BOUNDS_AT: usize = 0x70;
/// Bounds whose least is past their most, on 16 bytes as the title's aligned reads need: the title tests each
/// axis for least <= most and goes on to the next entry where one fails.
#[repr(C, align(16))]
struct Bounds {
    least: [f32; 4],
    most: [f32; 4],
}
static NO_BOUNDS: Bounds = Bounds { least: [1.0, 1.0, 1.0, 0.0], most: [-1.0, -1.0, -1.0, 0.0] };
/// How often an entry had none (said in the log at 1, 2, 4, 8, ...).
static NO_BOUNDS_GIVEN: AtomicU32 = AtomicU32::new(0);

/// In place of that one call.
extern "system" fn bounds_or_none(interior: usize) -> usize {
    if interior != 0 {
        return interior + BOUNDS_AT;
    }
    let times = NO_BOUNDS_GIVEN.fetch_add(1, Ordering::Relaxed).saturating_add(1);
    if times.is_power_of_two() {
        tracing::warn!(times, "game fixes: an interior with no bounds yet, passed over");
    }
    &raw const NO_BOUNDS as usize
}

/// The skinning blocks' free list, walked for a block large enough: `cmp eax, r11d; jne`, where only the list's
/// end stops it. A link of -1 (a block out of the list) then goes round for ever, and every thread that wants
/// the list's lock stands with it. With `jb` a link past the end is the end too: none is free, as the title has it.
const BLOCK_WALKS: [Patch; 2] = [
    Patch {
        what: "a broken link ends the search for a skinning block",
        rva: 0x262_6879,
        old: &[0x41, 0x0F, 0xBF, 0x42, 0x04, 0x44, 0x39, 0xD8, 0x75, 0xE4],
        new: &[0x41, 0x0F, 0xBF, 0x42, 0x04, 0x44, 0x39, 0xD8, 0x72, 0xE4],
    },
    Patch {
        what: "a broken link ends the search for a skinning block from the end",
        rva: 0x262_6979,
        old: &[0x41, 0x0F, 0xBF, 0x42, 0x06, 0x44, 0x39, 0xD8, 0x75, 0xE4],
        new: &[0x41, 0x0F, 0xBF, 0x42, 0x06, 0x44, 0x39, 0xD8, 0x72, 0xE4],
    },
];

/// Gives a skinning block back: `push r15; push r14; push r13; ...`.
const BLOCK_FREE: usize = 0xAD_5100;
const BLOCK_FREE_OLD: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
/// The title's own, as it is.
static BLOCK_FREE_OWN: AtomicUsize = AtomicUsize::new(0);
/// How many blocks there are, where they lie, and the first number of those that can be free.
const BLOCKS: [usize; 3] = [0x908_F01C, 0x908_F020, 0x908_F02E];
/// A block's 20 bytes in 16-bit words: the next and the one before in memory, its two links in the free list,
/// then its place and its size, 32 bits each.
const BLOCK_WORDS: usize = 10;

/// Whether the walk from block `id` back to a free one (numbered `first_free` and up) ends in the list.
fn comes_to_a_free_block(blocks: &[u16], first_free: u16, id: u16) -> bool {
    let mut at = usize::from(id);
    for _ in 0..blocks.len() / BLOCK_WORDS {
        let Some(&before) = blocks.get(at * BLOCK_WORDS + 1) else { return false };
        at = usize::from(before);
        if before >= first_free {
            return at < blocks.len() / BLOCK_WORDS;
        }
    }
    false
}

/// In place of the giving back of a skinning block. The title walks to the free block before it with no end to
/// the walk: in a list that goes round, the frame stood for ever. Such a block is kept instead.
extern "system" fn block_free(id: u16) {
    let base = BASE.load(Ordering::Acquire);
    let [count, at, first_free] = BLOCKS;
    // SAFETY: the title's own words for this list and the list itself, read under the lock its callers hold.
    let (blocks, first_free) = unsafe {
        let count = ((base + count) as *const u32).read_volatile() as usize;
        let at = ((base + at) as *const *const u16).read_volatile();
        (std::slice::from_raw_parts(at, count * BLOCK_WORDS), ((base + first_free) as *const u16).read_volatile())
    };
    let size = blocks.get(usize::from(id) * BLOCK_WORDS + 6..).and_then(|b| b.get(..2));
    // (With no size it holds nothing, and the title lets it be.)
    if size.is_some_and(|s| s != [0, 0]) && !comes_to_a_free_block(blocks, first_free, id) {
        static TIMES: AtomicU32 = AtomicU32::new(0);
        let times = TIMES.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        if times.is_power_of_two() {
            tracing::warn!(id, times, "game fixes: the list of skinning blocks is broken: a block is kept, the game goes on");
        }
        return;
    }
    // SAFETY: the title's function (`install`), with the call's own argument.
    let own: extern "system" fn(u16) = unsafe { std::mem::transmute(BLOCK_FREE_OWN.load(Ordering::Acquire)) };
    own(id)
}

/// A call of a removal that uses the record it looks up unchecked, and what is called in place of the lookup.
struct RecordCall {
    what: &'static str,
    at: usize,
    old: [u8; 5],
    /// `(entity id) -> record, or 0`.
    lookup: usize,
    own: &'static AtomicUsize,
    ours: extern "system" fn(u32) -> usize,
}

/// The title's two lookups, as they are.
static PERSON_RECORD: AtomicUsize = AtomicUsize::new(0);
static VEHICLE_RECORD: AtomicUsize = AtomicUsize::new(0);
const RECORD_CALLS: [RecordCall; 3] = [
    RecordCall {
        what: "a person already leaving is not deleted again",
        at: 0x24A_5EE9,
        old: [0xE8, 0x62, 0x32, 0x9B, 0x02],
        lookup: 0x4E5_9150,
        own: &PERSON_RECORD,
        ours: person_record,
    },
    RecordCall {
        what: "a vehicle already leaving is not deleted again",
        at: 0x236_3D47,
        old: [0xE8, 0xF4, 0x25, 0xA5, 0x02],
        lookup: 0x4DB_6340,
        own: &VEHICLE_RECORD,
        ours: vehicle_record,
    },
    RecordCall {
        what: "a vehicle may hang on one already leaving",
        at: 0x236_3D81,
        old: [0xE8, 0xBA, 0x25, 0xA5, 0x02],
        lookup: 0x4DB_6340,
        own: &VEHICLE_RECORD,
        ours: vehicle_record,
    },
];

/// The record given for one that is gone, with the flags each removal tests for "already leaving": a person's
/// bit 0 at +0x14 (set again, so it is written), a vehicle's bits 1 and 3 at +0x6A0. Nothing else of it is used.
static LEAVING: [AtomicU32; 0x6A4 / 4] = {
    let mut words = [const { AtomicU32::new(0) }; 0x6A4 / 4];
    words[0x14 / 4] = AtomicU32::new(1);
    words[0x6A0 / 4] = AtomicU32::new(0xA);
    words
};
/// How often a record was gone (said in the log at 1, 2, 4, 8, ...).
static LEAVING_GIVEN: AtomicU32 = AtomicU32::new(0);

extern "system" fn person_record(id: u32) -> usize {
    record_or_leaving(&PERSON_RECORD, id, "person")
}

extern "system" fn vehicle_record(id: u32) -> usize {
    record_or_leaving(&VEHICLE_RECORD, id, "vehicle")
}

fn record_or_leaving(own: &AtomicUsize, id: u32, what: &str) -> usize {
    // SAFETY: the title's lookup (`install`), with the call's own argument.
    let lookup: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(own.load(Ordering::Acquire)) };
    let found = lookup(id);
    if found != 0 {
        return found;
    }
    let times = LEAVING_GIVEN.fetch_add(1, Ordering::Relaxed).saturating_add(1);
    if times.is_power_of_two() {
        tracing::warn!(id, times, "game fixes: a {what} already leaving was deleted again: let go");
    }
    LEAVING.as_ptr() as usize
}

fn more_contexts(own: u32) -> u32 {
    own.saturating_mul(4).min(MOST_CONTEXTS).max(own)
}

/// In place of that one call of the lookup `(table, buckets, pool, default) -> count`.
extern "system" fn contexts_asked(table: usize, buckets: u32, pool: u32, default: u32) -> u32 {
    // SAFETY: the title's lookup (`install`), with the call's own arguments.
    let lookup: extern "system" fn(usize, u32, u32, u32) -> u32 = unsafe { std::mem::transmute(LOOKUP.load(Ordering::Acquire)) };
    let own = lookup(table, buckets, pool, default);
    let made = more_contexts(own);
    tracing::info!(own, made, "game fixes: batch contexts for the frame's jobs");
    made
}

/// Places them in the image at `base`, if it is the retail build. Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    if blake3_hex != RETAIL_BUILD {
        tracing::warn!("game fixes: none for this build");
        return;
    }
    if std::env::var("LARP_GAME_FIXES").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("game fixes: left out (LARP_GAME_FIXES=0)");
        return;
    }
    let said = |what: &str, rva: usize, placed: Result<(), larp_loader::DetourError>| match placed {
        Ok(()) => tracing::info!("game fixes: {what} (title+{rva:#x})"),
        Err(e) => tracing::warn!("game fixes: {what}: not placed at title+{rva:#x}: {e}"),
    };
    for p in PATCHES.iter().chain(&BLOCK_WALKS) {
        // SAFETY: the bytes are the retail build's (its hash), mapped at `base`, and compared before they
        // are written; no title code runs yet.
        said(p.what, p.rva, unsafe { larp_loader::patch(base + p.rva, p.old, p.new) });
    }
    for removal in RECORD_REMOVALS {
        let patches = own_record(removal);
        // SAFETY: as above; each is one instruction for another of its length.
        said(patches[0].what, removal, unsafe { all_or_none(base, &patches) }.map_err(|(_, e)| e));
    }
    for p in STUBS {
        // SAFETY: as above; no branch enters either site but at its first instruction, and each stand-in
        // leaves the registers the code after it reads.
        said(p.what, p.rva, unsafe { larp_loader::call_stub(base + p.rva, p.old, p.new) });
    }
    LOOKUP.store(base + POOL_SIZE, Ordering::Release);
    // SAFETY: as above; `contexts_asked` has the lookup's signature.
    said("more batch contexts", CONTEXTS_ASKED, unsafe {
        larp_loader::call_site(base + CONTEXTS_ASKED, &CONTEXTS_ASKED_OLD, contexts_asked as *const () as usize)
    });
    MODEL_INFO.store(base + MODEL_INFO_LOOKUP, Ordering::Release);
    // SAFETY: as above; `model_info_or_none` has the lookup's signature, and keeps the registers the code after
    // the call reads (rbx, rbp, rsi, rdi and r14 are callee-saved).
    said("a person's object with no model info is read as one with no flags", MODEL_INFO_CALL, unsafe {
        larp_loader::call_site(base + MODEL_INFO_CALL, &MODEL_INFO_CALL_OLD, model_info_or_none as *const () as usize)
    });
    BASE.store(base, Ordering::Release);
    // SAFETY: as above; the ten bytes are whole instructions with no address in them, and the stand-in has the
    // function's signature.
    said("the loading screen's constants wait for their ring", UPLOAD, unsafe {
        larp_loader::detour(base + UPLOAD, &UPLOAD_OLD, &[], upload_once_the_ring_is_made as *const () as usize, &UPLOAD_OWN)
    });
    // SAFETY: as above; the stand-in has the signature of the function called there.
    said("an interior with no bounds is passed over", BOUNDS_CALL, unsafe {
        larp_loader::call_site(base + BOUNDS_CALL, &BOUNDS_CALL_OLD, bounds_or_none as *const () as usize)
    });
    // SAFETY: as above; the six bytes are whole instructions with no address in them, and the stand-in has the
    // function's signature.
    said("a broken list of skinning blocks does not stop the game", BLOCK_FREE, unsafe {
        larp_loader::detour(base + BLOCK_FREE, &BLOCK_FREE_OLD, &[], block_free as *const () as usize, &BLOCK_FREE_OWN)
    });
    for c in RECORD_CALLS {
        c.own.store(base + c.lookup, Ordering::Release);
        // SAFETY: as above; the stand-in has the lookup's signature, and the code after each call reads only
        // its answer and registers a callee keeps.
        said(c.what, c.at, unsafe { larp_loader::call_site(base + c.at, &c.old, c.ours as *const () as usize) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(at: *const u8, bytes: usize, kind: u32, protect: u32) -> *mut u8;
    }
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const PAGE_EXECUTE_READWRITE: u32 = 0x40;

    /// `code` in a page that can run, kept for the test process's life (its stand-ins lie near it).
    fn page(code: &[u8]) -> usize {
        // SAFETY: a new page, larger than the code.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!page.is_null() && code.len() <= 0x1000);
            page.copy_from_nonoverlapping(code.as_ptr(), code.len());
            page as usize
        }
    }

    /// A take shaped as the title's: an empty list (`0x1FFFE`) jumps to the stop, anything else makes 7.
    fn take(full: &Patch) -> (usize, usize) {
        let mut code = vec![0x57, 0x81, 0xF9, 0xFE, 0xFF, 0x01, 0x00, 0x74, 0x00, 0xBF, 7, 0, 0, 0, 0xE9, 0, 0, 0, 0];
        let window = code.len();
        code[8] = (window + 7 - 9) as u8;
        let done = window + 7 + 0xA6;
        code[15..19].copy_from_slice(&((done - window) as u32).to_le_bytes());
        code.extend_from_slice(full.old);
        code.resize(done, 0xCC);
        code.extend_from_slice(&[0x48, 0x89, 0xF8, 0x5F, 0xC3]); // mov rax, rdi; pop rdi; ret
        (page(&code), window)
    }

    /// Blocks 0..4 in use and 4..8 for free ones; 6 and 7 are the free list's two ends. Block 3 lies after 2,
    /// after 1, after 0, after the free block 4.
    fn blocks() -> Vec<u16> {
        let mut b = vec![0xFFFF; 8 * BLOCK_WORDS];
        for (id, before) in [(0, 4), (1, 0), (2, 1), (3, 2), (4, 6)] {
            b[id * BLOCK_WORDS + 1] = before;
        }
        b
    }

    #[test]
    fn a_list_of_blocks_that_goes_round_is_told_from_a_whole_one() {
        let mut b = blocks();
        assert!((0..4).all(|id| comes_to_a_free_block(&b, 4, id)));
        b[BLOCK_WORDS + 1] = 2; // (1 lies after 2, and 2 after 1)
        assert!(comes_to_a_free_block(&b, 4, 0), "not on the ring");
        assert!(!comes_to_a_free_block(&b, 4, 3), "the title's walk never ended here");
        b[BLOCK_WORDS + 1] = 0xFFFF;
        assert!(!comes_to_a_free_block(&b, 4, 3), "a link out of the list");
    }

    #[test]
    fn a_link_out_of_the_list_ends_the_search_for_a_block() {
        // The title's walk: rcx the blocks, edx the size wanted, r8d the list's end, r9d the first; at most 100 steps
        // here, so that the title's own loop ends too. Gives the steps left.
        let run = |p: &Patch, blocks: &[u16]| {
            let mut code = vec![0x45, 0x89, 0xC3, 0x44, 0x89, 0xC8, 0x49, 0x89, 0xC8, 0xB9, 100, 0, 0, 0]; // mov r11d, r8d; mov eax, r9d; mov r8, rcx; mov ecx, 100
            let top = code.len();
            code.extend_from_slice(&[0xFF, 0xC9, 0x74, 0]); // dec ecx; jz out
            let out = code.len();
            code.extend_from_slice(&[0x44, 0x0F, 0xB7, 0xD0, 0x47, 0x8D, 0x14, 0x92, 0x4F, 0x8D, 0x14, 0x90]); // movzx r10d, ax; lea r10d, [r10+r10*4]; lea r10, [r8+r10*4]
            code.extend_from_slice(p.new);
            let end = code.len();
            code[end - 1] = (top as i64 - end as i64) as u8;
            code[end - 2] = p.new[8];
            code[out - 1] = (end - out) as u8;
            code.extend_from_slice(&[0x89, 0xC8, 0xC3]); // mov eax, ecx; ret
            // SAFETY: the code above; block 5's -1 is followed only by the title's own test, to block 65535, which the list below holds.
            let f: extern "system" fn(*const u16, u32, u32, u32) -> u32 = unsafe { std::mem::transmute(page(&code)) };
            f(blocks.as_ptr(), 1, 7, 4)
        };
        let mut blocks = vec![0xFFFF_u16; 0x1_0000 * BLOCK_WORDS];
        for link in [2, 3] {
            blocks[4 * BLOCK_WORDS + link] = 5;
        }
        for p in &BLOCK_WALKS {
            let title = Patch { what: p.what, rva: p.rva, old: p.old, new: p.old };
            assert_eq!(run(&title, &blocks), 0, "{}: the title's goes on for ever", p.what);
            assert_eq!(run(p, &blocks), 98, "{}: two steps, 4 and 5", p.what);
        }
    }

    /// The moved call and jumps still go where the title's own do: the queue's take, the look at
    /// the worker's own queue, and the start of the way for a job found by that look.
    #[test]
    fn a_worker_marks_itself_idle_and_then_looks_into_both_queues() {
        let to = |code: &[u8], at: usize, len: usize| {
            let rel = match len {
                2 => i64::from(code[at + 1] as i8),
                _ => i64::from(i32::from_le_bytes(code[at + len - 4..at + len].try_into().unwrap())),
            };
            (WORKER_IDLE.rva + at + len) as i64 + rel
        };
        let (old, new) = (WORKER_IDLE.old, WORKER_IDLE.new);
        assert_eq!(old.len(), new.len());
        assert_eq!(new[..5], old[23..], "idle first");
        assert_eq!((to(old, 9, 5), to(new, 14, 5)), (0x4D9_D9F0, 0x4D9_D9F0), "the same call");
        assert_eq!(to(new, 12, 2), 0x221_C39D, "no shared queue: the look at its own");
        assert_eq!(to(new, 22, 6), 0x221_C3AA, "a job found: busy again, and run");
    }

    #[test]
    fn a_full_pool_gives_nothing_and_others_are_as_before() {
        let (at, window) = take(&FULL_POOL);
        // SAFETY: the page above, which nothing runs yet; then code with this signature.
        let run: extern "system" fn(u32) -> usize = unsafe {
            larp_loader::patch(at + window, FULL_POOL.old, FULL_POOL.new).unwrap();
            std::mem::transmute(at)
        };
        assert_eq!(run(3), 7);
        assert_eq!(run(0x1_FFFE), 0);
    }

    #[test]
    fn patches_that_belong_together_are_placed_together_or_not_at_all() {
        let of = |rva, old: &'static [u8]| Patch { what: "", rva, old, new: &[9, 9] };
        let at = page(&[1, 2, 3, 4, 5, 6]);
        // SAFETY: the page above, larger than what is read; nothing runs it.
        let now = || unsafe { std::slice::from_raw_parts(at as *const u8, 6) }.to_vec();
        // SAFETY: as above.
        let refused = unsafe { all_or_none(at, &[of(0, &[1, 2]), of(2, &[3, 4]), of(4, &[5, 7])]) };
        assert_eq!(refused.map_err(|(rva, _)| rva), Err(4));
        assert_eq!(now(), [1, 2, 3, 4, 5, 6]);
        // SAFETY: as above.
        assert!(unsafe { all_or_none(at, &[of(0, &[1, 2]), of(4, &[5, 6])]) }.is_ok());
        assert_eq!(now(), [9, 9, 3, 4, 9, 9]);
    }

    static CALLED: AtomicU32 = AtomicU32::new(0);

    /// A child's function, at 0x28 and 0x90 of its table: keeps its second argument.
    extern "system" fn child_called(_: usize, asked: u32) -> u8 {
        CALLED.store(asked, Ordering::Relaxed);
        0
    }

    /// Runs a loop body shaped as the title's around `site` (`head`, the site, `after`, then the place the
    /// stand-in skips to, `skip` bytes past the site) on a child with a table and on one without. Gives
    /// the function's result for each: 0 when `after` ran to its end, 1 when it was skipped.
    fn child(site: &Patch, head: &[u8], after: &[u8], skip: usize, tail: &[u8]) -> [(u32, u32); 2] {
        let mut code = head.to_vec();
        let at = code.len();
        code.extend_from_slice(site.old);
        code.extend_from_slice(after);
        code.resize(at + skip, 0x90);
        code.extend_from_slice(tail);
        let start = page(&code);
        // SAFETY: the page above, which nothing runs yet; then code with this signature.
        let run: extern "system" fn(*mut u64) -> u32 = unsafe {
            larp_loader::call_stub(start + at, site.old, site.new).unwrap();
            std::mem::transmute(start)
        };
        let table = [child_called as *const () as usize as u64; 0x98 / 8];
        [table.as_ptr() as u64, 0].map(|first| {
            let mut object = [0u64; 0x150 / 8];
            object[0] = first;
            CALLED.store(0, Ordering::Relaxed);
            let result = run(object.as_mut_ptr());
            (result, CALLED.load(Ordering::Relaxed))
        })
    }

    #[test]
    fn a_child_that_is_gone_is_skipped_and_others_are_called() {
        // push r15; sub rsp, 0x20; mov r15, rcx; mov edx, 5
        let head = [0x41, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x49, 0x89, 0xCF, 0xBA, 5, 0, 0, 0];
        // mov dword [r15+0x148], 1: the state copied into the child
        let after = [0x41, 0xC7, 0x87, 0x48, 0x01, 0, 0, 1, 0, 0, 0];
        // mov eax, [r15+0x148]; add rsp, 0x20; pop r15; ret
        let tail = [0x41, 0x8B, 0x87, 0x48, 0x01, 0, 0, 0x48, 0x83, 0xC4, 0x20, 0x41, 0x5F, 0xC3];
        assert_eq!(child(&CHILD_STATE, &head, &after, 0xDA_B11F - CHILD_STATE.rva, &tail), [(1, 5), (0, 0)]);

        // push rdi; sub rsp, 0x20; mov rdi, rcx
        let head = [0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCF];
        // mov rax, [rdi]; mov rcx, rdi; call [rax+0x90]; mov dword [rdi+0x148], 1
        let after = [
            0x48, 0x8B, 0x07, 0x48, 0x89, 0xF9, 0xFF, 0x90, 0x90, 0, 0, 0, 0xC7, 0x87, 0x48, 0x01, 0, 0, 1, 0, 0, 0,
        ];
        // mov eax, [rdi+0x148]; add rsp, 0x20; pop rdi; ret
        let tail = [0x8B, 0x87, 0x48, 0x01, 0, 0, 0x48, 0x83, 0xC4, 0x20, 0x5F, 0xC3];
        assert_eq!(child(&CHILD_ASKED, &head, &after, 0xDA_B196 - CHILD_ASKED.rva, &tail), [(1, 0x1D45_8290), (0, 0)]);
    }

    #[test]
    fn the_stream_wait_runs_on_to_its_return() {
        // The site, then its jump back to the return, which lies before it.
        let back = (STREAM_WAIT.rva + 3) - 0x227_9D41;
        assert_eq!(STREAM_WAIT.old[2], (back as u8).wrapping_neg());
        let mut code = vec![0xB8, 9, 0, 0, 0, 0xC3]; // mov eax, 9; ret
        code.resize(back - 3, 0xCC);
        let site = code.len();
        code.extend_from_slice(STREAM_WAIT.old);
        let start = page(&code);
        // SAFETY: the page above, which nothing runs yet; then code with this signature.
        let run: extern "system" fn() -> u32 = unsafe {
            larp_loader::patch(start + site, STREAM_WAIT.old, STREAM_WAIT.new).unwrap();
            std::mem::transmute(start + site)
        };
        assert_eq!(run(), 9);
    }

    /// A lookup that knows every id but 0.
    static FOUND: [u8; 0xA2] = [0x20; 0xA2];
    extern "system" fn lookup_all_but_zero(id: u32) -> usize {
        if id == 0 { 0 } else { FOUND.as_ptr() as usize }
    }

    #[test]
    fn an_object_with_no_model_info_reads_as_one_with_no_flags() {
        MODEL_INFO.store(lookup_all_but_zero as *const () as usize, Ordering::Release);
        assert_eq!(model_info_or_none(7), FOUND.as_ptr() as usize);
        let none = model_info_or_none(0);
        assert_eq!(none, NO_MODEL_INFO.as_ptr() as usize);
        // SAFETY: NO_MODEL_INFO, 0xA2 bytes long.
        let flags = unsafe { [*(none as *const u8).add(0x15), *(none as *const u8).add(0xA1)] };
        assert_eq!(flags, [0, 0]);
    }

    #[test]
    fn an_interior_with_no_bounds_gives_a_box_the_title_skips() {
        assert_eq!(bounds_or_none(0x1234_5000), 0x1234_5070);
        let none = bounds_or_none(0);
        assert_eq!(none % 16, 0, "read with aligned instructions");
        // SAFETY: the static above.
        let b = unsafe { &*(none as *const Bounds) };
        assert!((0..3).all(|axis| b.least[axis] > b.most[axis]));
        // The call's target is the function whose work the stand-in does.
        let to = i32::from_le_bytes(BOUNDS_CALL_OLD[1..].try_into().unwrap());
        assert_eq!((BOUNDS_CALL + 5).wrapping_add_signed(to as isize), 0x50E_7610);
    }

    #[test]
    fn the_loading_screens_upload_waits_for_the_ring_and_no_other_does() {
        static UPLOADS: AtomicU32 = AtomicU32::new(0);
        extern "system" fn own(_: usize, _: usize, _: usize) {
            UPLOADS.fetch_add(1, Ordering::Relaxed);
        }
        UPLOAD_OWN.store(own as *const () as usize, Ordering::Release);
        // An image in which only the ring's two words are.
        let words: Box<[AtomicUsize; 7]> = Box::new([const { AtomicUsize::new(0) }; 7]);
        BASE.store((words.as_ptr() as usize).wrapping_sub(RING[0]), Ordering::Release);
        let uploads = |table, buffer| {
            let before = UPLOADS.load(Ordering::Relaxed);
            upload_once_the_ring_is_made(1, table, buffer);
            UPLOADS.load(Ordering::Relaxed) - before
        };
        assert_eq!(uploads(1, 0), 0, "no ring");
        assert_eq!([uploads(0, 0), uploads(1, 1)], [1, 1], "these take nothing from it");
        words[(RING[1] - RING[0]) / 8].store(5, Ordering::Release);
        assert_eq!(uploads(1, 0), 0, "half made");
        words[0].store(5, Ordering::Release);
        assert_eq!(uploads(1, 0), 1);
        words[0].store(0, Ordering::Release);
        assert_eq!(uploads(1, 0), 1, "once made it is not asked again");
    }

    #[test]
    fn the_model_info_call_is_the_lookups() {
        let to = i32::from_le_bytes(MODEL_INFO_CALL_OLD[1..].try_into().unwrap());
        assert_eq!(MODEL_INFO_CALL_OLD[0], 0xE8);
        assert_eq!((MODEL_INFO_CALL + 5).wrapping_add_signed(to as isize), MODEL_INFO_LOOKUP);
    }

    /// The title's lookup knows every id but 0: the record is the id itself.
    extern "system" fn record_of(id: u32) -> usize {
        id as usize
    }

    #[test]
    fn a_person_or_vehicle_with_no_record_reads_as_one_already_leaving() {
        PERSON_RECORD.store(record_of as *const () as usize, Ordering::Release);
        VEHICLE_RECORD.store(record_of as *const () as usize, Ordering::Release);
        assert_eq!([person_record(7), vehicle_record(9)], [7, 9], "a record that is there is given as it is");
        // SAFETY: LEAVING, which both offsets lie in; atomics, as other tests and the title may write it.
        let word = |record: usize, at: usize| unsafe { &*((record + at) as *const AtomicU32) };
        for _ in 0..2 {
            // `lock bts dword [rax+0x14], 0; jb <out>`: it writes there, and leaves when the bit was set.
            assert_eq!(word(person_record(0), 0x14).fetch_or(1, Ordering::Relaxed) & 1, 1);
            // `test r15b, 0xA; jne <out>`, and of the one it hangs on `test byte [rax+0x6A0], 2; je <take it instead>`.
            assert_eq!(word(vehicle_record(0), 0x6A0).load(Ordering::Relaxed) & 0xA, 0xA);
        }
    }

    #[test]
    fn the_record_calls_are_the_lookups() {
        for (at, old, lookup) in RECORD_CALLS.map(|c| (c.at, c.old, c.lookup)) {
            let to = i32::from_le_bytes(old[1..].try_into().unwrap());
            assert_eq!((old[0], (at + 5).wrapping_add_signed(to as isize)), (0xE8, lookup));
        }
    }

    #[test]
    fn four_times_the_contexts_never_fewer_and_not_past_the_most() {
        assert_eq!(more_contexts(1), 4);
        assert_eq!(more_contexts(256), 1024);
        assert_eq!(more_contexts(2000), MOST_CONTEXTS);
        assert_eq!(more_contexts(5000), 5000);
        assert_eq!(more_contexts(u32::MAX), u32::MAX);
    }
}
