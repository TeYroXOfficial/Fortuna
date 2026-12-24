//! An autosave around each mission (`mission_autosave` in the settings, off
//! by default).
//!
//! As a mission begins, the title's last autosave, from before it, is kept in
//! an empty manual slot (`xgamesave::keep_autosave`): the title writes over
//! its one autosave about once a minute and does not save in a mission. After
//! a mission the title is asked for an autosave, by the function its own
//! scripts ask with; when it saves, and whether, stays the title's decision.
//!
//! The places are PengVIn's (GPL-3.0), after the catalogue of VISE (MIT); the
//! copy in a manual slot is Vilocity's idea (GPL-3.0).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::time::Instant;

/// `REQUEST_SCRIPT_SAVE`'s handler and its first bytes.
const REQUEST: usize = 0x446_1180;
const ENTRY: [u8; 13] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE];
/// The lock its handler takes, and that lock with nobody in it: never waited for here.
const LOCK_FREE: u64 = 0xFFFF_FFFF_0000_0000;
/// A load is asked for; saving is barred.
const LOADING: usize = 0x9DF_77C0;
const BARRED: usize = 0x78B_27F1;

/// After a mission: so long until the first request, between two, and in all.
const SETTLE_MS: i64 = 5_000;
const AGAIN_MS: i64 = 2_000;
const GIVE_UP_MS: i64 = 90_000;

struct Site {
    base: usize,
    on_mission: usize,
    lock: usize,
}

static SITE: OnceLock<Site> = OnceLock::new();

/// What one look at the title asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Nothing,
    KeepBefore,
    AskAfter,
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    on: bool,
    mission: bool,
    loading: bool,
    ready: bool,
}

/// The mission flag as last seen (2: not yet), and when the mission ended and
/// the next request is due (ms; 0: none).
struct Watch {
    mission: AtomicU8,
    ended: AtomicI64,
    due: AtomicI64,
}

impl Watch {
    const fn new() -> Self {
        Watch { mission: AtomicU8::new(2), ended: AtomicI64::new(0), due: AtomicI64::new(0) }
    }

    /// One thread calls it, the title's.
    fn step(&self, now: i64, seen: Seen) -> Act {
        let before = self.mission.swap(u8::from(seen.mission), Ordering::Relaxed);
        // A load ends a mission too, and what it loads is saved already.
        if !seen.on || seen.loading || seen.mission {
            self.due.store(0, Ordering::Relaxed);
            let begins = seen.on && !seen.loading && before == 0 && seen.mission;
            return if begins { Act::KeepBefore } else { Act::Nothing };
        }
        if before == 1 {
            self.ended.store(now, Ordering::Relaxed);
            self.due.store(now + SETTLE_MS, Ordering::Relaxed);
        }
        let due = self.due.load(Ordering::Relaxed);
        if due == 0 || now < due || !seen.ready {
            return Act::Nothing;
        }
        if now - self.ended.load(Ordering::Relaxed) > GIVE_UP_MS {
            self.due.store(0, Ordering::Relaxed);
            tracing::warn!("autosave: the title took none after the mission");
            return Act::Nothing;
        }
        self.due.store(now + AGAIN_MS, Ordering::Relaxed);
        Act::AskAfter
    }

    fn taken(&self) {
        self.due.store(0, Ordering::Relaxed);
    }
}

static WATCH: Watch = Watch::new();

/// Finds the places, if this is the build they were read in.
///
/// # Safety
/// The image is mapped at `base` and nothing of it runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let Some(g) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.weather).map(|w| w.globals) else {
        return;
    };
    // SAFETY: inside the known image.
    if unsafe { std::slice::from_raw_parts((base + REQUEST) as *const u8, ENTRY.len()) } != ENTRY {
        tracing::warn!("autosave: title+{REQUEST:#x} is not the expected function; none around missions");
        return;
    }
    let _ = SITE.set(Site { base, on_mission: g.on_mission_flag, lock: g.script_mutex });
    larp_hle::settings::mission_autosave_ready();
    larp_hle::modules::xgamesave::progress::can_ask();
}

/// `LARP_AUTOSAVE_TRIAL=1`: a mission is pretended for 20 s of each minute,
/// to try this in the title without playing one.
fn trial() -> bool {
    static TRIAL: OnceLock<bool> = OnceLock::new();
    *TRIAL.get_or_init(|| std::env::var("LARP_AUTOSAVE_TRIAL").is_ok_and(|v| v.trim() == "1"))
}

/// Asks the title for an autosave as its scripts do: whether it takes it.
/// Only on the title's own thread.
fn request(site: &Site) -> bool {
    let mut results = [0u64; 4];
    let mut arguments = [0u64; 4];
    /// What a script's call hands a native.
    #[repr(C)]
    struct Call {
        results: *mut u64,
        arguments: *mut u64,
        count: i32,
        rest: [u32; 13],
    }
    // The handler answers through its second pointer.
    let mut call = Call { results: results.as_mut_ptr(), arguments: arguments.as_mut_ptr(), count: 0, rest: [0; 13] };
    // SAFETY: the handler checked by `install`, on the title's own
    // thread as its scripts call it; it reads the call and answers there.
    unsafe { std::mem::transmute::<usize, extern "system" fn(*mut Call)>(site.base + REQUEST)(&mut call) };
    arguments[0] & 0xFF != 0
}

