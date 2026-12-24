//! Crashes of the title on an object that went away: a person, a car, a list or a task that one of
//! its threads took down while another was still at it, build 1.0.2.1 only.
//!
//! The title checks most such links once, at a function's start, and reads some of them again
//! later without looking. On a console few threads meet there; on a PC with many, and with many
//! people and cars about, some do: the game then ends with a read near address 0 (`0xC0000005`),
//! one of its own stops (`int3`, `ud2`), or memory written that was given back. Each guard sits
//! where such a read faulted for a player and takes the way the function itself has for a link that
//! is not there; with the link there it runs the title's own instructions. Two make the title's
//! jobs take turns at a map or list that two of them changed at once.
//!
//! Every place is compared with the build's bytes first, and one whose bytes differ is left out,
//! with a warning. `LARP_GONE_OBJECTS=0` leaves them all out, `LARP_GONE_OBJECTS_SKIP=<names>`
//! (with commas) some. The log says when one of those that count took over for the first time.
//!
//! The places, the stubs ([`stubs`]) and their notes are from sixm (Eloi Santos and others, with
//! TideOPL; `mods/sixm/src/crashfix.rs`, `native_guards.rs`, build of 2026-12-22;
//! GPL-3.0-or-later), whose players' crash reports the dates and numbers in them are of. Left out
//! here: its search of vehicles (`larp_loader`'s script guard has the place), its lookup of a
//! person's model ([`crate::gamefixes`] has it), and three natives only a mod calls.

#[path = "gone_objects/stubs.rs"]
mod stubs;

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use stubs as guards;

const RETAIL_BUILD: &str = crate::run::gi_ultra::BUILD;

/// `mov rax,[rdi+10h]; mov r12,0FFFFFFFF00000000h; cmp byte [rax+28h],0; js`
const AT: usize = 0x1EC_8C2F;
#[cfg(test)]
const EXPECT: [u8; 20] = [0x48, 0x8B, 0x47, 0x10, 0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x78, 0x28, 0x00, 0x0F, 0x88];
/// The bytes replaced: those four instructions.
const LEN: usize = 24;
/// Where the walk lets an entry go, and where it moves to the next one.
const FINISHED: usize = 0x1EC_8C47;
const NEXT: usize = 0x1EC_8D53;

/// A per-part update (`push rsi; push rdi; sub rsp,78h`, two register
/// saves) that reads through the part's pointer at +1180h without looking:
/// a read of 0x64 at title+0x506E177 (2026-12-09, with another player).
const PART_AT: usize = 0x506_E0A0;
const PART_EXPECT: [u8; 18] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x78, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x60, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x50];

/// Another that reads through the same pointer at +1180h without looking
/// (`push r15; push r14; push rsi; push rdi; push rbp; push rbx; sub
/// rsp,0D8h`): a read of 0 at title+0x5CAEB72 (2026-12-09, many clones).
const PLACE_AT: usize = 0x5CA_E950;
const PLACE_EXPECT: [u8; 15] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8, 0x00, 0x00, 0x00];

/// A getter (`mov rax,[rcx+68h]; vmovss xmm0,[rax+40h]; ret`, then padding)
/// called with no object in a ped's update: a read of 0x68 at
/// title+0x4E3FA80, the commonest fault with other players' people about
/// (2026-12-09).
const GET_AT: usize = 0x4E3_FA80;
const GET_EXPECT: [u8; 16] = [0x48, 0x8B, 0x41, 0x68, 0xC5, 0xFA, 0x10, 0x40, 0x40, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];

/// A per-frame flip of two buffers resets the one it moves to, and deletes that buffer's object
/// at +18h through its vtable (`mov rcx,[rsi+18h]; test; jz; mov rax,[rcx]; mov edx,1; call
/// [rax]`). Sometimes the object is already torn down: its vtable is then an abstract base's,
/// whose first entry is the title's stop (`ud2` at title+0x21B9C40), and the game ends (in a
/// tour of fast teleports, 2026-12-18; the same stop as the teleport fault of build 187).
const FLIP_AT: usize = 0x9B_2AF4;
/// Up to the delete's `call [rax]` (at +11h), which stays the title's own: the stub never calls,
/// so nothing of ours is ever on the stack under the destructor.
const FLIP_BYTES: [u8; 17] = [0x48, 0x8B, 0x4E, 0x18, 0x48, 0x85, 0xC9, 0x74, 0x0A, 0x48, 0x8B, 0x01, 0xBA, 0x01, 0x00, 0x00, 0x00];
/// The title's `call [rax]` right after them, and what follows it (the slot is cleared there).
const FLIP_CALL: [u8; 2] = [0xFF, 0x10];
/// The title's stop, and its bytes (`ud2`).
const STOP_AT: usize = 0x21B_9C40;
const STOP_BYTES: [u8; 2] = [0x0F, 0x0B];

/// The flip's delete, skipped for an object whose first vtable entry is the stop (it is gone
/// already, or going; the slot is cleared after as before). Otherwise it goes back to the title's
/// own call (`call_at`) with the same registers; `after`: right after that call.
fn flip(call_at: usize, after: usize, stop: usize) -> Vec<u8> {
    let mut v = vec![
        0x48, 0x8B, 0x4E, 0x18, // mov rcx, [rsi+18h]
        0x48, 0x85, 0xC9, // test rcx, rcx
        0x74, 0x25, // jz skip
        0x48, 0x8B, 0x01, // mov rax, [rcx]
        0x49, 0xB8, // mov r8, stop
    ];
    v.extend_from_slice(&(stop as u64).to_le_bytes());
    v.extend_from_slice(&[
        0x4C, 0x39, 0x00, // cmp [rax], r8
        0x74, 0x13, // je skip
        0xBA, 0x01, 0x00, 0x00, 0x00, // mov edx, 1
    ]);
    v.extend_from_slice(&jump(call_at)); // to the title's call [rax]
    v.extend_from_slice(&jump(after)); // skip:
    v
}

/// The same with the whole `js`.
const LIST_WALK: [u8; LEN] = [
    0x48, 0x8B, 0x47, 0x10, 0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x78, 0x28, 0x00, 0x0F, 0x88, 0x0C, 0x01, 0x00, 0x00,
];

const EXECUTE_READWRITE: u32 = 0x40;
const COMMIT_RESERVE: u32 = 0x3000;

#[link(name = "kernel32")]
unsafe extern "win64" {
    fn Sleep(ms: u32);
    fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protect: u32) -> *mut u8;
}

/// `jmp [rip]` to `to`.
fn jump(to: usize) -> [u8; 14] {
    let mut j = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    j[6..].copy_from_slice(&(to as u64).to_le_bytes());
    j
}

/// The `len` bytes of the image at `at`.
fn code(at: usize, len: usize) -> Vec<u8> {
    // SAFETY: every place read is inside the retail image ([`install`]).
    unsafe { std::slice::from_raw_parts(at as *const u8, len) }.to_vec()
}

/// Puts the guards in, and keeps the names of those that went in and of those that did not.
struct Put<'a> {
    leave_out: &'a str,
    /// The stubs' memory: where the next goes, and its end.
    next: usize,
    end: usize,
    placed: Vec<&'static str>,
    missing: Vec<&'static str>,
}

