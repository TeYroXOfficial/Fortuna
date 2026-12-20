//! Everything outside the window: the folder of the build, the machine, the
//! launcher's own choices, and starting the game the way
//! `Launch-LARP-NoMesh.ps1` does.
use crate::lang::{polish, tr};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const LAYER: &str = "vodka.exe";
pub const TITLE_ID: &str = "7952987A";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The sizes the layer offers (`LARP_RESOLUTION`).
pub const SIZES: [&str; 11] = [
    "3840x2400", "3840x2160", "3440x1440", "2560x1600", "2560x1440", "1920x1200", "1920x1080", "1680x1050", "1664x936",
    "1280x800", "1280x720",
];

/// [`Config::resolution`] for the picture of the console itself.
pub const AS_CONSOLE: &str = "console";

/// What is passed at the start (the settings file has no line for these).
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub game_exe: String,
    pub console: String,
    pub resolution: String,
    pub shadows: String,
    pub prompts: String,
    pub anisotropy: String,
    pub amd_fast_fp: String,
    pub stream_budget: u32,
    pub card_budget: u32,
    pub debug: bool,
    /// `0`: without the card's mesh shaders, the way older cards run it.
    pub mesh: String,
    /// How much `prepare-shaders` makes: `fast`, `balanced`, `full`.
    pub prepare: String,
    /// Shaders first, then the game.
    pub prepare_first: bool,
    /// What they were last all made for (`shaders::key`).
    pub shaders_for: String,
    pub after_start: String,
    /// `pl`, `en`, or nothing for the system's.
    pub language: String,
    pub played_s: u64,
    pub last_played: u64,
    /// Play times and crashes to the maker: `1`, `0`, or not yet asked.
    pub reports: String,
    /// `0`: new versions of this launcher are not looked for.
    pub updates: String,
    /// The player's number in them, and the name they chose.
    pub player: String,
    pub nick: String,
    /// The launcher's window: its size in points, and `max`, `full` or nothing.
    pub window: [f32; 2],
    pub window_mode: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            game_exe: String::new(),
            console: "series-x".into(),
            resolution: String::new(),
            shadows: "0".into(),
            prompts: "auto".into(),
            anisotropy: "16".into(),
            amd_fast_fp: "safe".into(),
            stream_budget: 0,
            card_budget: 0,
            debug: false,
            mesh: String::new(),
            prepare: "fast".into(),
            prepare_first: false,
            shaders_for: String::new(),
            after_start: "minimize".into(),
            language: String::new(),
            played_s: 0,
            last_played: 0,
            reports: String::new(),
            updates: "1".into(),
            player: String::new(),
            nick: String::new(),
            window: [0.0; 2],
            window_mode: String::new(),
        }
    }
}

impl Config {
    fn path(root: &Path) -> PathBuf {
        root.join("fortuna.json")
    }

    /// Ours, or at the first start the game's place and the choices made in
    /// the script's setup. That file is only read.
    pub fn load(root: &Path) -> Config {
        if let Some(c) = read_json::<Config>(&Self::path(root)) {
            return c;
        }
        let mut c = Config::default();
        if let Some(old) = read_json::<serde_json::Value>(&root.join("vodka-nomesh-config.json")) {
            let text = |k: &str| old[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
            if let Some(v) = text("gameExe") { c.game_exe = v }
            if let Some(v) = text("shadowMode") { c.shadows = v }
            if let Some(v) = text("prompts") { c.prompts = v }
            if let Some(v) = text("resolution").filter(|v| SIZES.contains(&v.as_str())) { c.resolution = v }
            c.stream_budget = old["streamBudget"].as_u64().unwrap_or(0) as u32;
        }
        c
    }

    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        let new = root.join("fortuna.json.new");
        std::fs::write(&new, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(new, Self::path(root))
    }
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The folder with the layer: the one given, the launcher's own, its parent,
/// or `Fortuna` beside it. Where there is none yet, the launcher's own folder
/// if it is alone there, else a `Fortuna` of its own: a launcher dropped on a
/// desktop must not spread its files there.
pub fn root(given: Option<PathBuf>) -> PathBuf {
    let own = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default();
    if let Some(d) = given.filter(|d| d.is_dir()) {
        return d;
    }
    let beside = own.join("Fortuna");
    [own.clone(), own.parent().map(Path::to_owned).unwrap_or_default(), beside.clone()]
        .into_iter()
        .find(|d| d.join(LAYER).is_file())
        .unwrap_or(if alone(&own) { own } else { beside })
}

fn alone(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|d| d.flatten().all(|e| e.path().is_file() && e.file_name().to_string_lossy().to_lowercase().starts_with("fortuna")))
}

pub fn settings_file(root: &Path) -> PathBuf {
    let data = root.join("data");
    std::fs::read_dir(&data)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("settings.ini"))
        .find(|p| p.is_file())
        .unwrap_or_else(|| data.join(TITLE_ID).join("settings.ini"))
}

