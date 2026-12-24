//! Room for twice the draw records the title makes, and no crash when even
//! those run out (`larp_game::hooks::RecordPool`).
//!
//! The title keeps a 48-byte record for each set of resources a draw names
//! (`gpupool_record48_rebuild_q`), in a pool of 20,000 made once at start.
//! With all of them in use its allocator returns 0 and the caller writes the
//! record there: an access violation writing 0x10 at title+0x4F3FC13, on
//! every thread that wants a record at that moment.
//!
//! The pool is the last thing in a memory region the title reserves and
//! commits whole, 10.5 MB of which stay unused. Right after the title lays
//! the region out, [`laid_out`] raises the pool's size to 40,000 records.
//! The title makes the pool, its free list and the card's view of it from
//! that size, so no memory is added. More would not be safe: the records
//! freed in a frame go into a list of 40,000 that nothing checks.
//!
//! When all 40,000 are in use, [`taken_stub`] answers with the title's own
//! record for "none", which every set starts with, and the caller writes to
//! memory of ours. What asked may lack its textures until the title makes
//! its record again.
//!
//! Ported from larpcity/larp #371 (`5617766a`) by ExzoTikStyle and vanya890,
//! after sanleesam's skuza-oss/vodka #3802, GPL-3.0-or-later.

use std::cell::UnsafeCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use larp_game::hooks::RecordPool;
use larp_loader::{LoadedImage, PreparedImage};

/// What [`Plan::install`] changes, and the title's code from the allocator's
/// end through the store that faults, as the file has it.
pub struct Plan {
    pool: RecordPool,
    code: Vec<u8>,
}

/// The plan for the image `prepared` was made from, if it is a build there
/// is a table for.
pub fn plan(prepared: &PreparedImage) -> Option<Plan> {
    let pool = larp_game::hooks::hooks(&prepared.original_hash.to_hex())?.heap_events?.record_pool;
    let at = prepared.info.rva_to_file_offset(u32::try_from(pool.taken.rva).ok()?)? as usize;
    Plan::read(pool, prepared.bytes.get(at..)?)
}

static POOL: OnceLock<RecordPool> = OnceLock::new();

impl Plan {
    /// `code` starts at the allocator's end.
    fn read(pool: RecordPool, code: &[u8]) -> Option<Self> {
        // The longest x86 instruction covers the store whole.
        let len = pool.store.checked_sub(pool.taken.rva)?.checked_add(15)?;
        Some(Self { pool, code: code.get(..len)?.to_vec() })
    }

    /// The first stretch of the image that is not the code the table and the
    /// file name.
    ///
    /// # Safety
    /// `base..base + size` is the mapped image.
    unsafe fn other_code(&self, base: usize, size: usize) -> Option<usize> {
        let p = &self.pool;
        [(p.laid_out.rva, &p.laid_out.bytes[..]), (p.taken.rva, p.taken.entry), (p.taken.rva, &self.code)]
            .into_iter()
            .find(|&(at, code)| {
                at.checked_add(code.len()).is_none_or(|end| end > size)
                    // SAFETY: inside the image, checked just before.
                    || unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code
            })
            .map(|(at, _)| at)
    }

    /// Catches the pool's end, then raises its size. The catch goes in first,
    /// so without it the title's pool stays as it is.
    ///
    /// # Safety
    /// `image` is mapped from the file this plan was made from, and no title
    /// code runs yet.
    pub unsafe fn install(self, image: &LoadedImage) {
        let base = image.base();
        // SAFETY: the mapped image, by contract.
        if let Some(at) = unsafe { self.other_code(base, image.info().size_of_image as usize) } {
            tracing::warn!("record pool: title+{at:#x} is not the code the table names, the title's pool stays");
            return;
        }
        let p = self.pool;
        let stub = taken_stub(base + p.none, p.taken.entry, full as *const () as usize);
        // SAFETY: two whole instructions, compared above, which no branch
        // enters but at the first. rsi and rdi are the allocator's own; the
        // other registers a call may change are set again before they are read,
        // but for eax, which the stub sets, and the flags, which it keeps.
        if let Err(e) = unsafe { larp_loader::call_stub(base + p.taken.rva, p.taken.entry, &stub) } {
            tracing::warn!("record pool: its end is not caught, the title's pool stays ({e})");
            return;
        }
        if POOL.set(p).is_err() {
            return;
        }
        // SAFETY: a direct call, compared above, of a function that returns.
        if let Err(e) = unsafe { larp_loader::call_after(base + p.laid_out.rva, &p.laid_out.bytes, laid_out, base) } {
            tracing::warn!("record pool: the title's size stays ({e})");
        }
    }
}

