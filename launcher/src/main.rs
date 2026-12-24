//! Fortuna: the launcher. It shows the settings the layer has, writes them
//! where the layer reads them, and starts the game.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod art;
mod bench;
mod game;
mod ini;
mod keys;
mod lang;
mod mods;
mod parts;
mod reports;
mod saves;
mod shaders;
mod updates;
mod versions;

use art::*;
use eframe::egui::*;
use game::{Config, Ended, Machine, Running};
use ini::Ini;
use lang::{polish, tr};
use parts::{Need, Pack, Part, State};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const SIZE: Vec2 = vec2(1180.0, 740.0);
const RAIL: f32 = 206.0;
/// The smallest window: everything is drawn smaller in it.
const LEAST: Vec2 = vec2(885.0, 555.0);
/// Lines of options no longer than this, however wide the window.
const WIDE: f32 = 1180.0;

/// How large things are drawn in a window of `size`: a smaller one than
/// [`SIZE`] still shows as much; a larger one gives half of its growth to
/// larger words, half to more of them. In steps, so that letters are not made
/// anew at every pixel of a drag.
fn scale(size: Vec2) -> f32 {
    let k = (size.x / SIZE.x).min(size.y / SIZE.y);
    let k = if k < 1.0 { k } else { 1.0 + (k - 1.0) * 0.5 };
    ((k * 20.0 + 0.01).floor() / 20.0).clamp(0.7, 2.5)
}

/// The size a kept one gives, if it is one.
fn opening(kept: [f32; 2]) -> Vec2 {
    if kept.iter().all(|v| v.is_finite() && *v >= 100.0) { Vec2::from(kept).max(LEAST) } else { SIZE }
}

/// One option of the layer's table (`tools/catalog.py`).
#[derive(Deserialize)]
struct Opt {
    key: String,
    page: String,
    label: String,
    about: String,
    choices: Vec<String>,
    when: String,
    label_pl: Option<String>,
    about_pl: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Play,
    Picture,
    Speed,
    Controls,
    Expert,
    Bench,
    Saves,
    Mods,
    System,
    Parts,
}

const PAGES: [(Page, &str, &str, &str); 10] = [
    (Page::Play, "\u{E768}", "Graj", "Play"),
    (Page::Picture, "\u{E7F4}", "Obraz", "Picture"),
    (Page::Speed, "\u{EC4A}", "Wydajność", "Performance"),
    (Page::Controls, "\u{E7FC}", "Sterowanie", "Controls"),
    (Page::Expert, "\u{E9E9}", "Zaawansowane", "Advanced"),
    (Page::Bench, "\u{E9D9}", "Benchmark", "Benchmark"),
    (Page::Saves, "\u{E74E}", "Save'y", "Saves"),
    (Page::Mods, "\u{EA86}", "Mody", "Mods"),
    (Page::System, "\u{E713}", "System", "System"),
    (Page::Parts, "\u{E896}", "Składniki", "Components"),
];

/// What a page is split into, so that no part is long.
fn tabs(page: Page) -> &'static [(&'static str, &'static str)] {
    match page {
        Page::Play | Page::Parts | Page::Saves | Page::Mods | Page::Bench => &[],
        Page::Picture => &[("Zestawy", "Presets"), ("Ekran", "Screen"), ("Skalowanie i klatki", "Upscaling and frames"), ("Efekty", "Effects")],
        Page::Speed => &[("Świat", "World"), ("Cienie i tekstury", "Shadows and textures"), ("Pamięć karty", "Video memory"), ("Opóźnienie i panel", "Input lag and panel"), ("Shadery", "Shaders")],
        Page::Controls => &[("Klawiatura", "Keyboard"), ("Mysz", "Mouse"), ("Pojazdy", "Vehicles"), ("Pad", "Controller"), ("Kamera", "Camera")],
        Page::Expert => &[("Światło i cienie", "Light and shadows"), ("Tekstury i zasięg", "Textures and distance"), ("Woda i odbicia", "Water and reflections"), ("Postacie i natura", "People and nature"), ("Reszta", "The rest")],
        Page::System => &[("Gra i foldery", "Game and folders"), ("Wersje", "Versions"), ("Fortuna", "Fortuna"), ("Ten komputer", "This computer")],
    }
}

/// The tab of the advanced page an option is on.
fn kind(key: &str) -> usize {
    let has = |list: &[&str]| list.iter().any(|w| key.contains(w));
    if has(&["water", "reflection", "mirror", "ssro"]) {
        2
    } else if has(&["hair", "fur", "subsurface", "tree", "deepsurface", "damage", "particle_quality", "ped_", "weapon"]) {
        3
    } else if has(&["shadow", "light", "illumination", "volumetrics", "alpha_transmission", "timecycle", "lens_flares"]) {
        0
    } else if has(&["tex", "lod", "cull", "decal", "decoration", "pom_", "mip", "imposter", "vehicle_hd"]) {
        1
    } else {
        4
    }
}

/// What a player agrees to.
fn what_goes() -> &'static str {
    tr(
        "Do autora trafi: kiedy i ile grasz, FPS, ustawienia grafiki, wersja, tryb, karta, procesor, RAM, ekran i Windows, a po crashu lub zawieszeniu także log gry. Nazwa użytkownika Windows jest z logu usuwana. Nick podajesz, tylko jeśli chcesz. Wyłączysz to na stronie System, w zakładce Fortuna.",
        "The maker gets: when and how long you play, FPS, graphics settings, version, mode, card, processor, RAM, screen and Windows, and after a crash or a freeze the game's log. Your Windows user name is taken out of the log. A nickname only if you give one. Turn it off on the System page, under Fortuna.",
    )
}

/// Where the donate button leads, in the browser.
const DONATE: &str = "https://ko-fi.com/teyroxofficial";

const UPSCALING: &[&str] = &["upscaler", "upscaler_mode", "upscaler_sharpening", "upscaler_sharpener"];
const FRAMES: &[&str] = &["frame_generation", "frame_generator", "frame_rate", "sync_interval"];
const SCREEN: &[&str] = &["display_mode", "gamma", "hdr", "hdr_paper_white", "hdr_peak_nits", "hdr_peak_brightness", "hdr_brightness", "hdr_black_level"];
const EFFECTS: &[&str] = &["depth_of_field", "motion_blur", "motion_blur_scale", "motion_blur_limit", "vignette", "aim_vignette", "dark_edges", "heat_haze", "taa", "rain_fix", "ray_reconstruction", "neural_rendering", "neural_rendering_scale"];
const WORLD: &[&str] = &["texture_detail", "draw_scale", "crowd_density", "traffic_density", "scaling_mode"];
/// What is drawn far away: flat stand-ins of distant trees, and where real
/// models take over. Measured on an RX 7800 XT at 1920x1200: 48, 48, 47, 45 fps
/// over the bay and 46, -, 44, 41 in a street.
const FAR: [&[(&str, &str)]; 4] = [
    &[("imposter_quality", "default"), ("lod_scale", "default")],
    &[("imposter_quality", "ultra"), ("lod_scale", "default")],
    &[("imposter_quality", "ultra"), ("lod_scale", "1.5")],
    &[("imposter_quality", "ultra"), ("lod_scale", "2")],
];
/// The details of the PS5 Pro, after Tequila's preset (recompdev, adapted from
/// VODKA and larp-more-better, GPL-3.0-or-later), without what has no reader.
/// Measured on an RX 7800 XT at 1920x1200: no frames lost to the game's own.
const PS5_PRO: &[(&str, &str)] = &[
    ("global_illumination_quality", "high"), ("volumetrics_quality", "medium"), ("volumetrics_lighting_quality", "medium"),
    ("shadow_grass_shadows", "high"), ("shadow_soft_shadows", "high"), ("shadow_alpha_shadow_quality", "high"), ("pom_quality", "high"),
    ("reflection_quality", "high"), ("mirror_quality", "high"), ("directional_shadow_quality", "high"), ("local_shadow_quality", "high"),
    ("rt_directional_shadows", "low"), ("rt_lod_light_shadows", "off"), ("rt_dynamic_shadows", "on"), ("bvh_quality", "high"),
    ("lighting_quality", "high"), ("particle_quality", "high"), ("subsurface_scatter_quality", "high"), ("tessellation", "high"),
    ("decal_quality", "high"), ("deepsurface_quality", "high"), ("fur_display_quality", "high"), ("hair_simulation_quality", "high"),
    ("shadow_alpha_tinted_shadows", "on"), ("shadow_long_shadows", "off"), ("shadow_particle_shadows", "on"), ("tree_tessellation_enabled", "off"),
    ("water_quality", "high"), ("water_lighting_quality", "high"), ("water_simulation_quality", "high"), ("vrs_enabled", "off"),
];

const LATENCY: &[&str] = &["anti_lag", "reflex", "frame_warp", "frame_warp_reach"];
const PANEL: &[&str] = &["panel_scale", "perf_alerts"];
const SAVING: &[&str] = &["mission_autosave"];
const CAMERA: &[&str] = &["first_person", "fov_third_on_foot", "fov_third_vehicle", "fov_first_on_foot", "fov_first_vehicle"];
const STICKS: &[&str] = &["left_stick_sensitivity", "left_stick_curve", "right_stick_sensitivity", "right_stick_curve"];
const NVIDIA_ONLY: &[&str] = &["reflex", "frame_warp", "frame_warp_reach", "ray_reconstruction", "neural_rendering", "neural_rendering_scale", "upscaler_sharpener"];

/// Our words: the key, a Polish name where the table has none, what it does in
/// Polish and in English (the table's own English is written for its makers).
const WORDS: &[(&str, &str, &str, &str)] = &[
    ("resolution", "", "Rozmiar okna i obrazu na wyjściu.", "Size of the window and the final picture."),
    ("display_mode", "Tryb okna", "Bez ramek: gra zajmuje cały monitor. Alt+Enter przełącza w grze.", "Borderless fills the whole screen. Alt+Enter switches while playing."),
    ("frame_rate", "", "Ile klatek na sekundę gra ma najwyżej liczyć. Bez generowanych.", "The most frames a second the game should render, without generated ones."),
    ("upscaler", "", "Gra liczy mniejszy obraz, a skaler powiększa go do pełnego rozmiaru.", "The game renders a smaller picture and the upscaler enlarges it to full size."),
    ("upscaler_mode", "", "Im mniejszy obraz liczy gra, tym więcej klatek i mniej szczegółów.", "The smaller the rendered picture, the more frames and the less detail."),
    ("upscaler_sharpening", "", "Wyostrza obraz po powiększeniu.", "Sharpens the picture after upscaling."),
    ("frame_generation", "", "Wstawia klatki pomiędzy policzone. Płynniej, ale z większym opóźnieniem. Wymaga skalera.", "Adds frames between the rendered ones. Smoother, with more input lag. Needs an upscaler."),
    ("frame_generator", "", "Czym tworzone są dodatkowe klatki.", "What makes the extra frames."),
    ("sync_interval", "Synchronizacja z ekranem", "Co które odświeżenie ekranu pokazać nową klatkę.", "On which screen refresh to show a new frame."),
    ("gamma", "", "Jasność ciemnych partii. Gra używa domyślnie 15.", "Brightness of the dark parts. The game uses 15 by default."),
    ("hdr", "", "Wymaga ekranu HDR i włączonego HDR w Windows.", "Needs an HDR screen and HDR turned on in Windows."),
    ("depth_of_field", "", "Rozmywa tło w scenkach i przy celowaniu. Wyłączenie daje parę klatek.", "Blurs the background in cutscenes and when aiming. Turning it off gives a few frames."),
    ("motion_blur", "", "Smuży obraz przy ruchu kamery.", "Smears the picture when the camera moves."),
    ("vignette", "", "Przyciemnia rogi obrazu.", "Darkens the corners of the picture."),
    ("heat_haze", "", "Falowanie powietrza nad asfaltem.", "Shimmering air above hot asphalt."),
    ("taa", "", "Wygładzanie samej gry. Przy skalerze zwykle wyłączone, bo robi to skaler.", "The game's own smoothing. Usually off with an upscaler, which does this itself."),
    ("texture_detail", "", "Każdy poziom w dół zwalnia dużo pamięci karty. Pomaga przy 6 i 8 GB.", "Each level down frees a lot of video memory. Helps with 6 and 8 GB."),
    ("draw_scale", "", "Jak daleko rysowane są szczegóły. Mniej odciąża i kartę, i procesor.", "How far away detail is drawn. Less is easier on both the card and the processor."),
    ("crowd_density", "", "Ilu przechodniów chodzi po mieście. Mniej odciąża procesor.", "How many people walk around the city. Fewer is easier on the processor."),
    ("traffic_density", "", "Ile aut jeździ po mieście. Mniej odciąża procesor.", "How many cars drive around the city. Fewer is easier on the processor."),
    ("scaling_mode", "", "Rozmiar liczony przez samą grę. Działa, gdy skaler jest wyłączony.", "The size rendered by the game itself. Works when the upscaler is off."),
    ("anti_lag", "Anti-Lag", "Skraca czas od ruchu padem do reakcji na ekranie. Działa na każdej karcie, też z generowaniem klatek. Na Radeonach używa Anti-Lag 2, jeśli sterownik go ma.", "Shortens the time from moving the stick to seeing it. Works on any card, with frame generation too. On Radeons it uses Anti-Lag 2 where the driver has it."),
    ("reflex", "NVIDIA Reflex", "Skraca czas od ruchu padem do reakcji na ekranie.", "Shortens the time from moving the stick to seeing it."),
    ("panel_scale", "", "Rozmiar panelu wydajności w grze (F9).", "Size of the in-game performance panel (F9)."),
    ("perf_alerts", "", "Podpowiedzi w grze, gdy coś ją spowalnia.", "Hints in the game when something slows it down."),
    ("upscaler_sharpener", "", "Sposób wyostrzania przy DLSS.", "How to sharpen with DLSS."),
    ("hdr_paper_white", "", "Jasność białej kartki na ekranie HDR, w nitach.", "Brightness of a white page on an HDR screen, in nits."),
    ("hdr_peak_nits", "", "Najjaśniejszy punkt, jaki pokaże ekran, w nitach.", "The brightest point your screen can show, in nits."),
    ("hdr_peak_brightness", "", "Jasność najmocniejszych świateł, w nitach. Gra używa domyślnie 1000.", "Brightness of the strongest lights, in nits. The game uses 1000 by default."),
    ("hdr_brightness", "", "Ogólna jasność obrazu HDR.", "Overall brightness of the HDR picture."),
    ("hdr_black_level", "", "Jak ciemne są cienie w HDR. Mniej daje głębszą czerń.", "How dark the shadows are in HDR. Lower gives deeper blacks."),
    ("motion_blur_scale", "", "Siła rozmycia ruchu.", "Strength of the motion blur."),
    ("motion_blur_limit", "", "Największa długość smugi.", "The longest a smear can get."),
    ("aim_vignette", "", "Ciemne rogi przy celowaniu i szybkiej jeździe.", "Dark corners when aiming and driving fast."),
    ("dark_edges", "", "Przyciemnione brzegi ekranu.", "Darkened edges of the screen."),
    ("rain_fix", "Poprawka deszczu", "Naprawia znikający lub migoczący deszcz.", "Fixes rain that vanishes or flickers."),
    ("mission_autosave", "Autozapis przed i po misji", "Przed misją: kopia ostatniego autozapisu w pustym slocie gry, najwyżej 3 naraz, Twoich zapisów nie rusza. Po misji: gra dostaje prośbę o autozapis.", "Before a mission: a copy of the last autosave in an empty slot of the game, 3 at most, your own saves are left alone. After it: the game is asked to autosave."),
    ("ray_reconstruction", "", "Odszumia ray tracing na kartach RTX.", "Removes noise from ray tracing on RTX cards."),
    ("neural_rendering", "", "Przerabia oświetlenie siecią neuronową. Karty RTX.", "Reworks the lighting with a neural network. RTX cards."),
    ("neural_rendering_scale", "", "Ile pikseli liczy sieć. Mniej znaczy szybciej i mniej ostro.", "How many pixels the network works on. Fewer is faster and less sharp."),
    ("frame_warp", "", "Przesuwa gotową klatkę za ruchem kamery tuż przed pokazaniem.", "Shifts the finished frame with the camera just before it is shown."),
    ("frame_warp_reach", "", "O ile stopni może przesunąć obraz.", "How many degrees it may shift the picture."),
    ("left_stick_sensitivity", "", "Ruch postaci i skręt auta. Poniżej 100% pełne wychylenie działa słabiej.", "Walking and steering. Below 100% a full push does less."),
    ("left_stick_curve", "", "Kwadratowa łagodzi małe ruchy, a pełne zostawia bez zmian.", "Quadratic softens small moves and keeps the full push."),
    ("right_stick_sensitivity", "", "Jak szybko obraca się kamera.", "How fast the camera turns."),
    ("right_stick_curve", "", "Kwadratowa ułatwia dokładne celowanie małymi ruchami.", "Quadratic makes precise aiming with small moves easier."),
    ("first_person", "", "Widok z oczu postaci. W grze przełącza go też F7.", "The view from the character's eyes. F7 also switches it in the game."),
    ("fov_third_on_foot", "Pole widzenia: pieszo", "Szerokość widoku zza pleców, w stopniach.", "Width of the view from behind, in degrees."),
    ("fov_third_vehicle", "Pole widzenia: auto", "Szerokość widoku zza pojazdu, w stopniach.", "Width of the view from behind the vehicle, in degrees."),
    ("fov_first_on_foot", "Pole widzenia z oczu: pieszo", "Szerokość widoku z pierwszej osoby, w stopniach.", "Width of the first-person view, in degrees."),
    ("fov_first_vehicle", "Pole widzenia z oczu: auto", "Szerokość widoku z wnętrza pojazdu, w stopniach.", "Width of the view from inside the vehicle, in degrees."),
];

/// Sets of choices that go together.
const PRESETS: [([&str; 2], [&str; 2], &[(&str, &str)]); 4] = [
    (["Więcej klatek", "More frames"], ["FSR Wydajność, generowanie 2x, lżejsze miasto", "FSR Performance, 2x frame generation, quieter city"], &[
        ("upscaler", "fsr"), ("upscaler_mode", "performance"), ("frame_generation", "2x"), ("frame_generator", "fsr"),
        ("texture_detail", "1 level down"), ("draw_scale", "80%"), ("crowd_density", "75%"), ("traffic_density", "75%"),
        ("motion_blur", "off"), ("depth_of_field", "off"),
    ]),
    (["Złoty środek", "Balanced"], ["FSR Jakość, generowanie 2x, pełne tekstury", "FSR Quality, 2x frame generation, full textures"], &[
        ("upscaler", "fsr"), ("upscaler_mode", "quality"), ("frame_generation", "2x"), ("frame_generator", "fsr"),
        ("texture_detail", "full"), ("draw_scale", "default"), ("crowd_density", "default"), ("traffic_density", "default"),
        ("motion_blur", "off"), ("depth_of_field", "default"),
    ]),
    (["Najładniej", "Best looking"], ["FSR w natywnej rozdzielczości, bez generowania", "FSR at native size, no frame generation"], &[
        ("upscaler", "fsr"), ("upscaler_mode", "native"), ("frame_generation", "off"),
        ("texture_detail", "full"), ("draw_scale", "default"), ("crowd_density", "default"), ("traffic_density", "default"),
        ("motion_blur", "default"), ("depth_of_field", "default"),
    ]),
    (["Jak PS5 Pro", "Like PS5 Pro"], ["FSR Jakość, limit 60, szczegóły z PS5 Pro", "FSR Quality, 60 fps cap, PS5 Pro details"], &[
        ("upscaler", "fsr"), ("upscaler_mode", "quality"), ("frame_generation", "off"), ("frame_rate", "60"),
        ("draw_scale", "100%"), ("motion_blur", "off"),
    ]),
];
/// The one of [`PRESETS`] that also sets [`PS5_PRO`]; the others take back
/// what it set.
const CONSOLE: usize = 3;

