//! [PengVIn, GPL-3.0-or-later] Fixes to the title's own code for crashes and freezes that show on a PC
//! and hardly ever on a console, where fewer threads meet: bytes of the retail build are compared
//! before anything is written, all of it before the title runs. A fix whose bytes differ is left out,
//! with a warning. `LARP_TITLE_FIXES=0` leaves them all out, `LARP_TITLE_FIXES_SKIP=<names>` (the
//! module names, with commas) some. PengVIn's `pose_locks` is not here: `hooks::node_lock` mends the same.
//!
//! - `task_delete_sync`: the flag that lets a person's task be deleted at once was one byte four
//!   systems wrote over each other; a task went away under another thread (`int3` at +0x3BF4).
//! - `world_clear_sync`: a slot of the ambient pool showed as taken before its object was made, and
//!   clearing the world (a teleport, a mission's start) ran beside the spawner.
//! - `event_pool`: the title's event and lock pools lost slots above 31 and gave one that is not there
//!   when none was free.
//! - `entity_lookup`: a look for an object no longer there went round its table for ever (a freeze).
//! - `secmo_colliders`: the tables of moving hair and clothes pointed at memory given back
//!   (+0x88B2C).
//! - `leg_ik_bound`: a foot placed on something whose shape is not loaded yet.
//! - `script_shutdown_gc`: `int3` at +0x3DDE8AD as a session ends or another save loads.
//! - `page_transitions`: a pause menu page that moved between screens.
//! - `mixer_chains`: sound effects changed twice before the mixer heard of the first, above some 50
//!   frames a second.
//! - `title_guards` [VIctory Bogdy]: one of 36 parts of an object, or a list, that is gone is passed over, as the title
//!   does with an empty one.
//! - `cull_area`: plants at the edge of the near area dropped out for single frames, as the area's far
//!   corners moved by hundreds of units with the camera still.
//! - `phone_exposure`: the picture's brightness jumped as the phone came out or went away.
//! - `async_job_pool`: with every slot for a background job taken, all workers waited for a free one
//!   and none was left to free it (`int3` at +0x54A19); the job goes on in a slot of ours.
//! - `ccd_pair_lookup`: an object that went away during a fast collision was still read.
//! - `map_types`: files of a crowded place let in together ran over the room for object types.
//! - `spin_fixes`: less work for the processor in the title's lock, job queue and frame heap.

mod async_job_pool;
mod ccd_pair_lookup;
mod cull_area;
mod entity_lookup;
mod event_pool;
mod leg_ik_bound;
mod map_types;
mod mixer_chains;
mod page_transitions;
mod phone_exposure;
pub(crate) mod place;
mod script_shutdown_gc;
mod secmo_colliders;
mod spin_fixes;
mod task_delete_sync;
#[cfg(test)]
pub(crate) mod testing;
mod title_guards;
mod world_clear_sync;

use crate::run::gi_ultra::BUILD as RETAIL_BUILD;

/// A fix's name and what places it; whether it did.
type Fix = (&'static str, fn(usize, usize) -> bool);

/// Every fix. Each is safe to call for the retail image before the title runs.
const FIXES: [Fix; 16] = [
    ("event_pool", |b, s| unsafe { event_pool::install(b, s) }),
    ("task_delete_sync", |b, s| unsafe { task_delete_sync::install(b, s) }),
    ("world_clear_sync", |b, s| unsafe { world_clear_sync::install(b, s) }),
    ("script_shutdown_gc", |b, s| unsafe { script_shutdown_gc::install(b, s) }),
    ("page_transitions", |b, s| unsafe { page_transitions::install(b, s) }),
    ("entity_lookup", |b, s| unsafe { entity_lookup::install(b, s) } == entity_lookup::Outcome::Placed),
    ("leg_ik_bound", |b, s| unsafe { leg_ik_bound::install(b, s) } == leg_ik_bound::Outcome::Placed),
    ("secmo_colliders", |b, s| unsafe { secmo_colliders::install(b, s) } == secmo_colliders::Outcome::Placed),
    ("mixer_chains", |b, _| said("mixer_chains", unsafe { mixer_chains::install(b) })),
    ("title_guards", |b, s| unsafe { title_guards::install(b, s) }),
    ("cull_area", |b, s| unsafe { cull_area::install(b, s) }),
    ("phone_exposure", |b, s| unsafe { phone_exposure::install(b, s) }),
    ("async_job_pool", |b, s| unsafe { async_job_pool::install(b, s) }),
    ("ccd_pair_lookup", |b, s| unsafe { ccd_pair_lookup::install(b, s) } == ccd_pair_lookup::Outcome::Placed),
    ("map_types", |b, s| unsafe { map_types::install(b, s) }),
    ("spin_fixes", |b, s| unsafe { spin_fixes::install(b, s) }),
];

fn said(name: &str, placed: Result<bool, place::replace::ReplaceError>) -> bool {
    placed.unwrap_or_else(|error| {
        tracing::error!(%error, name, "title fixes: half placed");
        false
    })
}

/// Places the fixes `leave_out` does not name; the names of those placed and of those not.
///
/// # Safety
/// The retail image of `size` bytes is mapped at `base` for the process's life and no title code runs yet.
unsafe fn place_all(base: usize, size: usize, leave_out: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    FIXES
        .iter()
        .filter(|(name, _)| !leave_out.split(',').any(|out| out.trim() == *name))
        .map(|(name, place)| (*name, place(base, size)))
        .fold((Vec::new(), Vec::new()), |(mut placed, mut not), (name, done)| {
            if done { &mut placed } else { &mut not }.push(name);
            (placed, not)
        })
}

/// Call once the image is mapped, before the title runs.
pub fn install(blake3_hex: &str, base: usize, size: usize) {
    if blake3_hex != RETAIL_BUILD || std::env::var("LARP_TITLE_FIXES").as_deref() == Ok("0") {
        return;
    }
    let leave_out = std::env::var("LARP_TITLE_FIXES_SKIP").unwrap_or_default();
    // SAFETY: the image matches the hash the fixes were read from, and the title has not started.
    let (placed, missing) = unsafe { place_all(base, size, &leave_out) };
    if missing.is_empty() {
        tracing::info!("title fixes: placed {}", placed.join(", "));
    } else {
        tracing::warn!("title fixes: placed {}; not placed {}", placed.join(", "), missing.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over the title's own code, after the fixes that go in before these: every byte these compare is
    /// there and each of them goes in.
    #[test]
    #[ignore = "title: needs LARP_TEST_TITLE, the path of game_scarlett_master.exe"]
    fn every_fix_goes_into_the_retail_image() {
        let mut map = testing::title();
        let size = map.as_mut_slice().unwrap().len();
        let base = map.addr();
        crate::gamefixes::install(RETAIL_BUILD, base);
        // SAFETY: a copy of the retail image nothing runs.
        let (placed, missing) = unsafe { place_all(base, size, "") };
        assert!(missing.is_empty(), "not placed: {missing:?}");
        assert_eq!(placed.len(), FIXES.len());
    }

    #[test]
    fn a_fix_named_is_left_out_and_another_build_gets_none() {
        let map = testing::Mapping::anonymous(0x1000, testing::Access::ReadWrite).unwrap();
        // SAFETY: too small for any fix: each finds its place outside the image.
        let names: Vec<_> = FIXES.iter().map(|f| f.0).filter(|n| *n != "event_pool").collect();
        let (placed, missing) = unsafe { place_all(map.addr(), 0x1000, &names.join(", ")) };
        assert_eq!((placed, missing), (vec![], vec!["event_pool"]));
    }
}