pub fn version(root: &Path) -> String {
    std::fs::read_to_string(root.join("VERSION.txt")).map(|s| s.trim().to_owned()).unwrap_or_default()
}

#[derive(Clone, Default)]
pub struct Machine {
    pub card: String,
    pub vram_gb: f32,
    pub ram_gb: f32,
    /// What Windows lends to all programs together now: RAM and page file.
    pub lends_gb: f32,
    /// The most it may lend, where the page file is of a set size or off.
    pub lends_most_gb: Option<f32>,
    pub threads: usize,
    pub screen: (u32, u32, u32),
}

impl Machine {
    pub fn nvidia(&self) -> bool {
        self.card.to_ascii_uppercase().contains("NVIDIA")
    }
    pub fn amd(&self) -> bool {
        let c = self.card.to_ascii_uppercase();
        c.contains("AMD") || c.contains("RADEON")
    }
    /// Whether AMD's driver can be counted on for Anti-Lag 2: RX 6000 and
    /// newer. (It should on the RX 5000 too, where players find it missing.)
    pub fn anti_lag_2(&self) -> bool {
        let digits = self.card.to_ascii_uppercase().split_once("RX ").map(|(_, r)| r.chars().take_while(char::is_ascii_digit).collect::<String>());
        self.amd() && digits.is_some_and(|d| d.len() == 4 && d.parse::<u32>().is_ok_and(|n| n >= 6000))
    }
    /// The screen's own size, if the layer offers it.
    pub fn native(&self) -> Option<String> {
        let s = format!("{}x{}", self.screen.0, self.screen.1);
        SIZES.contains(&s.as_str()).then_some(s)
    }

    pub fn read() -> Machine {
        use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = Machine { threads: std::thread::available_parallelism().map_or(0, |n| n.get()), ..Default::default() };
        // SAFETY: both structs are plain data with their sizes set.
        unsafe {
            let mut mode: DEVMODEW = std::mem::zeroed();
            mode.dmSize = size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) != 0 {
                m.screen = (mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency);
            }
            let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
            mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut mem) != 0 {
                m.ram_gb = mem.ullTotalPhys as f32 / (1u64 << 30) as f32;
                m.lends_gb = mem.ullTotalPageFile as f32 / (1u64 << 30) as f32;
                m.lends_most_gb = page_files().and_then(|l| page_most_mb(&l)).map(|mb| (m.ram_gb + mb as f32 / 1024.0).max(m.lends_gb));
            }
        }
        if let Some(card) = cards().into_iter().next() {
            (m.card, m.vram_gb) = card;
        }
        m
    }
}