impl Put<'_> {
    fn not(&mut self, what: &'static str) {
        self.missing.push(what);
    }

    /// A jump to `stub` over the bytes `expect` at `at`.
    fn at(&mut self, what: &'static str, at: usize, expect: &[u8], stub: &[u8]) {
        if self.leave_out.split(',').any(|out| out.trim() == what) {
            return;
        }
        let to = self.next.next_multiple_of(16);
        if expect.len() < 14 || code(at, expect.len()) != expect || to + stub.len() > self.end {
            return self.not(what);
        }
        // SAFETY: memory of our own, large enough (checked).
        unsafe { std::ptr::copy_nonoverlapping(stub.as_ptr(), to as *mut u8, stub.len()) };
        self.next = to + stub.len();
        let mut over = vec![0x90u8; expect.len()];
        over[..14].copy_from_slice(&jump(to));
        // SAFETY: whole instructions of the retail image, compared above, which nothing enters but
        // at the first; no title code runs yet.
        match unsafe { larp_loader::patch(at, expect, &over) } {
            Ok(()) => self.placed.push(what),
            Err(error) => {
                tracing::warn!("gone objects: {what}: {error}");
                self.not(what);
            }
        }
    }
}

/// Places every guard `leave_out` does not name; the names of those placed and of those not.
///
/// # Safety
/// The retail image is mapped at `base` for the process's life and no title code runs yet.
unsafe fn place_all(base: usize, leave_out: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    const ROOM: usize = 0x4000;
    // SAFETY: memory of our own for the process's life.
    let room = unsafe { VirtualAlloc(std::ptr::null(), ROOM, COMMIT_RESERVE, EXECUTE_READWRITE) } as usize;
    if room == 0 {
        return (Vec::new(), vec!["all: no memory"]);
    }
    let mut all = Put { leave_out, next: room, end: room + ROOM, placed: Vec::new(), missing: Vec::new() };
    let put = &mut all;
    let mut entry = vec![
        0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, // mov r12, 0FFFFFFFF00000000h
        0x48, 0x8B, 0x47, 0x10, // mov rax, [rdi+10h]
        0x48, 0x85, 0xC0, // test rax, rax
        0x74, 0x06, // jz finished
        0x80, 0x78, 0x28, 0x00, // cmp byte [rax+28h], 0
        0x78, 0x0E, // js next
    ];
    entry.extend_from_slice(&jump(base + FINISHED));
    entry.extend_from_slice(&jump(base + NEXT));
    put.at("list walk", base + AT, &LIST_WALK, &entry);

    put.at("part update", base + PART_AT, &PART_EXPECT, &guard_part(base + PART_AT, &PART_EXPECT));
    let get = [
        0x48, 0x85, 0xC9, // test rcx, rcx
        0x74, 0x13, // jz none
        0x48, 0x8B, 0x41, 0x68, // mov rax, [rcx+68h]
        0x48, 0x85, 0xC0, // test rax, rax
        0x74, 0x0A, // jz none
        0xC5, 0xFA, 0x10, 0x40, 0x40, // vmovss xmm0, [rax+40h]
        0xC3, // ret
        0x90, 0x90, 0x90, 0x90, // (none is at +24)
        0xC5, 0xF8, 0x57, 0xC0, // vxorps xmm0, xmm0, xmm0
        0xC3, // ret
    ];
    put.at("empty getter", base + GET_AT, &GET_EXPECT, &get);
    put.at("part place", base + PLACE_AT, &PLACE_EXPECT, &guard_part(base + PLACE_AT, &PLACE_EXPECT));
    put.at("vehicle update lookup", base + guards::VEHICLE_AT, &guards::VEHICLE_BYTES, &guards::vehicle(base + guards::VEHICLE_AT + guards::VEHICLE_BYTES.len(), base + 0x35F_650E));
    // Setup can leave a partial allocation. Take the original failure path,
    // which releases any owned record/array and resets the update state.
    put.at("update allocation", base + guards::SETUP_AT, &guards::SETUP_BYTES, &guards::setup(base + guards::SETUP_AT + guards::SETUP_BYTES.len(), base + 0x153_75A8));
    // Recheck after the intervening title helper as well.
    put.at("update record", base + guards::RECORD_AT, &guards::RECORD_BYTES, &guards::record(base + guards::RECORD_AT + guards::RECORD_BYTES.len(), base + 0x153_75A8));
    put.at("update array", base + guards::ARRAY_AT, &guards::ARRAY_BYTES, &guards::array(base + guards::ARRAY_AT + guards::ARRAY_BYTES.len(), base + 0x153_74E7));
    put.at("update array scan", base + guards::ARRAY_SCAN_AT, &guards::ARRAY_SCAN_BYTES, &guards::array_scan(base + guards::ARRAY_SCAN_AT + guards::ARRAY_SCAN_BYTES.len(), base + 0x153_74E7));
    // The early exit also depends on the original completed stack prologue,
    // not just the displaced call instructions. Refuse a modified frame.
    let boundary_frame=code(base+guards::BOUNDARY_PROLOGUE_AT, guards::BOUNDARY_PROLOGUE.len());
    if boundary_frame==guards::BOUNDARY_PROLOGUE {
        put.at("vehicle update boundary", base + guards::BOUNDARY_AT, &guards::BOUNDARY_BYTES, &guards::boundary(base + guards::BOUNDARY_AT + guards::BOUNDARY_BYTES.len(), base + 0x4DA_0DF0, base + 0x4FC_FF50, base + 0x4E4_F2E0));
    } else {
        put.not("vehicle update boundary");
    }
    put.at("vehicle later consumer", base + guards::SECOND_VEHICLE_AT, &guards::SECOND_VEHICLE_BYTES, &guards::second_vehicle(base + guards::SECOND_VEHICLE_AT + guards::SECOND_VEHICLE_BYTES.len(), base + 0x388_9FCE, base + 0x4DA_0DF0));
    put.at("vehicle motion boundary", base + guards::MOTION_ENTRY_AT, &guards::MOTION_ENTRY_BYTES, &guards::motion_entry(base + guards::MOTION_ENTRY_AT + guards::MOTION_ENTRY_BYTES.len(), base + 0x4DA_0DF0));
    put.at("vehicle motion consumer", base + guards::MOTION_AT, &guards::MOTION_BYTES, &guards::motion(base + guards::MOTION_AT + guards::MOTION_BYTES.len(), base + 0x3D0_3966, base + 0x4DA_0DF0));
    put.at("vehicle part set", base + guards::PARTS_AT, &guards::PARTS_BYTES, &guards::parts(base + guards::PARTS_AT + guards::PARTS_BYTES.len()));
    put.at("vehicle collision target", base + guards::COLLISION_AT, &guards::COLLISION_BYTES, &guards::collision(base + guards::COLLISION_AT + guards::COLLISION_BYTES.len(), base + 0x505_AC46, base + 0x4DA_0DF0));
    let steer_entry = code(base + guards::STEER_ENTRY_AT, guards::STEER_ENTRY.len());
    let steer_exit = code(base + guards::STEER_EXIT_AT, guards::STEER_EXIT.len());
    if steer_entry == guards::STEER_ENTRY && steer_exit == guards::STEER_EXIT {
        put.at("vehicle part physics", base + guards::STEER_AT, &guards::STEER_BYTES, &guards::steer(base + guards::STEER_AT + guards::STEER_BYTES.len(), base + guards::STEER_EXIT_AT));
    } else {
        put.not("vehicle part physics");
    }
    let link_gone = code(base + guards::LINK_GONE, guards::LINK_GONE_BYTES.len());
    if link_gone == guards::LINK_GONE_BYTES {
        put.at("linked object", base + guards::LINK_AT, &guards::LINK_BYTES, &guards::link(base + guards::LINK_AT + guards::LINK_BYTES.len(), base + guards::LINK_GONE));
    } else {
        put.not("linked object");
    }
    let no_ground = code(base + guards::GROUND_NONE, guards::GROUND_NONE_BYTES.len());
    if no_ground == guards::GROUND_NONE_BYTES {
        put.at("ground check", base + guards::GROUND_AT, &guards::GROUND_BYTES, &guards::ground(base + guards::GROUND_AT + guards::GROUND_BYTES.len(), base + guards::GROUND_NONE));
    } else {
        put.not("ground check");
    }
    put.at("world unload", base + guards::DESTROY_AT, &guards::DESTROY_BYTES, &guards::destroy(base + guards::DESTROY_AT + guards::DESTROY_BYTES.len(), base + guards::REGISTERED));
    later_guards(base, put);
    // Keep the original missing-contact continuation: it writes the loop's
    // zero vector, then runs the normal per-part cleanup and next iteration.
    let empty_contact = code(base + guards::CONTACT_EMPTY, guards::CONTACT_EMPTY_BYTES.len());
    let contact_args = code(base + guards::CONTACT_ARGS_AT, guards::CONTACT_ARGS.len());
    let contact_zero = code(base + guards::CONTACT_ZERO_AT, guards::CONTACT_ZERO.len());
    if empty_contact == guards::CONTACT_EMPTY_BYTES
        && contact_args == guards::CONTACT_ARGS && contact_zero == guards::CONTACT_ZERO {
        put.at("vehicle contact surface", base + guards::CONTACT_AT, &guards::CONTACT_BYTES, &guards::contact(base + guards::CONTACT_AT + guards::CONTACT_BYTES.len(),
                base + guards::CONTACT_EMPTY, base + 0x26_E850));
    } else {
        put.not("vehicle contact surface");
    }
    (all.placed, all.missing)
}

