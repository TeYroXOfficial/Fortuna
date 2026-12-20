//! Mods and trainers. The layer loads every `.dll` and `.asi` of `mods`
//! beside `vodka.exe` (its `apps/larp/src/mods.rs`); some trainers come as a
//! library Windows loads with the program (`winmm.dll` beside `vodka.exe`).
//! One that is off lies in `mods-off`, where nothing reads it.
use crate::game::stamp;
use crate::lang::tr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ON: &str = "mods";
const OFF: &str = "mods-off";
/// Libraries of Windows that a trainer may stand in for beside the program.
const PROXIES: [&str; 9] = ["winmm.dll", "version.dll", "dinput8.dll", "dxgi.dll", "winhttp.dll", "wininet.dll", "dsound.dll", "xinput1_3.dll", "xinput1_4.dll"];
/// What a mod's archive has beside the mod that is of no use to the game.
/// Programs and scripts are never put in, nor started.
const LEFT: [&str; 10] = ["exe", "cmd", "bat", "ps1", "vbs", "js", "msi", "lnk", "url", "pdb"];
const ARCHIVES: [&str; 3] = ["zip", "7z", "rar"];
/// A mod's own settings, which the player may have changed.
const SETTINGS: [&str; 7] = ["ini", "cfg", "json", "toml", "xml", "yaml", "yml"];

#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub file: String,
    pub on: bool,
    /// Beside `vodka.exe` in place of a library of Windows.
    pub proxy: bool,
    pub bytes: u64,
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn proxy(p: &Path) -> bool {
    PROXIES.contains(&name(p).to_lowercase().as_str())
}

fn loads(p: &Path) -> bool {
    matches!(ext(p).as_str(), "dll" | "asi")
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    v.sort();
    v
}

pub fn look(root: &Path) -> Vec<Mod> {
    let one = |p: &PathBuf, on, proxy| Mod { file: name(p), on, proxy, bytes: p.metadata().map_or(0, |m| m.len()) };
    let mut v: Vec<Mod> = files(&root.join(ON)).iter().filter(|p| loads(p)).map(|p| one(p, true, false)).collect();
    v.extend(files(root).iter().filter(|p| proxy(p)).map(|p| one(p, true, true)));
    v.extend(files(&root.join(OFF)).iter().filter(|p| loads(p)).map(|p| one(p, false, proxy(p))));
    v.sort_by_key(|m| m.file.to_lowercase());
    v
}

fn home(root: &Path, m: &Mod) -> PathBuf {
    if !m.on { root.join(OFF) } else if m.proxy { root.to_owned() } else { root.join(ON) }
}

pub fn path(root: &Path, m: &Mod) -> PathBuf {
    home(root, m).join(&m.file)
}

/// Turns one on or off. Its own settings stay where they are.
pub fn switch(root: &Path, m: &Mod) -> Result<(), String> {
    let to = home(root, &Mod { on: !m.on, ..m.clone() });
    let new = to.join(&m.file);
    if new.exists() {
        return Err(format!("{} {}", tr("Jest tam już", "There already is"), new.display()));
    }
    std::fs::create_dir_all(&to).and_then(|()| std::fs::rename(path(root, m), new)).map_err(|e| format!("{}: {e}", m.file))
}

/// Into the bin of Windows, where it can be brought back from.
pub fn bin(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: the list of names ends in two zeros and outlives the call.
    let (r, stopped) = unsafe {
        let mut o: SHFILEOPSTRUCTW = std::mem::zeroed();
        o.wFunc = FO_DELETE;
        o.pFrom = from.as_ptr();
        o.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
        (SHFileOperationW(&mut o), o.fAnyOperationsAborted != 0)
    };
    if r == 0 && !stopped { Ok(()) } else { Err(format!("{} ({r:#x})", tr("Nie przeniesiono do kosza", "Not moved to the bin"))) }
}

/// What to put in from a folder: the mods themselves, and what lies with them.
struct Plan {
    /// From, and the path below `mods`.
    list: Vec<(PathBuf, PathBuf)>,
    /// A library to put beside `vodka.exe`.
    beside: Option<PathBuf>,
    /// The same mod in other guises: only one of them may run.
    same: Vec<PathBuf>,
}

fn all(dir: &Path, out: &mut Vec<PathBuf>, deep: u32) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (Ok(t), p) = (e.file_type(), e.path()) else { continue };
        if t.is_dir() && deep > 0 {
            all(&p, out, deep - 1);
        } else if t.is_file() {
            out.push(p);
        }
    }
}