/// A value as a person reads it.
fn value(key: &str, v: &str) -> String {
    let s = match (key, v) {
        (_, "default") => tr("Domyślnie", "Default"),
        ("upscaler", "off") => tr("Z gry", "In-game"),
        (_, "off") => tr("Wył.", "Off"),
        (_, "on") => tr("Wł.", "On"),
        (_, "low") => tr("Niska", "Low"),
        (_, "medium") => tr("Średnia", "Medium"),
        (_, "high") => tr("Wysoka", "High"),
        (_, "ultra") => "Ultra",
        (_, "fsr") => "FSR",
        (_, "dlss") => "DLSS",
        (_, "xess") => "XeSS",
        (_, "dittosr") => "DittoSR",
        (_, "mvfg") => "MVFG",
        (_, "ditto") => "Ditto",
        (_, "native") => tr("Natywny", "Native"),
        (_, "ultra quality") => tr("Ultra jakość", "Ultra quality"),
        (_, "quality") => tr("Jakość", "Quality"),
        (_, "balanced") => tr("Zbalansowany", "Balanced"),
        (_, "performance") => tr("Wydajność", "Performance"),
        (_, "ultra performance") => tr("Ultra wydajność", "Ultra performance"),
        (_, "full") => tr("Pełna", "Full"),
        (_, "1 level down") => tr("Poziom niżej", "1 level down"),
        (_, "2 levels down") => tr("2 poziomy niżej", "2 levels down"),
        (_, "borderless") => tr("Bez ramek", "Borderless"),
        (_, "windowed") => tr("W oknie", "Windowed"),
        (_, "boost") => "Boost",
        (_, "auto") => "Auto",
        (_, "always") => tr("Zawsze", "Always"),
        (_, "linear") => tr("Liniowa", "Linear"),
        (_, "quadratic") => tr("Kwadratowa", "Quadratic"),
        (k, n) if k.starts_with("fov_") => return format!("{n}°"),
        ("frame_rate", n) => return format!("{n} FPS"),
        (_, other) => other,
    };
    s.to_owned()
}

struct App {
    root: PathBuf,
    /// Where reports go, if this build has a place for them.
    server: Option<reports::Server>,
    update: updates::Work,
    /// The player wants it another time.
    later: bool,
    /// `--update`: taken without a click.
    at_once: bool,
    /// What the player writes with a log sent by hand.
    words: String,
    cfg: Config,
    machine: Machine,
    version: String,
    table: Vec<Opt>,
    settings: Ini,
    keys: Ini,
    page: Page,
    search: String,
    undo: Vec<(String, String)>,
    note: Option<(String, Color32, Instant)>,
    running: Option<Running>,
    ended: Option<Ended>,
    /// Whether a layer runs at all, looked up beside the window's own work.
    layer: Arc<AtomicBool>,
    foreign: bool,
    looked: Instant,
    killing: Option<Instant>,
    moving: bool,
    /// Seconds the scene has moved for.
    time: f32,
    coast: Coast,
    tab: [usize; PAGES.len()],
    turned: Instant,
    /// Whether the part shown is longer than the window.
    tall: bool,
    shot: Option<Shot>,
    pace: Option<Pace>,
    /// What this launcher carries inside.
    pack: Pack,
    parts: Vec<Part>,
    work: Option<parts::Work>,
    /// It brings only what the game starts without.
    aside: bool,
    /// The missing libraries were asked for once by themselves.
    filled: bool,
    /// Windows' question about the page file under way.
    paging: Option<Slot<game::Paged>>,
    catch: Option<keys::Catch>,
    /// The launcher for another PC being made, then how it went.
    full: Option<Arc<Mutex<Option<Result<u64, String>>>>>,
    /// The saves on this PC, and the search for them under way.
    saves: Option<saves::Found>,
    searching: Option<Slot<saves::Found>>,
    /// A folder of saves the player pointed at.
    pointed: Option<saves::Place>,
    mods: Vec<mods::Mod>,
    /// The builds of the layer on this PC.
    versions: Vec<versions::Version>,
    /// And those on the maker's server.
    shelf: updates::OnShelf,
    adding: Option<Slot<Result<Vec<String>, String>>>,
    preparing: Option<shaders::Preparing>,
    /// The benchmarks made, the newest first, and the one shown.
    runs: Vec<bench::Run>,
    run_at: usize,
    /// The folder of the one under way, and how far it is.
    benching: Option<(PathBuf, bench::Result_)>,
    /// The window's size and mode, and since when.
    window: ([f32; 2], &'static str, Instant),
    /// The last window was of a mode of its own: to be asked for once it is
    /// open (asked for at its making, centring it undoes it).
    unfit: bool,
}

/// What a thread beside the window gives back once.
type Slot<T> = Arc<Mutex<Option<T>>>;

fn taken<T>(slot: &Option<Slot<T>>) -> Option<T> {
    slot.as_ref().and_then(|s| s.lock().unwrap_or_else(|e| e.into_inner()).take())
}

/// Does `what` beside the window and wakes it when that is done.
fn beside<T: Send + 'static>(ctx: &Context, what: impl FnOnce() -> T + Send + 'static) -> Slot<T> {
    let slot: Slot<T> = Arc::new(Mutex::new(None));
    let (out, ctx) = (slot.clone(), ctx.clone());
    std::thread::spawn(move || {
        let v = what();
        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
        ctx.request_repaint();
    });
    slot
}

/// `--pace <file.txt>`: how even the frames of the start page come, for
/// checking the animation.
struct Pace {
    file: PathBuf,
    at: Vec<Instant>,
    cpu: Vec<f32>,
}