/// Call once the image is mapped, before the title runs and after the fixes of [`crate::gamefixes`]
/// and [`crate::titlefixes`].
pub fn install(blake3_hex: &str, base: usize) {
    if blake3_hex != RETAIL_BUILD || std::env::var("LARP_GONE_OBJECTS").as_deref() == Ok("0") {
        return;
    }
    let leave_out = std::env::var("LARP_GONE_OBJECTS_SKIP").unwrap_or_default();
    // SAFETY: the image matches the hash the guards were read from, and the title has not started.
    let (placed, missing) = unsafe { place_all(base, &leave_out) };
    if missing.is_empty() {
        tracing::info!("gone objects: {} guards placed", placed.len());
    } else {
        tracing::warn!("gone objects: {} guards placed; not placed: {}", placed.len(), missing.join(", "));
    }
    if PAGE.load(Ordering::Acquire) != 0 {
        let _ = std::thread::Builder::new().name("larp-gone-objects".into()).stack_size(64 << 10).spawn(tell);
    }
}

// #209: a type-4 task can outlive its movement. Reject that clone at
// dispatch, BEFORE allocating either object. The ordinary default returns
// no clone; never construct a partial one or overwrite its failure flag.
const CLONE: usize = 0x19E_3406;
const CLONE_HEAD: [u8; 18] = [
    0x8B, 0x81, 0x28, 1, 0, 0, 0x48, 0x89, 0xCE, // eax = kind; rsi = this
    0x83, 0xF8, 2, 0x0F, 0x85, 0xBA, 0, 0, 0, // cmp eax,2; jne dispatch
];
const NO_CLONE: usize = 0x19E_34C3;
const DISPATCH: usize = 0x19E_34D2;

fn clone_context(base: usize) -> bool {
    let matches = |at: usize, bytes: &[u8]| {
        let mut got = vec![0; bytes.len()];
        {
            got.copy_from_slice(&code(base + at, bytes.len()));
            got == bytes
        }
    };
    matches(CLONE - 6, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28])
        && matches(NO_CLONE, &[0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3])
        && matches(DISPATCH, &[0x31, 0xFF, 0x83, 0xC0, 0xFD, 0x83, 0xF8, 0x2B, 0x77, 0xE7])
        && matches(0x19E_353E, &[
            0xE8, 0xCD, 0x94, 0x92, 0xFF, 0x48, 0x85, 0xC0, 0x74, 0x86,
            0x48, 0x8B, 0x96, 0x48, 1, 0, 0, 0x48, 0x89, 0xC1, 0x48, 0x89, 0xC7,
            0xE8, 0xC6, 0xCE, 0xB0, 1,
        ])
}

fn clone_guard(base: usize) -> Vec<u8> {
    let mut stub = CLONE_HEAD[..9].to_vec();
    stub.extend_from_slice(&[
        0x83, 0xF8, 4, 0x75, 26, // other kind: original comparison
        0x48, 0x83, 0xBE, 0x48, 1, 0, 0, 0, // cmp qword [rsi+148h],0
        0x75, 16, // present: original comparison
        0x31, 0xFF, // edi = 0 as on the default path
    ]);
    stub.extend_from_slice(&jump(base + NO_CLONE));
    stub.extend_from_slice(&[0x83, 0xF8, 2, 0x75, 14]);
    stub.extend_from_slice(&jump(base + CLONE + CLONE_HEAD.len()));
    stub.extend_from_slice(&jump(base + DISPATCH));
    stub
}

/// A task gives its entity a part of 0x13A0 bytes (title+0x8FDFA0) taken
/// from the pool at title+0x99AAEE8, whose size is the game's setting
/// 0x77541B22. With its free list empty the title stops (int3 at
/// title+0xF97708; 2026-12-19, one player alone, driving, 9 s after getting
/// into a parked car). The task already goes on without the part when it
/// still finds none afterwards, so an empty list now gives none: the
/// function's own way out with nothing (title+0xF9771F), before anything is
/// taken or written. `cmp eax,1FFFEh; je stop; mov rbx,[rdx+28h]`, inside
/// the take's retry loop, which comes back to the jump's first byte.
const COMPONENT_AT: usize = 0xF9_7642;
const COMPONENT_BYTES: [u8; 15] = [0x3D, 0xFE, 0xFF, 1, 0, 0x0F, 0x84, 0xBB, 0, 0, 0, 0x48, 0x8B, 0x5A, 0x28];
/// `xor ebx,ebx; jmp` to `mov rax,rbx`, the frame given back and `ret`.
const COMPONENT_NONE: usize = 0xF9_771F;
const COMPONENT_NONE_BYTES: [u8; 4] = [0x31, 0xDB, 0xEB, 0xD6];
const COMPONENT_RETURN: [u8; 15] = [0x48, 0x89, 0xD8, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3];

fn component_guard(base: usize) -> Vec<u8> {
    let mut stub = vec![0x3D, 0xFE, 0xFF, 1, 0, 0x75, 14]; // cmp eax,1FFFEh; jne take
    stub.extend_from_slice(&jump(base + COMPONENT_NONE));
    stub.extend_from_slice(&COMPONENT_BYTES[11..]); // take: mov rbx,[rdx+28h]
    stub.extend_from_slice(&jump(base + COMPONENT_AT + COMPONENT_BYTES.len()));
    stub
}

