//! `LARP_AB=<what>[:<frames>]`: an old and a new way compared within one flight of the benchmark
//! tour. The ways change places every few frames (16 unless said) while a place is measured, so both
//! draw the same scene; two flights differ by several percent for the traffic alone.
//!
//! `overlap`: batches of emulated mesh draws that overlap, against one after another. `wait`: the
//! same, the old way also with a wait before every batch's arguments. `stores`: emulated mesh draws
//! whose pixel program stores in batches, against one by one. `none`: nothing changes, what
//! the comparison finds is its own noise.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Overlap,
    Wait,
    Stores,
}

struct Plan {
    parts: &'static [Part],
    block: usize,
}

/// Frames at the start of a block that still show the way before: the title records ahead.
const LATE: usize = 4;

static OLD: AtomicBool = AtomicBool::new(false);

fn parse(v: &str) -> Option<Plan> {
    let (what, block) = v.split_once(':').unwrap_or((v, "16"));
    let parts: &[Part] = match what {
        "overlap" => &[Part::Overlap],
        "wait" => &[Part::Overlap, Part::Wait],
        "stores" => &[Part::Stores],
        "none" => &[],
        _ => return None,
    };
    let block = block.parse().ok().filter(|n| (2 * LATE..=240).contains(n))?;
    Some(Plan { parts, block })
}

fn plan() -> Option<&'static Plan> {
    static PLAN: OnceLock<Option<Plan>> = OnceLock::new();
    PLAN.get_or_init(|| {
        let v = std::env::var("LARP_AB").ok()?;
        let plan = parse(&v);
        if plan.is_none() {
            tracing::warn!("LARP_AB: not understood, nothing is compared");
        }
        plan
    })
    .as_ref()
}

/// Whether `part` goes the old way now.
pub(crate) fn old(part: Part) -> bool {
    // The hardest case for the tests: another way at every look.
    #[cfg(test)]
    {
        static FLIP: OnceLock<bool> = OnceLock::new();
        static LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if part == Part::Overlap && *FLIP.get_or_init(|| std::env::var_os("LARP_TEST_AB_FLIPS").is_some()) {
            let n = LOOKS.fetch_add(1, Relaxed);
            return n.wrapping_mul(0x9e37_79b9) >> 30 == 0;
        }
    }
    OLD.load(Relaxed) && plan().is_some_and(|p| p.parts.contains(&part))
}

/// Whether block `i` goes the old way: old new new old, then new old old new, so that neither a
/// steady change of the scene nor the order favours one.
fn old_block(i: usize) -> bool {
    matches!(i % 4, 0 | 3) != (i / 4 % 2 == 1)
}

/// `frames` of the place are measured (`None`: no place is).
pub(crate) fn at(frames: Option<usize>) {
    if let Some(p) = plan() {
        OLD.store(frames.is_some_and(|n| old_block(n / p.block)), Relaxed);
    }
}

/// What a place's frames say: how much longer the new way's frame takes in ms, by each group of
/// four blocks.
fn differences(us: &[u32], block: usize) -> (Vec<f64>, f64) {
    let means: Vec<f64> = us
        .chunks_exact(block)
        .map(|b| {
            let mut b = b[LATE..].to_vec();
            b.sort_unstable();
            // Without the longest and the shortest tenth: a hitch says nothing about the way.
            let cut = b.len() / 10;
            let b = &b[cut..b.len() - cut];
            b.iter().map(|&t| f64::from(t)).sum::<f64>() / b.len() as f64 / 1000.0
        })
        .collect();
    let found = means
        .chunks_exact(4)
        .enumerate()
        .map(|(q, m)| (0..4).map(|k| if old_block(q * 4 + k) { -m[k] } else { m[k] }).sum::<f64>() / 2.0)
        .collect();
    (found, means.iter().sum::<f64>() / means.len().max(1) as f64)
}

/// The mean and its standard error.
fn mean(d: &[f64]) -> Option<(f64, f64)> {
    let n = d.len() as f64;
    if d.len() < 3 {
        return None;
    }
    let mean = d.iter().sum::<f64>() / n;
    let var = d.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
    Some((mean, (var / n).sqrt()))
}

/// A place is done: says what its frames show, and all places so far.
pub(crate) fn done(us: &[u32]) {
    static ALL: std::sync::Mutex<Vec<f64>> = std::sync::Mutex::new(Vec::new());
    let Some(p) = plan() else { return };
    let (found, ms) = differences(us, p.block);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.extend(&found);
    let list = found.iter().map(|d| format!("{d:.2}")).collect::<Vec<_>>().join(" ");
    if let (Some((d, e)), Some((da, ea))) = (mean(&found), mean(&all)) {
        tracing::info!(
            "compared {:?}: new - old {d:+.3} ms +- {e:.3} of {ms:.2} ms, {} groups; all places {da:+.3} ms +- {ea:.3}, \
             {} groups; each: {list}",
            p.parts, found.len(), all.len(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read() {
        assert_eq!(parse("overlap").unwrap().block, 16);
        assert_eq!(parse("wait:32").unwrap().parts, [Part::Overlap, Part::Wait]);
        assert!(parse("none").unwrap().parts.is_empty());
        assert!(parse("").is_none() && parse("overlap:1").is_none() && parse("overlap:x").is_none());
    }

    /// Frames of 30 ms, the new way 0.4 ms quicker but seen `LATE` frames late, on a scene that gets
    /// 6 ms heavier meanwhile, with hitches: the difference is found, and none where there is none.
    #[test]
    fn a_small_difference_is_found_under_a_drift() {
        for gain in [0.0, 0.4] {
            let us: Vec<u32> = (0..768usize)
                .map(|i| {
                    let way = i.saturating_sub(LATE) / 16;
                    let noise = (i * 7919 % 101) as f64 / 100.0 - 0.5;
                    let ms = 30.0 + 6.0 * i as f64 / 768.0 + noise + if i % 97 == 5 { 25.0 } else { 0.0 };
                    ((ms - if old_block(way) { 0.0 } else { gain }) * 1000.0) as u32
                })
                .collect();
            let (found, _) = differences(&us, 16);
            let (d, e) = mean(&found).unwrap();
            assert_eq!(found.len(), 12);
            assert!((d + gain).abs() < 0.12 && e < 0.08, "{gain}: {d} +- {e}");
        }
    }

    #[test]
    fn each_way_gets_half_the_blocks() {
        for q in 0..4 {
            assert_eq!((0..4).filter(|k| old_block(q * 4 + k)).count(), 2);
        }
    }
}