/// `--at <seconds>`: where the scene of the start page begins.
/// `--shot <page> <file.bmp>`: draws one page, saves it and leaves. For
/// checking the look without a person at the screen.
struct Shot {
    file: PathBuf,
    frames: u32,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, args: &[String]) -> App {
        // The window's size says how large things are, not Ctrl and plus.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        fonts(&cc.egui_ctx);
        style(&cc.egui_ctx);
        let after = |flag: &str, n: usize| args.iter().position(|a| a == flag).and_then(|i| args.get(i + n)).cloned();
        let root = game::root(after("--root", 1).map(PathBuf::from));
        let shot = after("--shot", 2).map(|f| Shot { file: f.into(), frames: 0 });
        let page = after("--shot", 1).and_then(|n| n.parse::<usize>().ok()).and_then(|n| PAGES.get(n)).map_or(Page::Play, |p| p.0);
        let mut machine = Machine::read();
        // `--card <name>`: as if this PC had that card.
        if let Some(c) = after("--card", 1) {
            machine.card = c;
        }
        let pack = std::env::current_exe().map(|e| Pack::of(&e)).unwrap_or_default();
        let mut cfg = Config::load(&root);
        // With 6 GB the game does not get past its loading screen otherwise.
        if !root.join("fortuna.json").exists() && cfg.stream_budget == 0 && (1.0..6.6).contains(&machine.vram_gb) {
            cfg.stream_budget = 3000;
        }
        if let Some(l) = after("--lang", 1) {
            cfg.language = l;
        }
        // Before anything is put into words.
        lang::choose(&cfg.language);
        let mut app = App {
            parts: parts::look(&root, &machine, &pack),
            versions: versions::look(&root, &pack),
            shelf: Default::default(),
            pack,
            work: None,
            aside: false,
            filled: shot.is_some(),
            paging: None,
            // `--catch <action>`: for checking its look.
            catch: after("--catch", 1).map(|a| keys::Catch::of(a, 0)),
            full: None,
            saves: shot.is_some().then(|| saves::look(&root)),
            searching: None,
            pointed: None,
            mods: mods::look(&root),
            adding: None,
            // `--progress <done>/<total>`: for checking its look.
            preparing: after("--progress", 1).map(|p| shaders::Preparing::pictured(&p)),
            runs: bench::look(&root),
            run_at: 0,
            benching: None,
            window: ([0.0; 2], "", Instant::now()),
            unfit: true,
            cfg,
            machine,
            version: game::version(&root),
            table: serde_json::from_str(include_str!("../assets/catalog.json")).expect("the catalog is built in"),
            settings: Ini::open(&game::settings_file(&root)),
            keys: Ini::open(&root.join("bindings.ini")).or(keys::DEFAULTS),
            page,
            search: String::new(),
            undo: Vec::new(),
            note: None,
            running: None,
            ended: None,
            layer: look_for_layer(&cc.egui_ctx),
            foreign: game::layer_running(),
            looked: Instant::now(),
            killing: None,
            moving: game::animations(),
            time: after("--at", 1).and_then(|t| t.parse().ok()).unwrap_or(4.0),
            coast: Coast::default(),
            tab: [0; PAGES.len()],
            turned: Instant::now(),
            tall: false,
            shot,
            pace: after("--pace", 1).map(|f| Pace { file: f.into(), at: Vec::new(), cpu: Vec::new() }),
            server: reports::server(&root),
            update: Arc::default(),
            later: false,
            at_once: false,
            words: String::new(),
            root,
        };
        if let Some(n) = after("--tab", 1).and_then(|n| n.parse().ok()) {
            app.tab[app.page as usize] = n;
        }
        if app.shot.is_none() && app.sending() && !app.foreign {
            reports::lost(&app.root);
            app.send();
        }
        if args.iter().any(|a| a == "--updated") {
            // This launcher carries a newer layer than the folder has.
            let list = app.parts.iter().filter(|p| p.state == State::Other).cloned().collect();
            app.bring(list, &cc.egui_ctx);
        }
        if app.shot.is_none() && app.cfg.updates != "0" && updates::wanted() {
            if let Some(s) = app.server.clone() {
                let c = cc.egui_ctx.clone();
                updates::look(s, app.pack.made, app.update.clone(), move || c.request_repaint());
            }
        }
        app.at_once = args.iter().any(|a| a == "--update");
        // `--paging <GB>`: a page file of that size, for checking its look.
        if let Some(g) = after("--paging", 1).and_then(|g| g.parse::<u64>().ok()) {
            (app.machine.paging, app.foreign) = (Some((g * 1024, g * 1024)), false);
        }
        if app.shot.is_none() && !app.foreign {
            app.suit_card();
        }
        // `--news <done>/<size>`: for checking its look.
        if let Some((a, b)) = after("--news", 1).and_then(|n| n.split_once('/').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)))) {
            *updates::job(&app.update) = updates::Job { found: Some(updates::Release { version: "v0.9".into(), size: b, notes: "Szybszy teren i poprawione światło w pomieszczeniach.".into(), ..Default::default() }), loading: a > 0, done: a, ..Default::default() };
        }
        // `--shelf <done>/<size>`: older releases, for checking their look.
        if let Some((a, b)) = after("--shelf", 1).and_then(|n| n.split_once('/').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)))) {
            let r = |v: &str, made| updates::Release { version: v.into(), size: b, made, notes: "Mniej zacięć i crashy, także w misjach. Lepsze użycie pamięci karty.\nDruga linia".into(), ..Default::default() };
            let list = vec![r("v0.8.8-max30", 1797000000), r("v0.8.8-max29", 1796000000)];
            *updates::shelf(&app.shelf) = updates::Shelf { asked: true, loading: (a > 0).then(|| list[0].clone()), done: a, list, ..Default::default() };
        }
        // A shortcut straight into the game.
        if args.iter().any(|a| a == "--play") {
            app.play(&cc.egui_ctx);
        }
        // And one into the benchmark: `--bench full` or `quick`.
        if let Some(b) = after("--bench", 1) {
            app.page = Page::Bench;
            app.bench(b == "full", &cc.egui_ctx);
        }
        app
    }

    fn opt(&self, key: &str) -> Option<&Opt> {
        self.table.iter().find(|o| o.key == key)
    }

    fn now(&self, key: &str) -> String {
        self.settings.get(key).unwrap_or("default").to_owned()
    }

    fn tell(&mut self, text: impl Into<String>, col: Color32) {
        self.note = Some((text.into(), col, Instant::now()));
    }

    fn save_config(&mut self) {
        if let Err(e) = self.cfg.save(&self.root) {
            self.tell(format!("{}: {e}", tr("Nie zapisano ustawień", "Settings were not saved")), CORAL);
        }
    }

    fn set(&mut self, list: &[(String, String)]) -> bool {
        let rows: Vec<_> = list
            .iter()
            .filter_map(|(k, v)| self.opt(k).map(|o| (k.as_str(), v.as_str(), Some(if o.page == "untested" { "untested" } else { "picture" }))))
            .collect();
        match self.settings.save(&rows) {
            Ok(()) => true,
            Err(e) => {
                self.tell(format!("{}: {e}", tr("Nie zapisano ustawień", "Settings were not saved")), CORAL);
                false
            }
        }
    }

    /// The upscaler this PC's card runs best, once for each card.
    fn suit_card(&mut self) {
        if self.machine.card.is_empty() || self.cfg.card_for == self.machine.card {
            return;
        }
        let new = self.machine.suits(&self.now("upscaler"), &self.now("frame_generator"));
        if !new.is_empty() {
            if !self.set(&new) {
                return;
            }
            let up = value("upscaler", &self.now("upscaler"));
            self.tell(format!("{}: {}. {} {up}.", tr("Wykryta karta", "Card found"), self.machine.card, tr("Skalowanie ustawione na", "Upscaling set to")), PALM);
        }
        self.cfg.card_for = self.machine.card.clone();
        self.save_config();
    }

    /// Asks Windows for a page file large enough, beside the window.
    fn set_paging(&mut self, ctx: &Context) {
        if self.paging.is_none() {
            let m = self.machine.clone();
            self.paging = Some(beside(ctx, move || game::set_paging(&m)));
        }
    }

    fn in_game(&self) -> bool {
        self.running.is_some() || self.foreign
    }

    fn play(&mut self, ctx: &Context) {
        if let Some(p) = &mut self.preparing {
            // The game starts as soon as that has stopped.
            p.then_play = true;
            p.stop();
            return;
        }
        if self.cfg.prepare_first && !self.ready() {
            self.prepare(true, ctx);
            if self.preparing.is_some() {
                return;
            }
        }
        self.launch(ctx);
    }

    /// Whether the shaders are made for what the game would start with.
    fn ready(&self) -> bool {
        self.cfg.shaders_for == shaders::key(&self.cfg, &self.machine, &self.version)
    }

    fn prepare(&mut self, then_play: bool, ctx: &Context) {
        if self.preparing.is_some() || self.busy() {
            return;
        }
        let c = ctx.clone();
        match shaders::Preparing::start(&self.root, &self.cfg, &self.machine, &self.version, then_play, move || c.request_repaint()) {
            Ok(p) => self.preparing = Some(p),
            Err(e) => self.tell(e, CORAL),
        }
    }

    /// Whether the player agreed to reports, and there is a place for them.
    fn sending(&self) -> bool {
        self.server.is_some() && self.cfg.reports == "1"
    }

    fn send(&self) {
        if let Some(s) = self.server.clone().filter(|_| self.sending()) {
            reports::flush(&self.root, s);
        }
    }

    fn agree(&mut self, yes: bool) {
        self.cfg.reports = if yes { "1" } else { "0" }.into();
        if yes && self.cfg.player.is_empty() {
            self.cfg.player = reports::random();
        }
        if !yes {
            reports::clear(&self.root);
        }
        self.save_config();
    }

    /// Asks once, on the start page, with yes and no alike.
    fn ask(&mut self, ui: &mut Ui, full: Rect) {
        let b = Rect::from_min_size(pos2(full.left() + RAIL + 44.0, full.top() + 62.0), vec2(600.0, 174.0));
        ui.painter().rect(b, 12.0, DEEP.gamma_multiply(0.94), Stroke::new(1.0, LINE), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(b.shrink2(vec2(20.0, 16.0))).layout(Layout::top_down(Align::Min)), |ui| {
            ui.label(RichText::new(tr("Pomóc w naprawianiu Fortuny?", "Help to fix Fortuna?")).font(bold(16.5)).color(IVORY));
            ui.add_space(4.0);
            ui.label(RichText::new(what_goes()).font(text(13.5)).color(HAZE));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if button(ui, "\u{E8FB}", tr("Tak, wysyłaj", "Yes, send"), IVORY).clicked() {
                    self.agree(true);
                }
                if button(ui, "\u{E711}", tr("Nie", "No"), IVORY).clicked() {
                    self.agree(false);
                }
            });
        });
    }

    /// A new version of the launcher, on the start page.
    fn news(&mut self, ui: &mut Ui, full: Rect) {
        let j = updates::job(&self.update).clone();
        let Some(r) = &j.found else { return };
        let ctx = ui.ctx().clone();
        if j.ready {
            match updates::again() {
                Ok(()) => ctx.send_viewport_cmd(ViewportCommand::Close),
                Err(e) => {
                    self.tell(e, CORAL);
                    self.later = true;
                }
            }
            updates::job(&self.update).found = None;
            return;
        }
        let b = Rect::from_min_size(pos2(full.left() + RAIL + 44.0, full.top() + 62.0), vec2(600.0, 132.0));
        ui.painter().rect(b, 12.0, DEEP.gamma_multiply(0.94), Stroke::new(1.0, LINE), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(b.shrink2(vec2(20.0, 16.0))).layout(Layout::top_down(Align::Min)), |ui| {
            ui.label(RichText::new(format!("{} {}", tr("Jest nowa Fortuna:", "A new Fortuna is out:"), r.version)).font(bold(16.5)).color(IVORY));
            ui.add_space(4.0);
            let (words, col) = match &j.failed {
                Some(e) => (format!("{} {e}", tr("Nie udało się pobrać.", "It did not come through.")), CORAL),
                None if r.notes.is_empty() => (tr("Save'y i ustawienia zostają.", "Saves and settings stay.").to_owned(), HAZE),
                None => (r.notes.clone(), HAZE),
            };
            ui.add(Label::new(RichText::new(words).font(text(13.5)).color(col)).truncate());
            ui.add_space(14.0);
            if j.loading {
                let (at, _) = ui.allocate_exact_size(vec2(560.0, 7.0), Sense::hover());
                bar(ui.painter(), at, j.done as f32 / r.size.max(1) as f32);
                ui.add_space(6.0);
                ui.label(RichText::new(if polish() { format!("Pobrano {} z {}. Fortuna uruchomi się potem sama.", megabytes(j.done), megabytes(r.size)) } else { format!("{} of {} downloaded. Fortuna then starts again by itself.", megabytes(j.done), megabytes(r.size)) }).font(text(13.5)).color(HAZE));
                return;
            }
            ui.horizontal(|ui| {
                if (button(ui, "\u{E896}", &format!("{} ({})", tr("Aktualizuj", "Update"), megabytes(r.size)), IVORY).clicked() || std::mem::take(&mut self.at_once)) && !self.busy() {
                    if self.work.is_some() || self.preparing.is_some() {
                        self.tell(tr("Poczekaj, aż skończy się przygotowywanie", "Wait until the preparing is over"), SUN);
                    } else if let Some(s) = self.server.clone() {
                        updates::take(s, self.update.clone(), move || ctx.request_repaint());
                    }
                }
                if button(ui, "", tr("Później", "Later"), IVORY).clicked() {
                    self.later = true;
                }
            });
        });
    }

    fn reports_part(&mut self, ui: &mut Ui) {
        ui.add_space(22.0);
        section(ui, tr("Raporty dla autora", "Reports to the maker"));
        let on = self.cfg.reports == "1";
        let names = [tr("Wył.", "Off").to_owned(), tr("Wł.", "On").to_owned()];
        if let Some(i) = row(ui, "reports", tr("Czas gry i crashe", "Play time and crashes"), what_goes(), on, Some(usize::from(on)), "", &names) {
            self.agree(i == 1);
        }
        if !on {
            return;
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let r = ui.add(TextEdit::singleline(&mut self.cfg.nick).char_limit(24).font(text(15.0)).hint_text(tr("Nick, jeśli chcesz", "A nickname, if you like")).desired_width(230.0).margin(vec2(12.0, 8.0)));
            if r.lost_focus() {
                self.save_config();
            }
            ui.label(RichText::new(format!("{} {}", tr("Twój numer:", "Your number:"), self.cfg.player)).font(text(13.0)).color(HAZE));
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut self.words).char_limit(500).font(text(15.0)).hint_text(tr("Co poszło nie tak? Gdzie i kiedy?", "What went wrong? Where and when?")).desired_width(430.0).margin(vec2(12.0, 8.0)));
            if button(ui, "\u{E724}", tr("Wyślij ostatni log", "Send the last log"), IVORY).clicked() {
                let r = reports::Report::new(&self.root, &self.cfg, &self.machine, &self.version);
                match reports::by_hand(&self.root, r, &self.words) {
                    Ok(()) => {
                        self.words.clear();
                        self.send();
                        self.tell(tr("Log pójdzie do autora, gdy tylko serwer odpowie", "The log goes to the maker as soon as the server answers"), PALM);
                    }
                    Err(e) => self.tell(e, CORAL),
                }
            }
        });
    }

    fn launch(&mut self, ctx: &Context) {
        match Running::start(&self.root, &self.cfg, self.machine.native(), Vec::new()) {
            Ok(r) => {
                if self.sending() {
                    reports::began(&self.root, &reports::Report::new(&self.root, &self.cfg, &self.machine, &self.version), &r.log);
                    self.send();
                }
                self.running = Some(r);
                self.ended = None;
                self.note = None;
                self.cfg.last_played = game::now();
                self.save_config();
                match self.cfg.after_start.as_str() {
                    "minimize" => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    "close" => ctx.send_viewport_cmd(ViewportCommand::Close),
                    _ => {}
                }
            }
            Err(e) => self.tell(e, CORAL),
        }
    }

    /// Starts the game to fly through the benchmark's places by itself.
    fn bench(&mut self, full: bool, ctx: &Context) {
        if self.in_game() || self.busy() || self.preparing.is_some() {
            return;
        }
        let (picture, settings) = reports::chosen(&self.root, &self.cfg, &self.machine);
        let setup = bench::Setup { at: game::now(), full, version: self.version.clone(), console: self.cfg.console.clone(), card: self.machine.card.clone(), picture, settings };
        let dir = match bench::begin(&self.root, &setup) {
            Ok(d) => d,
            Err(e) => return self.tell(format!("{}: {e}", tr("Nie można utworzyć folderu", "Could not create the folder")), CORAL),
        };
        let more = vec![("LARP_TOUR", if full { "full" } else { "quick" }.to_owned()), ("LARP_TOUR_DIR", dir.to_string_lossy().into_owned())];
        match Running::start(&self.root, &self.cfg, self.machine.native(), more) {
            Ok(r) => {
                self.running = Some(r);
                self.ended = None;
                self.note = None;
                self.benching = Some((dir, bench::Result_::default()));
                if self.cfg.after_start == "minimize" {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            }
            Err(e) => self.tell(e, CORAL),
        }
    }

    /// The end of a benchmark: its figures are shown, whole or not.
    fn benched(&mut self, dir: PathBuf, end: Ended, ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        self.runs = bench::look(&self.root);
        self.run_at = 0;
        self.page = Page::Bench;
        self.turned = Instant::now();
        let r = bench::result(&dir);
        if r.state == "done" {
            self.tell(tr("Benchmark gotowy", "The benchmark is done"), PALM);
        } else if end.stopped {
            self.tell(tr("Benchmark przerwany", "The benchmark was stopped"), SUN);
        } else if r.state == "stopped" {
            self.tell(tr("Benchmark się nie udał: gra nie doszła do świata. Wczytaj grę raz ręcznie i zapisz.", "The benchmark failed: the game did not reach the world. Play once by hand and save."), CORAL);
            self.ended = Some(end);
        } else {
            self.tell(tr("Gra zamknęła się w trakcie benchmarku. Log otworzysz na stronie Graj.", "The game closed during the benchmark. Its log is on the Play page."), CORAL);
            self.ended = Some(end);
        }
    }

    fn watch(&mut self, ctx: &Context) {
        if let Some(end) = self.running.as_mut().filter(|_| self.benching.is_some()).and_then(Running::ended) {
            (self.running, self.killing) = (None, None);
            if let Some((dir, _)) = self.benching.take() {
                self.benched(dir, end, ctx);
            }
        }
        if let Some(end) = self.running.as_mut().and_then(Running::ended) {
            self.running = None;
            self.killing = None;
            self.cfg.played_s += end.played.as_secs();
            self.save_config();
            self.settings.refresh();
            if self.cfg.after_start == "minimize" {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            }
            if self.sending() {
                reports::over(&self.root, &end.log, end.code, end.stopped, end.played);
                self.send();
            }
            self.ended = Some(end);
        }
        if self.looked.elapsed() > Duration::from_secs(2) {
            self.looked = Instant::now();
            // (Making shaders is the layer at work too.)
            self.foreign = self.running.is_none() && self.preparing.is_none() && self.layer.load(Relaxed);
            self.settings.refresh();
            self.keys.refresh();
            if let Some((dir, r)) = &mut self.benching {
                *r = bench::result(dir);
            }
            if self.page == Page::Mods {
                self.mods = mods::look(&self.root);
            }
            if self.page == Page::Parts || self.lacking() {
                self.parts = parts::look(&self.root, &self.machine, &self.pack);
            }
        }
        if let Some(end) = self.work.as_ref().and_then(|w| parts::state(w).over) {
            self.work = None;
            self.parts = parts::look(&self.root, &self.machine, &self.pack);
            self.version = game::version(&self.root);
            self.versions = versions::look(&self.root, &self.pack);
            match end {
                Ok(()) => self.tell(tr("Składniki gotowe", "Components are ready"), PALM),
                Err(e) if e.is_empty() => self.tell(tr("Przerwano. To, co już pobrane, zostało.", "Stopped. What was already brought stays."), SUN),
                Err(e) => self.tell(e, CORAL),
            }
        }
        // What this card can use comes by itself, once the game can start.
        if !self.filled && self.work.is_none() && !self.in_game() && !self.lacking() {
            self.filled = true;
            self.bring(self.to_bring(), ctx);
        }
        if let Some(end) = taken(&self.paging) {
            self.paging = None;
            self.machine.read_paging();
            match end {
                game::Paged::Done => self.tell(tr("Plik wymiany ustawiony. Uruchom Windows ponownie.", "The page file is set. Restart Windows."), PALM),
                game::Paged::Refused => self.tell(tr("Bez zgody Windows nic nie zmieniono.", "Without Windows' permission nothing was changed."), SUN),
                game::Paged::Full => self.tell(tr("Za mało miejsca na dysku na plik wymiany. Zwolnij miejsce i spróbuj ponownie.", "Too little disk space for the page file. Free some and try again."), CORAL),
                game::Paged::Failed => self.tell(tr("Nie udało się. Ustaw go ręcznie: strona System, Ten komputer.", "It did not work. Set it by hand: System page, This computer."), CORAL),
            }
        }
        let made = self.full.as_ref().and_then(|f| f.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(end) = made {
            self.full = None;
            match end {
                Ok(n) => {
                    self.tell(format!("{} {FULL} ({})", tr("Gotowe:", "Done:"), megabytes(n)), PALM);
                    game::show(&self.root.join(FULL));
                }
                Err(e) => self.tell(format!("{}: {e}", tr("Nie udało się zrobić pliku", "The file could not be made")), CORAL),
            }
        }
        if let Some(end) = self.preparing.as_ref().and_then(|p| p.over()) {
            let p = self.preparing.take().unwrap();
            self.layer.store(false, Relaxed);
            if end.is_ok() {
                self.cfg.shaders_for = p.key.clone();
                self.save_config();
            }
            if p.then_play {
                self.launch(ctx);
            }
            match end {
                Ok(()) if !p.then_play => self.tell(format!("{} ({})", tr("Shadery gotowe", "The shaders are ready"), clock(p.since.elapsed().as_secs())), PALM),
                Err(e) if e.is_empty() && !p.then_play => self.tell(tr("Przerwano. To, co gotowe, zostaje.", "Stopped. What is done stays."), SUN),
                Err(e) if !e.is_empty() => self.tell(e, CORAL),
                _ => {}
            }
        }
        if let Some(f) = taken(&self.searching) {
            self.searching = None;
            self.saves = Some(f);
        }
        if let Some(end) = taken(&self.adding) {
            self.adding = None;
            self.mods = mods::look(&self.root);
            match end {
                Ok(list) => self.tell(format!("{} {}", tr("Dodano:", "Added:"), list.join(", ")), PALM),
                Err(e) => self.tell(e, CORAL),
            }
        }
        if self.killing.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) {
            self.killing = None;
        }
        if self.note.as_ref().is_some_and(|n| n.2.elapsed() > Duration::from_secs(9)) {
            self.note = None;
        }
    }

    // ---- frame of the window -------------------------------------------

    fn title_bar(&mut self, ui: &mut Ui, full: Rect) {
        let bar = Rect::from_min_size(full.min, vec2(full.width(), 40.0));
        let (max, whole) = ui.ctx().input(|i| (i.viewport().maximized == Some(true), i.viewport().fullscreen == Some(true)));
        let drag = ui.interact(bar.with_max_x(bar.right() - 192.0), Id::unique("drag"), Sense::click_and_drag());
        if drag.double_clicked() && !whole {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        } else if drag.drag_started_by(PointerButton::Primary) && !whole {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if ui.ctx().input(|i| i.key_pressed(Key::F11) || whole && self.catch.is_none() && i.key_pressed(Key::Escape)) && self.catch.is_none() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(!whole));
        }
        let buttons = [
            ("\u{E8BB}", tr("Zamknij", "Close"), ViewportCommand::Close),
            (if max { "\u{E923}" } else { "\u{E922}" }, if max { tr("Przywróć", "Restore") } else { tr("Maksymalizuj", "Maximise") }, ViewportCommand::Maximized(!max)),
            ("\u{E921}", tr("Zwiń", "Minimise"), ViewportCommand::Minimized(true)),
            (if whole { "\u{E73F}" } else { "\u{E740}" }, if whole { tr("Zamknij pełny ekran (F11)", "Leave full screen (F11)") } else { tr("Pełny ekran (F11)", "Full screen (F11)") }, ViewportCommand::Fullscreen(!whole)),
        ];
        for (i, (glyph, words, what)) in buttons.into_iter().enumerate() {
            let hot = if i == 0 { Color32::from_rgb(0xD8, 0x3A, 0x4B) } else { LIFT };
            let b = Rect::from_min_size(pos2(bar.right() - 48.0 * (i + 1) as f32, bar.top()), vec2(48.0, 36.0));
            let r = ui.interact(b, Id::unique(("window", i)), Sense::click()).on_hover_text(words);
            if r.hovered() {
                ui.painter().rect_filled(b, 0.0, hot);
            }
            ui.painter().text(b.center(), Align2::CENTER_CENTER, glyph, icon(10.5), IVORY);
            if r.clicked() {
                // Full screen has no size of its own to make the largest.
                if whole && i == 1 {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(false));
                } else {
                    ui.ctx().send_viewport_cmd(what);
                }
            }
        }
    }

    /// The edges to take hold of: the window has no frame of Windows'.
    fn edges(&mut self, ui: &mut Ui, full: Rect) {
        if ui.ctx().input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true)) || self.catch.is_some() {
            return;
        }
        use ResizeDirection as D;
        let (t, c) = (5.0, 14.0);
        let (l, r, u, d) = (full.left(), full.right(), full.top(), full.bottom());
        let edges = [
            (D::North, [l + c, u, r - c, u + t], CursorIcon::ResizeNorth), (D::South, [l + c, d - t, r - c, d], CursorIcon::ResizeSouth),
            (D::West, [l, u + c, l + t, d - c], CursorIcon::ResizeWest), (D::East, [r - t, u + c, r, d - c], CursorIcon::ResizeEast),
            (D::NorthWest, [l, u, l + c, u + t], CursorIcon::ResizeNorthWest), (D::NorthWest, [l, u, l + t, u + c], CursorIcon::ResizeNorthWest),
            (D::NorthEast, [r - c, u, r, u + t], CursorIcon::ResizeNorthEast), (D::NorthEast, [r - t, u, r, u + c], CursorIcon::ResizeNorthEast),
            (D::SouthWest, [l, d - c, l + c, d], CursorIcon::ResizeSouthWest), (D::SouthEast, [r - c, d - c, r, d], CursorIcon::ResizeSouthEast),
        ];
        for (i, (way, [x0, y0, x1, y1], cursor)) in edges.into_iter().enumerate() {
            let e = ui.interact(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), Id::unique(("edge", i)), Sense::drag()).on_hover_cursor(cursor);
            if e.drag_started_by(PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(way));
            }
        }
    }

    /// Draws things as large as the window wants and keeps its size for the
    /// next start, once it has stood for a moment.
    fn fit(&mut self, ctx: &Context, full: Rect) {
        let size = full.size() * ctx.zoom_factor();
        let (min, max, whole) = ctx.input(|i| (i.viewport().minimized == Some(true), i.viewport().maximized == Some(true), i.viewport().fullscreen == Some(true)));
        if min || size.x < 100.0 || size.y < 100.0 {
            return;
        }
        let k = scale(size);
        if (k - ctx.zoom_factor()).abs() > 0.001 {
            ctx.set_zoom_factor(k);
        }
        if self.shot.is_some() {
            return;
        }
        if std::mem::take(&mut self.unfit) {
            match self.cfg.window_mode.as_str() {
                "full" => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true)),
                "max" => ctx.send_viewport_cmd(ViewportCommand::Maximized(true)),
                _ => {}
            }
        }
        let mode = if whole { "full" } else if max { "max" } else { "" };
        let kept = if mode.is_empty() { [size.x.round(), size.y.round()] } else { self.cfg.window };
        if self.window.0 != kept || self.window.1 != mode {
            self.window = (kept, mode, Instant::now());
        } else if self.window.2.elapsed() > Duration::from_millis(700) && (self.cfg.window != kept || self.cfg.window_mode != mode) {
            (self.cfg.window, self.cfg.window_mode) = (kept, mode.to_owned());
            self.save_config();
        }
    }

    fn rail(&mut self, ui: &mut Ui, full: Rect) {
        let r = full.with_max_x(full.left() + RAIL);
        let on_scene = self.page == Page::Play;
        ui.painter().rect_filled(r, 0.0, if on_scene { Color32::from_rgb(0x0A, 0x10, 0x1E).gamma_multiply(0.55) } else { DEEP });
        ui.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, if on_scene { Color32::from_white_alpha(18) } else { LINE }));
        spaced(ui.painter(), r.min + vec2(24.0, 26.0), "FORTUNA", poster(23.0), IVORY, 3.2);
        let mut y = r.top() + 92.0;
        for (page, glyph, pl, en) in PAGES {
            let name = tr(pl, en);
            let b = Rect::from_min_size(pos2(r.left() + 12.0, y), vec2(RAIL - 24.0, 42.0));
            y += 46.0;
            let resp = ui.interact(b, Id::unique(("page", pl)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = self.page == page;
            let lit = ui.ctx().animate_bool_with_time(resp.id, on || resp.hovered(), 0.12);
            ui.painter().rect_filled(b, 9.0, if on { CORAL.gamma_multiply(0.20) } else { Color32::from_white_alpha((14.0 * lit) as u8) });
            if resp.has_focus() {
                ui.painter().rect_stroke(b, 9.0, Stroke::new(2.0, PALM), StrokeKind::Inside);
            }
            let col = if on { IVORY } else { mix(HAZE, IVORY, lit) };
            ui.painter().text(pos2(b.left() + 14.0, b.center().y), Align2::LEFT_CENTER, glyph, icon(16.0), if on { CORAL } else { col });
            ui.painter().text(pos2(b.left() + 44.0, b.center().y), Align2::LEFT_CENTER, name, if on { bold(15.0) } else { text(15.0) }, col);
            if resp.clicked() && !on {
                self.page = page;
                self.turned = Instant::now();
                self.parts = parts::look(&self.root, &self.machine, &self.pack);
                self.mods = mods::look(&self.root);
                self.versions = versions::look(&self.root, &self.pack);
                if page == Page::Saves {
                    self.find_saves(ui.ctx());
                }
            }
        }
        let b = Rect::from_min_size(pos2(r.left() + 12.0, r.bottom() - 120.0), vec2(RAIL - 24.0, 42.0));
        let resp = ui.interact(b, Id::unique("donate"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(DONATE);
        let lit = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
        ui.painter().rect(b, 9.0, CORAL.gamma_multiply(0.20 * lit), Stroke::new(1.0, if resp.has_focus() { PALM } else { mix(LINE, CORAL, lit) }), StrokeKind::Inside);
        ui.painter().text(pos2(b.left() + 14.0, b.center().y), Align2::LEFT_CENTER, "\u{EB52}", icon(16.0), CORAL);
        ui.painter().text(pos2(b.left() + 44.0, b.center().y), Align2::LEFT_CENTER, tr("Wesprzyj projekt", "Donate"), text(15.0), IVORY);
        if resp.clicked() {
            game::open(std::path::Path::new(DONATE));
        }
        let foot = pos2(r.left() + 24.0, r.bottom() - 22.0);
        say(ui.painter(), foot, Align2::LEFT_BOTTOM, &self.version, text(12.0), HAZE.gamma_multiply(0.8));
        if self.in_game() {
            ui.painter().circle_filled(pos2(foot.x + 4.0, foot.y - 30.0), 4.0, PALM);
            say(ui.painter(), pos2(foot.x + 16.0, foot.y - 22.0), Align2::LEFT_BOTTOM, tr("Gra działa", "Game running"), text(13.0), IVORY);
        }
    }

    fn toast(&self, ui: &Ui, full: Rect) {
        let Some((words, col, _)) = &self.note else { return };
        let g = ui.painter().layout(words.clone(), text(14.0), IVORY, 620.0);
        let b = Rect::from_center_size(pos2(full.left() + RAIL + (full.width() - RAIL) / 2.0, full.top() + 34.0 + g.size().y / 2.0), g.size() + vec2(44.0, 22.0));
        let p = ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique("note")));
        p.rect(b, 10.0, LIFT, Stroke::new(1.0, *col), StrokeKind::Inside);
        p.circle_filled(pos2(b.left() + 17.0, b.center().y), 4.0, *col);
        p.galley(b.min + vec2(30.0, 11.0), g, IVORY);
    }

    // ---- start page -----------------------------------------------------

    fn play_page(&mut self, ui: &mut Ui, full: Rect) {
        self.coast.draw(ui.painter(), full, self.time);
        shade(ui.painter(), full);
        let x = full.left() + RAIL + 44.0;
        let p = ui.painter().clone();
        spaced(&p, pos2(x - 5.0, full.bottom() - 408.0), "FORTUNA", poster(116.0), IVORY, 5.0);

        let (head, sub, col) = if let Some(r) = &self.running {
            let s = r.since.elapsed().as_secs();
            (format!("{} {}", tr("W grze od", "Playing for"), clock(s)), tr("Ustawienia zmienisz w grze klawiszem F10, panel wydajności pokaże F9.", "F10 opens the settings in the game, F9 shows the performance panel.").to_owned(), PALM)
        } else if self.foreign {
            (tr("Gra już działa", "The game is already running").into(), tr("Została uruchomiona poza Fortuną. Zamknij ją, żeby zagrać stąd.", "It was started outside Fortuna. Close it to play from here.").into(), PALM)
        } else if let Some(e) = self.ended.as_ref().filter(|e| e.code != Some(0) && !e.stopped) {
            (format!("{}{}", tr("Gra zamknęła się z błędem", "The game closed with an error"), e.code.map_or(String::new(), |c| format!(" ({:#X})", c as u32))), if polish() { format!("Po {} gry. Log mówi, co się stało.", clock(e.played.as_secs())) } else { format!("After {} of play. The log says what happened.", clock(e.played.as_secs())) }, CORAL)
        } else if let Some(s) = &self.preparing {
            let (words, _) = far(s);
            (tr("Przygotowuję shadery", "Preparing the shaders").into(), words, PALM)
        } else if self.held() {
            (tr("Przygotowuję składniki", "Getting things ready").into(), tr("Postęp widać na stronie Składniki.", "The Components page shows how far it is.").into(), PALM)
        } else if self.lacking() {
            (tr("Brakuje kilku składników", "Some components are missing").into(), tr("Fortuna je doda. Potem wskażesz swoją grę.", "Fortuna will add them. Then you choose your game.").into(), SUN)
        } else if self.cfg.game_exe.is_empty() {
            (tr("Wskaż grę, żeby zacząć", "Choose the game to begin").into(), tr("Potrzebny jest plik game_scarlett_master.exe.", "The file game_scarlett_master.exe is needed.").into(), SUN)
        } else if self.machine.lends_too_little() {
            (tr("Za mały plik wymiany Windows", "The Windows page file is too small").into(), tr("Gra może się wywalić mimo wolnego RAM-u. Potrzeba co najmniej 12 GB.", "The game can crash even with RAM free. It needs at least 12 GB.").into(), SUN)
        } else if self.machine.paging_waits() {
            (tr("Uruchom Windows ponownie", "Restart Windows").into(), tr("Dopiero wtedy zadziała nowy plik wymiany.", "Only then does the new page file work.").into(), SUN)
        } else {
            (self.summary(), self.history(), IVORY)
        };
        say(&p, pos2(x, full.bottom() - 262.0), Align2::LEFT_TOP, &head, bold(19.0), col);
        say(&p, pos2(x, full.bottom() - 234.0), Align2::LEFT_TOP, &sub, text(14.5), HAZE);

        if let Some(s) = self.preparing.as_ref().filter(|_| !self.in_game()) {
            bar(&p, Rect::from_min_size(pos2(x, full.bottom() - 205.0), vec2(560.0, 7.0)), far(s).1);
        }
        if self.server.is_some() && self.cfg.reports.is_empty() {
            self.ask(ui, full);
        } else if !self.later && !self.in_game() {
            self.news(ui, full);
        }
        let b = Rect::from_min_size(pos2(x, full.bottom() - 186.0), vec2(272.0, 68.0));
        let ctx = ui.ctx().clone();
        if !self.in_game() && (self.lacking() || self.held()) {
            if loud(ui, b, tr("PRZYGOTUJ", "GET READY"), "\u{E896}", self.work.is_none()).clicked() {
                self.page = Page::Parts;
                self.turned = Instant::now();
                self.bring(self.to_bring(), &ctx);
            }
        } else if self.cfg.game_exe.is_empty() {
            if loud(ui, b, tr("WSKAŻ GRĘ", "CHOOSE GAME"), "\u{E8B7}", true).clicked() {
                self.choose_game();
            }
        } else if loud(ui, b, if updates::job(&self.update).loading { tr("AKTUALIZUJĘ", "UPDATING") } else if self.in_game() { tr("W GRZE", "IN GAME") } else if self.preparing.is_some() { tr("GRAJ JUŻ", "PLAY NOW") } else { tr("GRAJ", "PLAY") }, "\u{E768}", !self.in_game() && !updates::job(&self.update).loading).clicked() {
            self.play(&ctx);
        }

        let side = Rect::from_min_size(pos2(b.right() + 20.0, b.top() + 17.0), vec2(520.0, 36.0));
        ui.scope_builder(UiBuilder::new().max_rect(side).layout(Layout::left_to_right(Align::Center)), |ui| {
            if self.running.is_some() {
                let armed = self.killing.is_some();
                if button(ui, "\u{E71A}", if armed { tr("Na pewno? Niezapisany postęp przepadnie", "Sure? Unsaved progress will be lost") } else { tr("Zakończ grę", "End the game") }, if armed { CORAL } else { IVORY }).clicked() {
                    if armed {
                        self.running.as_mut().unwrap().kill();
                    } else {
                        self.killing = Some(Instant::now());
                    }
                }
            } else if let (Some(s), false) = (&self.preparing, self.in_game()) {
                if button(ui, "\u{E711}", tr("Przerwij", "Stop"), IVORY).clicked() {
                    s.stop();
                }
                if s.then_play {
                    ui.label(RichText::new(tr("Gra ruszy sama, gdy skończę.", "The game starts by itself afterwards.")).font(text(14.0)).color(HAZE));
                }
            } else if !self.in_game() {
                let names = ["Series X".to_owned(), "Series S".to_owned()];
                let now = usize::from(self.cfg.console == "series-s");
                if let Some(i) = segments(ui, Id::unique("console"), Some(now), &names) {
                    self.cfg.console = ["series-x", "series-s"][i].into();
                    self.save_config();
                }
                if self.machine.lends_too_little() && button(ui, "\u{E713}", tr("Ustaw plik wymiany", "Set the page file"), IVORY).clicked() {
                    self.set_paging(&ctx);
                }
            }
            if let Some(log) = self.ended.as_ref().filter(|e| e.code != Some(0)).map(|e| e.log.clone()) {
                if button(ui, "\u{E7C3}", tr("Otwórz log", "Open the log"), IVORY).clicked() {
                    game::open(&log);
                }
            }
        });

        // What the game will run with, in one line along the bottom.
        let facts = self.facts();
        let y = full.bottom() - 46.0;
        p.hline(x..=full.right() - 40.0, y - 26.0, Stroke::new(1.0, Color32::from_white_alpha(26)));
        let mut at = x;
        for (name, v) in facts {
            let a = say(&p, pos2(at, y - 12.0), Align2::LEFT_TOP, name, text(12.0), HAZE);
            let b = say(&p, pos2(at, y + 4.0), Align2::LEFT_TOP, &v, bold(14.5), IVORY);
            at = a.right().max(b.right()) + 34.0;
        }
    }

    fn summary(&self) -> String {
        if self.cfg.console == "series-s" { tr("Tryb Series S: lżejszy, dla słabszych kart", "Series S mode: lighter, for weaker cards") } else { tr("Tryb Series X: pełna jakość", "Series X mode: full quality") }.into()
    }

    fn history(&self) -> String {
        match (self.cfg.last_played, self.cfg.played_s) {
            (0, _) if self.root.join("cache").join("pipelines").is_dir() => tr("Wszystko gotowe. F10 otwiera ustawienia w grze, F9 panel wydajności.", "All set. F10 opens the settings in the game, F9 the performance panel.").into(),
            (0, _) => tr("Pierwsze uruchomienie trwa dłużej, bo gra przygotowuje shadery.", "The first start takes longer while the game prepares its shaders.").into(),
            (at, s) => {
                let days = game::now().saturating_sub(at) / 86400;
                let when = match days { 0 => tr("w ciągu ostatniej doby", "within the last day").to_owned(), 1 => tr("wczoraj", "yesterday").into(), n if polish() => format!("{n} dni temu"), n => format!("{n} days ago") };
                if polish() { format!("Ostatnio grane {when}, łącznie {}.", clock(s)) } else { format!("Last played {when}, {} in all.", clock(s)) }
            }
        }
    }

    fn facts(&self) -> Vec<(&'static str, String)> {
        let size = self.cfg.size(self.machine.native()).unwrap_or_else(|| tr("z gry", "the game's own").into());
        let (mut up, mode, mut fg) = (self.now("upscaler"), self.now("upscaler_mode"), self.now("frame_generation"));
        if self.cfg.resolution == game::AS_CONSOLE {
            (up, fg) = ("off".into(), "off".into());
        }
        let mut f = vec![(tr("Karta", "Card"), self.machine.card.replace("AMD Radeon ", "").replace("NVIDIA GeForce ", "")), (tr("Obraz", "Picture"), size.replace('x', " × "))];
        f.push((tr("Skalowanie", "Upscaling"), match up.as_str() {
            "default" | "off" => tr("z gry", "the game's own").into(),
            _ if mode == "default" => value("upscaler", &up),
            _ => format!("{} {}", value("upscaler", &up), value("upscaler_mode", &mode).to_lowercase()),
        }));
        f.push((tr("Generowanie klatek", "Frame generation"), if fg == "default" || fg == "off" { tr("wyłączone", "off").into() } else { fg }));
        f
    }

    fn choose_game(&mut self) {
        if let Some(p) = game::pick_game() {
            self.cfg.game_exe = p;
            self.save_config();
            self.tell(tr("Zapisano miejsce gry", "Game location saved"), PALM);
        }
    }

    // ---- settings pages --------------------------------------------------

    /// The name of the page and its tabs, which stay while the rest scrolls.
    fn heading(&mut self, ui: &mut Ui) {
        let (_, _, pl, en) = PAGES[self.page as usize];
        let about = match self.page {
            Page::Picture => tr("Rozmiar, skalowanie i to, jak wygląda świat.", "Size, upscaling and how the world looks."),
            Page::Speed => tr("Co odciąża kartę i procesor.", "What takes load off the card and the processor."),
            Page::Controls => tr("Pad, mysz i klawiatura oraz kamera.", "Controller, mouse, keyboard and camera."),
            Page::Expert => tr("Ukryte ustawienia samej gry. Nie każde działa na PC, a niektóre potrafią ją wywrócić. Zmieniaj po jednym.", "Hidden settings of the game itself. Not all work on PC and some can crash it. Change one at a time."),
            Page::Saves => tr("Twoje postępy w grze i save'y z innych launcherów na tym komputerze.", "Your progress, and the saves other launchers on this PC have."),
            Page::Bench => tr("Gra sama przelatuje przez stałe miejsca na mapie i mierzy FPS w każdym z nich.", "The game flies through fixed places of the map by itself and measures the FPS of each."),
            Page::Mods => tr("Mody i trainery, które wczytują się razem z grą.", "Mods and trainers that load together with the game."),
            Page::Parts => tr("Co jest na tym komputerze, a czego brakuje, żeby grać.", "What this PC has and what it still needs to play."),
            _ => tr("Gra, foldery i sama Fortuna.", "The game, its folders and Fortuna itself."),
        };
        let title = tr(pl, en);
        ui.label(RichText::new(title).font(poster(38.0)).color(IVORY));
        ui.label(RichText::new(about).font(text(14.5)).color(HAZE));
        if self.in_game() && matches!(self.page, Page::Saves | Page::Mods) {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Gra działa. Zamknij ją, żeby coś tu zmienić.", "The game is running. Close it to change anything here.")).font(text(13.5)).color(SUN));
        } else if self.in_game() && self.page != Page::Bench {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Gra działa, więc zmiany stąd wejdą przy następnym uruchomieniu. W trakcie gry użyj F10.", "The game is running, so changes made here apply at its next start. Use F10 while playing.")).font(text(13.5)).color(SUN));
        }
        ui.add_space(14.0);
        if self.page == Page::Expert {
            self.search_row(ui);
            ui.add_space(12.0);
        }
        let names: Vec<&str> = tabs(self.page).iter().map(|t| tr(t.0, t.1)).collect();
        if names.is_empty() {
            return;
        }
        let searching = self.page == Page::Expert && !self.search.trim().is_empty();
        let at = &mut self.tab[self.page as usize];
        *at = (*at).min(names.len() - 1);
        if let Some(i) = tab_row(ui, (!searching).then_some(*at), &names) {
            *at = i;
            self.search.clear();
            self.turned = Instant::now();
        }
        ui.add_space(16.0);
    }

    fn part(&self) -> usize {
        self.tab[self.page as usize]
    }

    fn group(&mut self, ui: &mut Ui, title: &str, keys: &[&str]) {
        let keys: Vec<String> = keys.iter().filter(|k| self.fits(k)).map(|k| (*k).to_owned()).collect();
        if keys.is_empty() {
            return;
        }
        section(ui, title);
        for k in keys {
            self.option(ui, &k);
        }
        ui.add_space(20.0);
    }

    fn options(&mut self, ui: &mut Ui, keys: &[&str]) {
        for k in keys {
            if self.fits(k) {
                self.option(ui, k);
            }
        }
    }

    /// Whether the option does anything on this card.
    fn fits(&self, key: &str) -> bool {
        if NVIDIA_ONLY.contains(&key) {
            return self.machine.nvidia();
        }
        if key.starts_with("hdr_") && !matches!(self.now("hdr").as_str(), "on") {
            return false;
        }
        self.opt(key).is_some()
    }

    fn names(&self, o: &Opt) -> (String, String) {
        let ours = WORDS.iter().find(|w| w.0 == o.key);
        if !polish() {
            let label = match o.key.as_str() {
                "upscaler_mode" => "Upscaling quality",
                "hdr" => "HDR",
                "rain_fix" => "Rain fix",
                "panel_scale" => "Performance panel size",
                "perf_alerts" => "Performance hints",
                "scaling_mode" => "Game render scale",
                "sync_interval" => "Screen sync",
                _ => &o.label,
            };
            return (label.to_owned(), ours.map_or_else(|| if o.about.contains("no reader") { "Probably does nothing on PC.".to_owned() } else { o.about.clone() }, |w| w.3.to_owned()));
        }
        let label = ours.map(|w| w.1).filter(|s| !s.is_empty()).map(str::to_owned);
        (
            label.or_else(|| o.label_pl.clone()).unwrap_or_else(|| o.label.clone()),
            ours.map(|w| w.2.to_owned()).or_else(|| o.about_pl.clone()).unwrap_or_default(),
        )
    }

    fn option(&mut self, ui: &mut Ui, key: &str) {
        let now = self.now(key);
        let rtx = if key == "frame_generator" { self.machine.nvidia() } else { self.machine.rtx() };
        let Some(o) = self.opt(key) else { return };
        let (mut label, mut about) = self.names(o);
        if key == "anti_lag" {
            label = if self.machine.anti_lag_2() { "Anti-Lag 2" } else { "Anti-Lag" }.to_owned();
        }
        if o.when == "start" && !self.in_game() {
            about.push_str(if about.is_empty() { tr("Wchodzi po uruchomieniu gry.", "Takes effect when the game starts.") } else { tr(" Wchodzi po uruchomieniu gry.", " Takes effect when the game starts.") });
        }
        let choices: Vec<String> = std::iter::once("default".to_owned()).chain(o.choices.iter().filter(|c| rtx || *c != "dlss").cloned()).collect();
        let names: Vec<String> = choices.iter().map(|c| value(key, c)).collect();
        let at = choices.iter().position(|c| *c == now);
        if let Some(i) = row(ui, key, &label, &about, now != "default", at, &value(key, &now), &names) {
            let v = choices[i].clone();
            if self.set(&[(key.to_owned(), v)]) {
                self.undo.clear();
            }
        }
    }

    fn presets(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr("Jednym kliknięciem ustawia skaler, klatki i szczegóły. Resztę zmienisz w zakładkach obok.", "One click sets the upscaler, frames and detail. Change the rest in the other tabs.")).font(text(14.0)).color(HAZE));
        ui.add_space(10.0);
        let w = (ui.available_width() - 36.0) / 4.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (rtx, rtx_frames) = (self.machine.rtx(), self.machine.rtx_frames());
            for (i, (name, about, list)) in PRESETS.iter().enumerate() {
                let list: Vec<(&str, &str)> = list.iter().map(|&(k, v)| (k, if v == "fsr" && if k == "upscaler" { rtx } else { rtx_frames } { "dlss" } else { v })).collect();
                let like_console = PS5_PRO.iter().all(|(k, v)| self.now(k) == *v);
                let on = list.iter().all(|(k, v)| self.now(k) == *v) && like_console == (i == CONSOLE);
                let (r, resp) = ui.allocate_exact_size(vec2(w, 92.0), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                let edge = if on { PALM } else if resp.hovered() || resp.has_focus() { HAZE } else { LINE };
                ui.painter().rect(r, 12.0, if resp.hovered() { LIFT } else { DEEP }, Stroke::new(if on { 2.0 } else { 1.0 }, edge), StrokeKind::Inside);
                let p = ui.painter().with_clip_rect(r);
                p.text(r.min + vec2(16.0, 14.0), Align2::LEFT_TOP, tr(name[0], name[1]), bold(16.0), IVORY);
                let g = p.layout(if rtx { tr(about[0], about[1]).replace("FSR", "DLSS") } else { tr(about[0], about[1]).to_owned() }, text(12.5), HAZE, w - 30.0);
                p.galley(r.min + vec2(16.0, 37.0), g, HAZE);
                if on {
                    p.text(pos2(r.right() - 16.0, r.top() + 24.0), Align2::RIGHT_CENTER, "\u{E73E}", icon(15.0), PALM);
                }
                if resp.clicked() && !on {
                    let mut new: Vec<_> = list.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
                    if i == CONSOLE {
                        new.extend(PS5_PRO.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
                    } else if like_console {
                        new.extend(PS5_PRO.iter().map(|(k, _)| ((*k).to_owned(), "default".to_owned())));
                    }
                    let before: Vec<_> = new.iter().map(|(k, _)| (k.clone(), self.now(k))).collect();
                    if self.set(&new) {
                        self.undo = before;
                        self.tell(format!("{} {}", tr("Włączono zestaw", "Preset on:"), tr(PRESETS[i].0[0], PRESETS[i].0[1])), PALM);
                    }
                }
            }
        });
        if !self.undo.is_empty() {
            ui.add_space(8.0);
            if button(ui, "\u{E7A7}", tr("Przywróć poprzednie ustawienia", "Bring back the previous settings"), IVORY).clicked() {
                let back = std::mem::take(&mut self.undo);
                if self.set(&back) {
                    self.tell(tr("Przywrócono poprzednie ustawienia", "The previous settings are back"), PALM);
                }
            }
        }
        ui.add_space(22.0);
    }

    /// A row for a choice the launcher itself keeps.
    fn own(&mut self, ui: &mut Ui, key: &str, label: &str, about: &str, choices: &[(&str, &str)], get: fn(&mut Config) -> &mut String) {
        let now = get(&mut self.cfg).clone();
        let first = get(&mut Config::default()).clone();
        let names: Vec<String> = choices.iter().map(|c| c.1.to_owned()).collect();
        let at = choices.iter().position(|c| c.0 == now);
        let shown = at.map_or(now.clone(), |i| names[i].clone());
        if let Some(i) = row(ui, key, label, about, now != first, at, &shown, &names) {
            *get(&mut self.cfg) = choices[i].0.to_owned();
            self.save_config();
        }
    }

    fn budget(&mut self, ui: &mut Ui, key: &str, label: &str, about: &str, sizes: &[u32], get: fn(&mut Config) -> &mut u32) {
        let now = *get(&mut self.cfg);
        let names: Vec<String> = sizes.iter().map(|&m| if m == 0 { "Auto".into() } else { format!("{m} MB") }).collect();
        if let Some(i) = row(ui, key, label, about, now != 0, sizes.iter().position(|&m| m == now), &format!("{now} MB"), &names) {
            *get(&mut self.cfg) = sizes[i];
            self.save_config();
        }
    }

    fn picture_page(&mut self, ui: &mut Ui) {
        match self.part() {
            0 => self.presets(ui),
            1 => {
                let native = self.machine.native();
                let auto = native.as_ref().map_or("Auto".to_owned(), |n| format!("Auto ({n})"));
                let console = format!("{} ({})", tr("Jak na konsoli", "Native console"), self.cfg.console_size());
                let mut sizes = vec![("", auto.as_str()), (game::AS_CONSOLE, console.as_str())];
                sizes.extend(game::SIZES.iter().map(|s| (*s, *s)));
                self.own(ui, "size", tr("Rozdzielczość", "Resolution"), tr("Auto bierze rozmiar ekranu. „Jak na konsoli” bierze rozmiar i skaler samej gry: 4K w Series X, 1080p w Series S. FSR i generowanie klatek wtedy nie działają.", "Auto takes the size of your screen. Native console takes the game's own size and upscaler: 4K on Series X, 1080p on Series S. FSR and frame generation are off then."), &sizes, |c| &mut c.resolution);
                self.options(ui, SCREEN);
            }
            2 => {
                self.group(ui, tr("Skalowanie", "Upscaling"), UPSCALING);
                self.group(ui, tr("Klatki", "Frames"), FRAMES);
            }
            _ => self.options(ui, EFFECTS),
        }
    }

    fn far_row(&mut self, ui: &mut Ui) {
        let at = FAR.iter().position(|l| l.iter().all(|(k, v)| self.now(k) == *v));
        let names = [tr("Z gry", "In-game"), tr("Ładniej", "Better"), tr("Dalej", "Farther"), tr("Najdalej", "Farthest")].map(str::to_owned);
        if let Some(i) = row(ui, "far", tr("Obraz w oddali", "Distant detail"), tr("Ładniej: ostrzejsze odległe drzewa, prawie za darmo. Dalej i Najdalej: pełne modele z większej odległości, zwykle 1-5 klatek mniej.", "Better: sharper distant trees, almost free. Farther and Farthest: full models from farther away, usually 1-5 fps less."), at != Some(0), at, tr("Własne", "Custom"), &names) {
            let list: Vec<(String, String)> = FAR[i].iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
            if self.set(&list) {
                self.undo.clear();
            }
        }
    }

    fn speed_page(&mut self, ui: &mut Ui) {
        match self.part() {
            0 => {
                self.far_row(ui);
                self.options(ui, WORLD);
            }
            1 => {
                self.own(ui, "shadows", tr("Cienie z siatek", "Mesh shadows"), tr("Dalekie wyłączone: szybciej, ale część odległych cieni znika. Bez cieni: najszybciej i najbrzydziej.", "No distant: faster, but some far shadows vanish. None: fastest and ugliest."), &[("0", tr("Wszystkie", "All")), ("far", tr("Bez dalekich", "No distant")), ("1", tr("Bez cieni", "None"))], |c| &mut c.shadows);
                self.own(ui, "aniso", tr("Filtrowanie anizotropowe", "Anisotropic filtering"), tr("Ostrość tekstur oglądanych pod kątem, na przykład jezdni.", "Sharpness of textures seen at an angle, such as the road."), &[("", tr("Z gry", "In-game")), ("4", "4x"), ("8", "8x"), ("16", "16x")], |c| &mut c.anisotropy);
                if self.machine.amd() {
                    self.own(ui, "fastfp", tr("Szybsze obliczenia shaderów AMD", "Faster AMD shader maths"), tr("Bezpieczny skrót dla kart AMD, trochę więcej klatek. Zmiana przygotowuje shadery od nowa.", "A safe shortcut for AMD cards, a few more frames. Changing it prepares the shaders again."), &[("0", tr("Wył.", "Off")), ("safe", tr("Wł.", "On"))], |c| &mut c.amd_fast_fp);
                }
            }
            2 => {
                let about = if self.machine.vram_gb > 0.0 && self.machine.vram_gb < 6.6 {
                    tr("Twoja karta ma 6 GB: wybierz 3000 MB, inaczej wczytywanie może się nie skończyć.", "Your card has 6 GB: choose 3000 MB, or loading may never finish.")
                } else {
                    tr("Ile pamięci gra ma na tekstury i modele. Na kartach 6 GB wybierz 3000 MB.", "Memory for textures and models. Choose 3000 MB on 6 GB cards.")
                };
                self.budget(ui, "stream", tr("Limit wczytywania", "Streaming limit"), about, &[0, 2400, 3000, 4500, 6000, 8000], |c| &mut c.stream_budget);
                self.budget(ui, "card", tr("Limit całej karty", "Whole card limit"), tr("Gra będzie udawać, że karta ma tyle pamięci. Przydatne, gdy w tle działa coś jeszcze.", "The game will act as if the card had this much memory. Useful when something else runs beside it."), &[0, 6000, 8000, 10000, 12000, 16000], |c| &mut c.card_budget);
            }
            4 => self.shader_tab(ui),
            _ => {
                self.group(ui, tr("Opóźnienie", "Input lag"), LATENCY);
                self.group(ui, tr("Panel w grze", "In-game panel"), PANEL);
            }
        }
    }

    fn shader_tab(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        section(ui, tr("Przygotowanie przed grą", "Preparing before the game"));
        if let Some(s) = &self.preparing {
            let (words, part) = far(s);
            ui.label(RichText::new(words).font(bold(15.0)).color(IVORY));
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            bar(ui.painter(), r, part);
            ui.add_space(12.0);
            if button(ui, "\u{E711}", tr("Przerwij", "Stop"), IVORY).clicked() {
                s.stop();
            }
            ui.add_space(8.0);
        } else {
            let (words, col) = if self.ready() {
                (tr("Shadery są gotowe dla tej wersji i tych ustawień.", "The shaders are ready for this version and these settings."), PALM)
            } else {
                (tr("Gra robi shadery w trakcie i wtedy potrafi przyciąć. Możesz zrobić je teraz, kiedy nie grasz.", "The game makes shaders as you play, which can stutter. You can have them made now instead."), HAZE)
            };
            ui.label(RichText::new(words).font(text(14.0)).color(col));
            ui.add_space(8.0);
            if button(ui, "\u{E945}", if self.ready() { tr("Przygotuj jeszcze raz", "Prepare again") } else { tr("Przygotuj teraz", "Prepare now") }, SUN).clicked() {
                self.prepare(false, &ctx);
            }
            ui.add_space(8.0);
        }
        let names = [tr("Wył.", "Off").to_owned(), tr("Wł.", "On").to_owned()];
        if let Some(i) = row(ui, "prepare-first", tr("Zawsze przed grą", "Always before the game"), tr("Po kliknięciu Graj najpierw robi brakujące shadery, potem startuje gra. Tylko po zmianie wersji albo ustawień.", "After Play, missing shaders are made first and then the game starts. Only after a new version or setting."), self.cfg.prepare_first, Some(usize::from(self.cfg.prepare_first)), "", &names) {
            self.cfg.prepare_first = i == 1;
            self.save_config();
        }
        if self.preparing.is_none() {
            self.own(ui, "prepare", tr("Ile przygotować", "How much to prepare"), tr("Szybko: tłumaczy wszystkie shadery, zwykle kilka minut. Dokładnie i Wszystko: dodatkowo kompiluje je sterownik karty, co na AMD może zająć godzinę lub dłużej.", "Quick: translates every shader, usually a few minutes. Thorough and All: the card's driver compiles them too, which can take an hour or more on AMD."), &[("fast", tr("Szybko", "Quick")), ("balanced", tr("Dokładnie", "Thorough")), ("full", tr("Wszystko", "All"))], |c| &mut c.prepare);
            ui.add_space(22.0);
            section(ui, "Mesh shaders");
            self.own(ui, "mesh", "Mesh shaders", tr("Auto używa ich, jeśli karta je ma (RX 6000, RTX 2000 i nowsze). Wył. rysuje bez nich, jak na RX 5000: do porównania, zwykle wolniej. Zmiana wymaga innych shaderów.", "Auto uses them if the card has them (RX 6000, RTX 2000 and newer). Off draws without them, as on an RX 5000: for comparing, usually slower. Changing this needs other shaders."), &[("", "Auto"), ("0", tr("Wył.", "Off"))], |c| &mut c.mesh);
        }
    }

    fn search_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut self.search).font(text(15.0)).hint_text(tr("Szukaj, na przykład cienie albo woda", "Search, for example shadows or water")).desired_width(380.0).margin(vec2(12.0, 8.0)));
            let off: Vec<(String, String)> = self.table.iter().filter(|o| o.page == "untested" && self.now(&o.key) != "default").map(|o| (o.key.clone(), self.now(&o.key))).collect();
            if !off.is_empty() && button(ui, "\u{E7A7}", &format!("{} ({})", tr("Przywróć domyślne", "Back to defaults"), off.len()), IVORY).clicked() {
                let clear: Vec<_> = off.iter().map(|(k, _)| (k.clone(), "default".to_owned())).collect();
                if self.set(&clear) {
                    self.undo = off;
                    self.tell(tr("Ustawienia zaawansowane są znów domyślne", "Advanced settings are back to their defaults"), PALM);
                }
            }
        });
    }

    fn expert_page(&mut self, ui: &mut Ui) {
        let want = plain(&self.search);
        let part = self.part();
        let keys: Vec<String> = self
            .table
            .iter()
            .filter(|o| o.page == "untested")
            .filter(|o| if want.is_empty() { kind(&o.key) == part } else { plain(&self.names(o).0).contains(&want) || plain(&o.label).contains(&want) || o.key.contains(&want) })
            .map(|o| o.key.clone())
            .collect();
        if keys.is_empty() {
            ui.label(RichText::new(tr("Nic takiego tu nie ma. Spróbuj krótszego słowa.", "Nothing like that here. Try a shorter word.")).font(text(14.5)).color(HAZE));
        }
        // Changed ones first: they are what one comes back for.
        let (set, rest): (Vec<_>, Vec<_>) = keys.into_iter().partition(|k| self.now(k) != "default");
        let any = !set.is_empty();
        for (title, list) in [(tr("Zmienione", "Changed"), set), (tr("Pozostałe", "The rest"), rest)] {
            if !list.is_empty() {
                if any || !want.is_empty() {
                    section(ui, title);
                }
                for k in list {
                    self.option(ui, &k);
                }
                ui.add_space(20.0);
            }
        }
    }

    fn system_page(&mut self, ui: &mut Ui) {
        match self.part() {
            0 => {
                section(ui, tr("Gra", "Game"));
                let found = std::path::Path::new(&self.cfg.game_exe).is_file();
                ui.label(RichText::new(if self.cfg.game_exe.is_empty() { tr("Nie wskazano", "Not chosen") } else { &self.cfg.game_exe }).font(text(14.5)).color(if found { IVORY } else { CORAL }));
                if !found && !self.cfg.game_exe.is_empty() {
                    ui.label(RichText::new(tr("Tego pliku już tam nie ma.", "That file is no longer there.")).font(text(13.5)).color(CORAL));
                }
                ui.add_space(8.0);
                if button(ui, "\u{E8B7}", tr("Wskaż plik gry", "Choose the game file"), IVORY).clicked() {
                    self.choose_game();
                }
                ui.add_space(22.0);
                section(ui, tr("Foldery", "Folders"));
                ui.horizontal(|ui| {
                    for (glyph, name, dir) in [("\u{E7C3}", tr("Logi", "Logs"), "logs"), ("\u{E74E}", tr("Zapisy i ustawienia", "Saves and settings"), "data"), ("\u{E8B7}", tr("Folder gry", "Game folder"), "")] {
                        if button(ui, glyph, name, IVORY).clicked() {
                            game::open(&self.root.join(dir));
                        }
                    }
                });
                ui.add_space(22.0);
                section(ui, tr("Diagnostyka", "Diagnostics"));
                let names = [tr("Wył.", "Off").to_owned(), tr("Wł.", "On").to_owned()];
                if let Some(i) = row(ui, "debug", tr("Tryb diagnostyczny", "Diagnostic mode"), tr("Zapisuje, co robiła karta przed awarią. Gra działa wtedy dużo wolniej.", "Records what the card was doing before a crash. The game runs much slower."), self.cfg.debug, Some(usize::from(self.cfg.debug)), "", &names) {
                    self.cfg.debug = i == 1;
                    self.save_config();
                }
            }
            1 => self.versions_tab(ui),
            2 => {
                self.own(ui, "language", "Język / Language", tr("Auto bierze język systemu Windows.", "Auto takes the language of Windows."), &[("", "Auto"), ("pl", "Polski"), ("en", "English")], |c| &mut c.language);
                lang::choose(&self.cfg.language);
                self.own(ui, "after", tr("Okno po uruchomieniu gry", "Window after starting the game"), tr("Zwinięte wróci samo, gdy skończysz grać.", "Minimised, it comes back by itself when you stop playing."), &[("minimize", tr("Zwiń", "Minimise")), ("stay", tr("Zostaw", "Keep")), ("close", tr("Zamknij", "Close"))], |c| &mut c.after_start);
                if self.server.is_some() {
                    if updates::wanted() {
                        self.own(ui, "updates", tr("Aktualizacje", "Updates"), tr("Przy starcie Fortuna pyta serwer autora o nową wersję. Pobiera ją dopiero, gdy klikniesz.", "At its start Fortuna asks the maker's server for a new version. It downloads one only when you click."), &[("0", tr("Nie szukaj", "Do not look")), ("1", tr("Szukaj", "Look"))], |c| &mut c.updates);
                    }
                    self.reports_part(ui);
                }
            }
            _ => {
                let m = &self.machine;
                for (k, v) in [
                    (tr("Karta", "Card"), format!("{}, {:.0} GB", m.card, m.vram_gb)),
                    (tr("Procesor", "Processor"), m.cpu.clone()),
                    (tr("Pamięć", "Memory"), format!("{:.0} GB", m.ram_gb)),
                    (tr("Plik wymiany", "Page file"), format!("{:.0} GB{}", (m.lends_gb - m.ram_gb).max(0.0), if m.lends_too_little() { tr(", za mało dla gry", ", too little for the game") } else if m.paging_waits() { tr(", nowy rozmiar po restarcie Windows", ", new size after restarting Windows") } else if m.paging.is_none() { tr(", rozmiar dobiera Windows", ", sized by Windows") } else { "" })),
                    (tr("Ekran", "Screen"), format!("{} × {}, {} Hz", m.screen.0, m.screen.1, m.screen.2)),
                    (tr("Wersja gry na PC", "PC build"), self.version.clone()),
                ] {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(150.0, 26.0), Sense::hover());
                        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, k, text(14.5), HAZE);
                        ui.label(RichText::new(v).font(text(14.5)).color(IVORY));
                    });
                }
                if m.lends_too_little() {
                    let (least, most) = m.page_wish();
                    ui.add_space(18.0);
                    section(ui, tr("Plik wymiany", "Page file"));
                    let how = if polish() {
                        format!("Fortuna ustawi od {least} do {most} MB, a Windows zapyta o zgodę. Potem uruchom Windows ponownie.\n\nRęcznie: otwórz okno Windows, zakładka Zaawansowane, Zmień. Odznacz automatyczne zarządzanie, wybierz Rozmiar niestandardowy, początkowy {least}, maksymalny {most}. Kliknij Ustaw i OK, uruchom Windows ponownie.")
                    } else {
                        format!("Fortuna sets {least} to {most} MB and Windows asks first. Then restart Windows.\n\nBy hand: open Windows' window, Advanced tab, Change. Untick the automatic size, choose Custom size, initial {least}, maximum {most}. Click Set and OK, restart Windows.")
                    };
                    ui.label(RichText::new(how).font(text(14.0)).color(HAZE));
                    ui.add_space(10.0);
                    let ctx = ui.ctx().clone();
                    ui.horizontal(|ui| {
                        if button(ui, "\u{E713}", tr("Ustaw za mnie", "Set it for me"), SUN).clicked() {
                            self.set_paging(&ctx);
                        }
                        if button(ui, "\u{E8A7}", tr("Otwórz okno Windows", "Open Windows' window"), IVORY).clicked() {
                            game::open_paging();
                        }
                    });
                }
            }
        }
    }
}

