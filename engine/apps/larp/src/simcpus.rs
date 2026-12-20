//! `LARP_SIM_CPUS=<n>` (for measuring): runs on the PC's first `n` logical processors, and has
//! every `GetSystemInfo` of this program (`std::thread::available_parallelism` among them, by
//! which the layer sizes its thread pools) say that there are only those.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut u8;
    fn GetCurrentProcess() -> *mut c_void;
    fn SetProcessAffinityMask(process: *mut c_void, mask: usize) -> i32;
    fn VirtualProtect(at: *mut c_void, len: usize, new: u32, old: *mut u32) -> i32;
}

static REAL: AtomicUsize = AtomicUsize::new(0);
static COUNT: AtomicU32 = AtomicU32::new(0);

/// `SYSTEM_INFO`: the processors' mask at 24, their count at 32.
unsafe extern "system" fn system_info(info: *mut u8) {
    let n = COUNT.load(Relaxed);
    // SAFETY: the function the import named, and the caller's `SYSTEM_INFO`.
    unsafe {
        let real: unsafe extern "system" fn(*mut u8) = std::mem::transmute(REAL.load(Relaxed));
        real(info);
        info.add(24).cast::<usize>().write(mask(n));
        info.add(32).cast::<u32>().write(n);
    }
}

fn mask(n: u32) -> usize {
    (1usize << n) - 1
}

/// Called first in `main`, before any thread pool is sized.
pub fn apply() {
    let Some(n) = std::env::var("LARP_SIM_CPUS").ok().and_then(|v| v.trim().parse::<u32>().ok()) else { return };
    if !(2..64).contains(&n) {
        return;
    }
    COUNT.store(n, Relaxed);
    // SAFETY: this program's own loaded image, walked by its headers; the import slot is made
    // writable before it is written, and no other thread runs yet.
    let (bound, told) = unsafe {
        let bound = SetProcessAffinityMask(GetCurrentProcess(), mask(n)) != 0;
        let base = GetModuleHandleW(std::ptr::null());
        let at = |rva: u32| base.add(rva as usize);
        let nt = at(at(0x3C).cast::<u32>().read_unaligned());
        // PE32+: the import directory is entry 1 of those at 24 + 112.
        let mut import = at(nt.add(24 + 112 + 8).cast::<u32>().read_unaligned()).cast::<[u32; 5]>();
        let mut told = 0;
        while (*import)[3] != 0 {
            let [names, _, _, _, slots] = *import;
            let (mut name, mut slot) = (at(names).cast::<u64>(), at(slots).cast::<usize>());
            while names != 0 && *name != 0 {
                if *name >> 63 == 0 && CStr::from_ptr(at(*name as u32).add(2).cast()) == c"GetSystemInfo" {
                    REAL.store(*slot, Relaxed);
                    let mut old = 0;
                    if VirtualProtect(slot.cast(), 8, 4, &mut old) != 0 {
                        *slot = system_info as *const () as usize;
                        VirtualProtect(slot.cast(), 8, old, &mut old);
                        told += 1;
                    }
                }
                (name, slot) = (name.add(1), slot.add(1));
            }
            import = import.add(1);
        }
        (bound, told)
    };
    eprintln!(
        "LARP_SIM_CPUS={n}: bound {bound}, imports told {told}, processors now {}",
        std::thread::available_parallelism().map_or(0, |n| n.get())
    );
}