/// The pool's size in bytes with [`RecordPool::most`] records, from where the
/// title laid it out: `bytes` at `records`, in the region of `size` bytes at
/// `region`. `None` where that is not the layout the table was read from.
fn grown(p: &RecordPool, records: usize, bytes: u32, region: usize, size: usize) -> Option<u32> {
    if size != p.region_seen || region == 0 || records < region || bytes as usize != p.stock * p.record {
        return None;
    }
    let wanted = p.most.checked_mul(p.record)?;
    if records.checked_add(wanted)? > region.checked_add(size)? {
        return None;
    }
    u32::try_from(wanted).ok()
}

/// Right after the title laid its frame heaps out, in the image at `base`.
fn laid_out(_: usize, base: usize) {
    let Some(p) = POOL.get() else { return };
    // SAFETY: aligned globals of the image, just written on this thread, which
    // makes the pool from them next.
    unsafe {
        let long = |at: usize| ((base + at) as *const usize).read_volatile();
        let size = (base + p.bytes) as *mut u32;
        let was = size.read_volatile();
        match grown(p, long(p.records), was, long(p.region), long(p.region_size)) {
            Some(now) => {
                size.write_volatile(now);
                tracing::info!("record pool: room for {} records, the title's {}", p.most, p.stock);
            }
            None => tracing::warn!("record pool: not laid out as expected, the title's {was} bytes stay"),
        }
    }
}

/// Where a thread writes a record there was no room for. The allocator gives
/// its lock back before the caller writes, so each thread has its own.
struct Scratch(UnsafeCell<[u8; 128]>);

impl Scratch {
    /// A cache line inside it (Wine may align a thread's block to only 16).
    fn line(&self) -> *mut u8 {
        let start = self.0.get().cast::<u8>();
        // SAFETY: at most 63 bytes in, so the 64 after it are inside the 128.
        unsafe { start.add(start.addr().wrapping_neg() & 63) }
    }
}

thread_local! {
    static SCRATCH: Scratch = const { Scratch(UnsafeCell::new([0; 128])) };
}

/// Records asked for with none free.
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// The records asked for with none free, since the start.
pub fn refused() -> u64 {
    REFUSED.load(Ordering::Relaxed)
}

/// No record is free: where the caller writes instead.
extern "system" fn full() -> *mut u8 {
    let n = REFUSED.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!("record pool: full, asked {n} times so far; what asked may lack textures for a moment");
    }
    SCRATCH.with(Scratch::line)
}