/// The guards that count how often they take over, each a u64 in a page of
/// our own (see [`hit_page`]): what the log says of them. Their order is their place in the page.
const HITS: [(&str, &str); 17] = [
    ("owner_map", "owner map: a job waited for another at the same map"),
    ("part_link", "vehicle part: its entity went during the update (title+24F5759)"),
    ("part_kind", "vehicle part: its entity went during the update (title+24F5438)"),
    ("part_near", "vehicle part: its entity went during the update (title+24F4FD5)"),
    ("task_link", "person's motion task: its link was to a freed object (title+9F2500)"),
    ("task_link2", "person's motion task: its link was to a freed object (title+A7B72F)"),
    ("part_rank", "ranked parts: more parts than the frame's list holds (title+388B7C5)"),
    ("record_owner", "person's record: its owner went (title+4EFD38F)"),
    ("update_handle", "object update: its handle went during the update (title+821440)"),
    ("body_link", "body physics: its link went during the step (title+4E28686)"),
    ("gone_target", "target check: the target went before it was read (title+574D9A)"),
    ("bone_target", "bone target: the entity or its link went (title+167D27)"),
    ("teardown_set", "person teardown: the task had no owner (title+50E0BEB)"),
    ("teardown_clear", "person teardown: the owner went before the clear (title+50E0BD0)"),
    ("owner_match", "person teardown: a listener was asked about no owner (title+4E6E536)"),
    ("submit", "scene list: no processor for an item (title+C473E5)"),
    ("car_record", "vehicle update: its record went (title+4FE1A18)"),
];
const OWNER_MAP: usize = 0;
const PART_LINK: usize = 1;
const PART_KIND: usize = 2;
const PART_NEAR: usize = 3;
const TASK_LINK: usize = 4;
const TASK_TWIN: usize = 5;
const PART_RANK: usize = 6;
const RECORD_OWNER: usize = 7;
const UPDATE_HANDLE: usize = 8;
const BODY_LINK: usize = 9;
const GONE_TARGET: usize = 10;
const BONE_TARGET: usize = 11;
const TEARDOWN_SET: usize = 12;
const TEARDOWN_CLEAR: usize = 13;
const OWNER_MATCH: usize = 14;
const SUBMIT: usize = 15;
const CAR_RECORD: usize = 16;
/// Where in the page the owner map's lock is (after the counters).
const OWNER_MAP_LOCK: usize = 0x800;
static PAGE: AtomicUsize = AtomicUsize::new(0);

/// The page of counters (and locks) of the counting guards; 0 if there is none.
fn hit_page() -> usize {
    // SAFETY: memory of our own, zeroed, for as long as the game runs.
    let at = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, COMMIT_RESERVE, 4) } as usize;
    PAGE.store(at, Ordering::Release);
    at
}

/// Says in the log which counting guards took over, each as its count reaches a power of two.
fn tell() {
    let page = PAGE.load(Ordering::Acquire);
    let mut seen = [0u64; HITS.len()];
    loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        for (i, (what, was)) in HITS.iter().zip(&mut seen).enumerate() {
            // SAFETY: the page made by `hit_page`, never given back.
            let now = unsafe { ((page + 8 * i) as *const u64).read_volatile() };
            if now.checked_ilog2() != was.checked_ilog2() {
                tracing::info!("gone objects: {}: {now} times so far", what.1);
                *was = now;
            }
        }
    }
}

