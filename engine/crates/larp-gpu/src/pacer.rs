//! The layer's own low latency mode, for any card and any frame generator.
//!
//! A frame that is ready before the next stage can take it waits, and its
//! input grows older. This measures the waiting on each frame's way: for the
//! submit thread and the frame clock, and on the card, where it is the least
//! that any submission of the frame waited for the one before it (a frame sent
//! later than that leaves the card idle in its midst). The game ticks then
//! begin that much later, less a margin. It asks nothing of the driver: where
//! [`crate::antilag`] cannot have AMD's Anti-Lag 2, or that stands aside, this
//! takes its place.
//!
//! The ticks keep the pace of the frames and only their phase moves: a wait
//! added to each tick instead would follow its own effect, which is seen some
//! frames later, and cost frames. The phase moves gently: the title's time step
//! is the distance of its ticks, and one that leaps makes all that moves by
//! time (trees in the wind, cloth) leap between evenly shown frames.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a frame should still wait, so that a longer one costs nothing (µs).
const MARGIN_US: f64 = 2_000.0;
/// This part of how far the frames' waiting lies apart is kept too.
const SPREAD: f64 = 0.5;
/// Frames whose waiting is looked at, and those the pace is taken from.
const WINDOW: usize = 16;
const PACE_OF: usize = 9;
/// The part of what is left to move that one tick moves.
const GAIN: f64 = 0.15;
/// The most of a frame one tick comes earlier, after a lost one, and later.
const EARLIER: f64 = 0.15;
const LATER: f64 = 0.02;
/// So many of the frames that waited least are taken for chance.
const CHANCE: usize = 1;
/// The longest wait before a tick (µs), and at most this part of a frame.
const MOST_US: f64 = 40_000.0;
const MOST_OF_A_FRAME: f64 = 0.9;
/// A frame this long is a loading screen or a pause: all begins anew.
const PAUSE_US: u64 = 150_000;
const POSTED: usize = 4;

/// A frame the submit thread has begun.
struct Frame {
    phase: f64,
    /// What it waited for the submit thread and the frame clock; `None`:
    /// not known, the frame is not counted.
    waited: Option<u64>,
    /// The least its submissions so far waited on the card.
    card: Option<u64>,
    /// Its submissions that still wait there.
    open: usize,
}

#[derive(Default)]
struct Pace {
    /// How far the ticks have been moved against the frames' pace (µs).
    phase: f64,
    last_tick: Option<f64>,
    ticking: bool,
    /// The phase of the tick's frame, until the render thread begins it (the
    /// title flips with that thread idle: one at a time).
    built: Option<f64>,
    /// Frames posted and not begun: the phase, and when.
    posted: VecDeque<(f64, u64)>,
    begins: VecDeque<u64>,
    /// Frames begun and not settled, and the number of the first.
    frames: VecDeque<Frame>,
    settled: u64,
    last_sent: u64,
    /// Submissions that wait on the card: for which one, since when, and the
    /// number of their frame.
    sends: VecDeque<(u64, u64, u64)>,
    /// Each frame's waiting, as if its tick had phase 0.
    waits: VecDeque<f64>,
    /// The last tick's distance from the one before (µs), and how much each
    /// differed from the one before it, since the log last asked.
    step: Option<f64>,
    leaps: Vec<f64>,
}

impl Pace {
    /// Where the ticks' distance changed by more than 2 ms, the 95th in a
    /// hundred changes and the greatest (µs).
    fn leaps(&mut self) -> Option<(usize, usize, f64, f64)> {
        let mut leaps = std::mem::take(&mut self.leaps);
        leaps.sort_by(f64::total_cmp);
        let most = *leaps.last()?;
        Some((leaps.iter().filter(|l| **l > 2_000.0).count(), leaps.len(), leaps[leaps.len() * 95 / 100], most))
    }

    /// The frames' pace (µs), once there are enough of them.
    fn frame_us(&self) -> Option<f64> {
        let (first, last) = (self.begins.front()?, self.begins.back()?);
        (self.begins.len() > 4 && last > first).then(|| (last - first) as f64 / (self.begins.len() - 1) as f64)
    }