/// The page files Windows is set to keep.
fn page_files() -> Option<Vec<String>> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ, RegGetValueW};
    let (key, name) = (wide("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management"), wide("PagingFiles"));
    let mut b = [0u16; 2048];
    let mut n = size_of_val(&b) as u32;
    // SAFETY: the buffer and its size go together; the names end in a zero.
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_MULTI_SZ, std::ptr::null_mut(), b.as_mut_ptr().cast(), &mut n) };
    (r == 0).then(|| b[..(n as usize / 2).min(b.len())].split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect())
}

/// The most the page files may grow to; `None` where Windows sizes any of
/// them itself. A line is `C:\\pagefile.sys 2048 4096`, with no sizes or
/// `0 0` for Windows' own choice.
fn page_most_mb(list: &[String]) -> Option<u64> {
    let mut sum = 0;
    for l in list {
        let mut w = l.rsplitn(3, ' ');
        match (w.next().and_then(|n| n.parse::<u64>().ok()), w.next().and_then(|n| n.parse::<u64>().ok())) {
            (Some(most), Some(_)) if most > 0 => sum += most,
            _ => return None,
        }
    }
    Some(sum)
}

impl Machine {
    /// The game takes up to about 24 GB, the card's share with it; Windows
    /// and other programs take theirs on top.
    pub fn lends_too_little(&self) -> bool {
        self.lends_most_gb.is_some_and(|g| g < 44.0)
    }
}

/// Windows' own window with the page file, under its Advanced tab.
pub fn open_paging() {
    let _ = Command::new("explorer.exe").arg("C:\\Windows\\System32\\SystemPropertiesPerformance.exe").spawn();
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The cards in this computer and the memory of their own in GB, in the order the layer
/// takes them (`select_device` of larp-gpu's host.rs): the fastest first. The registry is no
/// place to ask: the drivers of cards taken out stay listed there.
fn cards() -> Vec<(String, f32)> {
    use windows::Win32::Graphics::Dxgi::*;
    // SAFETY: calls on a live factory and its adapters.
    unsafe {
        let Ok(f) = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) else { return Vec::new() };
        (0..)
            .map_while(|i| f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok())
            .filter_map(|a| a.GetDesc1().ok())
            // Not Windows' own renderer in software.
            .filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 && (d.VendorId, d.DeviceId) != (0x1414, 0x8c))
            .map(|d| {
                let name: Vec<u16> = d.Description.iter().copied().take_while(|&c| c != 0).collect();
                (String::from_utf16_lossy(&name).trim().to_owned(), d.DedicatedVideoMemory as f32 / (1u64 << 30) as f32)
            })
            .collect()
    }
}

/// Whether Windows is set to animate windows at all.
pub fn animations() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = 1i32;
    // SAFETY: the parameter is a BOOL the call writes.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

/// A layer started by anyone (the .cmd files too).
pub fn layer_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    // SAFETY: the snapshot is walked with a struct of the right size, then closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut p: PROCESSENTRY32W = std::mem::zeroed();
        p.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut p);
        let mut found = false;
        while more != 0 && !found {
            let n = p.szExeFile.iter().position(|&c| c == 0).unwrap_or(p.szExeFile.len());
            found = String::from_utf16_lossy(&p.szExeFile[..n]).eq_ignore_ascii_case(LAYER);
            more = Process32NextW(snap, &mut p);
        }
        CloseHandle(snap);
        found
    }
}

/// Asks for the game's program. None: closed without a choice.
pub fn pick_game() -> Option<String> {
    pick_file(
        tr("Wskaż game_scarlett_master.exe", "Choose game_scarlett_master.exe"),
        tr("Gra (game_scarlett_master.exe)\0*.exe\0", "Game (game_scarlett_master.exe)\0*.exe\0"),
    )
}

/// Asks for a file; `filter` is names and patterns, each ended by a zero.
pub fn pick_file(title: &str, filter: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let (title, filter) = (wide(title), wide(filter));
    let mut file = vec![0u16; 2048];
    // SAFETY: every pointer outlives the call, and the buffer's length is given.
    let ok = unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrTitle = title.as_ptr();
        o.lpstrFile = file.as_mut_ptr();
        o.nMaxFile = file.len() as u32;
        o.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        GetOpenFileNameW(&mut o)
    };
    let n = file.iter().position(|&c| c == 0)?;
    (ok != 0).then(|| String::from_utf16_lossy(&file[..n]))
}