/// Found from crash reports on 2026-12-12; each at its own place in
/// `native_guards.rs`.
fn later_guards(base: usize, put: &mut Put) {
    if clone_context(base) {
        put.at("missing movement", base + CLONE, &CLONE_HEAD, &clone_guard(base));
    }
    if code(base + COMPONENT_NONE, 4) == COMPONENT_NONE_BYTES
        && code(base + COMPONENT_NONE - 0x26, COMPONENT_RETURN.len()) == COMPONENT_RETURN
    {
        put.at("full component pool", base + COMPONENT_AT, &COMPONENT_BYTES, &component_guard(base));
    }
    let after = |at: usize, bytes: &[u8]| base + at + bytes.len();
    // SAFETY: memory of our own, zeroed, for as long as the game runs.
    let locks = unsafe { VirtualAlloc(std::ptr::null(), guards::CONTACTS_LOCKS * 4, COMMIT_RESERVE, 4) } as usize;
    if locks != 0 {
        put.at("contacts given back", base + guards::CONTACTS_AT, &guards::CONTACTS_BYTES, &guards::contacts(after(guards::CONTACTS_AT, &guards::CONTACTS_BYTES), base + guards::CONTACTS_FIRST, locks, Sleep as *const () as usize));
    }
    let page = hit_page();
    let at = |site: usize, bytes: &[u8]| code(base + site, bytes.len()) == bytes;
    if page != 0 && at(guards::OWNER_JOB_MAP.0, &guards::OWNER_JOB_MAP.1) && at(guards::OWNER_READ_MAP.0, &guards::OWNER_READ_MAP.1) {
        // Both under one lock, or neither.
        let (lock, waits) = (page + OWNER_MAP_LOCK, page + 8 * OWNER_MAP);
        let job = code(base + guards::OWNER_JOB_AT, guards::OWNER_JOB_BYTES.len());
        let read = code(base + guards::OWNER_READ_AT, guards::OWNER_READ_BYTES.len());
        let ours = |now: &[u8], bytes: &[u8]| now == bytes || now.starts_with(&[0xFF, 0x25]);
        if ours(&job, &guards::OWNER_JOB_BYTES) && ours(&read, &guards::OWNER_READ_BYTES) {
            put.at("owner map", base + guards::OWNER_JOB_AT, &guards::OWNER_JOB_BYTES, &guards::serial(&guards::OWNER_JOB_BYTES, after(guards::OWNER_JOB_AT, &guards::OWNER_JOB_BYTES), lock, Sleep as *const () as usize, waits));
            put.at("owner map reader", base + guards::OWNER_READ_AT, &guards::OWNER_READ_BYTES, &guards::serial(&guards::OWNER_READ_BYTES, after(guards::OWNER_READ_AT, &guards::OWNER_READ_BYTES), lock, Sleep as *const () as usize, waits));
        }
    }
    if page != 0 && at(guards::PART_LINK_OTHER, &guards::PART_LINK_OTHER_BYTES) {
        put.at("part entity", base + guards::PART_LINK_AT, &guards::PART_LINK_BYTES, &guards::part_link(after(guards::PART_LINK_AT, &guards::PART_LINK_BYTES), base + guards::PART_LINK_OTHER, page + 8 * PART_LINK));
    }
    if page != 0 && at(guards::PART_KIND_OTHER, &guards::PART_KIND_OTHER_BYTES) {
        put.at("part entity kind", base + guards::PART_KIND_AT, &guards::PART_KIND_BYTES, &guards::part_kind(after(guards::PART_KIND_AT, &guards::PART_KIND_BYTES), base + guards::PART_KIND_OTHER, page + 8 * PART_KIND));
    }
    if page != 0 && at(guards::PART_NEAR_NONE, &guards::PART_NEAR_NONE_BYTES) {
        put.at("part entity nearby", base + guards::PART_NEAR_AT, &guards::PART_NEAR_BYTES, &guards::part_near(after(guards::PART_NEAR_AT, &guards::PART_NEAR_BYTES), base + guards::PART_NEAR_NONE,
                base + guards::PART_NEAR_LOOKUP, page + 8 * PART_NEAR));
    }
    // A stale link to a person's task: its vtable checked before its type
    // check is called. Only with the title's stop in place, as the ranges
    // and the stop are this build's.
    if page != 0 && at(STOP_AT, &STOP_BYTES) {
        let range = |(from, to): (usize, usize)| (base + from, base + to);
        for (site, bytes, none, none_bytes, counter) in [
            (guards::TASK_AT, &guards::TASK_BYTES, guards::TASK_NONE, &guards::TASK_NONE_BYTES, TASK_LINK),
            (guards::TWIN_AT, &guards::TWIN_BYTES, guards::TWIN_NONE, &guards::TWIN_NONE_BYTES, TASK_TWIN),
        ] {
            let call_at = after(site, bytes);
            if at(none, none_bytes) && code(call_at, guards::TASK_CALL.len()) == guards::TASK_CALL {
                put.at(if counter == TASK_LINK { "task link" } else { "task link twin" }, base + site, bytes, &guards::task_link(call_at, base + none, range(guards::TITLE_RDATA), range(guards::TITLE_CODE),
                        base + STOP_AT, page + 8 * counter));
            }
        }
    }
    // Parts ranked past the list's room: not ranked. Only in the frame the
    // guard reads the list's ends from.
    if page != 0 && at(guards::RANK_NEXT, &guards::RANK_NEXT_BYTES) && at(guards::RANK_FRAME.0, &guards::RANK_FRAME.1)
        && at(guards::RANK_LIST.0, &guards::RANK_LIST.1)
    {
        put.at("ranked parts", base + guards::RANK_AT, &guards::RANK_BYTES, &guards::rank(after(guards::RANK_AT, &guards::RANK_BYTES), base + guards::RANK_NEXT, page + 8 * PART_RANK));
    }
    if page != 0 && at(guards::RECORD_OWNER_NONE, &guards::RECORD_OWNER_NONE_BYTES) {
        put.at("record owner", base + guards::RECORD_OWNER_AT, &guards::RECORD_OWNER_BYTES, &guards::record_owner(after(guards::RECORD_OWNER_AT, &guards::RECORD_OWNER_BYTES), base + guards::RECORD_OWNER_NONE,
                page + 8 * RECORD_OWNER));
    }
    if page != 0 && at(guards::HANDLE_END, &guards::HANDLE_END_BYTES) {
        put.at("update handle", base + guards::HANDLE_AT, &guards::HANDLE_BYTES, &guards::handle(base + guards::HANDLE_END, page + 8 * UPDATE_HANDLE));
    }
    if page != 0 {
        reread_guards(base, page, put);
        teardown_guards(base, page, put);
        if at(guards::SUBMIT_NONE, &guards::SUBMIT_NONE_BYTES) {
            put.at("scene list processor", base + guards::SUBMIT_AT, &guards::SUBMIT_BYTES, &guards::submit(after(guards::SUBMIT_AT, &guards::SUBMIT_BYTES), base + guards::SUBMIT_NONE, page + 8 * SUBMIT));
        }
        if at(guards::CAR_RECORD_NONE, &guards::CAR_RECORD_NONE_BYTES) {
            put.at("vehicle record", base + guards::CAR_RECORD_AT, &guards::CAR_RECORD_BYTES, &guards::car_record(after(guards::CAR_RECORD_AT, &guards::CAR_RECORD_BYTES), base + guards::CAR_RECORD_NONE,
                    page + 8 * CAR_RECORD));
        }
    }
    put.at("held object", base + guards::HELD_AT, &guards::HELD_BYTES, &guards::held(after(guards::HELD_AT, &guards::HELD_BYTES)));
    put.at("vehicle piece", base + guards::PIECE_AT, &guards::PIECE_BYTES, &guards::piece(after(guards::PIECE_AT, &guards::PIECE_BYTES), base + guards::PIECE_OTHER));
    put.at("missing list", base + guards::LIST_AT, &guards::LIST_BYTES, &guards::list(after(guards::LIST_AT, &guards::LIST_BYTES), base + guards::LIST_EMPTY));
    put.at("model part", base + guards::MODEL_PART_AT, &guards::MODEL_PART_BYTES, &guards::model_part(after(guards::MODEL_PART_AT, &guards::MODEL_PART_BYTES), base + guards::MODEL_PART_SKIP));
    put.at("driver's animation", base + guards::SUBJECT_AT, &guards::SUBJECT_BYTES, &guards::subject(after(guards::SUBJECT_AT, &guards::SUBJECT_BYTES), base + guards::SUBJECT_NONE, base + guards::SUBJECT_OTHER));
    let call_at = after(FLIP_AT, &FLIP_BYTES);
    if code(base + STOP_AT, STOP_BYTES.len()) == STOP_BYTES && code(call_at, FLIP_CALL.len()) == FLIP_CALL {
        put.at("frame flip", base + FLIP_AT, &FLIP_BYTES, &flip(call_at, call_at + FLIP_CALL.len(), base + STOP_AT));
    }
}

/// Links read again after they were checked (#945, by TideOPL): each goes in
/// only if the function's own way for a missing link is as expected too, and
/// counts in the page of [`hit_page`], which outlives a reload of the mod.
fn reread_guards(base: usize, page: usize, put: &mut Put) {
    let after = |at: usize, bytes: &[u8]| base + at + bytes.len();
    let there = |at: usize, bytes: &[u8]| code(base + at, bytes.len()) == bytes;
    if there(guards::BODY_LINK_NONE, &guards::BODY_LINK_NONE_BYTES) {
        put.at("body link", base + guards::BODY_LINK_AT, &guards::BODY_LINK_BYTES, &guards::body_link(after(guards::BODY_LINK_AT, &guards::BODY_LINK_BYTES), base + guards::BODY_LINK_NONE, page + 8 * BODY_LINK));
    }
    if there(guards::TARGET_OUT, &guards::TARGET_OUT_BYTES) {
        put.at("gone target", base + guards::TARGET_AT, &guards::TARGET_BYTES, &guards::target(after(guards::TARGET_AT, &guards::TARGET_BYTES), base + guards::TARGET_OUT,
                base + guards::TARGET_RESOLVE, page + 8 * GONE_TARGET));
    }
    if there(guards::BONE_TARGET_NONE, &guards::BONE_TARGET_NONE_BYTES) {
        put.at("bone target", base + guards::BONE_TARGET_AT, &guards::BONE_TARGET_BYTES, &guards::bone_target(after(guards::BONE_TARGET_AT, &guards::BONE_TARGET_BYTES), base + guards::BONE_TARGET_NONE,
                base + guards::BONE_TARGET_LOOKUP, page + 8 * BONE_TARGET));
    }
}