fn plan(dir: &Path) -> Option<Plan> {
    let mut every = Vec::new();
    all(dir, &mut every, 8);
    every.sort();
    // The folder with a mod in it that is the least deep is the mod's own.
    let base = every.iter().filter(|p| loads(p)).min_by_key(|p| p.components().count())?.parent()?.to_owned();
    let top: Vec<PathBuf> = every.iter().filter(|p| loads(p) && p.parent() == Some(&base)).cloned().collect();
    let real: Vec<&PathBuf> = top.iter().filter(|p| !proxy(p)).collect();
    if real.is_empty() {
        let beside = top.first().cloned();
        return Some(Plan { list: Vec::new(), beside, same: top });
    }
    // `x.asi` and `x.dll` are one mod for two kinds of loader.
    let twice = |p: &Path| ext(p) == "dll" && real.iter().any(|q| ext(q) == "asi" && q.file_stem() == p.file_stem());
    let list = every
        .iter()
        .filter(|p| p.starts_with(&base) && !LEFT.contains(&ext(p).as_str()) && !(top.contains(p) && (proxy(p) || twice(p))))
        .filter(|p| !(p.parent() == Some(&base) && matches!(ext(p).as_str(), "" | "txt" | "md" | "png" | "jpg")))
        .map(|p| (p.clone(), p.strip_prefix(&base).unwrap().to_owned()))
        .collect();
    Some(Plan { list, beside: None, same: top })
}

/// Moves what is in the way to `mods-off/replaced`, so that nothing is lost.
fn aside(root: &Path, p: &Path) -> std::io::Result<()> {
    let dir = root.join(OFF).join("replaced").join(stamp());
    std::fs::create_dir_all(&dir)?;
    let to = (0..).map(|n| dir.join(if n == 0 { name(p) } else { format!("{n}-{}", name(p)) })).find(|t| !t.exists()).unwrap();
    std::fs::rename(p, to)
}

fn same(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.metadata().map(|m| m.len()).ok();
    n(a) == n(b) && std::fs::read(a).ok().zip(std::fs::read(b).ok()).is_some_and(|(a, b)| a == b)
}

/// Puts a mod in: a `.dll` or `.asi`, an archive with one, or its folder.
/// Nothing from it is started. Gives back the files the layer will load.
pub fn add(root: &Path, from: &Path) -> Result<Vec<String>, String> {
    let kind = ext(from);
    let temp = root.join(OFF).join(format!(".unpack-{}-{}", std::process::id(), stamp()));
    let end = if from.is_dir() {
        put_in(root, plan(from))
    } else if loads(from) {
        let one = vec![from.to_owned()];
        put_in(root, Some(if proxy(from) { Plan { list: Vec::new(), beside: Some(from.to_owned()), same: one } } else { Plan { list: vec![(from.to_owned(), name(from).into())], beside: None, same: one } }))
    } else if ARCHIVES.contains(&kind.as_str()) {
        unpack(from, &temp).and_then(|()| put_in(root, plan(&temp)))
    } else {
        Err(tr("To nie jest mod: potrzebny jest plik .asi, .dll, archiwum .zip albo folder.", "This is not a mod: an .asi or .dll file, a .zip archive or a folder is needed.").into())
    };
    if temp.exists() {
        let _ = std::fs::remove_dir_all(&temp);
    }
    end
}

/// With the `tar` of Windows, which refuses paths that lead out of the folder.
fn unpack(archive: &Path, to: &Path) -> Result<(), String> {
    let tar = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("System32").join("tar.exe");
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let ok = Command::new(tar).arg("-xf").arg(archive).arg("-C").arg(to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).status().is_ok_and(|s| s.success());
    if ok { Ok(()) } else { Err(tr("Nie udało się rozpakować archiwum. Rozpakuj je i dodaj folder.", "The archive could not be unpacked. Unpack it and add the folder.").into()) }
}

