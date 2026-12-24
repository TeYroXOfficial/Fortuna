//! The reverse out of the truck in chapter 3's "Meet the Heders" (skuza-oss/vodka #2580).
//!
//! The mission reads the scripted pair `INPUT_SCRIPT_LT` / `INPUT_SCRIPT_RT` there, not the
//! vehicle's controls, and the car stays where it is while the left trigger is only held: on any
//! pad and on the keyboard. Players got out by pumping it: full revs, let go until the engine
//! idles, again, about four times. Why a hold is not enough is not known. So a left trigger held
//! alone through that pair for longer than [`UP`] is let go and pressed again in that rhythm.
//! `LARP_ROCK_REVERSE=0` leaves the hold as it is.

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::PadState;
use crate::native_actions::TriggerContext;

/// The trigger is down this long (as the player pressed it, the first time), then up for [`DOWN`].
const UP: Duration = Duration::from_millis(1500);
const DOWN: Duration = Duration::from_millis(1200);

/// Since when the left trigger has been held alone.
#[derive(Default)]
struct Rock {
    since: Option<Instant>,
}

impl Rock {
    fn step(&mut self, mut pad: PadState, scripted: bool, now: Instant) -> PadState {
        if !scripted || pad.left_trigger < 0.9 || pad.right_trigger > 0.1 {
            self.since = None;
            return pad;
        }
        let since = *self.since.get_or_insert(now);
        let at = now.duration_since(since).as_millis() % (UP + DOWN).as_millis();
        if at >= UP.as_millis() {
            pad.left_trigger = 0.0;
        }
        pad
    }
}

/// `pad` as the title gets it.
pub(super) fn apply(pad: PadState) -> PadState {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var("LARP_ROCK_REVERSE").map_or(true, |v| v.trim() != "0"));
    static ROCK: Mutex<Rock> = Mutex::new(Rock { since: None });
    let scripted = *ON && crate::native_actions::trigger_context() == TriggerContext::Digital;
    ROCK.lock().unwrap_or_else(|e| e.into_inner()).step(pad, scripted, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(left: f32, right: f32) -> PadState {
        PadState { left_trigger: left, right_trigger: right, ..PadState::default() }
    }

    #[test]
    fn a_long_scripted_hold_is_pumped_and_a_new_press_starts_over() {
        let (mut rock, t) = (Rock::default(), Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        for (ms, level) in [(0, 1.0), (1499, 1.0), (1500, 0.0), (2699, 0.0), (2700, 1.0), (4199, 1.0), (4200, 0.0)] {
            assert_eq!(rock.step(held(1.0, 0.0), true, at(ms)).left_trigger, level, "{ms} ms");
        }
        assert_eq!(rock.step(held(0.0, 0.0), true, at(4300)).left_trigger, 0.0);
        assert_eq!(rock.step(held(1.0, 0.0), true, at(4400)).left_trigger, 1.0);
        assert_eq!(rock.step(held(1.0, 0.0), true, at(5800)).left_trigger, 1.0);
    }

    #[test]
    fn other_holds_stay_as_they_are() {
        for (pad, scripted) in [(held(1.0, 0.0), false), (held(1.0, 1.0), true), (held(0.5, 0.0), true)] {
            let (mut rock, t) = (Rock::default(), Instant::now());
            for ms in [0, 1600, 2000, 9000] {
                let out = rock.step(pad, scripted, t + Duration::from_millis(ms));
                assert_eq!((out.left_trigger, out.right_trigger), (pad.left_trigger, pad.right_trigger));
            }
        }
    }
}