    /// The title is ready to tick: what it should wait first (µs).
    fn tick(&mut self, now: u64) -> u64 {
        self.ticking = true;
        let now = now as f64;
        let mut at = now;
        if let (Some(frame), Some(last)) = (self.frame_us(), self.last_tick) {
            if self.waits.len() == WINDOW {
                let mut waits: Vec<f64> = self.waits.iter().copied().collect();
                waits.sort_by(f64::total_cmp);
                let least = waits[CHANCE];
                let room = least - self.phase - MARGIN_US - SPREAD * (waits[WINDOW * 3 / 4] - least);
                let target = last + frame + (GAIN * room).clamp(-EARLIER * frame, LATER * frame);
                at = target.min(now + MOST_US.min(frame * MOST_OF_A_FRAME)).max(now);
            }
            self.phase += at - last - frame;
            if let Some(before) = self.step.replace(at - last).filter(|_| self.leaps.len() < 4_096) {
                self.leaps.push((at - last - before).abs());
            }
        }
        self.last_tick = Some(at);
        (at - now) as u64
    }

    fn built(&mut self) {
        if std::mem::take(&mut self.ticking) {
            self.built = Some(self.phase);
        }
    }

    fn posted(&mut self, now: u64) {
        let phase = self.built.take().unwrap_or(self.phase);
        self.posted.push_back((phase, now));
        while self.posted.len() > POSTED {
            self.posted.pop_front();
        }
    }

    /// The submit thread begins a frame.
    fn begun(&mut self, now: u64) {
        if self.begins.back().is_some_and(|last| now.saturating_sub(*last) > PAUSE_US) {
            *self = Pace { ticking: self.ticking, last_sent: self.last_sent, ..Pace::default() };
        }
        self.begins.push_back(now);
        if self.begins.len() > PACE_OF {
            self.begins.pop_front();
        }
        let posted = self.posted.pop_front();
        self.frames.push_back(Frame {
            phase: posted.map_or(0.0, |(phase, _)| phase),
            waited: posted.map(|(_, at)| now.saturating_sub(at)),
            card: None,
            open: 0,
        });
        self.settle();
    }

    /// Submission `number` is sent to the card, which has finished `finished`.
    fn sent(&mut self, now: u64, number: u64, finished: u64) {
        if number <= self.last_sent {
            return;
        }
        self.last_sent = number;
        let Some(frame) = self.frames.back_mut() else { return };
        if finished >= number - 1 {
            frame.card = Some(0);
        } else {
            frame.open += 1;
            self.sends.push_back((number - 1, now, self.settled + self.frames.len() as u64 - 1));
        }
    }

    /// The card has finished up to submission `number`.
    fn landed(&mut self, now: u64, number: u64) {
        while let Some(&(_, at, frame)) = self.sends.front().filter(|(awaited, ..)| number >= *awaited) {
            self.sends.pop_front();
            let frame = &mut self.frames[(frame - self.settled) as usize];
            let waited = now.saturating_sub(at);
            frame.card = Some(frame.card.map_or(waited, |least| least.min(waited)));
            frame.open -= 1;
        }
        self.settle();
    }

    /// Frames with a later one begun and nothing of theirs waiting: theirs is known.
    fn settle(&mut self) {
        while self.frames.len() > 1 && self.frames[0].open == 0 {
            self.settled += 1;
            let Some(Frame { phase, waited: Some(waited), card, .. }) = self.frames.pop_front() else { continue };
            self.waits.push_back((waited + card.unwrap_or(0)) as f64 + phase);
            if self.waits.len() > WINDOW {
                self.waits.pop_front();
            }
        }
    }
}

static PACE: Mutex<Option<Pace>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);
/// The submission the first of those on the card waits for: others cost one load.
static AWAITED: AtomicU64 = AtomicU64::new(u64::MAX);

fn pace(with: impl FnOnce(&mut Pace)) {
    if ON.load(Relaxed) {
        let mut held = PACE.lock().unwrap_or_else(|e| e.into_inner());
        let pace = held.get_or_insert_default();
        with(pace);
        AWAITED.store(pace.sends.front().map_or(u64::MAX, |s| s.0), Relaxed);
    }
}

pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

/// Switches it; what was measured before is forgotten.
pub(crate) fn set(on: bool) {
    if ON.swap(on, Relaxed) != on {
        *PACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        AWAITED.store(u64::MAX, Relaxed);
        tracing::info!(on, "Anti-Lag: the layer's own pacing switched");
    }
}

/// Before a game tick: the wait, in µs.
pub(crate) fn wait_for_tick() -> u64 {
    let mut us = 0;
    pace(|p| us = p.tick(crate::latency::now()));
    if us == 0 {
        return 0;
    }
    let _zone = larp_tracy::zone!("Anti-Lag: the layer's wait before the game tick");
    let (blocked, _) = crate::frame::wait_until(Instant::now() + Duration::from_micros(us), Instant::now, std::thread::sleep);
    blocked.as_micros() as u64
}

/// How evenly the ticks have come since this was last asked, for the log.
pub(crate) fn evenness() -> Option<String> {
    let mut seen = None;
    pace(|p| seen = p.leaps());
    let (many, of, p95, most) = seen?;
    Some(format!("; the ticks' distance changed by {:.1} ms (95%), {:.1} at most, over 2 ms {many} times of {of}", p95 / 1e3, most / 1e3))
}

pub(crate) fn frame_built() {
    pace(|p| p.built());
}

/// With a `token` it is an old frame shown again.
pub(crate) fn frame_posted(token: u64) {
    if token == 0 {
        pace(|p| p.posted(crate::latency::now()));
    }
}

pub(crate) fn submit_begin() {
    pace(|p| p.begun(crate::latency::now()));
}

/// Something of the last submission started is sent to the card.
pub(crate) fn sent() {
    pace(|p| {
        let (started, finished) = crate::host::submissions();
        p.sent(crate::latency::now(), started, finished);
    });
}