/// Once a frame, on the title's own thread, before its in-game tick.
pub fn tick() {
    let Some(site) = SITE.get() else { return };
    static START: OnceLock<Instant> = OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_millis() as i64 + 1;
    // SAFETY: the known image's globals, inside it.
    let byte = |at: usize| unsafe { ((site.base + at) as *const u8).read_volatile() };
    let seen = Seen {
        on: larp_hle::settings::mission_autosave() || trial(),
        mission: byte(site.on_mission) != 0 || trial() && now % 60_000 >= 40_000,
        loading: byte(LOADING) != 0,
        // SAFETY: as above; the lock's word is aligned.
        ready: byte(BARRED) == 0
            && unsafe { ((site.base + site.lock) as *const u64).read_volatile() } == LOCK_FREE,
    };
    use larp_hle::modules::xgamesave::progress;
    if progress::wants(progress::Now { mission: seen.mission, loading: seen.loading, ready: seen.ready }) {
        progress::asked(request(site));
        return;
    }
    match WATCH.step(now, seen) {
        Act::Nothing => {}
        Act::KeepBefore => {
            // Files are written: not on the title's thread.
            let kept = std::thread::Builder::new()
                .name("keep autosave".into())
                .spawn(larp_hle::modules::xgamesave::keep_autosave);
            if let Err(e) = kept {
                tracing::warn!(%e, "autosave: the one from before the mission is not kept");
            }
        }
        Act::AskAfter => {
            if request(site) {
                WATCH.taken();
                tracing::info!("autosave: the title was asked for one after the mission");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: Seen = Seen { on: true, mission: false, loading: false, ready: true };
    const BUSY: Seen = Seen { mission: true, ..FREE };

    fn acts(w: &Watch, now: &mut i64, seen: Seen, ms: i64) -> Vec<Act> {
        let end = *now + ms;
        let mut out = Vec::new();
        while *now < end {
            let act = w.step(*now, seen);
            if act != Act::Nothing {
                out.push(act);
            }
            if act == Act::AskAfter {
                w.taken();
            }
            *now += 16;
        }
        out
    }

    #[test]
    fn one_is_kept_as_a_mission_begins_and_one_asked_for_after_it() {
        let (w, mut now) = (Watch::new(), 1);
        assert_eq!(acts(&w, &mut now, FREE, 60_000), []);
        assert_eq!(acts(&w, &mut now, BUSY, 60_000), [Act::KeepBefore]);
        assert_eq!(acts(&w, &mut now, FREE, SETTLE_MS - 100), []);
        assert_eq!(acts(&w, &mut now, FREE, 60_000), [Act::AskAfter]);
    }

    #[test]
    fn a_start_in_a_mission_a_load_or_a_new_attempt_asks_for_nothing() {
        let (w, mut now) = (Watch::new(), 1);
        // The save loaded is in a mission already.
        assert_eq!(acts(&w, &mut now, BUSY, 1_000), []);
        // The mission ends in a load of another save.
        assert_eq!(acts(&w, &mut now, FREE, 1_000), []);
        assert_eq!(acts(&w, &mut now, Seen { loading: true, ..FREE }, 500), []);
        assert_eq!(acts(&w, &mut now, FREE, 60_000), []);
        // A failed mission begins again at once.
        assert_eq!(acts(&w, &mut now, BUSY, 1_000), [Act::KeepBefore]);
        assert_eq!(acts(&w, &mut now, FREE, 1_000), []);
        assert_eq!(acts(&w, &mut now, BUSY, 60_000), [Act::KeepBefore]);
    }

    #[test]
    fn it_waits_for_the_title_gives_up_and_does_nothing_while_off() {
        let (w, mut now) = (Watch::new(), 1);
        acts(&w, &mut now, FREE, 100);
        acts(&w, &mut now, BUSY, 100);
        assert_eq!(acts(&w, &mut now, Seen { ready: false, ..FREE }, 20_000), []);
        assert_eq!(acts(&w, &mut now, FREE, 100), [Act::AskAfter]);
        acts(&w, &mut now, BUSY, 100);
        acts(&w, &mut now, Seen { ready: false, ..FREE }, GIVE_UP_MS + 1_000);
        assert_eq!(acts(&w, &mut now, FREE, 60_000), []);
        let off = |s: Seen| Seen { on: false, ..s };
        assert_eq!(acts(&w, &mut now, off(BUSY), 1_000), []);
        assert_eq!(acts(&w, &mut now, off(FREE), 60_000), []);
    }
}
