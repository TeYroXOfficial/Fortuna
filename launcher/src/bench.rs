//! The benchmark: a start of the game that flies through fixed places by
//! itself (`LARP_TOUR` of the layer), and the list of those made. Each has its
//! folder in `benchmark`: `setup.json` from here, `result.json` from the layer.
use crate::game;
use crate::lang::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The layer's ids, what a place is called and what there is to draw.
const PLACES: [(&str, [&str; 2], [&str; 2]); 10] = [
    ("keys", ["Wyspy Key Lento", "Key Lento islands"], ["morze i mała zabudowa, z wysoka", "sea and low houses, from above"]),
    ("swamp", ["Bagna Grassrivers", "Grassrivers swamp"], ["woda i trawy, z wysoka", "water and reeds, from above"]),
    ("country", ["Droga za miastem", "Country road"], ["szybki przelot między polami i drzewami", "a fast run past fields and trees"]),
    ("roadworks", ["Roboty drogowe na północy", "Roadworks up north"], ["droga na prowincji", "a road far from the city"]),
    ("golf", ["Leaf Links, pole golfowe", "Leaf Links golf course"], ["dużo trawy i palm", "lots of grass and palms"]),
    ("beach", ["Plaża Vice Beach", "Vice Beach"], ["piasek, woda i ludzie", "sand, water and people"]),
    ("hotels", ["Hotele przy plaży", "Beach hotels"], ["wieczór, 19:30", "evening, 19:30"]),
    ("avenue", ["Aleja na północ od centrum", "Avenue north of downtown"], ["gęste miasto, dzień", "dense city, day"]),
    ("downtown", ["Centrum Vice City", "Downtown Vice City"], ["wieżowce i ruch, dzień", "towers and traffic, day"]),
    ("night", ["Centrum nocą", "Downtown at night"], ["ta sama trasa o 23:00, pełno świateł", "the same streets at 23:00, full of lights"]),
];

pub fn place(id: &str) -> (String, &'static str) {
    PLACES.iter().find(|p| p.0 == id).map_or_else(|| (id.to_owned(), ""), |p| (tr(p.1[0], p.1[1]).to_owned(), tr(p.2[0], p.2[1])))
}

/// What a benchmark was started with.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Setup {
    pub at: u64,
    pub full: bool,
    pub version: String,
    pub console: String,
    pub card: String,
    /// In short, and every choice made (`reports::chosen`).
    pub picture: String,
    pub settings: String,
}

#[derive(Clone, Default, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Place {
    pub id: String,
    pub clock: String,
    pub ok: bool,
    pub fps: f32,
    /// The mean of the slowest hundredth of the frames.
    pub low: f32,
    pub longest_ms: f32,
    /// With the generated frames.
    pub shown: f32,
    /// The card's busy share in percent; 0 unknown.
    pub busy: f32,
    pub vram_mb: u64,
    pub seconds: Vec<u32>,
}

#[derive(Clone, Default, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Result_ {
    pub state: String,
    pub why: String,
    pub of: usize,
    pub render: String,
    pub output: String,
    pub places: Vec<Place>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub dir: PathBuf,
    pub setup: Setup,
    pub result: Result_,
}

impl Run {
    pub fn flown(&self) -> impl Iterator<Item = &Place> {
        self.result.places.iter().filter(|p| p.ok)
    }

    /// The rate over all the places, each with the same weight in time.
    pub fn fps(&self) -> Option<f32> {
        let n = self.flown().count();
        (n > 0).then(|| n as f32 / self.flown().map(|p| 1.0 / p.fps.max(0.1)).sum::<f32>())
    }

    pub fn low(&self) -> Option<f32> {
        self.flown().map(|p| p.low).reduce(f32::min)
    }

    pub fn done(&self) -> bool {
        self.result.state == "done"
    }

    /// The same place in another run.
    pub fn at(&self, id: &str) -> Option<&Place> {
        self.flown().find(|p| p.id == id)
    }
}

pub fn home(root: &Path) -> PathBuf {
    root.join("benchmark")
}

fn read<T: for<'a> Deserialize<'a>>(file: PathBuf) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

pub fn result(dir: &Path) -> Result_ {
    read(dir.join("result.json")).unwrap_or_default()
}

/// Those with at least one place flown through, the newest first.
pub fn look(root: &Path) -> Vec<Run> {
    let mut all: Vec<Run> = std::fs::read_dir(home(root)).into_iter().flatten().flatten()
        .filter_map(|e| Some(Run { setup: read(e.path().join("setup.json"))?, result: result(&e.path()), dir: e.path() }))
        .filter(|r| r.flown().next().is_some())
        .collect();
    all.sort_by(|a, b| b.setup.at.cmp(&a.setup.at));
    all
}