/// The launcher for another PC, made beside this one.
const FULL: &str = "Fortuna-pelna.exe";

fn megabytes(n: u64) -> String {
    if n < 1 << 20 { format!("{} KB", n.div_ceil(1 << 10)) } else { format!("{} MB", (n + (1 << 19)) >> 20) }
}

/// How far the shaders are, in words and as a part of one.
fn far(s: &shaders::Preparing) -> (String, f32) {
    let p = s.progress();
    if p.total == 0 {
        return (if polish() { format!("Przeglądam pliki gry: {}, znalezione shadery: {}", p.files, p.found) } else { format!("Looking through the game's files: {}, shaders found: {}", p.files, p.found) }, 0.0);
    }
    let part = (p.done as f32 / p.total as f32).min(1.0);
    let mut words = format!("{:.0}%  ·  {} {} {}", (part * 100.0).floor(), p.done, tr("z", "of"), p.total);
    if let Some(t) = s.left() {
        words += &format!("  ·  {} {}", tr("jeszcze ok.", "about"), clock(t.as_secs().max(1)));
        words += tr("", " left");
    }
    (words, part)
}

fn bar(p: &Painter, r: Rect, part: f32) {
    p.rect_filled(r, r.height() / 2.0, LIFT);
    ember(p, Rect::from_min_size(r.min, vec2((r.width() * part).max(r.height()), r.height())), r.height() / 2.0, 0.0);
}