/// A person's task teardown (`title+0x20EAF0`, reached during task abort,
/// `SET_ENTITY_COORDS` and ped/component destruction) writes a link at
/// `[owner+0x88]` through `0x50E0BE0` on entry and clears it through
/// `0x50E0BD0` on exit, with no null check on `owner = [task+0x20]` in either.
/// Seen 2026-12-19 on a remote copy seated in a car: a write of 0x88 at
/// `title+0x50E0BEB` with `rcx=0` (#913, #945, by TideOPL).
///
/// Site 1 (`0x20EAFE`, 16 bytes): `mov rcx,[rdx+20h]; mov rsi,rdx; lea
/// rdx,[rdi+28h]; call 0x50E0BE0`. With a null owner the whole step is skipped:
/// the stub returns from `0x20EAF0`. The rest of the body reads the same owner
/// again by other routes (the virtual call at `0x20EB3E` lands in `0x2137D0`,
/// which faulted at `title+0x2137E4` reading `[rdx+20h]`). The original body
/// always faulted at its first use of a null owner, so returning changes
/// nothing on a path that worked; what is left undone is the parent being told
/// about a task that has already lost its owner.
const TEARDOWN_SET_AT: usize = 0x20_EAFE;
const TEARDOWN_SET_BYTES: [u8; 16] = [
    0x48, 0x8B, 0x4A, 0x20, 0x48, 0x89, 0xD6, 0x48, 0x8D, 0x57, 0x28, 0xE8, 0xD2, 0x20, 0xED, 0x04,
];
/// The function's prologue, which the early return of site 1 undoes:
/// `push r15; push r14; push rsi; push rdi; push rbx; sub rsp,20h; mov rdi,rcx`.
const TEARDOWN_ENTRY_AT: usize = 0x20_EAF0;
const TEARDOWN_ENTRY_BYTES: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCF,
];
/// `add rsp,20h; pop rbx; pop rdi; pop rsi; pop r14; pop r15; ret`.
const TEARDOWN_RETURN: [u8; 12] = [0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3];
const TEARDOWN_SET_HELPER: usize = 0x50E_0BE0;
/// `lea rax,[rdx+8]; test rdx,rdx; cmove rax,rdx; mov [rcx+88h],rax; ret`.
const TEARDOWN_SET_HELPER_BYTES: [u8; 19] = [
    0x48, 0x8D, 0x42, 0x08, 0x48, 0x85, 0xD2, 0x48, 0x0F, 0x44, 0xC2,
    0x48, 0x89, 0x81, 0x88, 0x00, 0x00, 0x00, 0xC3,
];
/// Site 2 (`0x20EB98`, 20 bytes, also the exact target of the `je` at `0x20EBD7`):
/// `mov rcx,[rsi+20h]; add rsp,20h; pop rbx; pop rdi; pop rsi; pop r14; pop r15; jmp 0x50E0BD0`.
const TEARDOWN_CLEAR_AT: usize = 0x20_EB98;
const TEARDOWN_CLEAR_BYTES: [u8; 20] = [
    0x48, 0x8B, 0x4E, 0x20, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F,
    0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xE9, 0x24, 0x20, 0xED, 0x04,
];
const TEARDOWN_CLEAR_HELPER: usize = 0x50E_0BD0;
/// `mov qword [rcx+88h],0; ret`.
const TEARDOWN_CLEAR_HELPER_BYTES: [u8; 12] = [
    0x48, 0xC7, 0x81, 0x88, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC3,
];
/// Site 3, the other teardown branch: `0x5301FC0` hands the same task's owner
/// to each listener, and two listener kinds ask `0x5302110` whether they
/// match; it passes the owner as `r8` to `0x519FAE0` (a jump to `0x4E6E530`),
/// which reads `[r8+78h]` (fault at `title+0x4E6E536`, `r8=0`, 2026-12-20).
/// The whole 40-byte function is replaced by the same code plus a null check
/// on `r8`: a null owner answers "no match", as a missing listener does.
const OWNER_MATCH_AT: usize = 0x530_2110;
/// `push rsi; sub rsp,20h; test rdx,rdx; je no; mov sil,1; test rcx,rcx; je done;
/// mov rdx,r8; call 0x519FAE0; test al,al; jne done; no: xor esi,esi;
/// done: mov eax,esi; add rsp,20h; pop rsi; ret`.
const OWNER_MATCH_BYTES: [u8; 40] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x85, 0xD2, 0x74, 0x14, 0x40, 0xB6, 0x01, 0x48, 0x85, 0xC9,
    0x74, 0x0E, 0x4C, 0x89, 0xC2, 0xE8, 0xB6, 0xD9, 0xE9, 0xFF, 0x84, 0xC0, 0x75, 0x02, 0x31, 0xF6,
    0x89, 0xF0, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3,
];
const OWNER_MATCH_CALLEE: usize = 0x519_FAE0;

/// `mov rax,counter; lock inc qword [rax]`: only on a way out that sets RAX
/// itself or returns nothing.
fn bump(v: &mut Vec<u8>, counter: usize) {
    v.extend_from_slice(&[0x48, 0xB8]);
    v.extend_from_slice(&(counter as u64).to_le_bytes());
    v.extend_from_slice(&[0xF0, 0x48, 0xFF, 0x00]);
}

/// Site 1: `rsi = rdx`, `rcx = [rdx+20h]`, and the helper (`0x50E0BE0`) with
/// `rdx = [rdi+28h]` only for an owner; otherwise counted, and a return from
/// the function (see [`TEARDOWN_SET_AT`]). The call goes on at `resume`.
fn teardown_set(resume: usize, helper: usize, counter: usize) -> Vec<u8> {
    let mut v = vec![
        0x48, 0x89, 0xD6, // mov rsi, rdx
        0x48, 0x8B, 0x4A, 0x20, // mov rcx, [rdx+20h]
        0x48, 0x85, 0xC9, // test rcx, rcx
        0x74, 0, // jz none
    ];
    let jz = v.len() - 1;
    v.extend_from_slice(&[0x48, 0x8D, 0x57, 0x28]); // lea rdx, [rdi+28h]
    // call [rip+2]; jmp +8: the caller's shadow space and alignment kept.
    v.extend_from_slice(&[0xFF, 0x15, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x08]);
    v.extend_from_slice(&(helper as u64).to_le_bytes());
    v.extend_from_slice(&jump(resume));
    v[jz] = u8::try_from(v.len() - (jz + 1)).expect("short guard branch");
    bump(&mut v, counter);
    v.extend_from_slice(&TEARDOWN_RETURN);
    v
}

/// Site 2: the title's epilogue (`mov rcx,[rsi+20h]; add rsp,20h; pop ...`),
/// then the helper (`0x50E0BD0`) only for an owner; otherwise counted, and
/// a return.
fn teardown_clear(helper: usize, counter: usize) -> Vec<u8> {
    let mut v = TEARDOWN_CLEAR_BYTES[..15].to_vec();
    v.extend_from_slice(&[0x48, 0x85, 0xC9, 0x74, 0]); // test rcx, rcx; jz none
    let jz = v.len() - 1;
    v.extend_from_slice(&jump(helper));
    v[jz] = u8::try_from(v.len() - (jz + 1)).expect("short guard branch");
    bump(&mut v, counter);
    v.push(0xC3); // ret
    v
}

