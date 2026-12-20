//! Sun shadows that stay sharp farther out (`LARP_SUN_REACH=0` leaves the
//! title's own fit).
//!
//! The title fits four shadow maps to the view, one behind the other; with
//! "Sun shadow quality" at ultra each is 4096 texels wide where high has
//! 2048. This widens the second and the third map's share of the view while
//! the maps are that large: at about the detail high has near 40 m, the third
//! then reaches about 124 m, and the coarse fourth begins only behind it. At
//! high the maps allow less: the third goes from 40 m to about 76 m, so that
//! the change to the coarse fourth is no longer a few car lengths ahead.
//!
//! Adapted from PengVIn (GPL-3.0), `apps/pengvin/src/shadows.rs`: its middle
//! fit without its private map sizes and without its long shadows, which
//! need changes to the title's shaders.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::detour::{DetourError, call_site};

/// The one build these places were read in.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

struct Site {
    at: usize,
    bytes: [u8; 5],
}

impl Site {
    const fn target(&self) -> usize {
        let b = &self.bytes;
        (self.at + 5).wrapping_add(i32::from_le_bytes([b[1], b[2], b[3], b[4]]) as isize as usize)
    }
}

/// The cascade builder's read of the map's width, ahead of the fits.
const FIT: Site = Site { at: 0x97_E023, bytes: [0xE8, 0x98, 0x25, 0x00, 0x00] };
/// Its call that builds one cascade's projection.
const DEPTH: Site = Site { at: 0x97_E579, bytes: [0xE8, 0xD2, 0x1B, 0x00, 0x00] };
/// Its last test before the frame's record is published.
const PUBLISH: Site = Site { at: 0x97_F542, bytes: [0xE8, 0x39, 0x0D, 0xA5, 0x04] };

static RESOLUTION: AtomicUsize = AtomicUsize::new(0);
static DEPTH_FN: AtomicUsize = AtomicUsize::new(0);
static DISABLED: AtomicUsize = AtomicUsize::new(0);
/// All three calls are redirected. Until then each shim only forwards.
static READY: AtomicBool = AtomicBool::new(false);
/// The frame being built has the widened fit.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// How much farther the second and the third map reach, by the maps' width.
const ULTRA: [f32; 2] = [2.0, 3.10];
const HIGH: [f32; 2] = [1.5, 1.9];

fn reach(width: u32) -> Option<[f32; 2]> {
    match width {
        4096.. => Some(ULTRA),
        2048.. => Some(HIGH),
        _ => None,
    }
}

/// The third map's share of it in the frame being built, as bits.
static THIRD: AtomicU32 = AtomicU32::new(0);

fn third() -> f32 {
    f32::from_bits(THIRD.load(Ordering::Acquire))
}
/// The part of the third map's width the trim takes off at the widened reach.
const TRIM: f32 = 0.13;

thread_local! {
    /// The second map's middle, from which the view's direction is told.
    static PREVIOUS: Cell<Option<[f32; 2]>> = const { Cell::new(None) };
}

fn centre(lo: &[f32; 4], hi: &[f32; 4]) -> [f32; 2] {
    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
}

/// Takes the part behind the view off the third map's box, so that its
/// texels go to what is seen; the far edge stays. The sphere the title
/// culls casters by moves along.
fn trim_bounds(lo: &mut [f32; 4], hi: &mut [f32; 4], previous: [f32; 2], sphere: &mut [f32; 4], third: f32) {
    let span = [hi[0] - lo[0], hi[1] - lo[1]];
    let mid = centre(lo, hi);
    let (dx, dy) = (mid[0] - previous[0], mid[1] - previous[1]);
    let distance = dx.hypot(dy);
    if !span.iter().all(|d| d.is_finite() && *d > 0.0)
        || !(0.1..500.0).contains(&distance)
        || !sphere.iter().all(|v| v.is_finite())
        || sphere[3] <= 0.0
    {
        return;
    }
    let width = span[0].min(span[1]);
    let trim = (1.0 - 155.412 / ULTRA[1] * third / width).clamp(0.0, 0.25);
    let shift = width * trim * 0.5 / distance;
    for i in 0..2 {
        let inset = span[i] * (trim * 0.5);
        let moved = (mid[i] - previous[i]) * shift;
        sphere[i] += moved;
        lo[i] += inset + moved;
        hi[i] += moved - inset;
    }
    sphere[3] *= 1.0 - trim;
}

extern "system" fn fit_box(lo: &mut [f32; 4], hi: &mut [f32; 4], index: usize, sphere: &mut [f32; 4]) {
    if index == 1 {
        PREVIOUS.set(Some(centre(lo, hi)));
    } else if let Some(previous) = PREVIOUS.take() {
        trim_bounds(lo, hi, previous, sphere, third());
    }
}

