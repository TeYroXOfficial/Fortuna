//! The benchmark a player starts (`LARP_TOUR=full|quick`): a short flight
//! through each of [`PLACES`], light and heavy ones, with the figures of each.
//!
//! At each place: the clock set and frozen, the player put at the start and
//! held there [`HOLD`] s while the place loads, then flown along it in
//! [`FLIGHT`] s with the frame times taken. `LARP_TOUR_DIR` gets `result.json`,
//! whole after every place. The title reads and writes copies of the saves
//! ([`saves`]), so the program ends itself at the end: played on, it would
//! lose what the player does.
//!
//! The roads through downtown, the golf island, the beach, the hotels, the
//! roadworks and the country are PengVIn's (`config/routes/streets.txt`,
//! GPL-3.0-or-later), thinned out; Key Lento and Grassrivers were placed by
//! Vilocity's list of places (GPL-3.0-or-later).

use super::*;

struct Spot {
    id: &'static str,
    /// The clock's hour and minute.
    at: (i32, i32),
    /// Metres above the road.
    up: f32,
    quick: bool,
    road: &'static [[f32; 3]],
}

const HOLD: f32 = 12.0;
const FLIGHT: f64 = 20.0;
/// Seconds for each light of `LARP_LIGHT_PICTURES`.
const LIGHT_EACH: f32 = 7.0;

const DOWNTOWN: &[[f32; 3]] = &[
    [-778.9, -192.2, 2.0], [-690.0, -192.2, 2.4], [-683.3, -190.9, 2.4], [-679.0, -187.6, 2.4], [-669.2, -176.5, 2.4],
    [-666.0, -170.0, 2.3], [-665.3, -87.2, 1.9], [-663.0, -80.7, 1.9], [-653.7, -70.5, 1.9],
];

/// The launcher names them by their ids (`fortuna`, `src/bench.rs`).
const PLACES: &[Spot] = &[
    Spot { id: "keys", at: (12, 0), up: 18.0, quick: true, road: &[[-3200.0, -6670.0, 4.0], [-2798.0, -6294.0, 5.0], [-2688.0, -6150.0, 5.1]] },
    Spot { id: "swamp", at: (12, 0), up: 10.0, quick: false, road: &[[-4200.0, -3450.0, 3.0], [-4560.0, -3200.0, 3.0]] },
    Spot { id: "country", at: (12, 0), up: 4.0, quick: false, road: &[
        [-295.7, 3453.4, 2.3], [-313.5, 3476.7, 3.0], [-364.4, 3536.0, 3.6], [-429.8, 3620.2, 5.4], [-526.5, 3754.6, 10.1],
        [-664.3, 3951.0, 13.7], [-695.4, 3995.7, 15.7],
    ] },
    Spot { id: "roadworks", at: (12, 0), up: 4.0, quick: false, road: &[
        [-371.8, 5766.6, 21.4], [-360.2, 5752.8, 21.3], [-355.7, 5745.2, 21.3], [-305.6, 5628.2, 20.8], [-271.3, 5489.7, 19.1],
    ] },
    Spot { id: "golf", at: (12, 0), up: 5.0, quick: false, road: &[
        [819.2, 2411.2, 3.3], [825.1, 2398.2, 3.1], [822.3, 2386.2, 3.1], [812.1, 2373.0, 3.5], [791.7, 2357.2, 4.5],
        [779.0, 2343.9, 5.6], [767.6, 2322.3, 6.2], [759.7, 2291.8, 5.0], [760.0, 2264.4, 3.1], [752.4, 2248.7, 2.5], [724.3, 2240.7, 2.6],
    ] },
    Spot { id: "beach", at: (12, 0), up: 4.0, quick: true, road: &[[2192.0, 1697.7, 2.6], [2207.4, 1567.0, 2.6], [2210.5, 1399.6, 2.6]] },
    Spot { id: "hotels", at: (19, 30), up: 5.0, quick: false, road: &[
        [1861.3, 1575.2, 4.5], [1860.2, 1564.7, 4.6], [1873.0, 1549.3, 4.5], [1880.0, 1545.6, 4.5], [1984.9, 1543.6, 3.2],
        [1995.3, 1537.8, 3.2], [2010.2, 1512.9, 3.2], [2011.5, 1493.2, 3.1],
    ] },
    Spot { id: "avenue", at: (12, 0), up: 6.0, quick: false, road: &[[-690.2, 170.8, 3.7], [-709.2, 514.6, 4.1]] },
    Spot { id: "downtown", at: (12, 0), up: 6.0, quick: true, road: DOWNTOWN },
    Spot { id: "night", at: (23, 0), up: 6.0, quick: true, road: DOWNTOWN },
];