/// How a component stands, at the end of its row.
enum End {
    Word(&'static str, Color32),
    Button(String),
}

impl App {
    /// Whether the game cannot start for want of something.
    fn lacking(&self) -> bool {
        self.parts.iter().any(|p| p.need == Need::Must && matches!(p.state, State::Missing(_) | State::Nowhere))
    }

    /// What this PC can use and can be brought.
    fn to_bring(&self) -> Vec<Part> {
        self.parts.iter().filter(|p| p.need != Need::Not && matches!(p.state, State::Missing(_))).cloned().collect()
    }

    /// Whether the game has to wait for what is being brought.
    fn held(&self) -> bool {
        self.work.is_some() && !(self.aside && matches!(self.now("upscaler").as_str(), "default" | "off" | "fsr" | "dittosr"))
    }

    fn bring(&mut self, list: Vec<Part>, ctx: &Context) {
        if self.work.is_none() && !list.is_empty() {
            self.aside = list.iter().all(|p| p.need != Need::Must);
            let ctx = ctx.clone();
            self.work = Some(parts::bring(self.root.clone(), list, self.pack.clone(), move || ctx.request_repaint()));
        }
    }

    fn parts_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let list = self.to_bring();
        let nowhere = self.parts.iter().any(|p| p.need == Need::Must && p.state == State::Nowhere);
        let bytes: u64 = list.iter().map(|p| if let State::Missing(n) = p.state { n } else { 0 }).sum();
        let get = if bytes > 0 { format!("{} ({})", tr("Uzupełnij wszystko", "Get everything"), megabytes(bytes)) } else { tr("Uzupełnij wszystko", "Get everything").into() };
        if let Some(w) = &self.work {
            let j = parts::state(w);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}: {}", tr("Przygotowuję", "Getting"), j.what)).font(bold(16.0)).color(IVORY));
                if j.total > 0 {
                    ui.label(RichText::new(format!("{} / {}", megabytes(j.done), megabytes(j.total))).font(text(14.0)).color(HAZE));
                }
            });
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            ui.painter().rect_filled(r, 4.0, LIFT);
            let part = if j.total == 0 { 0.0 } else { j.done as f32 / j.total as f32 };
            ember(ui.painter(), Rect::from_min_size(r.min, vec2((r.width() * part.min(1.0)).max(8.0), 8.0)), 4.0, 0.0);
            ui.add_space(12.0);
            if button(ui, "\u{E711}", tr("Przerwij", "Stop"), IVORY).clicked() {
                parts::stop(w);
            }
        } else {
            if nowhere {
                ui.label(RichText::new(tr("Ta Fortuna nie ma w środku naszej wersji.", "This Fortuna does not carry our build.")).font(bold(16.0)).color(CORAL));
                ui.label(RichText::new(tr("Na komputerze, na którym gra już działa, kliknij na dole tej strony „Zrób plik na drugi komputer” i przenieś tu Fortuna-pelna.exe.", "On the PC where the game already works, click \u{201c}Make the file for another PC\u{201d} at the bottom of this page and bring Fortuna-pelna.exe here.")).font(text(14.0)).color(HAZE));
                ui.add_space(10.0);
            } else if list.is_empty() {
                ui.label(RichText::new(tr("Wszystko na miejscu", "Everything is in place")).font(bold(16.0)).color(PALM));
            }
            if !list.is_empty() && button(ui, "\u{E896}", &get, SUN).clicked() {
                self.bring(list, &ctx);
            }
        }
        ui.add_space(14.0);

        let game = std::path::Path::new(&self.cfg.game_exe).is_file();
        let words = if game { self.cfg.game_exe.clone() } else { tr("Twoja kopia, plik game_scarlett_master.exe. Fortuna jej nie pobiera.", "Your own copy, the file game_scarlett_master.exe. Fortuna does not download it.").into() };
        if part_row(ui, tr("Gra", "The game"), &words, if game { End::Word(tr("Jest", "In place"), PALM) } else { End::Button(tr("Wskaż", "Choose").into()) }, true) {
            self.choose_game();
        }
        let short = self.machine.lends_too_little();
        let (words, end) = if short {
            (tr("Co najmniej 12 GB, inaczej gra może się wywalić. Windows zapyta o zgodę.", "At least 12 GB, or the game can crash. Windows will ask first."), End::Button(tr("Ustaw", "Set").into()))
        } else if self.machine.paging_waits() {
            (tr("Zadziała po ponownym uruchomieniu Windows.", "Works after Windows is restarted."), End::Word(tr("Czeka", "Waiting"), SUN))
        } else {
            (tr("Zapas pamięci dla gry na dysku.", "Room for the game's memory on the disk."), End::Word(tr("Jest", "In place"), PALM))
        };
        if part_row(ui, tr("Plik wymiany Windows", "Windows page file"), words, end, true) {
            self.set_paging(&ctx);
        }
        for p in self.parts.clone() {
            let end = match p.state {
                State::Here => End::Word(tr("Jest", "In place"), PALM),
                State::Nowhere => End::Word(tr("Brak", "Missing"), CORAL),
                State::Missing(0) => End::Button(tr("Dodaj", "Add").into()),
                State::Missing(n) => End::Button(format!("{} {}", tr("Pobierz", "Get"), megabytes(n))),
                State::Other => End::Button(format!("{} {}", tr("Zmień na", "Change to"), self.pack.version)),
            };
            let why = match (p.need, p.state) {
                (_, State::Other) => format!("{} {}.", tr("Masz tu", "You have"), self.version),
                (Need::Not, _) => format!("{} {}", p.why, tr("Niepotrzebne na tej karcie.", "Not needed on this card.")),
                _ => p.why.to_owned(),
            };
            if part_row(ui, p.name, &why, end, p.need != Need::Not) {
                if self.in_game() {
                    self.tell(tr("Najpierw zamknij grę", "Close the game first"), SUN);
                } else {
                    self.bring(vec![p], &ctx);
                }
            }
        }

        ui.add_space(22.0);
        section(ui, tr("Drugi komputer", "Another PC"));
        let inside = self.pack.full() && self.pack.version == self.version;
        if inside {
            ui.label(RichText::new(tr("Ten plik fortuna.exe ma w środku naszą wersję gry na PC, poprawione shadery i FSR. Skopiuj sam ten plik, uruchom, kliknij Przygotuj i wskaż grę.", "This fortuna.exe carries our build, the reworked shaders and FSR. Copy just this file, start it, click Get ready and choose the game.")).font(text(14.0)).color(HAZE));
            ui.add_space(10.0);
            if button(ui, "\u{E8B7}", tr("Pokaż plik", "Show the file"), IVORY).clicked() {
                if let Ok(me) = std::env::current_exe() {
                    game::show(&me);
                }
            }
            return;
        }
        ui.label(RichText::new(tr("Powstanie jeden plik z Fortuną i naszą wersją w środku. Na drugim komputerze uruchom go, kliknij Przygotuj i wskaż grę. Gra, zapisy i ustawienia nie trafiają do pliku.", "Makes one file with Fortuna and our build inside. On the other PC start it, click Get ready and choose the game. The game, saves and settings do not go into the file.")).font(text(14.0)).color(HAZE));
        ui.add_space(10.0);
        if self.full.is_some() {
            ui.label(RichText::new(tr("Pakuję, to potrwa kilka sekund…", "Packing, this takes a few seconds…")).font(text(14.5)).color(PALM));
        } else if self.root.join(game::LAYER).is_file() && button(ui, "\u{E8C8}", tr("Zrób plik na drugi komputer", "Make the file for another PC"), IVORY).clicked() {
            let slot = Arc::new(Mutex::new(None));
            self.full = Some(slot.clone());
            let root = self.root.clone();
            std::thread::spawn(move || {
                let end = std::env::current_exe().map_err(|e| e.to_string()).and_then(|me| parts::make_full(&root, &me, &root.join(FULL), None));
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(end);
                ctx.request_repaint();
            });
        }
    }
}