/// In place of the allocator's end `publish` (`mov [rsi], eax`; `mov rax,
/// rdi`): the same, after a record at 0 is made `full`'s memory and its index
/// the one at `none`. The registers show what this thread was given; the free
/// list may have changed since the lock went back.
fn taken_stub(none: usize, publish: &[u8], full: usize) -> Vec<u8> {
    let mut code = vec![0x9C, 0x48, 0x85, 0xFF, 0x75, 0]; // pushfq; test rdi, rdi; jnz to popfq
    // rsp is 16-aligned at the site: the call here, pushfq and these 32 bytes
    // (the callee's shadow space) keep it so.
    code.extend([0x48, 0x83, 0xEC, 0x20, 0x48, 0xB8]); // sub rsp, 20h; mov rax, full
    code.extend(full.to_le_bytes());
    code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x20]); // call rax; add rsp, 20h
    code.extend([0x48, 0x89, 0xC7, 0x48, 0xB9]); // mov rdi, rax; mov rcx, none
    code.extend(none.to_le_bytes());
    code.extend([0x8B, 0x01]); // mov eax, [rcx]
    code[5] = (code.len() - 6) as u8;
    code.push(0x9D); // popfq
    code.extend(publish);
    code.push(0xC3); // ret
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Barrier, Mutex};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(at: *const std::ffi::c_void, bytes: usize, kind: u32, protect: u32) -> *mut std::ffi::c_void;
        fn VirtualFree(at: *mut std::ffi::c_void, bytes: usize, kind: u32) -> i32;
    }
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_EXECUTE_READWRITE: u32 = 0x40;

    /// The region and the pool in it as a run laid them out.
    const REGION: usize = 0x436F_0000;
    const SIZE: usize = 49_283_072;
    const RECORDS: usize = REGION + 37_748_736;

    fn pool() -> RecordPool {
        larp_game::hooks::hooks(larp_game::KNOWN_BUILDS[0].blake3).unwrap().heap_events.unwrap().record_pool
    }

    #[test]
    fn the_pool_grows_to_the_most_records_in_the_region_seen() {
        let p = pool();
        assert_eq!(grown(&p, RECORDS, 960_000, REGION, SIZE), Some(1_920_000));
        // The last place in the region they fit in, and one byte on.
        let last = REGION + SIZE - 1_920_000;
        assert_eq!(grown(&p, last, 960_000, REGION, SIZE), Some(1_920_000));
        assert_eq!(grown(&p, last + 1, 960_000, REGION, SIZE), None);
    }

    #[test]
    fn any_other_layout_keeps_the_titles_pool() {
        let p = pool();
        for bytes in [0, 959_999, 960_048, 1_920_000] {
            assert_eq!(grown(&p, RECORDS, bytes, REGION, SIZE), None, "{bytes} bytes");
        }
        for size in [0, SIZE - 1, SIZE + 1, SIZE + (4 << 20)] {
            assert_eq!(grown(&p, RECORDS, 960_000, REGION, size), None, "a region of {size}");
        }
        assert_eq!(grown(&p, RECORDS, 960_000, 0, SIZE), None);
        assert_eq!(grown(&p, REGION - 1, 960_000, REGION, SIZE), None);
        assert_eq!(grown(&p, usize::MAX - 8, 960_000, REGION, SIZE), None);
        assert_eq!(grown(&p, usize::MAX - 8, 960_000, usize::MAX - 16, SIZE), None);
    }

    #[test]
    fn one_other_byte_in_the_code_leaves_the_image_alone() {
        let mut p = pool();
        // The call at 0, the allocator's end behind it, the store at its distance.
        p.store = 5 + (p.store - p.taken.rva);
        p.laid_out.rva = 0;
        p.taken.rva = 5;
        let mut image = [0x90u8; 33];
        image[..5].copy_from_slice(&p.laid_out.bytes);
        image[5..10].copy_from_slice(p.taken.entry);
        assert!(Plan::read(p, &image[5..32]).is_none(), "the store is cut off");
        let plan = Plan::read(p, &image[5..]).unwrap();
        // SAFETY: the slice stands for the mapped image.
        let other = |image: &[u8]| unsafe { plan.other_code(image.as_ptr() as usize, image.len()) };
        assert_eq!(other(&image), None);
        for i in 0..image.len() {
            let mut changed = image;
            changed[i] ^= 1;
            assert!(other(&changed).is_some(), "byte {i}");
        }
        assert!(other(&image[..32]).is_some(), "past the image's end");
    }

    #[test]
    fn a_threads_scratch_holds_a_cache_line_at_any_alignment() {
        assert_eq!((align_of::<Scratch>(), size_of::<Scratch>()), (1, 128));
        let mut bytes = [0u8; 128 + 63];
        for i in 0..64 {
            let start = bytes[i..].as_mut_ptr();
            // SAFETY: 128 initialized bytes of ours, and any address will do.
            let line = unsafe { (*start.cast::<Scratch>()).line() }.addr();
            assert_eq!(line % 64, 0);
            assert!(start.addr() <= line && line + 64 <= start.addr() + 128);
        }
    }

    static NONE: u32 = 77;
    /// CF, PF, AF, ZF, SF and OF.
    const STATUS: u64 = 0x8D5;

    /// The allocator's last lines for a caller: `(index out, record, index,
    /// flags) -> record`, with the flags as they are behind the site stored
    /// at `index out + 8`.
    type End = extern "system" fn(*mut u64, *mut u8, u32, u64) -> *mut u8;

    /// Runs `test` with those lines in a page of their own, the title's two
    /// instructions in them replaced as [`Plan::install`] does it. `overflow`
    /// is what runs with no record, [`full`] without one.
    fn with_end(overflow: Option<&[u8]>, test: impl FnOnce(End)) {
        let p = pool();
        let mut code = vec![
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, // push rsi; push rdi; sub rsp, 28h
            0x48, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC0, // mov rsi, rcx; mov rdi, rdx; mov eax, r8d
            0x41, 0x51, 0x9D, // push r9; popfq
        ];
        let site = code.len();
        code.extend(p.taken.entry);
        code.extend([
            0x9C, 0x59, 0x48, 0x89, 0x4E, 0x08, // pushfq; pop rcx; mov [rsi+8], rcx
            0x48, 0x39, 0xF8, 0x74, 0x02, 0x31, 0xC0, // cmp rax, rdi; je +2; xor eax, eax
            0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3, // add rsp, 28h; pop rdi; pop rsi; ret
        ]);
        let own = code.len();
        code.extend(overflow.unwrap_or_default());
        // SAFETY: a page of ours, freed when the test is done with it.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
            let full = overflow.map_or(full as *const () as usize, |_| page as usize + own);
            let stub = taken_stub(&raw const NONE as usize, p.taken.entry, full);
            larp_loader::call_stub(page as usize + site, p.taken.entry, &stub).unwrap();
            test(std::mem::transmute::<*mut std::ffi::c_void, End>(page));
            assert_ne!(VirtualFree(page, 0, MEM_RELEASE), 0);
        }
    }

    #[test]
    fn the_flags_and_the_stack_are_as_the_title_and_a_callee_need_them() {
        // mov rax, rsp; and eax, 0Fh; ret: the callee's stack as its answer.
        with_end(Some(&[0x48, 0x89, 0xE0, 0x83, 0xE0, 0x0F, 0xC3]), |end| {
            for flags in [0, STATUS, 0x081, 0x840] {
                let (mut out, mut record) = ([0u64; 2], [0u8; 48]);
                assert_eq!(end(out.as_mut_ptr(), record.as_mut_ptr(), 42, flags | 2), record.as_mut_ptr());
                assert_eq!((out[0], out[1] & STATUS), (42, flags), "a record");
                let mut out = [0u64; 2];
                assert_eq!(end(out.as_mut_ptr(), std::ptr::null_mut(), 42, flags | 2).addr(), 8, "rsp % 16 at entry");
                assert_eq!((out[0], out[1] & STATUS), (u64::from(NONE), flags), "no record");
            }
        });
    }

    #[test]
    fn threads_without_a_record_write_to_places_of_their_own() {
        const THREADS: usize = 8;
        let mut last = [0u8; 48];
        let free = Mutex::new(Some(last.as_mut_ptr() as usize));
        let (all, asked) = (Barrier::new(THREADS), refused());
        with_end(None, |end| {
            let mut given: Vec<_> = std::thread::scope(|scope| {
                let threads: Vec<_> = (1..=THREADS as u8)
                    .map(|n| {
                        let (free, all) = (&free, &all);
                        scope.spawn(move || {
                            all.wait();
                            let record = free.lock().unwrap().take().unwrap_or(0) as *mut u8;
                            let mut out = [0u64; 2];
                            let to = end(out.as_mut_ptr(), record, 39_999, 2);
                            assert_eq!(out[0], if record.is_null() { u64::from(NONE) } else { 39_999 });
                            all.wait();
                            // SAFETY: the one record or this thread's scratch.
                            unsafe { to.write_bytes(n, 48) };
                            all.wait();
                            // SAFETY: as above.
                            assert!(unsafe { std::slice::from_raw_parts(to, 48) }.iter().all(|&b| b == n));
                            all.wait();
                            to.addr()
                        })
                    })
                    .collect();
                threads.into_iter().map(|t| t.join().unwrap()).collect()
            });
            given.sort_unstable();
            given.dedup();
            assert_eq!(given.len(), THREADS);
        });
        assert_eq!(refused() - asked, THREADS as u64 - 1);
    }
}