fn put_in(root: &Path, plan: Option<Plan>) -> Result<Vec<String>, String> {
    let plan = plan.ok_or_else(|| tr("Nie ma tam żadnego pliku .asi ani .dll.", "There is no .asi or .dll file there.").to_owned())?;
    let fail = |p: &Path, e: std::io::Error| format!("{}: {e}", name(p));
    // The same mod under another name would run twice.
    let now = look(root);
    for m in &now {
        let p = path(root, m);
        let takes = plan.beside.as_ref().is_some_and(|b| name(b).eq_ignore_ascii_case(&m.file)) || plan.list.iter().any(|(_, t)| t.to_string_lossy().eq_ignore_ascii_case(&m.file));
        if takes || (m.on && plan.same.iter().any(|s| same(s, &p))) {
            aside(root, &p).map_err(|e| fail(&p, e))?;
        }
    }
    if let Some(b) = &plan.beside {
        std::fs::copy(b, root.join(name(b))).map_err(|e| fail(b, e))?;
        return Ok(vec![name(b)]);
    }
    let mut put = Vec::new();
    for (from, below) in &plan.list {
        let to = root.join(ON).join(below);
        std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| fail(from, e))?;
        if to.exists() {
            if SETTINGS.contains(&ext(&to).as_str()) {
                continue;
            }
            aside(root, &to).map_err(|e| fail(&to, e))?;
        }
        std::fs::copy(from, &to).map_err(|e| fail(from, e))?;
        if loads(below) && below.components().count() == 1 {
            put.push(name(below));
        }
    }
    Ok(put)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fortuna-mods-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("game")).unwrap();
        d
    }
    fn write(p: PathBuf, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }
    fn shown(root: &Path) -> Vec<(String, bool, bool)> {
        look(root).into_iter().map(|m| (m.file, m.on, m.proxy)).collect()
    }

    #[test]
    fn a_trainer_in_three_guises_goes_in_once() {
        let d = dir("trainer");
        let (root, pack) = (d.join("game"), d.join("worldsmith"));
        write(pack.join("worldsmith.asi"), "mod");
        write(pack.join("worldsmith.dll"), "mod");
        write(pack.join("winmm.dll"), "proxy");
        write(pack.join("Install.cmd"), "x");
        write(pack.join("README.txt"), "x");
        // Already here in its third guise.
        write(root.join("winmm.dll"), "proxy");
        assert_eq!(shown(&root), [("winmm.dll".into(), true, true)]);
        assert_eq!(add(&root, &pack).unwrap(), ["worldsmith.asi"]);
        assert_eq!(shown(&root), [("worldsmith.asi".into(), true, false)]);
        assert_eq!(files(&root.join(ON)).len(), 1);
        // The proxy alone goes beside the program, and then is the only one.
        assert_eq!(add(&root, &pack.join("winmm.dll")).unwrap(), ["winmm.dll"]);
        assert!(root.join("winmm.dll").is_file());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn off_and_on_again() {
        let d = dir("switch");
        let root = d.join("game");
        write(root.join("winmm.dll"), "p");
        write(root.join("SDL3.dll"), "not a mod");
        write(root.join("mods").join("a.asi"), "a");
        for m in look(&root) {
            switch(&root, &m).unwrap();
        }
        assert_eq!(shown(&root), [("a.asi".into(), false, false), ("winmm.dll".into(), false, true)]);
        assert!(!root.join("winmm.dll").exists() && root.join("SDL3.dll").exists());
        for m in look(&root) {
            switch(&root, &m).unwrap();
        }
        assert!(root.join("winmm.dll").is_file() && root.join("mods").join("a.asi").is_file());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_update_from_an_archive_keeps_the_players_settings() {
        let d = dir("zip");
        let (root, pack) = (d.join("game"), d.join("pack"));
        write(root.join("mods").join("hook.dll"), "old");
        write(root.join("mods").join("hook.ini"), "mine");
        write(pack.join("Mod 1.2").join("hook.dll"), "new");
        write(pack.join("Mod 1.2").join("hook.ini"), "theirs");
        write(pack.join("Mod 1.2").join("setup.exe"), "x");
        write(pack.join("Mod 1.2").join("data").join("cars.txt"), "cars");
        let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("tar.exe");
        let zip = d.join("mod.zip");
        assert!(Command::new(tar).args(["-a", "-cf"]).arg(&zip).arg("-C").arg(&pack).arg("Mod 1.2").status().unwrap().success());
        assert_eq!(add(&root, &zip).unwrap(), ["hook.dll"]);
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        assert_eq!((read("mods/hook.dll"), read("mods/hook.ini"), read("mods/data/cars.txt")), ("new".into(), "mine".into(), "cars".into()));
        assert!(!root.join("mods").join("setup.exe").exists());
        let mut kept = Vec::new();
        all(&root.join(OFF), &mut kept, 5);
        assert!(kept.len() == 1 && std::fs::read_to_string(&kept[0]).unwrap() == "old", "{kept:?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn what_is_no_mod_is_refused() {
        let d = dir("none");
        write(d.join("a.txt"), "x");
        write(d.join("empty").join("readme.md"), "x");
        write(d.join("bad.zip"), "not an archive");
        for f in ["a.txt", "empty", "bad.zip"] {
            assert!(add(&d.join("game"), &d.join(f)).is_err(), "{f}");
        }
        assert!(look(&d.join("game")).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }
}