/// `LARP_TOUR`: the places to visit. Read once.
fn wanted() -> Option<&'static [&'static Spot]> {
    static WANTED: OnceLock<Option<Vec<&'static Spot>>> = OnceLock::new();
    WANTED
        .get_or_init(|| match var("LARP_TOUR")?.as_str() {
            "full" => Some(PLACES.iter().collect()),
            "quick" => Some(PLACES.iter().filter(|p| p.quick).collect()),
            _ => None,
        })
        .as_deref()
}

pub(crate) fn on() -> bool {
    wanted().is_some()
}

/// The folder the title keeps its saves in: during a tour a fresh copy of
/// `own`, made once, so that nothing the tour does reaches the player's.
pub(super) fn saves(own: PathBuf) -> PathBuf {
    static COPY: OnceLock<PathBuf> = OnceLock::new();
    if !on() {
        return own;
    }
    COPY.get_or_init(|| {
        let copy = own.with_file_name("saves-benchmark");
        // (Without one the title starts a new game, which the tour gives up on.)
        let made = match std::fs::remove_dir_all(&copy) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => copy_tree(&own, &copy),
        };
        match made {
            Ok(()) => tracing::info!("benchmark tour: the title uses a copy of the saves"),
            Err(e) => tracing::warn!(category = %e.kind(), "benchmark tour: the saves are not copied"),
        }
        copy
    })
    .clone()
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let there = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &there)?;
        } else {
            std::fs::copy(e.path(), there)?;
        }
    }
    Ok(())
}

/// Where the camera is to look while the player is flown: the way along the
/// road in degrees, as the player's heading; NaN: nowhere.
static FACING: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());
/// How far the camera was off at the last look, heading and pitch in radians.
static OFF: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// For the log of a flight: looks of the title, of them blocked by its look
/// lock (not steered), and steered.
pub(crate) static LOOKS: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
/// The camera looks this much down (radians): ahead over the player's shoulder.
const DOWN: f32 = -0.06;

pub(super) fn face(heading: Option<f32>) {
    FACING.store(heading.unwrap_or(f32::NAN).to_bits(), Ordering::Relaxed);
}

/// What the title's look is to turn the camera by now, heading and pitch in
/// radians (`mouselook`); `None` where the benchmark does not hold it. The
/// camera stays where a warp found it otherwise.
pub(crate) fn steer() -> Option<[f32; 2]> {
    let facing = f32::from_bits(FACING.load(Ordering::Relaxed));
    if facing.is_nan() {
        return None;
    }
    let camera = larp_gpu::dlssfg::current_camera()?;
    // The third row points back.
    let forward = [0, 1, 2].map(|i| -camera.matrix[2][i]);
    let off = off_by(forward, facing.to_radians())?;
    for (a, v) in OFF.iter().zip(off) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
    LOOKS[2].fetch_add(1, Ordering::Relaxed);
    // Some of it a look: the camera read is a frame or two old.
    Some(off.map(|v| (v * 0.2).clamp(-0.2, 0.2)))
}

/// From where `forward` points to `heading` and [`DOWN`], the short way round.
fn off_by(forward: [f32; 3], heading: f32) -> Option<[f32; 2]> {
    use std::f32::consts::{PI, TAU};
    let [x, y, z] = forward;
    let flat = x.hypot(y);
    if !(0.9..1.1).contains(&flat.hypot(z)) {
        return None;
    }
    let turn = (heading - (-x).atan2(y) + PI).rem_euclid(TAU) - PI;
    Some([turn, DOWN - z.atan2(flat)])
}

fn off_words() -> String {
    let [h, p] = OFF.each_ref().map(|a| f32::from_bits(a.load(Ordering::Relaxed)).to_degrees());
    format!("the camera is {h:.1} degrees off the way ahead and {p:.1} off level")
}

