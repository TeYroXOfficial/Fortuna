//! What was played since the last save is not lost: the title is asked for an
//! autosave when it has made none for a while, and once more before it ends.
//!
//! The title saves by itself about once a minute, but not always: a run of the
//! 20th of December ended 13 minutes after its last save, and what was bought
//! in between, a haircut for one, was gone at the next start. A console keeps
//! a closed title suspended; here closing it ends it.
//!
//! The title is asked by the function its scripts ask with (`autosave.rs` of
//! the program), on its own thread; whether it saves stays its decision. It is
//! asked only once a story save was read or made, so never at a title screen.
//! `LARP_KEEP_PROGRESS=0`: nothing is asked for, as before.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// So long without a save the title is asked for one, and again after `AGAIN_MS`.
const QUIET_MS: i64 = 180_000;
const AGAIN_MS: i64 = 60_000;
/// Before the end: so long for the title to take the request, and to write the save.
const TAKE: Duration = Duration::from_millis(2_000);
const WRITE: Duration = Duration::from_millis(5_000);

const NONE: u8 = 0;
const WANTED: u8 = 1;
const TAKEN: u8 = 2;
const REFUSED: u8 = 3;

/// What the title does now, as the program sees it.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub mission: bool,
    pub loading: bool,
    /// Nothing bars a save and the lock its handler takes is free.
    pub ready: bool,
}

struct Progress {
    /// When a story save was last read or made (ms; 0: none yet).
    kept: AtomicI64,
    made: AtomicU64,
    asked: AtomicI64,
    closing: AtomicU8,
}

impl Progress {
    const fn new() -> Self {
        Progress { kept: AtomicI64::new(0), made: AtomicU64::new(0), asked: AtomicI64::new(0), closing: AtomicU8::new(NONE) }
    }

    fn read(&self, now: i64) {
        self.kept.store(now, SeqCst);
    }

    fn made(&self, now: i64) {
        self.kept.store(now, SeqCst);
        self.made.fetch_add(1, SeqCst);
    }

    fn wants(&self, now: i64, title: Now) -> bool {
        let kept = self.kept.load(SeqCst);
        let closing = self.closing.load(SeqCst) == WANTED;
        if kept == 0 || title.mission || title.loading {
            if closing {
                self.closing.store(REFUSED, SeqCst);
            }
            return false;
        }
        title.ready
            && now - self.asked.load(SeqCst) >= if closing { 100 } else { AGAIN_MS }
            && (closing || now - kept >= QUIET_MS)
    }

    /// The title was asked and `took` it or not.
    fn asked(&self, now: i64, took: bool) {
        self.asked.store(now, SeqCst);
        if took {
            let _ = self.closing.compare_exchange(WANTED, TAKEN, SeqCst, SeqCst);
        }
    }

    /// Whether a save was made within the time there is.
    fn before_end(&self, take: Duration, write: Duration) -> bool {
        let before = self.made.load(SeqCst);
        self.closing.store(WANTED, SeqCst);
        let start = Instant::now();
        loop {
            // The closing request's own save comes after it was taken.
            match self.closing.load(SeqCst) {
                REFUSED => return false,
                TAKEN if self.made.load(SeqCst) != before => return true,
                TAKEN if start.elapsed() < take + write => {}
                WANTED if start.elapsed() < take => {}
                _ => return false,
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

static PROGRESS: Progress = Progress::new();
static CAN_ASK: AtomicBool = AtomicBool::new(false);

fn now() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64 + 1
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_KEEP_PROGRESS").is_none_or(|v| v != "0") && !crate::benchfly::tour::on())
}

/// The program can ask the title for a save (its build is a known one).
pub fn can_ask() {
    CAN_ASK.store(true, SeqCst);
}

/// Once a frame on the title's thread: whether to ask it for a save now. If
/// so [`asked`] is told whether the title took it.
pub fn wants(title: Now) -> bool {
    on() && PROGRESS.wants(now(), title)
}

pub fn asked(took: bool) {
    PROGRESS.asked(now(), took);
    tracing::info!(took, "game save: the title was asked for an autosave, so that nothing played is lost");
}

pub(super) fn story_read(slot: &str) {
    tracing::info!(slot, "game save: the title reads a story save");
    PROGRESS.read(now());
}

pub(super) fn story_made(slot: &str, version: u64) {
    tracing::info!(slot, version, "game save: a story save is written");
    PROGRESS.made(now());
}

/// The title is about to end by the player's wish: asks for a save and waits
/// for it, some seconds at most. Not on the title's threads.
pub(crate) fn before_end() {
    if !on() || !CAN_ASK.load(SeqCst) || PROGRESS.kept.load(SeqCst) == 0 {
        return;
    }
    let start = Instant::now();
    let saved = PROGRESS.before_end(TAKE, WRITE);
    tracing::info!(saved, ms = start.elapsed().as_millis() as u64, "game save: one before the end");
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: Now = Now { mission: false, loading: false, ready: true };

    #[test]
    fn a_long_time_without_a_save_asks_for_one() {
        let p = Progress::new();
        // At the title screen, before any story save: never.
        assert!(!p.wants(10 * QUIET_MS, FREE));
        p.read(1);
        assert!(!p.wants(QUIET_MS, FREE));
        assert!(p.wants(QUIET_MS + 1, FREE));
        for title in [Now { mission: true, ..FREE }, Now { loading: true, ..FREE }, Now { ready: false, ..FREE }] {
            assert!(!p.wants(QUIET_MS + 1, title), "{title:?}");
        }
        p.asked(QUIET_MS + 1, true);
        assert!(!p.wants(QUIET_MS + AGAIN_MS, FREE));
        assert!(p.wants(QUIET_MS + AGAIN_MS + 1, FREE), "taken but never made: again");
        // The title saves by itself: not asked.
        p.made(QUIET_MS + AGAIN_MS + 1);
        assert!(!p.wants(2 * QUIET_MS + AGAIN_MS, FREE));
    }

    #[test]
    fn the_end_waits_for_the_save_and_not_for_ever() {
        let (take, write) = (Duration::from_millis(300), Duration::from_millis(300));
        let end = |title: Now, saves: bool| {
            let p = Progress::new();
            p.read(1);
            std::thread::scope(|s| {
                let ending = s.spawn(|| {
                    let start = Instant::now();
                    (p.before_end(take, write), start.elapsed())
                });
                // The title's frames.
                while !ending.is_finished() {
                    if p.wants(200, title) {
                        p.asked(200, true);
                        std::thread::sleep(Duration::from_millis(50));
                        if saves {
                            p.made(3);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                ending.join().unwrap()
            })
        };
        assert!(end(FREE, true).0);
        let (saved, took) = end(FREE, false);
        assert!(!saved && took >= take + write);
        let (saved, took) = end(Now { ready: false, ..FREE }, true);
        assert!(!saved && took >= take && took < take + write);
        // In a mission the title does not save: no wait.
        let (saved, took) = end(Now { mission: true, ..FREE }, true);
        assert!(!saved && took < take);
    }
}