/// Site 3: [`OWNER_MATCH_BYTES`] with `test r8,r8` before the call; a null
/// owner is counted and answers 0.
fn owner_match(callee: usize, counter: usize) -> Vec<u8> {
    let mut v = vec![
        0x56, // push rsi
        0x48, 0x83, 0xEC, 0x20, // sub rsp, 20h
        0x48, 0x85, 0xD2, // test rdx, rdx
        0x74, 0, // jz no
        0x40, 0xB6, 0x01, // mov sil, 1
        0x48, 0x85, 0xC9, // test rcx, rcx
        0x74, 0, // jz done
        0x4D, 0x85, 0xC0, // test r8, r8
        0x74, 0, // jz null
        0x4C, 0x89, 0xC2, // mov rdx, r8
        0xFF, 0x15, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x08, // call [rip+2]; jmp +8
    ];
    let (jz_no, jz_done, jz_null) = (9, 17, 22);
    v.extend_from_slice(&(callee as u64).to_le_bytes());
    v.extend_from_slice(&[0x84, 0xC0, 0x75, 0]); // test al, al; jnz done
    let jnz_done = v.len() - 1;
    let no = v.len();
    v.extend_from_slice(&[0x31, 0xF6]); // xor esi, esi
    let done = v.len();
    v.extend_from_slice(&[0x89, 0xF0, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3]); // mov eax,esi; add rsp,20h; pop rsi; ret
    let null = v.len();
    bump(&mut v, counter);
    v.extend_from_slice(&[0xEB, 0]); // jmp no
    let jmp_no = v.len() - 1;
    let short = |from: usize, to: usize| (to as isize - (from as isize + 1)) as i8 as u8;
    v[jz_no] = short(jz_no, no);
    v[jz_done] = short(jz_done, done);
    v[jz_null] = short(jz_null, null);
    v[jnz_done] = short(jnz_done, done);
    v[jmp_no] = short(jmp_no, no);
    v
}

/// The three teardown sites, each on its own: one refused or already in
/// never keeps another out, and a later load puts in only what is missing
/// (`install` leaves a site that is already ours alone). Their counters are
/// in the page of [`hit_page`], the same after a reload, so a stub of an
/// earlier load still counts where [`hits`] reads.
fn teardown_guards(base: usize, page: usize, put: &mut Put) {
    let there = |at: usize, bytes: &[u8]| code(base + at, bytes.len()) == bytes;
    if there(TEARDOWN_ENTRY_AT, &TEARDOWN_ENTRY_BYTES) && there(TEARDOWN_SET_HELPER, &TEARDOWN_SET_HELPER_BYTES) {
        put.at("ped teardown link set", base + TEARDOWN_SET_AT, &TEARDOWN_SET_BYTES, &teardown_set(base + TEARDOWN_SET_AT + TEARDOWN_SET_BYTES.len(), base + TEARDOWN_SET_HELPER, page + 8 * TEARDOWN_SET));
    }
    if there(TEARDOWN_CLEAR_HELPER, &TEARDOWN_CLEAR_HELPER_BYTES) {
        put.at("ped teardown link clear", base + TEARDOWN_CLEAR_AT, &TEARDOWN_CLEAR_BYTES, &teardown_clear(base + TEARDOWN_CLEAR_HELPER, page + 8 * TEARDOWN_CLEAR));
    }
    put.at("ped teardown owner match", base + OWNER_MATCH_AT, &OWNER_MATCH_BYTES, &owner_match(base + OWNER_MATCH_CALLEE, page + 8 * OWNER_MATCH));
}