/// What a place ran at.
#[derive(Debug, Default, PartialEq)]
struct Figures {
    frames: usize,
    fps: f64,
    /// The mean of the slowest hundredth of the frames, as a rate.
    low: f64,
    longest_ms: f64,
    /// Frames of each whole second.
    seconds: Vec<u32>,
}

fn figures(us: &[u32]) -> Option<Figures> {
    let total: u64 = us.iter().map(|&t| u64::from(t)).sum();
    if us.len() < 20 || total == 0 {
        return None;
    }
    let mut slow = us.to_vec();
    slow.sort_unstable_by(|a, b| b.cmp(a));
    let tail = &slow[..us.len().div_ceil(100)];
    let (mut seconds, mut at) = (Vec::new(), 0u64);
    for &t in us {
        at += u64::from(t);
        let s = (at / 1_000_000) as usize;
        if seconds.len() <= s {
            seconds.resize(s + 1, 0);
        }
        seconds[s] += 1;
    }
    seconds.pop(); // not a whole one
    Some(Figures {
        frames: us.len(),
        fps: us.len() as f64 * 1e6 / total as f64,
        low: tail.len() as f64 * 1e6 / tail.iter().map(|&t| f64::from(t)).sum::<f64>(),
        longest_ms: f64::from(slow[0]) / 1000.0,
        seconds,
    })
}

/// One place's line of `result.json`.
fn line(spot: &Spot, taken: &larp_gpu::Taken, broken: Option<&str>) -> String {
    let (h, m) = spot.at;
    let head = format!("{{\"id\":\"{}\",\"clock\":\"{h:02}:{m:02}\"", spot.id);
    let Some(f) = figures(&taken.frames_us).filter(|_| broken.is_none()) else {
        return format!("{head},\"ok\":false}}");
    };
    let secs = taken.frames_us.iter().map(|&t| f64::from(t)).sum::<f64>() / 1e6;
    let shown = (f.frames as u64 + taken.generated) as f64 / secs;
    let list = f.seconds.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    format!(
        "{head},\"ok\":true,\"frames\":{},\"fps\":{:.1},\"low\":{:.1},\"longest_ms\":{:.1},\"shown\":{shown:.1},\"busy\":{:.0},\"vram_mb\":{},\"seconds\":[{list}]}}",
        f.frames,
        f.fps,
        f.low,
        f.longest_ms,
        taken.busy,
        taken.card_bytes >> 20,
    )
}

/// `state`: `loading`, `running`, `done` or `stopped`.
fn report(dir: &Path, state: &str, why: &str, of: usize, lines: &[String]) {
    let size = |s: Option<[u32; 2]>| s.map_or_else(String::new, |[w, h]| format!("{w}x{h}"));
    let [render, output] = larp_gpu::picture_sizes().map(size);
    let why: String = why.chars().filter(|c| !c.is_control()).map(|c| match c { '"' | '\\' => '\'', c => c }).collect();
    write_text(
        dir,
        "result.json",
        &format!(
            "{{\"state\":\"{state}\",\"why\":\"{why}\",\"of\":{of},\"render\":\"{render}\",\"output\":\"{output}\",\"places\":[\n{}\n]}}\n",
            lines.join(",\n")
        ),
    );
}

/// The whole tour, then the end of the program.
pub(super) fn run(plan: &Plan) {
    let places = wanted().unwrap_or_default();
    let dir = var("LARP_TOUR_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("benchmark"));
    let _ = std::fs::create_dir_all(&dir);
    let log = TpLog { dir: Some(dir.clone()) };
    let mut lines = Vec::new();
    report(&dir, "loading", "", places.len(), &lines);
    let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| visit(plan, places, &dir, &log, &mut lines)))
        .unwrap_or_else(|_| Err("the driver panicked (ours)".into()));
    let (state, why) = match &end {
        Ok(()) => ("done", ""),
        Err(why) => ("stopped", why.as_str()),
    };
    log.say(&format!("tour {state}: {why}"));
    report(&dir, state, why, places.len(), &lines);
    // Lets the log out.
    sleep(Duration::from_secs(1));
    // SAFETY: ends this process; its saves were copies.
    unsafe {
        windows_sys::Win32::System::Threading::TerminateProcess(GetCurrentProcess(), 0);
    }
}