/// Asks for a folder.
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW, SHGetPathFromIDListW};
    let title = wide(title);
    let mut path = [0u16; 260];
    // SAFETY: the title outlives the call, the path has the length the call
    // asks for, and the list it gives is freed once. (The window has already
    // set COM up on this thread.)
    let ok = unsafe {
        let mut b: BROWSEINFOW = std::mem::zeroed();
        b.lpszTitle = title.as_ptr();
        b.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        let list = SHBrowseForFolderW(&b);
        if list.is_null() {
            return None;
        }
        let ok = SHGetPathFromIDListW(list, path.as_mut_ptr());
        CoTaskMemFree(list.cast());
        ok != 0
    };
    let n = path.iter().position(|&c| c == 0)?;
    (ok && n > 0).then(|| String::from_utf16_lossy(&path[..n]).into())
}

/// A moment in local time, as `20.12.2026 02:20`.
pub fn when(unix: u64) -> String {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let t = (unix + 11_644_473_600) * 10_000_000;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    // SAFETY: plain data in and out; no zone given means the system's.
    let l: SYSTEMTIME = unsafe {
        let (mut u, mut l) = (std::mem::zeroed(), std::mem::zeroed());
        if FileTimeToSystemTime(&f, &mut u) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l) == 0 {
            return String::new();
        }
        l
    };
    format!("{:02}.{:02}.{} {:02}:{:02}", l.wDay, l.wMonth, l.wYear, l.wHour, l.wMinute)
}