/// A stub for a function at `at` that returns 0 when its part has no pointer
/// at +1180h, and else runs its first instructions (`head`) and goes on.
fn guard_part(at: usize, head: &[u8]) -> Vec<u8> {
    let mut stub = vec![
        0x48, 0x83, 0xB9, 0x80, 0x11, 0x00, 0x00, 0x00, // cmp qword [rcx+1180h], 0
        0x75, 0x03, // jnz on
        0x31, 0xC0, // xor eax, eax
        0xC3, // ret
    ];
    stub.extend_from_slice(head);
    stub.extend_from_slice(&jump(at + head.len()));
    stub
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "kernel32")]
    unsafe extern "win64" {
        fn VirtualFree(at: *mut u8, size: usize, kind: u32) -> i32;
    }

    /// Over the title's own code, after the fixes that go in before these: every place has the
    /// bytes read, and every guard goes in.
    #[test]
    #[ignore = "title: needs LARP_TEST_TITLE, the path of game_scarlett_master.exe"]
    fn every_guard_goes_into_the_retail_image() {
        let mut map = crate::titlefixes::testing::title();
        let size = map.as_mut_slice().unwrap().len();
        let base = map.addr();
        crate::gamefixes::install(RETAIL_BUILD, base);
        crate::titlefixes::install(RETAIL_BUILD, base, size);
        crate::entry_type::install(RETAIL_BUILD, base);
        assert!(larp_loader::enable_script_guard(RETAIL_BUILD, base));
        // SAFETY: a copy of the retail image nothing runs.
        let (placed, missing) = unsafe { place_all(base, "handbrake, frame flip") };
        assert!(missing.is_empty(), "not placed: {missing:?}");
        assert!(placed.len() > 40 && !placed.contains(&"frame flip"), "{placed:?}");
        println!("{} guards: {}", placed.len(), placed.join(", "));
    }

    #[test]
    fn the_list_walk_is_the_one_the_guard_expects() {
        assert_eq!(LIST_WALK[..EXPECT.len()], EXPECT);
        let next = AT + LEN + i32::from_le_bytes(LIST_WALK[20..].try_into().unwrap()) as usize;
        assert_eq!((next, AT + LEN), (NEXT, FINISHED));
    }

    /// The teardown stubs run in-process with a null and a real owner (#913/#945).
    #[test]
    fn the_teardown_link_guard_matches_disassembly_and_runs_both_paths() {
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        use std::sync::Mutex;
        let set_rel = i32::from_le_bytes(TEARDOWN_SET_BYTES[12..16].try_into().unwrap()) as isize;
        assert_eq!((TEARDOWN_SET_AT + 16) as isize + set_rel, TEARDOWN_SET_HELPER as isize);
        let clear_rel = i32::from_le_bytes(TEARDOWN_CLEAR_BYTES[16..20].try_into().unwrap()) as isize;
        assert_eq!((TEARDOWN_CLEAR_AT + 20) as isize + clear_rel, TEARDOWN_CLEAR_HELPER as isize);
        // The early return undoes exactly the prologue checked before the patch.
        assert_eq!(TEARDOWN_ENTRY_AT + TEARDOWN_ENTRY_BYTES.len(), TEARDOWN_SET_AT);
        assert_eq!(&TEARDOWN_ENTRY_BYTES[7..11], &[0x48, 0x83, 0xEC, 0x20]);
        assert_eq!(&TEARDOWN_RETURN[..11], &TEARDOWN_CLEAR_BYTES[4..15]);

        static SET_CALLS: AtomicU64 = AtomicU64::new(0);
        static SET_ARGS: Mutex<(usize, usize)> = Mutex::new((0, 0));
        static CLEAR_CALLS: AtomicU64 = AtomicU64::new(0);
        static CLEAR_ARG: AtomicUsize = AtomicUsize::new(0);
        extern "win64" fn fake_set(rcx: usize, rdx: usize) {
            SET_CALLS.fetch_add(1, Ordering::SeqCst);
            *SET_ARGS.lock().unwrap() = (rcx, rdx);
        }
        extern "win64" fn fake_clear(rcx: usize) {
            CLEAR_CALLS.fetch_add(1, Ordering::SeqCst);
            CLEAR_ARG.store(rcx, Ordering::SeqCst);
        }
        let c1 = AtomicU64::new(0);
        let c2 = AtomicU64::new(0);
        // SAFETY: an executable page of our own with the function's prologue and epilogue.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, COMMIT_RESERVE, EXECUTE_READWRITE);
            assert!(!page.is_null());
            let set_stub = teardown_set(page as usize + 0x100, fake_set as *const () as usize, c1.as_ptr() as usize);
            let clear_stub = teardown_clear(fake_clear as *const () as usize, c2.as_ptr() as usize);
            // Site 1: the title's prologue, the stub; resume: return rsi, epilogue.
            let mut w1 = TEARDOWN_ENTRY_BYTES.to_vec();
            w1.extend_from_slice(&set_stub);
            page.copy_from_nonoverlapping(w1.as_ptr(), w1.len());
            let resume1 = [0x48u8, 0x89, 0xF0, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3];
            page.add(0x100).copy_from_nonoverlapping(resume1.as_ptr(), resume1.len());
            // Site 2: prologue; mov rsi,rdx; the stub (epilogue and tail jump or ret).
            let mut w2 = vec![0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD6];
            w2.extend_from_slice(&clear_stub);
            page.add(0x200).copy_from_nonoverlapping(w2.as_ptr(), w2.len());
            let run1: extern "win64" fn(usize, usize) -> usize = std::mem::transmute(page);
            let run2: extern "win64" fn(usize, usize) = std::mem::transmute(page.add(0x200));

            let obj = [0u64; 16];
            let mut no_owner = [0u64; 8];
            let mut owner = [0u64; 8];
            owner[4] = 0x1234_5678_9ABC_DEF0; // +0x20
            // No owner: returns from the function itself, never at `resume`.
            assert_ne!(run1(obj.as_ptr() as usize, no_owner.as_mut_ptr() as usize), no_owner.as_ptr() as usize);
            assert_eq!((c1.load(Ordering::SeqCst), SET_CALLS.load(Ordering::SeqCst)), (1, 0));
            assert_eq!(run1(obj.as_ptr() as usize, owner.as_mut_ptr() as usize), owner.as_ptr() as usize);
            assert_eq!((c1.load(Ordering::SeqCst), SET_CALLS.load(Ordering::SeqCst)), (1, 1));
            assert_eq!(*SET_ARGS.lock().unwrap(), (0x1234_5678_9ABC_DEF0, obj.as_ptr() as usize + 0x28));

            run2(obj.as_ptr() as usize, no_owner.as_mut_ptr() as usize);
            assert_eq!((c2.load(Ordering::SeqCst), CLEAR_CALLS.load(Ordering::SeqCst)), (1, 0));
            run2(obj.as_ptr() as usize, owner.as_mut_ptr() as usize);
            assert_eq!((c2.load(Ordering::SeqCst), CLEAR_CALLS.load(Ordering::SeqCst)), (1, 1));
            assert_eq!(CLEAR_ARG.load(Ordering::SeqCst), 0x1234_5678_9ABC_DEF0);
            assert_ne!(VirtualFree(page, 0, 0x8000), 0);
        }
    }

    #[test]
    fn the_owner_match_guard_is_the_titles_function_plus_a_null_check() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Mutex;
        let rel = i32::from_le_bytes(OWNER_MATCH_BYTES[22..26].try_into().unwrap()) as isize;
        assert_eq!((OWNER_MATCH_AT + 26) as isize + rel, OWNER_MATCH_CALLEE as isize);
        static CALLS: AtomicU64 = AtomicU64::new(0);
        static ARGS: Mutex<(usize, usize)> = Mutex::new((0, 0));
        static ANSWER: AtomicU64 = AtomicU64::new(0);
        extern "win64" fn callee(rcx: usize, rdx: usize) -> u64 {
            CALLS.fetch_add(1, Ordering::SeqCst);
            *ARGS.lock().unwrap() = (rcx, rdx);
            0xABCD_EF00 | ANSWER.load(Ordering::SeqCst) // only `al` counts
        }
        let count = AtomicU64::new(0);
        let stub = owner_match(callee as *const () as usize, count.as_ptr() as usize);
        // SAFETY: an executable page of our own holding only the stub.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, COMMIT_RESERVE, EXECUTE_READWRITE);
            assert!(!page.is_null());
            page.copy_from_nonoverlapping(stub.as_ptr(), stub.len());
            let run: extern "win64" fn(usize, usize, usize) -> u32 = std::mem::transmute(page);
            assert_eq!(run(1, 0, 3) & 0xFF, 0, "no second argument: no");
            assert_eq!(run(0, 2, 3) & 0xFF, 1, "no first: yes without asking");
            assert_eq!(CALLS.load(Ordering::SeqCst), 0);
            assert_eq!(run(1, 2, 0) & 0xFF, 0, "no owner: no, never passed on");
            assert_eq!((count.load(Ordering::SeqCst), CALLS.load(Ordering::SeqCst)), (1, 0));
            ANSWER.store(1, Ordering::SeqCst);
            assert_eq!(run(0x11, 0x22, 0x33) & 0xFF, 1);
            assert_eq!(*ARGS.lock().unwrap(), (0x11, 0x33));
            ANSWER.store(0, Ordering::SeqCst);
            assert_eq!(run(0x11, 0x22, 0x33) & 0xFF, 0);
            assert_eq!((count.load(Ordering::SeqCst), CALLS.load(Ordering::SeqCst)), (1, 2));
            assert_ne!(VirtualFree(page, 0, 0x8000), 0);
        }
    }

    /// The review points of #945: a site refused never keeps the others out,
    /// a second load puts in only what is missing and leaves the earlier
    /// stubs (and their counters) as they are.
    #[test]
    fn the_flip_skips_a_torn_down_object_and_otherwise_uses_the_titles_own_call() {
        let (call, after) = (0x1111_2222_3333_4444, 0x1111_2222_3333_4446);
        let v = flip(call, after, 0xAAAA_BBBB_CCCC_DDDD);
        let skip = v.len() - 14;
        // Both skips land on the jump past the call.
        assert_eq!((v[7], 9 + v[8] as usize), (0x74, skip));
        assert_eq!(&v[22..25], &[0x4C, 0x39, 0x00]);
        assert_eq!((v[25], 27 + v[26] as usize), (0x74, skip));
        assert_eq!(&v[14..22], &0xAAAA_BBBB_CCCC_DDDDu64.to_le_bytes());
        assert_eq!(&v[skip..], &jump(after));
        // Else the title's own call, with edx set as the replaced bytes did; the stub has no call.
        assert_eq!(&v[27..32], &FLIP_BYTES[12..]);
        assert_eq!(&v[32..skip], &jump(call));
        assert!(!v.windows(2).any(|w| w == FLIP_CALL), "no call in the stub");
        assert_eq!(&v[..4], &FLIP_BYTES[..4]);
        assert!(FLIP_BYTES.len() >= 14, "room for the jump");
    }

    #[test]
    fn an_empty_component_pool_gives_none_and_otherwise_the_take_goes_on() {
        let base = 0x1_0000_0000;
        let v = component_guard(base);
        assert!(COMPONENT_BYTES.len() >= 14, "room for the jump");
        assert_eq!(&v[..5], &COMPONENT_BYTES[..5], "the same comparison");
        assert_eq!((v[5], 7 + v[6] as usize), (0x75, 21), "taken: past the way out");
        assert_eq!(&v[7..21], &jump(base + COMPONENT_NONE));
        assert_eq!(&v[21..25], &COMPONENT_BYTES[11..]);
        assert_eq!(&v[25..], &jump(base + COMPONENT_AT + COMPONENT_BYTES.len()));
    }
}