impl App {
    // ---- versions --------------------------------------------------------

    fn versions_tab(&mut self, ui: &mut Ui) {
        section(ui, tr("Wersja silnika gry", "Version of the game's layer"));
        ui.label(RichText::new(tr("Każda wersja ma własny silnik i shadery. Zapisy, ustawienia i mody są wspólne. Pierwsze uruchomienie po zmianie może trwać dłużej, bo shadery przygotują się od nowa.", "Each version has its own layer and shaders. Saves, settings and mods are shared. The first start after a change can take longer, as the shaders are made again.")).font(text(14.0)).color(HAZE));
        ui.add_space(12.0);
        let (mut take, mut drop) = (None, None);
        for v in &self.versions {
            let used = v.place == versions::Place::InUse;
            let mut words = vec![match v.place {
                versions::Place::InUse => tr("Z tej wersji uruchamia się gra", "The game starts with this one").to_owned(),
                versions::Place::Folder(_) => tr("Na dysku", "On the disk").to_owned(),
                versions::Place::Carried => tr("W pliku Fortuny", "Inside Fortuna's file").to_owned(),
            }];
            words.extend((v.made > 0).then(|| game::when(v.made)));
            words.extend((v.bytes > 0).then(|| megabytes(v.bytes)));
            item_row(ui, ("version", &v.name, format!("{:?}", v.place)), if used { "\u{E73E}" } else { "\u{E81C}" }, if used { PALM } else { HAZE }, &v.name, &words.join("  ·  "), 230.0, |ui| {
                if used {
                    ui.label(RichText::new(tr("W użyciu", "In use")).font(text(14.0)).color(PALM));
                    return;
                }
                if let versions::Place::Folder(d) = &v.place {
                    if button(ui, "\u{E74D}", "", HAZE).on_hover_text(tr("Przenieś do kosza", "Move to the bin")).clicked() {
                        drop = Some((v.name.clone(), d.clone()));
                    }
                }
                if button(ui, "", tr("Użyj", "Use"), IVORY).clicked() {
                    take = Some(v.clone());
                }
            });
        }
        let older = self.on_server(ui);
        if take.is_none() && drop.is_none() && older.is_none() || (older.is_none() && self.busy()) {
            return;
        }
        if updates::shelf(&self.shelf).loading.is_some() || self.work.is_some() || self.preparing.is_some() || self.full.is_some() {
            self.tell(tr("Poczekaj, aż Fortuna skończy to, co robi", "Wait until Fortuna has finished what it is doing"), SUN);
            return;
        }
        if let (Some(r), Some(s)) = (older, self.server.clone()) {
            let ctx = ui.ctx().clone();
            updates::take_older(s, r, self.root.clone(), self.shelf.clone(), move || ctx.request_repaint());
            return;
        }
        let end = match (take, drop) {
            (Some(v), _) => match v.place {
                versions::Place::Folder(d) => versions::switch(&self.root, &d).map(|()| format!("{} {}", tr("Gra ruszy na wersji", "The game will start with"), v.name)),
                // (Brought as any other part; the one in use is kept.)
                _ => {
                    let ctx = ui.ctx().clone();
                    let list = self.parts.iter().filter(|p| p.id == "layer").cloned().collect();
                    self.bring(list, &ctx);
                    return;
                }
            },
            (_, Some((name, d))) => mods::bin(&d).map(|()| format!("{}: {name}", tr("W koszu", "In the bin"))),
            _ => return,
        };
        self.version = game::version(&self.root);
        self.versions = versions::look(&self.root, &self.pack);
        self.parts = parts::look(&self.root, &self.machine, &self.pack);
        match end {
            Ok(words) => self.tell(words, PALM),
            Err(e) => self.tell(format!("{}: {e}", tr("Wersja bez zmian", "The version was not changed")), CORAL),
        }
    }

    /// The releases on the server that are not on this PC; gives back the one
    /// to bring.
    fn on_server(&mut self, ui: &mut Ui) -> Option<updates::Release> {
        let server = self.server.clone().filter(|_| updates::wanted())?;
        let over = updates::shelf(&self.shelf).over.take();
        if let Some(end) = over {
            self.versions = versions::look(&self.root, &self.pack);
            match end {
                Ok(v) => self.tell(format!("{v}: {}", tr("jest na dysku, możesz jej użyć", "on the disk, ready to use")), PALM),
                Err(e) => self.tell(format!("{} {e}", tr("Nie udało się pobrać.", "It did not come through.")), CORAL),
            }
        }
        let j = updates::shelf(&self.shelf).clone();
        let ctx = ui.ctx().clone();
        let mut ask = !j.asked && self.shot.is_none() && self.cfg.updates != "0";
        ui.add_space(24.0);
        section(ui, tr("Inne wydania do pobrania", "Other releases to download"));
        let list: Vec<_> = j.list.iter().filter(|r| !self.versions.iter().any(|v| v.name == r.version)).collect();
        let mut take = None;
        let words = if j.asking || ask {
            tr("Pytam serwer o listę…", "Asking the server for the list…")
        } else if j.failed.is_some() {
            tr("Serwer nie podał listy wydań.", "The server gave no list of releases.")
        } else if !j.asked {
            tr("Lista starszych wydań jest na serwerze autora.", "The list of older releases is on the maker's server.")
        } else if list.is_empty() {
            tr("Masz już wszystkie wydania z serwera.", "You have every release of the server.")
        } else {
            tr("Pobrana wersja dołączy do listy wyżej. Sama Fortuna się nie zmieni.", "A version you download joins the list above. Fortuna itself does not change.")
        };
        ui.label(RichText::new(words).font(text(14.0)).color(HAZE));
        ui.add_space(12.0);
        for r in list {
            let coming = j.loading.as_ref().is_some_and(|l| l.made == r.made);
            let about = if coming {
                format!("{} {} {} {}", tr("Pobrano", "Downloaded"), megabytes(j.done), tr("z", "of"), megabytes(r.size))
            } else {
                let first: String = r.notes.lines().next().unwrap_or("").chars().take(80).collect();
                [game::when(r.made), first].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("  ·  ")
            };
            item_row(ui, ("release", r.made), "\u{E896}", HAZE, &r.version, &about, 230.0, |ui| {
                if coming {
                    let (at, _) = ui.allocate_exact_size(vec2(200.0, 7.0), Sense::hover());
                    bar(ui.painter(), at, j.done as f32 / r.size.max(1) as f32);
                } else if j.loading.is_none() && button(ui, "", &format!("{} {}", tr("Pobierz", "Get"), megabytes(r.size)), IVORY).on_hover_text(&r.notes).clicked() {
                    take = Some(r.clone());
                }
            });
        }
        if !ask && !j.asking && (j.failed.is_some() || !j.asked) {
            ask = button(ui, "\u{E72C}", tr("Sprawdź", "Check"), IVORY).clicked();
        }
        if ask {
            updates::look_all(server, self.shelf.clone(), move || ctx.request_repaint());
        }
        take
    }

    // ---- saves -----------------------------------------------------------

    fn find_saves(&mut self, ctx: &Context) {
        if self.searching.is_none() {
            let root = self.root.clone();
            self.searching = Some(beside(ctx, move || saves::look(&root)));
        }
    }

    /// Looked up at once: what runs may have started a moment ago.
    fn busy(&mut self) -> bool {
        let busy = self.in_game() || (self.preparing.is_none() && game::layer_running());
        if busy {
            self.tell(tr("Najpierw zamknij grę", "Close the game first"), SUN);
        }
        busy
    }

    fn take_saves(&mut self, from: &saves::Place, ctx: &Context) {
        if self.busy() {
            return;
        }
        match saves::take(&self.root, &from.dir) {
            Ok(Some(_)) => self.tell(tr("Skopiowane. Poprzednie save'y są niżej, w kopiach.", "Copied. The previous saves are below, among the copies."), PALM),
            Ok(None) => self.tell(tr("Save'y skopiowane", "Saves copied"), PALM),
            Err(e) => self.tell(e, CORAL),
        }
        self.find_saves(ctx);
    }

    fn point_saves(&mut self, dir: &std::path::Path) {
        self.pointed = saves::pointed(dir);
        if self.pointed.is_none() {
            self.tell(tr("W tym folderze nie ma save'ów z gry", "There are no saves of the game in that folder"), SUN);
        }
    }

    fn saves_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(found) = self.saves.clone() else {
            self.find_saves(&ctx);
            ui.label(RichText::new(tr("Szukam save'ów…", "Looking for saves…")).font(text(14.5)).color(HAZE));
            return;
        };
        self.options(ui, SAVING);
        ui.add_space(14.0);
        section(ui, tr("W tej grze", "In this game"));
        match &found.own {
            Some(p) => {
                for s in p.saves.iter().filter(|s| s.story()) {
                    item_row(ui, &s.name, "\u{E74E}", PALM, &s.title, &game::when(s.at), 0.0, |_| {});
                }
            }
            None => {
                ui.label(RichText::new(tr("Nie ma tu jeszcze save'a. Zagraj albo skopiuj go poniżej.", "No save here yet. Play, or copy one from below.")).font(text(14.5)).color(HAZE));
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if found.own.is_some() && button(ui, "\u{E8C8}", tr("Zrób kopię", "Make a copy"), IVORY).clicked() {
                match saves::keep(&self.root) {
                    Ok(_) => self.tell(tr("Kopia save'ów gotowa", "The saves are copied"), PALM),
                    Err(e) => self.tell(e, CORAL),
                }
                self.find_saves(&ctx);
            }
            if button(ui, "\u{E8B7}", tr("Otwórz folder", "Open the folder"), IVORY).clicked() {
                let dir = game::settings_file(&self.root).with_file_name("saves");
                game::open(if dir.is_dir() { &dir } else { &self.root });
            }
        });

        ui.add_space(24.0);
        section(ui, tr("Z innych launcherów", "From other launchers"));
        ui.label(RichText::new(tr("Kopiowanie zastępuje save'y w tej grze. Obecne trafią wcześniej do kopii, a ustawienia gry zostaną twoje.", "Copying replaces the saves in this game. The present ones go to the copies first, and your game settings stay.")).font(text(14.0)).color(HAZE));
        ui.add_space(6.0);
        let mut take = None;
        let others: Vec<saves::Place> = self.pointed.iter().chain(found.others.iter().filter(|o| self.pointed.as_ref().is_none_or(|p| p.dir != o.dir))).cloned().collect();
        let newest_here = found.own.as_ref().and_then(|p| p.newest()).map_or(0, |s| s.at);
        for p in &others {
            let Some(s) = p.newest() else { continue };
            let newer = if newest_here > 0 && s.at > newest_here { tr(", nowszy niż twój", ", newer than yours") } else { "" };
            let words = format!("{}{newer}  ·  {}", told(p, s), p.dir.display());
            item_row(ui, &p.dir, "\u{E8F1}", SUN, &p.name, &words, 130.0, |ui| {
                if button(ui, "\u{E8C8}", tr("Skopiuj", "Copy"), IVORY).clicked() {
                    take = Some(p.clone());
                }
            });
        }
        if others.is_empty() {
            ui.label(RichText::new(tr("Nie znaleziono innych. Możesz wskazać folder launchera.", "None found. You can point at a launcher's folder yourself.")).font(text(14.5)).color(HAZE));
        }
        ui.add_space(10.0);
        if button(ui, "\u{E8B7}", tr("Wskaż inny folder", "Choose another folder"), IVORY).clicked() {
            if let Some(d) = game::pick_folder(tr("Folder launchera albo jego save'ów", "The folder of a launcher or of its saves")) {
                self.point_saves(&d);
            }
        }