/// Opens a folder, a text file or a web address with what Windows has for it.
pub fn open(path: &Path) {
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

/// Opens the folder of a file with the file picked out.
pub fn show(path: &Path) {
    let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

pub struct Running {
    child: Child,
    pub since: Instant,
    pub log: PathBuf,
    stopped: bool,
}

pub struct Ended {
    pub code: Option<i32>,
    pub played: Duration,
    pub log: PathBuf,
    /// The player ended it from here.
    pub stopped: bool,
}

/// The variables and arguments of a start.
pub fn plan(root: &Path, c: &Config, native: Option<String>) -> (Vec<(&'static str, String)>, Vec<String>) {
    let game = PathBuf::from(&c.game_exe);
    let path = |p: PathBuf| p.to_string_lossy().into_owned();
    let mut env = vec![
        ("LARP_HOME", path(root.to_owned())),
        ("LARP_DATA_DIR", path(root.join("data"))),
        ("LARP_CACHE_DIR", path(root.join("cache"))),
        ("LARP_GAME_DIR", path(game.parent().map(Path::to_owned).unwrap_or_default())),
        ("LARP_ALLOW_NO_RT", "1".into()),
        ("LARP_DSP_REVERB", "1".into()),
        ("LARP_SKIP_SHADOW_MESH", c.shadows.clone()),
        ("LARP_PROMPTS", c.prompts.clone()),
    ];
    for (var, dir) in [("LARP_SHADER_REPLACE", "shader-replace"), ("LARP_FSR_PATH", "fsr")] {
        if root.join(dir).is_dir() {
            env.push((var, path(root.join(dir))));
        }
    }
    env.extend(c.size(native).map(|s| ("LARP_RESOLUTION", s)));
    if c.resolution == AS_CONSOLE {
        // The game's own upscaler too, as there; the player's choice stays in
        // the settings file for the other sizes.
        env.push(("LARP_UPSCALER", "off".into()));
    }
    if !c.anisotropy.is_empty() {
        env.push(("LARP_ANISOTROPY", c.anisotropy.clone()));
    }
    if !c.amd_fast_fp.is_empty() {
        env.push(("LARP_AMD_FAST_FP", c.amd_fast_fp.clone()));
    }
    if c.mesh == "0" {
        env.push(("LARP_MESH_EMULATION", "1".into()));
    }
    if c.debug {
        env.extend([("LARP_D3D12_DRED", "1".into()), ("LARP_D3D12_DEBUG", "1".into())]);
    }
    let mut args: Vec<String> = ["run", "--execute", "--console", &c.console].map(str::to_owned).to_vec();
    for (flag, mb) in [("--stream-budget", c.stream_budget), ("--card-budget", c.card_budget)] {
        if mb > 0 {
            args.extend([flag.to_owned(), mb.to_string()]);
        }
    }
    args.push(c.game_exe.clone());
    (env, args)
}

impl Config {
    /// The size the game picks on the console chosen.
    pub fn console_size(&self) -> &'static str {
        if self.console == "series-s" { "1920x1080" } else { "3840x2160" }
    }

    /// The size of the final picture; nothing where the game settles it.
    pub fn size(&self, screen: Option<String>) -> Option<String> {
        match self.resolution.as_str() {
            "" => screen,
            AS_CONSOLE => Some(self.console_size().to_owned()),
            s => Some(s.to_owned()),
        }
    }
}

impl Running {
    pub fn start(root: &Path, c: &Config, native: Option<String>, more: Vec<(&'static str, String)>) -> Result<Running, String> {
        let layer = root.join(LAYER);
        if !layer.is_file() {
            return Err(if polish() { format!("Nie ma pliku {}. Fortuna musi leżeć w folderze z {LAYER}.", layer.display()) } else { format!("{} is missing. Fortuna must be in the folder with {LAYER}.", layer.display()) });
        }
        if !Path::new(&c.game_exe).is_file() {
            return Err(tr("Nie znaleziono pliku gry. Wskaż game_scarlett_master.exe w zakładce System.", "The game file was not found. Choose game_scarlett_master.exe under System.").into());
        }
        if layer_running() {
            return Err(tr("Gra już działa. Zamknij ją, zanim uruchomisz kolejną.", "The game is already running. Close it before starting another.").into());
        }
        for dir in ["data", "cache", "logs"] {
            std::fs::create_dir_all(root.join(dir)).map_err(|e| format!("{} {dir}: {e}", tr("Nie można utworzyć folderu", "Could not create the folder")))?;
        }
        let log = root.join("logs").join(format!("{}-{}.log", if c.debug { "dred" } else { "larp" }, stamp()));
        let out = File::create(&log).map_err(|e| format!("{}: {e}", tr("Nie można utworzyć logu", "Could not create the log")))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let (env, args) = plan(root, c, native);
        let child = Command::new(&layer)
            .args(args)
            .envs(env)
            .envs(more)
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("{} {LAYER}: {e}", tr("Nie udało się uruchomić", "Could not start")))?;
        Ok(Running { child, since: Instant::now(), log, stopped: false })
    }

    pub fn ended(&mut self) -> Option<Ended> {
        let code = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(s)) => s.code(),
            Err(_) => None,
        };
        Some(Ended { code, played: self.since.elapsed(), log: self.log.clone(), stopped: self.stopped })
    }

    pub fn kill(&mut self) {
        self.stopped = true;
        let _ = self.child.kill();
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Local `yyyyMMdd-HHmmss`, as the script names its logs.
pub fn stamp() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: the call fills the struct.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_file_of_a_set_size_is_told_from_windows_own() {
        let most = |l: &[&str]| page_most_mb(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(most(&["?:\\pagefile.sys"]), None);
        assert_eq!(most(&["C:\\pagefile.sys 0 0"]), None);
        assert_eq!(most(&["C:\\pagefile.sys 1024 2048", "D:\\pagefile.sys 16 4096"]), Some(6144));
        assert_eq!(most(&[]), Some(0));
        let m = |g| Machine { lends_most_gb: g, ..Default::default() }.lends_too_little();
        assert!(m(Some(32.0)) && !m(Some(64.0)) && !m(None));
    }

    #[test]
    fn a_start_is_what_the_script_and_its_shortcut_give() {
        let root = std::env::temp_dir().join(format!("fortuna-plan-{}", std::process::id()));
        std::fs::create_dir_all(root.join("fsr")).unwrap();
        let mut c = Config { game_exe: r"D:\g\game_scarlett_master.exe".into(), ..Default::default() };
        let (env, args) = plan(&root, &c, Some("1920x1200".into()));
        let get = |k: &str| env.iter().find(|e| e.0 == k).map(|e| e.1.as_str());
        assert_eq!(args, ["run", "--execute", "--console", "series-x", r"D:\g\game_scarlett_master.exe"]);
        assert_eq!(get("LARP_GAME_DIR"), Some(r"D:\g"));
        assert_eq!(get("LARP_RESOLUTION"), Some("1920x1200"));
        assert_eq!((get("LARP_ANISOTROPY"), get("LARP_AMD_FAST_FP")), (Some("16"), Some("safe")));
        assert_eq!((get("LARP_SKIP_SHADOW_MESH"), get("LARP_ALLOW_NO_RT"), get("LARP_DSP_REVERB")), (Some("0"), Some("1"), Some("1")));
        assert!(get("LARP_FSR_PATH").is_some() && get("LARP_SHADER_REPLACE").is_none() && get("LARP_D3D12_DEBUG").is_none());
        assert!(get("LARP_MESH_EMULATION").is_none());
        c.mesh = "0".into();
        assert!(plan(&root, &c, None).0.contains(&("LARP_MESH_EMULATION", "1".into())));
        (c.stream_budget, c.resolution) = (3000, "1280x720".into());
        let (env, args) = plan(&root, &c, Some("1920x1200".into()));
        assert_eq!(args[4..6], ["--stream-budget", "3000"]);
        assert!(env.contains(&("LARP_RESOLUTION", "1280x720".into())) && !env.iter().any(|e| e.0 == "LARP_UPSCALER"));
        c.resolution = AS_CONSOLE.into();
        for (console, size) in [("series-x", "3840x2160"), ("series-s", "1920x1080")] {
            c.console = console.into();
            let (env, _) = plan(&root, &c, Some("1920x1200".into()));
            assert!(env.contains(&("LARP_RESOLUTION", size.into())) && env.contains(&("LARP_UPSCALER", "off".into())), "{console}");
            assert!(SIZES.contains(&size));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_moment_is_told_in_local_time() {
        let w = when(1_797_729_610);
        assert!(w.ends_with(":20") && w.contains(".12.2026 "), "{w}");
    }

    #[test]
    fn the_scripts_choices_are_taken_over_once() {
        let root = std::env::temp_dir().join(format!("fortuna-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("vodka-nomesh-config.json"), "\u{feff}{\"gameExe\":\"D:\\\\g.exe\",\"shadowMode\":\"far\",\"resolution\":\"\",\"streamBudget\":3000}").unwrap();
        let mut c = Config::load(&root);
        assert_eq!((c.game_exe.as_str(), c.shadows.as_str(), c.stream_budget, c.resolution.as_str()), (r"D:\g.exe", "far", 3000, ""));
        c.shadows = "0".into();
        c.save(&root).unwrap();
        assert!(Config::load(&root) == c);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod card_tests {
    /// Prints what the launcher takes for the card, with the rest after it.
    #[test]
    fn the_cards_are_named_and_none_is_the_software_renderer() {
        let cards = super::cards();
        println!("cards: {cards:?}");
        assert!(cards.iter().all(|(name, _)| !name.is_empty() && !name.contains("Basic Render")));
        assert_eq!(super::Machine::read().card, cards.first().map(|c| c.0.clone()).unwrap_or_default());
    }
}