fn visit(plan: &Plan, places: &[&Spot], dir: &Path, log: &TpLog, lines: &mut Vec<String>) -> Result<(), String> {
    wait_world(plan, log)?;
    sleep(Duration::from_secs(8));
    titlecalls::ready().map_err(|why| format!("frame boundary not installed ({why})"))?;
    press(Key::W, Duration::from_secs(2));
    sleep(Duration::from_secs(4));
    look()
        .and_then(|l| l.checked().map(|_| ()))
        .map_err(|why| format!("player structure not plausible: {why}"))?;
    let folder = var("LARP_CAPTURE").map(PathBuf::from);
    for spot in places {
        report(dir, "running", "", places.len(), lines);
        let end = fly(spot, log, folder.as_deref());
        log.say(&format!("{}: at the end {}", spot.id, off_words()));
        face(None);
        let taken = larp_gpu::take_frames(false);
        if let Err(why) = &end {
            log.say(&format!("{}: {why}", spot.id));
        }
        let l = line(spot, &taken, end.err().as_deref());
        log.say(&l);
        lines.push(l);
    }
    if lines.iter().all(|l| l.contains("\"ok\":false")) {
        return Err("no place was flown through".into());
    }
    Ok(())
}

fn fly(spot: &Spot, log: &TpLog, pictures_to: Option<&Path>) -> Result<(), String> {
    let route = Route::new(spot.road, false).ok_or("the road has no length")?;
    let (start, heading) = route.at(0.0);
    if let Err(line) = clock(spot.at.0, spot.at.1) {
        log.say(&format!("clock -> {line}"));
    }
    let start = [start[0], start[1], start[2] + WARP_UP];
    // Somewhere near is near enough: the flight puts the player on the road.
    if let Err(line) = warp(start, heading) {
        log.say(&format!("{}: warp -> {line}", spot.id));
    }
    // `LARP_LIGHT_PICTURES=1`: before the flight a picture with each of the lights a card without
    // rays can have (`larp_gpu::LIGHTS`), all of the same view.
    let lights: &[&str] = if pictures_to.is_some() && super::var("LARP_LIGHT_PICTURES").is_some_and(|v| v == "1") {
        &larp_gpu::LIGHTS
    } else {
        &[]
    };
    let hold = HOLD + LIGHT_EACH * lights.len() as f32;
    let flight = FlyPlan {
        speed: (route.length / FLIGHT) as f32,
        step: None,
        up: spot.up,
        laps: 1,
        guard: true,
        hold,
        take: true,
    };
    let (shared, reporter) = fly_start(&route, flight, start, None, None)?;
    let began = Instant::now();
    let (mut tap, mut pictured) = (0u32, pictures_to.is_none());
    let (mut light, mut lit) = (usize::MAX, false);
    let mut said = 0u64;
    for l in &LOOKS {
        l.store(0, Ordering::Relaxed);
    }
    while shared.state.load(Ordering::Acquire) == FLY_RUNNING {
        sleep(Duration::from_millis(100));
        // Where the camera looked, each second: a look it lost shows here.
        if began.elapsed().as_secs() > said {
            said = began.elapsed().as_secs();
            let [looks, blocked, steered] = LOOKS.each_ref().map(|l| l.swap(0, Ordering::Relaxed));
            log.say(&format!("{}: {said} s, looks {looks}, blocked {blocked}, steered {steered}; {}", spot.id, off_words()));
        }
        if began.elapsed() > Duration::from_secs_f64(5.0 * f64::from(tap + 1)) {
            press(if tap % 2 == 0 { Key::W } else { Key::S }, Duration::from_millis(120));
            tap += 1;
        }
        // Each light has its time to settle; its picture is asked for near the end of it.
        let into = began.elapsed().as_secs_f32() - HOLD;
        if into >= 0.0 {
            let n = (into / LIGHT_EACH) as usize;
            if n != light && n <= lights.len() {
                light = n;
                larp_gpu::try_light(lights.get(n).copied().unwrap_or(""));
                lit = false;
            }
            if let (Some(name), Some(f), false) = (lights.get(light), pictures_to, lit)
                && into - n as f32 * LIGHT_EACH > LIGHT_EACH - 2.5
            {
                lit = true;
                let _ = std::fs::write(f.join("now"), b"");
                log.say(&format!("{}: picture with the light {name}", spot.id));
            }
        }
        if !pictured && began.elapsed() > Duration::from_secs_f32(HOLD - 4.0) {
            pictured = true;
            if let Some(f) = pictures_to {
                let _ = std::fs::write(f.join("now"), b"");
                log.say(&format!("{}: picture asked for; {}", spot.id, off_words()));
            }
        }
        if began.elapsed() > Duration::from_secs_f64(f64::from(hold) + FLIGHT * 3.0) {
            fly_stop(&shared);
        }
    }
    larp_gpu::try_light("");
    let _ = reporter.join();
    if shared.state.load(Ordering::Acquire) == FLY_FINISHED {
        Ok(())
    } else {
        Err(shared.report(None).lines().last().unwrap_or("the flight failed").to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_is_a_road_of_a_sane_length() {
        for p in PLACES {
            let r = Route::new(p.road, false).unwrap();
            assert!((150.0..900.0).contains(&r.length), "{} {}", p.id, r.length);
            assert!(p.road.iter().all(|v| in_world(*v) && pack(*v).is_some()), "{}", p.id);
        }
        assert_eq!(PLACES.iter().filter(|p| p.quick).count(), 4);
    }

    #[test]
    fn the_camera_turns_to_the_way_ahead_the_short_way() {
        let of = |heading: f32, pitch: f32| [-heading.sin() * pitch.cos(), heading.cos() * pitch.cos(), pitch.sin()];
        let close = |a: [f32; 2], b: [f32; 2]| assert!((a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3, "{a:?} {b:?}");
        close(off_by(of(0.5, DOWN), 0.5).unwrap(), [0.0, 0.0]);
        // Straight into the player's face from above, as after a warp.
        close(off_by(of(0.0, -1.2), 3.0).unwrap(), [3.0, 1.2 + DOWN]);
        close(off_by(of(3.0, 0.0), -3.0).unwrap(), [std::f32::consts::TAU - 6.0, DOWN]);
        assert_eq!(off_by([0.0; 3], 1.0), None);
        // It gets there and stays, though it sees itself two looks late.
        let mut at = vec![[0.0f32, -1.2]; 3];
        for _ in 0..200 {
            let seen = at[at.len() - 3];
            let d = off_by(of(seen[0], seen[1]), 3.0).unwrap().map(|v| (v * 0.2).clamp(-0.2, 0.2));
            let last = at[at.len() - 1];
            at.push([last[0] + d[0], last[1] + d[1]]);
        }
        close(at[at.len() - 1], [3.0, DOWN]);
        assert!(at.iter().all(|a| a[0] < 3.3 && a[1] < 0.2), "it swings too far");
    }

    #[test]
    fn the_figures_of_a_flight() {
        // 2 s at 100 fps, one frame of 60 ms.
        let mut us = vec![10_000u32; 194];
        us.push(60_000);
        let f = figures(&us).unwrap();
        assert!((f.fps - 97.5).abs() < 0.01, "{}", f.fps);
        assert!((f.low - 2e6 / 70_000.0).abs() < 0.01, "{}", f.low);
        assert_eq!((f.longest_ms, f.seconds.len()), (60.0, 2));
        assert_eq!(f.seconds[0], 99);
        assert_eq!(figures(&us[..10]), None);
        let l = line(&PLACES[0], &larp_gpu::Taken { frames_us: us, generated: 195, busy: 97.4, card_bytes: 5 << 30 }, None);
        assert!(l.contains("\"shown\":195.0") && l.contains("\"vram_mb\":5120") && l.contains("\"busy\":97"), "{l}");
    }

    #[test]
    fn the_saves_are_copied_with_their_folders() {
        let d = std::env::temp_dir().join(format!("larp-tour-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/u/x")).unwrap();
        std::fs::write(d.join("a/u/x/blob"), b"save").unwrap();
        copy_tree(&d.join("a"), &d.join("b")).unwrap();
        assert_eq!(std::fs::read(d.join("b/u/x/blob")).unwrap(), b"save");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