        if !found.kept.is_empty() {
            ui.add_space(24.0);
            section(ui, tr("Kopie", "Copies"));
            for p in &found.kept {
                let Some(s) = p.newest() else { continue };
                item_row(ui, &p.dir, "\u{E81C}", HAZE, &s.title, &told(p, s), 150.0, |ui| {
                    if button(ui, "\u{E7A7}", tr("Przywróć", "Restore"), IVORY).clicked() {
                        take = Some(p.clone());
                    }
                });
            }
        }
        if let Some(p) = take {
            self.take_saves(&p, &ctx);
        }
    }

    // ---- mods --------------------------------------------------------------

    fn bench_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some((_, r)) = &self.benching {
            let n = r.places.len();
            let part = if r.of == 0 { 0.0 } else { n as f32 / r.of as f32 };
            let words = match r.state.as_str() {
                "running" => format!("{} {} {} {}", tr("Miejsce", "Place"), (n + 1).min(r.of), tr("z", "of"), r.of),
                _ => tr("Gra się wczytuje", "The game is loading").into(),
            };
            ui.label(RichText::new(words).font(bold(18.0)).color(IVORY));
            ui.add_space(8.0);
            let (b, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            bar(ui.painter(), b, part);
            ui.add_space(10.0);
            ui.label(RichText::new(tr("Nie ruszaj pada, myszy ani klawiatury. Gra zamknie się sama.", "Leave the controller, mouse and keyboard alone. The game closes by itself.")).font(text(14.0)).color(HAZE));
            ui.add_space(8.0);
            if button(ui, "\u{E711}", tr("Przerwij", "Stop"), IVORY).clicked() {
                if let Some(g) = &mut self.running {
                    g.kill();
                }
            }
            return;
        }
        ui.label(RichText::new(tr("Liczy z ustawieniami, które masz teraz. Gra działa na kopii save'ów, więc twoje postępy zostają nietknięte. Potrzebny jest własny save, od którego wystartuje.", "Runs with the settings you have now. The game uses a copy of your saves, so your progress is not touched. It needs a save of yours to start from.")).font(text(14.0)).color(HAZE));
        ui.add_space(12.0);
        let free = !self.in_game() && !self.lacking() && self.preparing.is_none() && self.work.is_none();
        let mut start = None;
        ui.add_enabled_ui(free, |ui| {
            ui.horizontal(|ui| {
                if button(ui, "\u{E768}", tr("Pełny: 10 miejsc, ok. 8 min", "Full: 10 places, about 8 min"), SUN).clicked() {
                    start = Some(true);
                }
                if button(ui, "\u{E945}", tr("Szybki: 4 miejsca, ok. 4 min", "Quick: 4 places, about 4 min"), IVORY).clicked() {
                    start = Some(false);
                }
            });
        });
        if let Some(full) = start.filter(|_| free) {
            if self.cfg.game_exe.is_empty() {
                self.choose_game();
            }
            if !self.cfg.game_exe.is_empty() {
                self.bench(full, &ctx);
            }
        }
        ui.add_space(22.0);
        let Some(run) = self.runs.get(self.run_at).cloned() else {
            ui.label(RichText::new(tr("Nie ma jeszcze wyników.", "No results yet.")).font(text(14.5)).color(HAZE));
            return;
        };
        self.bench_result(ui, &run);

        ui.add_space(26.0);
        section(ui, tr("Wcześniejsze przeloty", "Earlier runs"));
        let mut show = None;
        for (i, r) in self.runs.iter().enumerate() {
            let words = format!("{}  ·  {}  ·  {}", r.setup.picture, if r.setup.full { tr("pełny", "full") } else { tr("szybki", "quick") }, r.setup.version);
            let name = format!("{:.1} FPS  ·  {}", r.fps().unwrap_or_default(), game::when(r.setup.at));
            item_row(ui, &r.dir, "\u{E9D9}", if i == self.run_at { SUN } else { HAZE }, &name, &words, 110.0, |ui| {
                if i == self.run_at {
                    ui.label(RichText::new(tr("pokazany", "shown")).font(text(13.5)).color(HAZE));
                } else if button(ui, "\u{E890}", tr("Pokaż", "Show"), IVORY).clicked() {
                    show = Some(i);
                }
            });
        }
        if let Some(i) = show {
            self.run_at = i;
            self.turned = Instant::now();
        }
        ui.add_space(10.0);
        if button(ui, "\u{E8B7}", tr("Otwórz folder", "Open the folder"), IVORY).clicked() {
            game::open(&bench::home(&self.root));
        }
    }

    /// One benchmark: the whole, each place beside the run before, and the settings.
    fn bench_result(&mut self, ui: &mut Ui, run: &bench::Run) {
        // The one before it on the same places, to compare with.
        let before = self.runs.iter().skip(self.run_at + 1).find(|r| r.setup.full == run.setup.full).cloned();
        section(ui, &format!("{} {}", tr("Wynik z", "Result of"), game::when(run.setup.at)));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
        let p = ui.painter().clone();
        let mut x = r.left();
        for (v, name, col) in [(run.fps(), tr("średnie FPS", "average FPS"), IVORY), (run.low(), tr("najgorszy 1% klatek", "worst 1% of frames"), IVORY)] {
            let a = say(&p, pos2(x, r.top()), Align2::LEFT_TOP, &v.map_or("-".into(), |v| format!("{v:.1}")), poster(40.0), col);
            let b = say(&p, pos2(x, r.top() + 50.0), Align2::LEFT_TOP, name, text(13.0), HAZE);
            x = a.right().max(b.right()) + 40.0;
        }
        let size = if run.result.render.is_empty() { run.result.output.clone() } else { format!("{} {} {}", run.result.render, tr("powiększany do", "enlarged to"), run.result.output) };
        let mode = if run.setup.console == "series-s" { "Series S" } else { "Series X" };
        for (y, words) in [(6.0, format!("{mode}  ·  {}", run.setup.picture)), (28.0, format!("{}  {size}", tr("Liczony obraz", "Rendered picture"))), (50.0, format!("{}  ·  {}", run.setup.card, run.setup.version))] {
            let mut job = text::LayoutJob::simple_singleline(words, text(13.5), HAZE);
            job.wrap = text::TextWrapping::truncate_at_width(r.right() - x);
            p.galley(pos2(x, r.top() + y), p.layout_job(job), HAZE);
        }
        if !run.done() {
            ui.label(RichText::new(tr("Przelot niepełny: policzone są tylko miejsca poniżej.", "An unfinished run: only the places below count.")).font(text(13.5)).color(SUN));
        }
        ui.add_space(10.0);

        let most = run.flown().map(|p| p.fps).fold(60.0, f32::max);
        let (best, worst) = (run.flown().map(|p| p.fps).fold(0.0, f32::max), run.flown().map(|p| p.fps).fold(f32::MAX, f32::min));
        let cap = run.setup.settings.split(", ").find_map(|s| s.strip_prefix("frame_rate=")?.parse().ok()).unwrap_or(60.0);
        let many = run.flown().count() > 1;
        // Columns from the right: what holds it back, the change, 1% low, FPS.
        let (c_limit, c_change, c_low, c_fps) = (0.0, 108.0, 180.0, 248.0);
        let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        for (c, name) in [(c_limit, tr("hamuje", "held by")), (c_change, if before.is_some() { tr("zmiana", "change") } else { "" }), (c_low, "1% low"), (c_fps, "FPS")] {
            say(&p, pos2(h.right() - c, h.center().y), Align2::RIGHT_CENTER, name, text(12.5), HAZE);
        }
        for q in &run.result.places {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
            let (name, about) = bench::place(&q.id);
            p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, LINE.gamma_multiply(0.6)));
            let a = say(&p, r.min + vec2(0.0, 7.0), Align2::LEFT_TOP, &name, bold(15.0), IVORY);
            if many && q.ok && (q.fps == best || q.fps == worst) {
                let (w, col) = if q.fps == worst { (tr("najciężej", "heaviest"), CORAL) } else { (tr("najlżej", "lightest"), PALM) };
                say(&p, pos2(a.right() + 10.0, a.center().y), Align2::LEFT_CENTER, w, text(12.5), col);
            }
            say(&p, r.min + vec2(0.0, 28.0), Align2::LEFT_TOP, about, text(13.0), HAZE);
            let at = |c: f32| pos2(r.right() - c, r.center().y - 3.0);
            if !q.ok {
                say(&p, at(c_limit), Align2::RIGHT_CENTER, tr("nie udało się", "failed"), text(13.5), CORAL);
                continue;
            }
            say(&p, at(c_fps), Align2::RIGHT_CENTER, &format!("{:.1}", q.fps), bold(17.0), IVORY);
            say(&p, at(c_low), Align2::RIGHT_CENTER, &format!("{:.1}", q.low), text(15.0), IVORY);
            if let Some(b) = before.as_ref().and_then(|b| b.at(&q.id)) {
                let d = (q.fps / b.fps.max(0.1) - 1.0) * 100.0;
                // Two flights of the same differ by about that much.
                let col = if d.abs() < 3.0 { HAZE } else if d > 0.0 { PALM } else { CORAL };
                say(&p, at(c_change), Align2::RIGHT_CENTER, &format!("{d:+.0}%"), text(14.0), col);
            }
            let held = match bench::limit(q, cap) {
                Some(bench::Limit::Cap) => tr("limit klatek", "frame cap"),
                Some(bench::Limit::Card) => tr("karta", "card"),
                Some(bench::Limit::Processor) => tr("procesor", "processor"),
                None => "-",
            };
            say(&p, at(c_limit), Align2::RIGHT_CENTER, held, text(13.5), HAZE);
            let line = Rect::from_min_size(pos2(r.left(), r.bottom() - 5.0), vec2(r.width(), 3.0));
            p.rect_filled(line.with_max_x(line.left() + line.width() * (q.fps / most).min(1.0)), 1.5, mix(CORAL, PALM, ((q.fps - 25.0) / 35.0).clamp(0.0, 1.0)));
            let mut more = format!("{} {:.0} ms  ·  {} {:.0}%  ·  {} {:.1} GB", tr("najdłuższa klatka", "longest frame"), q.longest_ms, tr("karta zajęta", "card busy"), q.busy, tr("pamięć karty", "video memory"), q.vram_mb as f32 / 1024.0);
            if q.shown > q.fps * 1.05 {
                more += &format!("  ·  {} {:.0} FPS", tr("z generowaniem", "with generated frames"), q.shown);
            }
            resp.on_hover_text(more);
        }
        ui.add_space(12.0);
        if let Some(b) = &before {
            let list = bench::changed(&b.setup.settings, &run.setup.settings);
            let mut words: Vec<String> = list.iter().take(8).map(|(k, a, n)| {
                let name = self.opt(k).map_or_else(|| k.clone(), |o| self.names(o).0);
                format!("{name}: {} ({} {})", value(k, n), tr("było", "was"), value(k, a))
            }).collect();
            if b.setup.console != run.setup.console {
                words.insert(0, mode.to_owned());
            }
            if b.setup.version != run.setup.version {
                words.insert(0, format!("{} ({} {})", run.setup.version, tr("było", "was"), b.setup.version));
            }
            if list.len() > 8 {
                words.push(format!("{} {}", tr("i jeszcze", "and more:"), list.len() - 8));
            }
            let head = format!("{} {}", tr("Zmiana względem", "Change against"), game::when(b.setup.at));
            let what = if words.is_empty() { tr("te same ustawienia", "the same settings").to_owned() } else { words.join(",  ") };
            ui.label(RichText::new(format!("{head}: {what}")).font(text(13.5)).color(HAZE));
            ui.add_space(8.0);
        }
        CollapsingHeader::new(RichText::new(tr("Wszystkie ustawienia tego przelotu", "All settings of this run")).font(text(14.0)).color(IVORY)).id_salt(&run.dir).show(ui, |ui| {
            ui.label(RichText::new(run.setup.settings.replace(", ", "\n")).font(text(13.0)).color(HAZE));
        });
        ui.add_space(8.0);
        if button(ui, "\u{E8C8}", tr("Kopiuj tabelę", "Copy the table"), IVORY).clicked() {
            ui.ctx().copy_text(bench::told(run));
            self.tell(tr("Skopiowano", "Copied"), PALM);
        }
    }

    fn add_mod(&mut self, from: PathBuf, ctx: &Context) {
        if self.adding.is_none() && !self.busy() {
            let root = self.root.clone();
            self.adding = Some(beside(ctx, move || mods::add(&root, &from)));
        }
    }

    fn mods_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.label(RichText::new(tr("Upuść tu plik .asi, .dll, archiwum .zip albo folder z modem. Fortuna wgra tylko to, czego potrzebuje gra, i nic z paczki nie uruchomi.", "Drop an .asi or .dll file, a .zip archive or a mod's folder here. Fortuna puts in only what the game needs and starts nothing from it.")).font(text(14.5)).color(IVORY));
        ui.label(RichText::new(tr("Mod działa z takimi samymi prawami jak każdy program. Dodawaj tylko te, którym ufasz.", "A mod can do anything a program can. Add only those you trust.")).font(text(13.5)).color(HAZE));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if self.adding.is_some() {
                ui.label(RichText::new(tr("Dodaję…", "Adding…")).font(text(14.5)).color(PALM));
                return;
            }
            if button(ui, "\u{E710}", tr("Dodaj plik", "Add a file"), SUN).clicked() {
                let kinds = tr("Mody (.asi, .dll, .zip, .7z, .rar)\0*.asi;*.dll;*.zip;*.7z;*.rar\0", "Mods (.asi, .dll, .zip, .7z, .rar)\0*.asi;*.dll;*.zip;*.7z;*.rar\0");
                if let Some(f) = game::pick_file(tr("Wskaż mod albo trainer", "Choose a mod or a trainer"), kinds) {
                    self.add_mod(f.into(), &ctx);
                }
            }
            if button(ui, "\u{E8B7}", tr("Dodaj folder", "Add a folder"), IVORY).clicked() {
                if let Some(d) = game::pick_folder(tr("Folder z modem", "The folder with the mod")) {
                    self.add_mod(d, &ctx);
                }
            }
            if button(ui, "\u{E8B7}", tr("Otwórz folder modów", "Open the mods folder"), IVORY).clicked() {
                let dir = self.root.join("mods");
                let _ = std::fs::create_dir_all(&dir);
                game::open(&dir);
            }
        });
        ui.add_space(20.0);
        section(ui, tr("Wgrane", "Installed"));
        if self.mods.is_empty() {
            ui.label(RichText::new(tr("Nie ma tu jeszcze żadnego moda.", "No mods here yet.")).font(text(14.5)).color(HAZE));
        }
        let (mut turn, mut drop) = (None, None);
        for m in &self.mods {
            let mut words = megabytes(m.bytes);
            if m.proxy {
                words += tr("  ·  wczytuje się sam, leży obok vodka.exe", "  ·  loads by itself, beside vodka.exe");
            }
            if !m.on {
                words += tr("  ·  wyłączony", "  ·  off");
            }
            item_row(ui, &m.file, "\u{EA86}", if m.on { PALM } else { HAZE }, &m.file, &words, 260.0, |ui| {
                if button(ui, "\u{E74D}", "", HAZE).on_hover_text(tr("Przenieś do kosza", "Move to the bin")).clicked() {
                    drop = Some(m.clone());
                }
                let names = [tr("Wył.", "Off").to_owned(), tr("Wł.", "On").to_owned()];
                if segments(ui, Id::unique(("mod", &m.file, m.on)), Some(usize::from(m.on)), &names).is_some_and(|i| (i == 1) != m.on) {
                    turn = Some(m.clone());
                }
            });
        }
        let done = match (turn, drop) {
            (Some(m), _) if !self.busy() => mods::switch(&self.root, &m).map(|()| None),
            (_, Some(m)) if !self.busy() => mods::bin(&mods::path(&self.root, &m)).map(|()| Some(format!("{}: {}", tr("W koszu", "In the bin"), m.file))),
            _ => return,
        };
        self.mods = mods::look(&self.root);
        match done {
            Ok(Some(words)) => self.tell(words, PALM),
            Ok(None) => {}
            Err(e) => self.tell(e, CORAL),
        }
    }

    /// Files dragged onto the window: a folder of saves on that page, a mod
    /// anywhere else.
    fn dropped(&mut self, ui: &mut Ui, full: Rect) {
        let ctx = ui.ctx().clone();
        let saves = self.page == Page::Saves;
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("drop")));
            p.rect_filled(full, 0.0, NIGHT.gamma_multiply(0.88));
            p.rect_stroke(full.shrink(26.0), 16.0, Stroke::new(2.0, PALM), StrokeKind::Inside);
            p.text(full.center(), Align2::CENTER_CENTER, if saves { tr("Upuść folder z save'ami", "Drop the folder with the saves") } else { tr("Upuść, żeby dodać mod", "Drop to add the mod") }, poster(34.0), IVORY);
        }
        let Some(path) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned())) else { return };
        if saves {
            self.point_saves(&path);
        } else {
            if self.page != Page::Mods {
                self.page = Page::Mods;
                self.turned = Instant::now();
            }
            self.add_mod(path, &ctx);
        }
    }
}

/// How many saves a place has and when the newest was made.
fn told(p: &saves::Place, s: &saves::Save) -> String {
    let n = p.count();
    let many = match n {
        1 => tr("1 save", "1 save").to_owned(),
        n if polish() => format!("{n} save'{}", if (2..5).contains(&(n % 10)) && !(12..15).contains(&(n % 100)) { "y" } else { "ów" }),
        n => format!("{n} saves"),
    };
    format!("{many}, {} {}", tr("ostatni", "newest"), game::when(s.at))
}

/// A thing with a name, a line about it and what can be done with it.
#[allow(clippy::too_many_arguments)]
fn item_row(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, glyph: &str, col: Color32, name: &str, about: &str, side: f32, what: impl FnOnce(&mut Ui)) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
    let p = ui.painter().clone();
    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, LINE.gamma_multiply(0.6)));
    p.text(pos2(r.left() + 10.0, r.center().y), Align2::CENTER_CENTER, glyph, icon(16.0), col);
    for (y, words, font, col) in [(8.0, name, bold(15.0), IVORY), (29.0, about, text(13.0), HAZE)] {
        let mut job = text::LayoutJob::simple_singleline(words.to_owned(), font, col);
        job.wrap = text::TextWrapping::truncate_at_width(r.width() - 34.0 - side - 14.0);
        let g = p.layout_job(job);
        p.galley(pos2(r.left() + 34.0, r.top() + y), g, col);
    }
    let area = Rect::from_min_max(pos2(r.right() - side - 2.0, r.center().y - 17.0), pos2(r.right() - 2.0, r.center().y + 17.0));
    let mut ui = ui.new_child(UiBuilder::new().id_salt(("item", key)).max_rect(area).layout(Layout::right_to_left(Align::Center)));
    what(&mut ui);
}

/// One component: a mark, its name, what it is for and how it stands. Gives
/// back whether its button was clicked.
fn part_row(ui: &mut Ui, name: &str, why: &str, end: End, wanted: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
    let p = ui.painter().clone();
    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, LINE.gamma_multiply(0.6)));
    let (glyph, col) = match end {
        End::Word(_, PALM) => ("\u{E73E}", PALM),
        _ if wanted => ("\u{E783}", CORAL),
        _ => ("\u{E738}", HAZE),
    };
    p.text(pos2(r.left() + 10.0, r.center().y), Align2::CENTER_CENTER, glyph, icon(16.0), col);
    p.text(pos2(r.left() + 34.0, r.top() + 8.0), Align2::LEFT_TOP, name, bold(15.0), if wanted { IVORY } else { HAZE });
    let mut job = text::LayoutJob::simple_singleline(why.to_owned(), text(13.0), HAZE);
    job.wrap = text::TextWrapping::truncate_at_width(r.width() - 34.0 - 220.0);
    let g = p.layout_job(job);
    p.galley(pos2(r.left() + 34.0, r.top() + 29.0), g, HAZE);
    match end {
        End::Word(w, col) => {
            p.text(pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, w, text(14.0), col);
            false
        }
        End::Button(label) => {
            let area = Rect::from_min_max(pos2(r.right() - 210.0, r.center().y - 17.0), pos2(r.right() - 2.0, r.center().y + 17.0));
            // (A child of its own: a scope would move the next row up.)
            let mut side = ui.new_child(UiBuilder::new().id_salt(name).max_rect(area).layout(Layout::right_to_left(Align::Center)));
            button(&mut side, "", &label, IVORY).clicked()
        }
    }
}