/// The card has finished up to submission `number`.
pub(crate) fn landed(number: u64) {
    if number >= AWAITED.load(Relaxed) {
        pace(|p| p.landed(crate::latency::now(), number));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's threads and the card, one frame after another (µs): the
    /// mean frame time, the mean age of the input when the card is done and
    /// the 95th in a hundred changes of the ticks' distance. Two frames of 45
    /// take `spike` longer to render.
    /// What the title could not know yet at a tick is told after it.
    fn run(on: bool, [update, render, submit, card, clock]: [u64; 5], jitter: u64, spike: u64) -> (f64, f64, f64) {
        const FRAMES: usize = 3_000;
        const PARTS: u64 = 4;
        let mut p = Pace::default();
        // Per frame: flipped (the render thread begins), rendered, begun,
        // finished, presented.
        let mut f = vec![[1_000u64; 5]; 2];
        let mut done = vec![1_000u64; 2 * PARTS as usize + 1];
        let mut events: Vec<(u64, u8, u64)> = Vec::new();
        let mut seed = 7u64;
        let (mut ages, mut first) = (0.0, 0);
        let (mut last_tick, mut step, mut leaps) = (0.0, 0.0, Vec::new());
        for n in 2..FRAMES {
            let mut vary = |us: u64| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                us + if jitter == 0 { 0 } else { (seed >> 33) % jitter }
            };
            let ready = f[n - 1][0];
            events.sort();
            let later = events.split_off(events.partition_point(|e| e.0 <= ready));
            for (at, what, number) in std::mem::replace(&mut events, later) {
                match what {
                    0 => p.landed(at, number),
                    1 => p.posted(at),
                    2 => p.begun(at),
                    _ => p.sent(at, number, if done[number as usize - 1] <= at { number - 1 } else { 0 }),
                }
            }
            let wait = p.tick(ready);
            let tick = ready + if on { wait } else { 0 };
            // The title flips once the last frame is rendered, and the one
            // before that presented.
            let built = (tick + vary(update)).max(f[n - 1][1]).max(f[n - 2][4]);
            let rendered = built + vary(render) + if n % 45 < 2 { spike } else { 0 };
            let free = built.max(f[n - 1][4]);
            let begun = if clock == 0 { free } else { free.max((f[n - 1][2] / clock + 1) * clock) };
            let last = rendered.max(begun + vary(submit));
            let (card, mut sent) = (vary(card), begun);
            for part in 1..=PARTS {
                sent = begun + (last - begun) * part / PARTS;
                let number = done.len() as u64;
                done.push(sent.max(done[number as usize - 1]) + card / PARTS);
                events.extend([(sent, 3, number), (done[number as usize], 0, number)]);
            }
            let presented = sent.max(f[n - 1][3]);
            let finished = *done.last().unwrap();
            f.push([built, rendered, begun, finished, presented]);
            // (The flip ends the tick, before the next.)
            p.built();
            events.extend([(built, 1, 0), (begun, 2, 0)]);
            if n == FRAMES / 2 {
                first = finished;
            }
            if n > FRAMES / 2 {
                ages += (finished - tick) as f64;
                leaps.push((tick as f64 - last_tick - step).abs());
            }
            (step, last_tick) = (tick as f64 - last_tick, tick as f64);
        }
        let frames = (FRAMES / 2 - 1) as f64;
        leaps.sort_by(f64::total_cmp);
        ((f[FRAMES - 1][3] - first) as f64 / frames, ages / frames, leaps[leaps.len() * 95 / 100])
    }

    #[test]
    fn the_input_is_younger_and_no_frame_is_lost() {
        for (what, times, jitter, gain) in [
            ("the card is the limit", [5_000, 6_000, 2_000, 20_000, 0], 0, 0.75),
            ("the card, uneven", [5_000, 6_000, 2_000, 20_000, 0], 1_500, 0.75),
            ("the card, very uneven", [5_000, 6_000, 2_000, 20_000, 0], 4_000, 0.85),
            ("the frame clock is the limit", [4_000, 5_000, 1_000, 6_000, 16_667], 0, 0.5),
            ("the render thread is the limit", [4_000, 14_000, 1_000, 6_000, 0], 0, 1.01),
            ("the title's tick is the limit", [16_000, 6_000, 1_000, 6_000, 0], 3_000, 1.01),
        ] {
            let (off, on) = (run(false, times, jitter, 0), run(true, times, jitter, 0));
            println!("{what}: frame {:.0} -> {:.0} us, age {:.0} -> {:.0} us", off.0, on.0, off.1, on.1);
            assert!(on.0 < off.0 * 1.01, "{what}: frame {} -> {} us", off.0, on.0);
            assert!(on.1 < off.1 * gain, "{what}: age {} -> {} us", off.1, on.1);
        }
    }

    /// What moves by the title's time step moves evenly: with a longer frame
    /// about once a second too.
    #[test]
    fn the_ticks_distance_does_not_leap() {
        let card = [5_000, 6_000, 2_000, 20_000, 0];
        for (jitter, spike, most) in [(0, 0, 300.0), (1_500, 0, 400.0), (4_000, 0, 700.0), (1_500, 8_000, 400.0), (1_500, 16_000, 600.0)] {
            let (off, on) = (run(false, card, jitter, spike), run(true, card, jitter, spike));
            println!("jitter {jitter}, spike {spike}: frame {:.0} -> {:.0} us, age {:.0} -> {:.0}, leaps {:.0} -> {:.0}", off.0, on.0, off.1, on.1, off.2, on.2);
            assert!(on.2 < most, "jitter {jitter}, spike {spike}: leaps of {} us", on.2);
            assert!(on.0 < off.0 * 1.01 && on.1 < off.1 * 0.85);
        }
    }

    #[test]
    fn a_pause_begins_anew_and_the_wait_is_bounded() {
        let mut p = Pace::default();
        for n in 1..40u64 {
            p.posted(n * 20_000 - 15_000);
            p.begun(n * 20_000);
            assert!(p.tick(n * 20_000) <= 18_000);
        }
        assert!(p.tick(800_000) > 0);
        p.begun(780_000 + PAUSE_US + 1);
        assert!(p.waits.is_empty() && p.frame_us().is_none());
        assert_eq!(p.tick(1_000_000), 0);
    }
}