/// Makes the folder of a new one.
pub fn begin(root: &Path, setup: &Setup) -> std::io::Result<PathBuf> {
    let dir = home(root).join(game::stamp());
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("setup.json"), serde_json::to_string_pretty(setup).map_err(std::io::Error::other)?)?;
    Ok(dir)
}

/// Where most of the time went, if it can be told: the cap the game holds its
/// frames to, the card, or the processor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Limit {
    Cap,
    Card,
    Processor,
}

pub fn limit(p: &Place, cap: f32) -> Option<Limit> {
    if p.fps >= cap * 0.97 {
        Some(Limit::Cap)
    } else if p.busy <= 0.0 {
        None
    } else if p.busy >= 85.0 {
        Some(Limit::Card)
    } else {
        Some(Limit::Processor)
    }
}

/// `key=value, ..` of two runs: what differs, as (key, then, now).
pub fn changed(then: &str, now: &str) -> Vec<(String, String, String)> {
    let split = |s: &str| -> std::collections::BTreeMap<String, String> { s.split(", ").filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect() };
    let (a, b) = (split(then), split(now));
    let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).filter(|k| *k != "windows_lends_gb").collect();
    let of = |m: &std::collections::BTreeMap<String, String>, k: &str| m.get(k).cloned().unwrap_or_else(|| "default".into());
    keys.into_iter().map(|k| (k.clone(), of(&a, k), of(&b, k))).filter(|(_, a, b)| a != b).collect()
}

/// The table as text, to paste somewhere.
pub fn told(r: &Run) -> String {
    let mut s = format!("Fortuna {}  |  {}  |  {}\n{}\n", r.setup.version, r.setup.card, game::when(r.setup.at), r.setup.picture);
    if !r.result.render.is_empty() {
        s += &format!("{} {} -> {}\n", tr("Obraz", "Picture"), r.result.render, r.result.output);
    }
    s += &format!("\n{:<30} {:>7} {:>7}\n", tr("Miejsce", "Place"), "FPS", "1% low");
    for p in &r.result.places {
        let name = place(&p.id).0;
        s += &if p.ok { format!("{name:<30} {:>7.1} {:>7.1}\n", p.fps, p.low) } else { format!("{name:<30} {:>7}\n", "-") };
    }
    if let (Some(f), Some(l)) = (r.fps(), r.low()) {
        s += &format!("{:<30} {f:>7.1} {l:>7.1}\n", tr("Razem", "Overall"));
    }
    s + &format!("\n{}\n", r.setup.settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(id: &str, fps: f32, low: f32, busy: f32) -> Place {
        Place { id: id.into(), ok: true, fps, low, busy, ..Default::default() }
    }

    #[test]
    fn a_run_is_kept_and_found_again() {
        let root = std::env::temp_dir().join(format!("fortuna-bench-{}", std::process::id()));
        let setup = Setup { at: 1_797_700_000, version: "v1".into(), settings: "upscaler=fsr".into(), ..Default::default() };
        let dir = begin(&root, &setup).unwrap();
        assert!(look(&root).is_empty(), "nothing flown yet");
        // As `line` and `report` of the layer write it.
        std::fs::write(dir.join("result.json"), r#"{"state":"done","why":"","of":2,"render":"1280x800","output":"1920x1200","places":[
{"id":"beach","clock":"12:00","ok":true,"frames":1000,"fps":50.0,"low":31.5,"longest_ms":40.1,"shown":99.8,"busy":97,"vram_mb":9000,"seconds":[50,50]},
{"id":"night","clock":"23:00","ok":false}
]}"#).unwrap();
        let all = look(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].fps(), all[0].low(), all[0].setup == setup, all[0].done()), (Some(50.0), Some(31.5), true, true));
        assert!(told(&all[0]).contains("50.0"));
    }

    #[test]
    fn the_overall_rate_weighs_time_not_frames() {
        let r = Run { dir: PathBuf::new(), setup: Setup::default(), result: Result_ { places: vec![a("keys", 60.0, 50.0, 90.0), a("night", 30.0, 20.0, 90.0)], ..Default::default() } };
        assert!((r.fps().unwrap() - 40.0).abs() < 0.01);
        assert_eq!(r.low(), Some(20.0));
    }

    #[test]
    fn what_holds_a_place_back() {
        for (fps, busy, l) in [(59.5, 70.0, Some(Limit::Cap)), (45.0, 97.0, Some(Limit::Card)), (45.0, 60.0, Some(Limit::Processor)), (45.0, 0.0, None)] {
            assert_eq!(limit(&a("x", fps, 1.0, busy), 60.0), l);
        }
    }

    #[test]
    fn the_choices_that_differ() {
        assert_eq!(changed("a=1, b=2, windows_lends_gb=9", "a=1, b=3, c=on"), [("b".into(), "2".into(), "3".into()), ("c".into(), "default".into(), "on".into())]);
    }
}