/// Looks for a running layer every two seconds. Walking all the processes
/// takes longer than a frame may, so it is not done where frames are drawn.
fn look_for_layer(ctx: &Context) -> Arc<AtomicBool> {
    let found = Arc::new(AtomicBool::new(false));
    let (out, ctx) = (found.clone(), ctx.clone());
    std::thread::spawn(move || {
        loop {
            let now = game::layer_running();
            if out.swap(now, Relaxed) != now {
                ctx.request_repaint();
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    found
}

pub(crate) fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(bold(16.0)).color(SUN));
    ui.add_space(6.0);
}

/// One option: what it is at the left, its choices at the right. Gives back
/// the choice clicked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn row(ui: &mut Ui, key: &str, label: &str, about: &str, changed: bool, now: Option<usize>, shown: &str, names: &[String]) -> Option<usize> {
    let w = ui.available_width();
    let short = names.len() <= 5 && names.iter().map(|n| n.chars().count()).sum::<usize>() <= 42;
    let right = if short { names.iter().map(|n| 22.0 + 7.6 * n.chars().count() as f32).sum::<f32>() + 16.0 } else { 200.0 };
    let words = ui.painter().layout(about.to_owned(), text(13.0), HAZE, (w - right - 48.0).max(220.0));
    let bare = about.is_empty();
    let h = if bare { 48.0 } else { (words.size().y + 44.0).max(58.0) };
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if !ui.is_rect_visible(r) {
        return None;
    }
    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, LINE.gamma_multiply(0.7)));
    if changed {
        ui.painter().circle_filled(pos2(r.left() - 12.0, if bare { r.center().y } else { r.top() + 20.0 }), 3.0, CORAL);
    }
    if bare {
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, text(15.5), IVORY);
    } else {
        ui.painter().text(r.min + vec2(0.0, 11.0), Align2::LEFT_TOP, label, text(15.5), IVORY);
        ui.painter().galley(r.min + vec2(0.0, 33.0), words, HAZE);
    }
    let side = Rect::from_min_max(pos2(r.right() - right.max(200.0) - 20.0, r.top()), r.max);
    ui.scope_builder(UiBuilder::new().max_rect(side).layout(Layout::right_to_left(Align::Center)), |ui| {
        let id = Id::unique(("row", key));
        if short { segments(ui, id, now, names) } else { pick(ui, id, shown, names, now) }
    })
    .inner
}

/// Without case or Polish letters, so that "cien" finds "cień".
fn plain(s: &str) -> String {
    s.trim().to_lowercase().chars().map(|c| match c {
        'ą' => 'a', 'ć' => 'c', 'ę' => 'e', 'ł' => 'l', 'ń' => 'n', 'ó' => 'o', 'ś' => 's', 'ź' | 'ż' => 'z', c => c,
    }).collect()
}

fn clock(s: u64) -> String {
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub(crate) fn key_name(k: &str) -> String {
    const NAMES: &[(&str, &str, &str)] = &[
        ("Enabled", "Czym grasz", "What you play with"), ("Sensitivity", "Czułość kamery", "Camera sensitivity"), ("NativeAim", "Celowanie myszą 1:1", "1:1 mouse aiming"), ("AimSensitivity", "Czułość celowania", "Aiming sensitivity"), ("InvertY", "Odwróć oś Y", "Invert Y axis"),
        ("MenuMouse", "Mysz w menu", "Mouse in menus"), ("Prompts", "Ikony", "Icons"), ("KeyboardDriving", "Jazda z klawiatury", "Keyboard driving"), ("VehicleAutoCenter", "Kamera wraca za auto", "Camera returns behind car"),
        ("NativeActions", "Akcje z klawiatury", "Actions from keyboard"), ("WheelWeaponSwitch", "Broń kółkiem myszy", "Weapons with mouse wheel"), ("Headlights", "Światła", "Headlights"), ("QuickThrow", "Szybki rzut", "Quick throw"),
        ("SwitchShoulder", "Zmiana ramienia", "Switch shoulder"), ("Dive", "Nurkowanie", "Dive under water"), ("VehicleAim", "Celowanie w aucie", "Aim in a vehicle"), ("Horn", "Klakson", "Horn"), ("Handbrake", "Ręczny", "Handbrake"),
        ("AircraftYawLeft", "Samolot: ster w lewo", "Aircraft: yaw left"), ("AircraftYawRight", "Samolot: ster w prawo", "Aircraft: yaw right"), ("AircraftPitchForward", "Samolot: nos w dół", "Aircraft: nose down"),
        ("AircraftPitchBack", "Samolot: nos w górę", "Aircraft: nose up"), ("AircraftGear", "Samolot: podwozie", "Aircraft: landing gear"), ("Focus", "Skupienie", "Focus"), ("RightStickMouse", "Mysz jako prawa gałka", "Mouse as right stick"),
        ("MoveUp", "Do przodu", "Forward"), ("MoveDown", "Do tyłu", "Back"), ("MoveLeft", "W lewo", "Left"), ("MoveRight", "W prawo", "Right"), ("Sprint", "Osobny klawisz sprintu", "Separate sprint key"), ("SprintMode", "Tryb sprintu", "Sprint mode"),
        ("RT", "Strzał", "Fire"), ("LT", "Celowanie", "Aim"), ("A", "Bieg, potwierdź", "Run, confirm"), ("B", "Przeładuj, wstecz", "Reload, back"), ("X", "Skok, cios", "Jump, melee"), ("Y", "Wsiądź, wysiądź", "Enter or leave a vehicle"),
        ("LB", "Koło broni", "Weapon wheel"), ("RB", "Osłona, strzał z auta", "Cover, fire from a car"), ("LS", "Kucanie", "Crouch"), ("RS", "Spójrz za siebie", "Look behind"), ("Menu", "Menu pauzy", "Pause menu"), ("View", "Mapa", "Map"),
        ("DpadUp", "Telefon", "Phone"), ("DpadDown", "Szybka nawigacja", "Quick navigation"), ("DpadLeft", "Menu pojazdu", "Vehicle menu"), ("DpadRight", "Akcja, rozmowa", "Interact"),
        ("LookUp", "Kamera w górę", "Camera up"), ("LookDown", "Kamera w dół", "Camera down"), ("LookLeft", "Kamera w lewo", "Camera left"), ("LookRight", "Kamera w prawo", "Camera right"),
    ];
    NAMES.iter().find(|n| n.0 == k).map_or_else(|| k.to_owned(), |n| tr(n.1, n.2).to_owned())
}

fn style(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(10.0, 4.0);
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        // A bar wide enough to take hold of, and always there to be seen.
        s.spacing.scroll = style::ScrollStyle {
            bar_width: 12.0,
            handle_min_length: 56.0,
            bar_inner_margin: 6.0,
            bar_outer_margin: 8.0,
            foreground_color: false,
            dormant_background_opacity: 1.0,
            active_background_opacity: 1.0,
            interact_background_opacity: 1.0,
            dormant_handle_opacity: 1.0,
            active_handle_opacity: 1.0,
            interact_handle_opacity: 1.0,
            ..style::ScrollStyle::solid()
        };
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = NIGHT;
        v.window_fill = DEEP;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = DEEP;
        v.text_edit_bg_color = Some(DEEP);
        v.selection.bg_fill = PALM.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, IVORY);
        for (w, fill, edge) in [
            (&mut v.widgets.inactive, NIGHT, LINE),
            (&mut v.widgets.hovered, LIFT, HAZE),
            (&mut v.widgets.active, LIFT, PALM),
            (&mut v.widgets.open, LIFT, PALM),
            (&mut v.widgets.noninteractive, DEEP, LINE),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, edge);
            w.corner_radius = CornerRadius::same(8);
            w.fg_stroke = Stroke::new(1.0, IVORY);
            w.expansion = 0.0;
        }
    });
}

impl eframe::App for App {
    /// Runs while the window is minimised too: that is when a game ends.
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.watch(ctx);
        ctx.request_repaint_after(Duration::from_millis(1000));
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        self.fit(&ctx, full);
        ui.painter().rect_filled(full, 0.0, NIGHT);
        if self.page == Page::Play {
            self.play_page(ui, full);
        } else {
            let body = Rect::from_min_max(full.min + vec2(RAIL, 40.0), full.max);
            ui.scope_builder(UiBuilder::new().id_salt(self.page as u8).max_rect(body), |ui| {
                Frame::new().inner_margin(Margin { left: 44, right: 40, top: 0, bottom: 0 }).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(WIDE));
                    self.heading(ui);
                });
                let salt = ("scroll", self.page as u8, self.part(), !self.search.is_empty());
                // A part comes in from below in a moment.
                let come = if self.moving && self.shot.is_none() { (self.turned.elapsed().as_secs_f32() / 0.16).min(1.0) } else { 1.0 };
                if come < 1.0 {
                    ctx.request_repaint();
                }
                let come = 1.0 - (1.0 - come).powi(3);
                ui.add_space(10.0 * (1.0 - come));
                ui.set_opacity(come);
                let plain = ui.visuals().widgets.clone();
                let w = &mut ui.visuals_mut().widgets;
                w.inactive.bg_fill = mix(LINE, HAZE, 0.35);
                w.hovered.bg_fill = HAZE;
                w.active.bg_fill = PALM;
                // Lines end at the same place with the bar and without it.
                let right = if self.tall { 14 } else { 40 };
                let out = ScrollArea::vertical().id_salt(salt).auto_shrink(false).show(ui, |ui| {
                    ui.visuals_mut().widgets = plain;
                    Frame::new().inner_margin(Margin { left: 44, right, top: 0, bottom: 12 }).show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(WIDE));
                        match self.page {
                        Page::Picture => self.picture_page(ui),
                        Page::Speed => self.speed_page(ui),
                        Page::Controls => self.controls_page(ui),
                        Page::Expert => self.expert_page(ui),
                        Page::System => self.system_page(ui),
                        Page::Parts => self.parts_page(ui),
                        Page::Saves => self.saves_page(ui),
                        Page::Bench => self.bench_page(ui),
                        Page::Mods => self.mods_page(ui),
                        Page::Play => {}
                        }
                    });
                });
                let tall = out.content_size.y > out.inner_rect.height() + 0.5;
                if tall != self.tall {
                    self.tall = tall;
                    ctx.request_repaint();
                }
            });
        }
        self.rail(ui, full);
        self.title_bar(ui, full);
        self.edges(ui, full);
        self.catch_key(ui, full);
        self.dropped(ui, full);
        self.toast(ui, full);

        // The scene moves only while it can be seen, and never beside the
        // game. It is drawn at every refresh of the screen: a timer of its own
        // falls in and out of step with the screen, which shows as stutter.
        let seen = ctx.input(|i| i.viewport().minimized != Some(true));
        if self.page == Page::Play && seen && self.moving && self.shot.is_none() && !self.in_game() {
            // Its clock stands while the scene does, so that it never jumps.
            self.time += ctx.input(|i| i.stable_dt).min(0.05);
            ctx.request_repaint();
        }
        self.take_pace(&ctx, frame);
        self.take_shot(&ctx);
    }
}

impl App {
    fn take_pace(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(p) = &mut self.pace else { return };
        p.at.push(Instant::now());
        p.cpu.extend(frame.info().cpu_usage);
        if p.at.len() < 60 || p.at.last().unwrap().duration_since(p.at[59]) < Duration::from_secs(8) {
            return;
        }
        // The first frames make the fonts and the scene.
        let mut gap: Vec<f32> = p.at[59..].windows(2).map(|w| (w[1] - w[0]).as_secs_f32() * 1000.0).collect();
        let mut cpu: Vec<f32> = p.cpu[60.min(p.cpu.len())..].iter().map(|s| s * 1000.0).collect();
        let late = gap.iter().filter(|&&g| g > 25.0).count();
        let line = |name: &str, v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            let at = |q: f32| v.get((q * v.len() as f32) as usize).or(v.last()).copied().unwrap_or(0.0);
            format!("{name} ms: median {:.2}, 5% {:.2}, 95% {:.2}, 99% {:.2}, most {:.2}\n", at(0.5), at(0.05), at(0.95), at(0.99), at(1.0))
        };
        let words = format!("{} frames, {late} later than 25 ms\n{}{}", gap.len(), line("between frames", &mut gap), line("work a frame", &mut cpu));
        let _ = std::fs::write(&p.file, words);
        self.pace = None;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn take_shot(&mut self, ctx: &Context) {
        let Some(shot) = &mut self.shot else { return };
        shot.frames += 1;
        ctx.request_repaint();
        if shot.frames != 12 {
            return;
        }
        let (file, ctx2) = (shot.file.clone(), ctx.clone());
        ctx.request_screenshot(move |img| {
            let [w, h] = img.resolution();
            let mut b = Vec::with_capacity(54 + w * h * 4);
            b.extend(*b"BM");
            for v in [54 + (w * h * 4) as u32, 0, 54, 40, w as u32, (h as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, (w * h * 4) as u32, 0, 0, 0, 0] {
                b.extend(v.to_le_bytes());
            }
            for p in img.pixels() {
                b.extend([p.b(), p.g(), p.r(), 255]);
            }
            let _ = std::fs::write(&file, b);
            ctx2.send_viewport_cmd(ViewportCommand::Close);
        });
    }
}

/// The mark in the task bar: the cut sun.
fn mark() -> IconData {
    const N: i32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            let edge = (30.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            let v = y as f32 / N as f32;
            let cut = v > 0.52 && ((v - 0.52) * 9.0).fract() < 0.18 + 0.5 * (v - 0.52);
            let c = mix(Color32::from_rgb(0xFF, 0xD9, 0x78), PINK, v);
            rgba.extend([c.r(), c.g(), c.b(), if cut { 0 } else { (edge * 255.0) as u8 }]);
        }
    }
    IconData { rgba, width: N as u32, height: N as u32 }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--page-file") {
        std::process::exit(i32::from(!game::write_paging()));
    }
    let given = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let root = game::root(given);
    if let Some(end) = parts::quiet(&args, &root) {
        std::process::exit(i32::from(end.is_err()));
    }
    let shot = args.iter().any(|a| a == "--shot");
    let kept = Config::load(&root);
    // `--size <w>x<h>`: for checking its look.
    let size = args.iter().position(|a| a == "--size").and_then(|i| args.get(i + 1)?.split_once('x')).and_then(|(w, h)| Some(vec2(w.parse().ok()?, h.parse().ok()?)));
    let size = size.unwrap_or(if shot { SIZE } else { opening(kept.window) });
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Fortuna")
            .with_inner_size(size)
            .with_min_inner_size(LEAST)
            .with_resizable(true)
            .with_decorations(false)
            .with_icon(mark()),
        centered: true,
        // The palms are bare triangles: their edges move by less than a pixel.
        multisampling: 4,
        ..Default::default()
    };
    eframe::run_native("Fortuna", options, Box::new(move |cc| Ok(Box::new(App::new(cc, &args)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Vec<Opt> {
        serde_json::from_str(include_str!("../assets/catalog.json")).unwrap()
    }

    #[test]
    fn every_option_named_here_is_in_the_layers_table() {
        let t = table();
        let has = |k: &str| t.iter().find(|o| o.key == k);
        for k in [UPSCALING, FRAMES, SCREEN, EFFECTS, WORLD, LATENCY, PANEL, SAVING, CAMERA, STICKS, NVIDIA_ONLY].concat() {
            assert!(has(k).is_some(), "{k}");
        }
        for (k, v) in [PS5_PRO, &FAR.concat()].concat() {
            assert!(v == "default" || has(k).is_some_and(|o| o.choices.iter().any(|c| c == v)), "{k} {v}");
        }
        for w in WORDS {
            assert!(has(w.0).is_some(), "{}", w.0);
        }
        for ([name, _], _, list) in PRESETS {
            for (k, v) in list {
                let o = has(k).unwrap_or_else(|| panic!("{name}: {k}"));
                assert!(*v == "default" || o.choices.iter().any(|c| c == v), "{name}: {k} = {v}");
            }
        }
    }

    #[test]
    fn anti_lag_has_amds_name_where_amds_driver_does_it() {
        for (card, two) in [("AMD Radeon RX 7800 XT", true), ("AMD Radeon RX 6600", true), ("AMD Radeon RX 9070 XT", true), ("AMD Radeon RX 5700 XT", false), ("AMD Radeon RX 580", false), ("NVIDIA GeForce RTX 4070", false), ("AMD Radeon(TM) Graphics", false)] {
            assert_eq!(game::Machine { card: card.to_owned(), ..Default::default() }.anti_lag_2(), two, "{card}");
        }
    }

    #[test]
    fn every_option_of_the_table_is_on_a_page() {
        let shown = [UPSCALING, FRAMES, SCREEN, EFFECTS, WORLD, LATENCY, PANEL, SAVING, CAMERA, STICKS].concat();
        let lost: Vec<_> = table().into_iter().filter(|o| o.page != "untested" && !shown.contains(&o.key.as_str())).map(|o| o.key).collect();
        assert_eq!(lost, ["resolution", "first_person_fov"], "the size is the launcher's own; the other has no choices in the table");
    }

    #[test]
    fn every_option_outside_the_expert_page_is_explained_in_polish() {
        let t = table();
        for o in t.iter().filter(|o| o.page != "untested" && o.key != "first_person_fov") {
            let ours = WORDS.iter().find(|w| w.0 == o.key);
            assert!(ours.is_some() || o.about_pl.is_some(), "{} has no Polish words", o.key);
            assert!(ours.is_some_and(|w| !w.1.is_empty()) || o.label_pl.is_some(), "{} has no Polish name", o.key);
        }
    }

    #[test]
    fn every_tab_of_the_advanced_page_has_a_fair_share() {
        let mut n = [0; 5];
        for o in table().iter().filter(|o| o.page == "untested") {
            n[kind(&o.key)] += 1;
        }
        assert_eq!(tabs(Page::Expert).len(), n.len());
        assert!(n.iter().all(|&n| (3..=28).contains(&n)), "{n:?}");
    }

    #[test]
    fn every_page_stands_where_its_number_says() {
        for (i, p) in PAGES.iter().enumerate() {
            assert!(p.0 as usize == i && tabs(p.0).iter().all(|t| !t.0.is_empty() && !t.1.is_empty()));
        }
    }

    #[test]
    fn a_window_of_any_size_has_room_for_the_pages() {
        for (w, h) in [(885.0, 555.0), (1000.0, 740.0), (1180.0, 740.0), (1366.0, 728.0), (1920.0, 1200.0), (3440.0, 1440.0), (3840.0, 2160.0)] {
            let k = scale(vec2(w, h));
            assert!(w / k >= SIZE.x - 1.0 && h / k >= SIZE.y - 1.0, "{w}x{h}: {k}");
        }
        assert_eq!(scale(SIZE), 1.0);
        assert!(scale(vec2(3840.0, 2160.0)) > 1.7);
        assert_eq!((opening([0.0; 2]), opening([f32::NAN, 900.0]), opening([300.0, 1000.0])), (SIZE, SIZE, vec2(LEAST.x, 1000.0)));
    }

    #[test]
    fn the_search_ignores_case_and_polish_letters() {
        assert_eq!(plain("  Cień ŻÓŁTY "), "cien zolty");
    }
}