/// Moves the second and the third split's far plane out; true when it did.
/// Planes it does not know, or a third that would pass the fourth, stay.
fn widen(planes: &mut [[f32; 4]; 4], [second, third]: [f32; 2]) -> bool {
    let v = planes.map(|p| p[0]);
    if !v.iter().all(|x| x.is_finite() && *x > 0.0)
        || !v.windows(2).all(|p| p[0] < p[1])
        || *planes != v.map(|d| [d; 4])
        || v[2] * third >= v[3]
    {
        return false;
    }
    planes[1] = [v[1] * second; 4];
    planes[2] = [v[2] * third; 4];
    true
}

/// # Safety
/// `planes` is the builder's four split planes.
unsafe extern "system" fn fit(planes: *mut [[f32; 4]; 4]) -> u32 {
    // SAFETY: `install` stored the getter, which takes nothing, before this call was redirected.
    let width = unsafe { std::mem::transmute::<usize, extern "system" fn() -> u32>(RESOLUTION.load(Ordering::Acquire))() };
    // SAFETY: the caller's frame holds the planes.
    let on = READY.load(Ordering::Acquire)
        && reach(width).is_some_and(|reach| {
            THIRD.store(reach[1].to_bits(), Ordering::Release);
            widen(unsafe { &mut *planes }, reach)
        });
    if ACTIVE.swap(on, Ordering::AcqRel) != on {
        static SAID: AtomicUsize = AtomicUsize::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::info!(width, on, "sun shadows: wider fit of the second and third map");
        }
    }
    width
}

/// The title drops casters that look small in a map; a wider map would lose
/// more of them, so its limit is lowered by as much.
///
/// # Safety
/// `record` and `selector` are the builder's record and cascade count.
unsafe fn keep_casters(record: *mut u8, selector: *const i32) {
    // SAFETY: the record reaches past +0x2EB0, as the builder writes it.
    unsafe {
        if matches!(*selector, 3 | 4) {
            let wider = third() * (1.0 - TRIM);
            *record.add(0x2EB0).cast::<f32>() /= wider * wider;
        }
    }
}

/// # Safety
/// As [`keep_casters`].
unsafe extern "system" fn publish(mode: u32, record: *mut u8, selector: *const i32) -> u8 {
    // SAFETY: the title's test takes the mode and returns a byte.
    let disabled =
        unsafe { std::mem::transmute::<usize, extern "system" fn(u32) -> u8>(DISABLED.load(Ordering::Acquire))(mode) };
    if disabled == 0 && READY.load(Ordering::Acquire) && ACTIVE.load(Ordering::Acquire) {
        // SAFETY: the published record and count of this call's frame.
        unsafe { keep_casters(record, selector) };
    }
    disabled
}

// The offsets into the caller's frame are 8 larger here: the return address.

/// The builder's planes lie at its `rsp + 0x180`.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "system" fn before_fit() -> u32 {
    core::arch::naked_asm!("lea rcx, [rsp + 0x188]", "jmp {}", sym fit)
}

/// `rsi` is the record, `rsp + 0xe0` the count of cascades.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "system" fn before_publish(_mode: u32) -> u8 {
    core::arch::naked_asm!("mov rdx, rsi", "lea r8, [rsp + 0xe8]", "jmp {}", sym publish)
}

/// Gives the second and the third cascade's box (`r8`, `r9`, two locals of the
/// builder's) and its sphere (`rsp + 0x290`) to [`fit_box`], then goes on into
/// the title's function with every argument as it was.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "system" fn before_depth() {
    core::arch::naked_asm!(
        "cmp r12, 1", "jne 4f", "cmp r13, 4", "jne 2f", "jmp 5f",
        "4:", "cmp r12, 2", "jne 2f", "cmp r13, 8", "jne 2f",
        "5:", "cmp byte ptr [rip + {active}], 0", "je 2f",
        "lea r10, [rsp + 0x3c8]", "cmp r8, r10", "jne 2f",
        "lea r10, [rsp + 0x3b8]", "cmp r9, r10", "jne 2f",
        "push rcx", "push rdx", "push r8", "push r9",
        "mov rcx, r8", "mov rdx, r9", "mov r8, r12", "lea r9, [rsp + 0x2b8]",
        "sub rsp, 40", "call {fit_box}", "add rsp, 40",
        "pop r9", "pop r8", "pop rdx", "pop rcx",
        "2:", "jmp qword ptr [rip + {next}]",
        fit_box = sym fit_box, active = sym ACTIVE, next = sym DEPTH_FN
    )
}

fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SUN_REACH").ok().as_deref().map(str::trim) != Some("0"))
}

/// Puts the three hooks in, or none.
///
/// # Safety
/// The image is mapped at `base` and nothing of it runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !wanted() || !BUILD.eq_ignore_ascii_case(blake3_hex) {
        return;
    }
    for site in [&FIT, &DEPTH, &PUBLISH] {
        // SAFETY: inside the known image.
        if unsafe { std::slice::from_raw_parts((base + site.at) as *const u8, 5) } != site.bytes {
            tracing::warn!("sun shadows: title+{:#x} is not the expected call; the title's own fit stays", site.at);
            return;
        }
    }
    RESOLUTION.store(base + FIT.target(), Ordering::Release);
    DEPTH_FN.store(base + DEPTH.target(), Ordering::Release);
    DISABLED.store(base + PUBLISH.target(), Ordering::Release);
    let put = |site: &Site, hook: usize| -> Result<(), DetourError> {
        // SAFETY: the call was compared above, the hook has its signature, nothing runs.
        unsafe { call_site(base + site.at, &site.bytes, hook) }
    };
    let done = put(&FIT, before_fit as *const () as usize)
        .and_then(|()| put(&DEPTH, before_depth as *const () as usize))
        .and_then(|()| put(&PUBLISH, before_publish as *const () as usize));
    match done {
        Ok(()) => READY.store(true, Ordering::Release),
        // What is in forwards while READY is false.
        Err(error) => tracing::warn!(%error, "sun shadows: the title's own fit stays"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_name_the_functions_read_in_the_build() {
        assert_eq!(FIT.target(), 0x98_05C0);
        assert_eq!(DEPTH.target(), 0x98_0150);
        assert_eq!(PUBLISH.target(), 0x53D_0280);
    }

    #[test]
    fn the_second_and_third_plane_move_out_and_only_those() {
        let mut planes = [3.5, 11.0, 40.0, 159.0].map(|v| [v; 4]);
        assert!(widen(&mut planes, ULTRA));
        assert_eq!(planes, [3.5, 22.0, 124.0, 159.0].map(|v| [v; 4]));
        let mut planes = [3.5, 11.0, 40.0, 159.0].map(|v| [v; 4]);
        assert!(widen(&mut planes, reach(2048).unwrap()));
        assert_eq!(planes, [3.5, 16.5, 76.0, 159.0].map(|v| [v; 4]));
        assert_eq!((reach(1024), reach(4096)), (None, Some(ULTRA)));
    }

    #[test]
    fn unknown_or_crowded_planes_stay() {
        for planes in [
            [3.0, 10.0, 50.0, 120.0].map(|v| [v; 4]),
            [3.0, 10.0, f32::NAN, 120.0].map(|v| [v; 4]),
            [3.0, 10.0, 9.0, 120.0].map(|v| [v; 4]),
            [[3.0; 4], [10.0; 4], [30.0, 30.0, 30.0, 29.0], [120.0; 4]],
        ] {
            let mut got = planes;
            assert!(!widen(&mut got, ULTRA));
            assert_eq!(format!("{got:?}"), format!("{planes:?}"));
        }
    }

    #[test]
    fn the_trim_keeps_the_far_edge_and_the_sphere_in_the_box() {
        let (mut lo, mut hi) = ([-100.0, -100.0, -90.0, 1.0], [100.0, 100.0, 110.0, 2.0]);
        let mut sphere = [0.0, 0.0, 10.0, 98.0];
        trim_bounds(&mut lo, &mut hi, [-40.0, 0.0], &mut sphere, ULTRA[1]);
        assert_eq!(hi[0], 100.0);
        assert!((hi[0] - lo[0] - 155.412).abs() < 0.001);
        assert!((centre(&lo, &hi)[0] - sphere[0]).abs() < 1e-5);
        assert!((sphere[3] / (hi[0] - lo[0]) - 0.49).abs() < 1e-6);
        assert_eq!((lo[2], hi[2], sphere[2]), (-90.0, 110.0, 10.0));
        let before = (lo, hi);
        trim_bounds(&mut lo, &mut hi, [-40.0, 0.0], &mut [0.0; 4], ULTRA[1]);
        assert_eq!((lo, hi), before);
    }

    #[test]
    fn the_caster_limit_follows_the_wider_map_only_with_three_or_more() {
        for (count, lowered) in [(2, false), (3, true), (4, true)] {
            THIRD.store(ULTRA[1].to_bits(), Ordering::Release);
            let mut record = [0f32; 0x2EB8 / 4];
            record[0x2EB0 / 4] = 0.01;
            // SAFETY: local storage through the limit.
            unsafe { keep_casters(record.as_mut_ptr().cast(), &count) };
            assert_eq!(record[0x2EB0 / 4] < 0.01, lowered);
        }
    }
}
