//! What the game needs beside the launcher: what is there, what is missing,
//! and bringing it. Our own files come from inside this program, if it was
//! made as a full one ([`make_full`]); the makers' libraries from their own
//! public releases, checked against a known sum. The game itself is the
//! player's: it is only pointed at.
use crate::game::{LAYER, Machine};
use crate::lang::tr;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MARK: &[u8; 8] = b"FORTUNA1";
const RUNTIME: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
const RUNTIME_FILES: [&str; 3] = ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"];
const RUNTIME_BYTES: u64 = 25 << 20;
/// What a full launcher carries. Never the game, saves, caches or logs.
const CARRIED: [&str; 9] = [LAYER, "VERSION.txt", "LICENSE", "sdl3-license.txt", "SDL3.dll", "D3D12", "shader-replace", "dittosr", "fsr"];

/// A file of a maker's release: whole at `url`, or `packed` deflated bytes
/// of the archive there, from `at`.
#[derive(Deserialize, Clone)]
struct Remote {
    path: String,
    size: u64,
    sha256: String,
    url: String,
    at: u64,
    packed: u64,
}

impl Remote {
    fn bytes(&self) -> u64 {
        if self.packed == 0 { self.size } else { self.packed }
    }
}

/// A file inside this program.
#[derive(Serialize, Deserialize, Clone)]
struct Carried {
    path: String,
    at: u64,
    packed: u64,
    size: u64,
    sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Pack {
    pub version: String,
    files: Vec<Carried>,
    #[serde(skip)]
    exe: PathBuf,
    /// Where what is carried begins: the length of the bare program.
    start: u64,
    /// When this version was released (0: never).
    #[serde(default)]
    pub made: u64,
}

impl Pack {
    /// What `exe` carries; nothing for a bare launcher.
    pub fn of(exe: &Path) -> Pack {
        Self::read(exe).unwrap_or_default()
    }

    /// Whether our own build is inside.
    pub fn full(&self) -> bool {
        !self.under(LAYER).is_empty()
    }

    fn read(exe: &Path) -> Option<Pack> {
        let mut f = File::open(exe).ok()?;
        let end = f.seek(SeekFrom::End(0)).ok()?.checked_sub(16)?;
        let mut tail = [0u8; 16];
        f.seek(SeekFrom::Start(end)).ok()?;
        f.read_exact(&mut tail).ok()?;
        if &tail[8..] != MARK {
            return None;
        }
        let n = u64::from_le_bytes(tail[..8].try_into().unwrap());
        f.seek(SeekFrom::Start(end.checked_sub(n)?)).ok()?;
        let mut text = Vec::new();
        f.take(n).read_to_end(&mut text).ok()?;
        let mut p: Pack = serde_json::from_slice(&text).ok()?;
        p.exe = exe.to_owned();
        Some(p)
    }

    fn under(&self, name: &str) -> Vec<Carried> {
        self.files.iter().filter(|f| f.path == name || f.path.strip_prefix(name).is_some_and(|r| r.starts_with('/'))).cloned().collect()
    }

    /// Writes what is carried under `names` into `dir`, in that order.
    pub fn write_out(&self, names: &[&str], dir: &Path) -> Result<(), String> {
        let end = names.iter().flat_map(|n| self.under(n)).try_for_each(|c| put(dir, &c.path, &self.unpack(&c)?, &c.sha256));
        let _ = std::fs::remove_dir_all(dir.join(TEMP));
        end
    }

    fn unpack(&self, c: &Carried) -> Result<Vec<u8>, String> {
        let mut f = File::open(&self.exe).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(c.at)).map_err(|e| e.to_string())?;
        inflate(f.take(c.packed), c.size)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Need {
    /// The game does not start without it.
    Must,
    /// It starts, with less.
    Good,
    /// Of no use on this card.
    Not,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Here,
    /// To bring: the bytes to download (0: from inside this program).
    Missing(u64),
    /// Missing, and this launcher does not carry it.
    Nowhere,
    /// Here, but of another version than the one this launcher carries.
    Other,
}

#[derive(Clone)]
pub struct Part {
    pub id: &'static str,
    pub name: &'static str,
    pub why: &'static str,
    pub need: Need,
    pub state: State,
}

fn remotes() -> Vec<Remote> {
    serde_json::from_str(include_str!("../assets/parts.json")).expect("the list of parts is built in")
}

fn remote_of(id: &str) -> Vec<Remote> {
    let dir = match id {
        "d3d12" => "D3D12/",
        "pads" => "SDL3.dll",
        "fsr" => "fsr/",
        "dlss" => "dlss/",
        "streamline" => "streamline/",
        "xess" => "xess/",
        _ => return Vec::new(),
    };
    remotes().into_iter().filter(|r| r.path.starts_with(dir)).collect()
}

fn there(p: &Path) -> bool {
    p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn system(file: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("System32").join(file)
}

/// Every part, as it stands in `root`.
pub fn look(root: &Path, m: &Machine, pack: &Pack) -> Vec<Part> {
    let same = pack.files.is_empty() || pack.version == crate::game::version(root);
    let carried = |name: &str, here: bool| {
        if here && !same {
            State::Other
        } else if here {
            State::Here
        } else if pack.under(name).is_empty() {
            State::Nowhere
        } else {
            State::Missing(0)
        }
    };
    let remote = |id: &str| {
        let lost: Vec<_> = remote_of(id).into_iter().filter(|r| !there(&root.join(&r.path))).collect();
        // What is inside needs no download.
        let bytes = lost.iter().filter(|r| pack.under(&r.path).is_empty()).map(Remote::bytes).sum();
        if lost.is_empty() { State::Here } else { State::Missing(bytes) }
    };
    let shaders = root.join("shader-replace").read_dir().is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "dxil")))
        && pack.under("shader-replace").iter().all(|f| there(&root.join(&f.path)));
    let runtime = if RUNTIME_FILES.iter().all(|f| there(&system(f))) { State::Here } else { State::Missing(RUNTIME_BYTES) };
    let good = |yes| if yes { Need::Good } else { Need::Not };
    let part = |id, name, why, need, state| Part { id, name, why, need, state };
    vec![
        part(
            "layer",
            tr("Silnik uruchamiający grę", "The layer that runs the game"),
            tr("vodka.exe w naszej wersji. Bez niego nic nie ruszy.", "vodka.exe, our build. Nothing starts without it."),
            Need::Must,
            carried(LAYER, there(&root.join(LAYER))),
        ),
        part(
            "shaders",
            tr("Poprawione shadery", "Reworked shaders"),
            tr("Szybsze i poprawne efekty światła, cieni i odbić.", "Faster and correct light, shadows and reflections."),
            Need::Must,
            carried("shader-replace", shaders),
        ),
        part(
            "runtime",
            "Visual C++",
            tr("Biblioteki Microsoftu. Windows zapyta o zgodę na instalację.", "Microsoft's libraries. Windows will ask before installing."),
            Need::Must,
            runtime,
        ),
        part(
            "d3d12",
            "Direct3D 12",
            tr("Nowsza wersja niż ta w systemie, od Microsoftu.", "Newer than the one in the system, from Microsoft."),
            Need::Must,
            remote("d3d12"),
        ),
        part(
            "pads",
            tr("Obsługa padów", "Controllers"),
            tr("SDL3. Bez niego pad może nie działać.", "SDL3. A controller may not work without it."),
            Need::Must,
            remote("pads"),
        ),
        part(
            "fsr",
            "AMD FSR 4.1",
            tr("Skalowanie i generowanie klatek.", "Upscaling and frame generation."),
            Need::Good,
            remote("fsr"),
        ),
        part("dlss", "NVIDIA DLSS", tr("Skalowanie dla kart RTX.", "Upscaling for RTX cards."), good(m.rtx()), remote("dlss")),
        part(
            "streamline",
            tr("NVIDIA: generowanie klatek", "NVIDIA frame generation"),
            tr("DLSS Frame Generation i Reflex.", "DLSS Frame Generation and Reflex."),
            good(m.nvidia()),
            remote("streamline"),
        ),
        part("xess", "Intel XeSS", tr("Skalowanie i generowanie klatek na każdej karcie.", "Upscaling and frame generation on any card."), Need::Good, remote("xess")),
    ]
}

/// What is being brought, for the window.
#[derive(Default, Clone)]
pub struct Job {
    pub what: String,
    pub done: u64,
    pub total: u64,
    stop: bool,
    /// How it ended; an empty error is the player's own stop.
    pub over: Option<Result<(), String>>,
}

pub type Work = Arc<Mutex<Job>>;

fn job(w: &Work) -> std::sync::MutexGuard<'_, Job> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn state(w: &Work) -> Job {
    job(w).clone()
}

pub fn stop(w: &Work) {
    job(w).stop = true;
}

/// Half-made files; only this module writes there.
const TEMP: &str = ".fortuna-tmp";

/// Brings `list` into `root` beside the window's own work. `told` is called
/// when there is something new to show.
pub fn bring(root: PathBuf, list: Vec<Part>, pack: Pack, told: impl Fn() + Send + 'static) -> Work {
    let total = list.iter().map(|p| if let State::Missing(n) = p.state { n } else { 0 }).sum();
    let work: Work = Arc::new(Mutex::new(Job { total, ..Default::default() }));
    let w = work.clone();
    std::thread::spawn(move || {
        let end = list.iter().try_for_each(|p| {
            job(&w).what = p.name.into();
            told();
            one(&root, p.id, &pack, &w, &told).map_err(|e| if e.is_empty() { e } else { format!("{}: {e}", p.name) })
        });
        let _ = std::fs::remove_dir_all(root.join(TEMP));
        job(&w).over = Some(end);
        told();
    });
    work
}

fn one(root: &Path, id: &str, pack: &Pack, w: &Work, told: &dyn Fn()) -> Result<(), String> {
    // Another version is not written over: it is kept, to go back to.
    if matches!(id, "layer" | "shaders") && pack.full() && there(&root.join(LAYER)) && pack.version != crate::game::version(root) {
        let before = crate::versions::set_aside(root)?;
        return write(root, "layer", pack, w, told).map_err(|e| match crate::versions::put_back(root, &before) {
            Ok(()) => e,
            Err(b) => format!("{e} ({b})"),
        });
    }
    write(root, id, pack, w, told)
}

fn write(root: &Path, id: &str, pack: &Pack, w: &Work, told: &dyn Fn()) -> Result<(), String> {
    let own = match id {
        // With its shaders, as they belong together; the version last, as it
        // says that all the rest is here.
        "layer" => ["shader-replace", "LICENSE", "sdl3-license.txt", "dittosr", LAYER, "VERSION.txt"].iter().flat_map(|n| pack.under(n)).collect(),
        "shaders" => pack.under("shader-replace"),
        "d3d12" => pack.under("D3D12"),
        _ => Vec::new(),
    };
    for c in own.iter().filter(|c| !std::fs::read(root.join(&c.path)).is_ok_and(|d| sum(&d) == c.sha256)) {
        if job(w).stop {
            return Err(String::new());
        }
        put(root, &c.path, &pack.unpack(c)?, &c.sha256)?;
    }
    if id == "runtime" {
        return runtime(root, w, told);
    }
    for r in remote_of(id).iter().filter(|r| !there(&root.join(&r.path))) {
        let data = match pack.under(&r.path).first() {
            Some(c) => pack.unpack(c)?,
            None => {
                let range = (r.packed > 0).then(|| (r.at, r.at + r.packed - 1));
                let got = fetch(root, &r.url, range, r.bytes(), w, told)?;
                if r.packed > 0 { inflate(&got[..], r.size)? } else { got }
            }
        };
        put(root, &r.path, &data, &r.sha256)?;
    }
    Ok(())
}

fn inflate(from: impl Read, size: u64) -> Result<Vec<u8>, String> {
    let bad = || tr("plik jest uszkodzony", "the file is damaged").to_owned();
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(from).take(size + 1).read_to_end(&mut out).map_err(|_| bad())?;
    if out.len() as u64 == size { Ok(out) } else { Err(bad()) }
}

fn sum(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes a file only whole and only with the sum it must have.
fn put(root: &Path, path: &str, data: &[u8], sha256: &str) -> Result<(), String> {
    if !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(format!("{path}?"));
    }
    if sum(data) != sha256 {
        return Err(tr("suma kontrolna się nie zgadza, niczego nie zapisano", "the checksum does not match, nothing was written").into());
    }
    let to = root.join(path);
    let new = root.join(TEMP).join("new");
    let write = || {
        std::fs::create_dir_all(new.parent().unwrap())?;
        std::fs::create_dir_all(to.parent().unwrap())?;
        std::fs::write(&new, data)?;
        std::fs::rename(&new, &to)
    };
    write().map_err(|e| format!("{path}: {e}"))
}

/// Windows' own curl: it knows the system's certificates.
fn fetch(root: &Path, url: &str, range: Option<(u64, u64)>, bytes: u64, w: &Work, told: &dyn Fn()) -> Result<Vec<u8>, String> {
    let dir = root.join(TEMP);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let part = dir.join("part");
    let _ = std::fs::remove_file(&part);
    let mut c = Command::new(system("curl.exe"));
    // (The tests read an archive of their own from the disk.)
    let proto = if cfg!(test) { "=https,file" } else { "=https" };
    c.args(["--fail", "--location", "--silent", "--show-error", "--proto", proto, "--proto-redir", "=https"]);
    c.args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30", "--retry", "2", "--output"]).arg(&part);
    if let Some((a, b)) = range {
        c.args(["--range", &format!("{a}-{b}")]);
    }
    let mut child = c
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("curl.exe: {e}"))?;
    let before = job(w).done;
    let code = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if job(w).stop {
            let _ = child.kill();
            let _ = child.wait();
            return Err(String::new());
        }
        job(w).done = before + part.metadata().map_or(0, |m| m.len().min(bytes));
        told();
        std::thread::sleep(Duration::from_millis(120));
    };
    if !code.success() {
        let mut why = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut why);
        }
        return Err(format!("{} ({})", tr("nie udało się pobrać, sprawdź internet", "could not be downloaded, check the connection"), why.trim()));
    }
    job(w).done = before + bytes;
    std::fs::read(&part).map_err(|e| e.to_string())
}

/// Microsoft's installer. Its sum changes with each release, so its
/// signature is looked at instead.
fn runtime(root: &Path, w: &Work, told: &dyn Fn()) -> Result<(), String> {
    let data = fetch(root, RUNTIME, None, RUNTIME_BYTES, w, told)?;
    let exe = root.join(TEMP).join("vc_redist.x64.exe");
    std::fs::write(&exe, data).map_err(|e| e.to_string())?;
    let ask = "$s = Get-AuthenticodeSignature -LiteralPath $env:FORTUNA_FILE; \
               if ($s.Status -eq 'Valid' -and $s.SignerCertificate.Subject -like '*O=Microsoft Corporation*') { exit 0 } else { exit 1 }";
    let signed = Command::new(system("WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", ask])
        .env("FORTUNA_FILE", &exe)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    if !signed.is_ok_and(|s| s.success()) {
        return Err(tr("instalator nie ma podpisu Microsoftu, nie uruchomiono go", "the installer is not signed by Microsoft and was not run").into());
    }
    Command::new(&exe).args(["/install", "/passive", "/norestart"]).status().map_err(|e| e.to_string())?;
    if RUNTIME_FILES.iter().all(|f| there(&system(f))) {
        Ok(())
    } else {
        Err(tr("instalacja nie doszła do końca", "the installation did not finish").into())
    }
}

/// Without a window: `--make-full <file>`, or `--fill <id,id>` for parts by
/// name, or `--use-version <name>` for one kept here. `None` when neither was asked for.
pub fn quiet(args: &[String], root: &Path) -> Option<Result<(), String>> {
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let me = std::env::current_exe().ok()?;
    if let Some(to) = after("--make-full") {
        return Some(make_full(root, &me, Path::new(to), args.iter().any(|a| a == "--now").then(crate::game::now)).map(|_| ()));
    }
    if let Some(key) = after("--new-key") {
        return Some(crate::updates::new_key(Path::new(key)));
    }
    if let (Some(dir), Some(key)) = (after("--release"), after("--key")) {
        let notes = after("--notes").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let end = crate::updates::release(root, Path::new(dir), Path::new(key), &notes);
        if let Err(e) = &end {
            // (There is no console to say it in.)
            let _ = std::fs::write(Path::new(dir).join("blad.txt"), e);
        }
        return Some(end);
    }
    if let Some(name) = after("--use-version") {
        let kept = crate::versions::look(root, &Pack::default()).into_iter().find_map(|v| match v.place {
            crate::versions::Place::Folder(d) if v.name == *name => Some(d),
            _ => None,
        });
        return Some(match kept {
            _ if crate::game::layer_running() => Err(tr("Najpierw zamknij grę", "Close the game first").into()),
            Some(d) => crate::versions::switch(root, &d),
            None => Err(format!("{name}?")),
        });
    }
    let ids = after("--fill")?;
    let pack = Pack::of(&me);
    let list = look(root, &Machine::read(), &pack).into_iter().filter(|p| ids.split(',').any(|i| i == p.id) && matches!(p.state, State::Missing(_) | State::Other)).collect();
    let w = bring(root.to_owned(), list, pack, || ());
    loop {
        if let Some(end) = state(&w).over {
            return Some(end);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn walk(at: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if at.is_file() {
        out.push(at.to_owned());
    } else if at.is_dir() {
        for e in std::fs::read_dir(at)? {
            walk(&e?.path(), out)?;
        }
    }
    Ok(())
}

/// Writes `to`: this launcher with our own files of `root` inside, so that
/// it alone is enough on another PC. `made`: released now; else a copy of this
/// one, as old as it is.
pub fn make_full(root: &Path, exe: &Path, to: &Path, made: Option<u64>) -> Result<u64, String> {
    let say = |e: std::io::Error| e.to_string();
    if !there(&root.join(LAYER)) {
        return Err(format!("{LAYER}?"));
    }
    let old = Pack::of(exe);
    let mut out = std::fs::read(exe).map_err(say)?;
    if old.start > 0 {
        out.truncate(old.start as usize);
    }
    let mut pack = Pack { version: crate::game::version(root), start: out.len() as u64, made: made.unwrap_or(old.made), ..Default::default() };
    for name in CARRIED {
        let mut files = Vec::new();
        walk(&root.join(name), &mut files).map_err(say)?;
        files.sort();
        for f in files {
            let data = std::fs::read(&f).map_err(say)?;
            let path = f.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            let at = out.len() as u64;
            let mut z = flate2::write::DeflateEncoder::new(&mut out, flate2::Compression::new(7));
            z.write_all(&data).and_then(|()| z.finish().map(|_| ())).map_err(say)?;
            pack.files.push(Carried { path, at, packed: out.len() as u64 - at, size: data.len() as u64, sha256: sum(&data) });
        }
    }
    let index = serde_json::to_vec(&pack).map_err(|e| e.to_string())?;
    out.extend(&index);
    out.extend((index.len() as u64).to_le_bytes());
    out.extend(MARK);
    let new = to.with_extension("new");
    std::fs::write(&new, &out).and_then(|()| std::fs::rename(&new, to)).map_err(say)?;
    Ok(out.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fortuna-parts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_full_launcher_fills_an_empty_folder() {
        let (a, b) = (dir("from"), dir("to"));
        std::fs::create_dir_all(a.join("shader-replace/no-ray")).unwrap();
        std::fs::create_dir_all(a.join("data")).unwrap();
        for (f, t) in [
            (LAYER, "layer ".repeat(900)),
            ("VERSION.txt", "v9\n".into()),
            ("shader-replace/x.dxil", "x".into()),
            ("shader-replace/no-ray/y.dxil", "y".into()),
            ("winmm.dll", "a mod".into()),
            ("data/save", "mine".into()),
        ] {
            std::fs::write(a.join(f), t).unwrap();
        }
        let bare = a.join("bare.exe");
        std::fs::write(&bare, b"MZ the bare program").unwrap();
        assert!(Pack::of(&bare).files.is_empty());
        let full = a.join("full.exe");
        make_full(&a, &bare, &full, Some(7)).unwrap();
        let pack = Pack::of(&full);
        assert!(pack.version.contains("v9") && pack.full() && !Pack::default().full());
        assert!(pack.files.iter().all(|f| f.path != "winmm.dll" && !f.path.starts_with("data")), "only our own files go along");
        // A full one made from a full one is not twice the size.
        let again = a.join("again.exe");
        make_full(&a, &full, &again, None).unwrap();
        assert_eq!(Pack::of(&again).made, 7);
        assert!(std::fs::read(&full).unwrap() == std::fs::read(&again).unwrap());

        let m = Machine::default();
        let state = |p: &Pack, id: &str| look(&b, &m, p).into_iter().find(|p| p.id == id).unwrap().state;
        assert_eq!(state(&Pack::default(), "layer"), State::Nowhere);
        assert_eq!(state(&pack, "layer"), State::Missing(0));
        let w = Work::default();
        for id in ["layer", "shaders"] {
            one(&b, id, &pack, &w, &|| ()).unwrap();
            assert_eq!(state(&pack, id), State::Here);
        }
        assert_eq!(std::fs::read(b.join(LAYER)).unwrap(), std::fs::read(a.join(LAYER)).unwrap());
        assert_eq!(std::fs::read(b.join("shader-replace/no-ray/y.dxil")).unwrap(), b"y");
        // An older one is told apart and replaced whole.
        for f in ["VERSION.txt", LAYER, "shader-replace/x.dxil"] {
            std::fs::write(b.join(f), "v8").unwrap();
        }
        assert_eq!(state(&pack, "layer"), State::Other);
        one(&b, "layer", &pack, &w, &|| ()).unwrap();
        assert_eq!(state(&pack, "layer"), State::Here);
        assert_eq!(std::fs::read(b.join("shader-replace/x.dxil")).unwrap(), b"x");
        assert_eq!(std::fs::read(b.join("wersje/v8/shader-replace/x.dxil")).unwrap(), b"v8", "the one before is kept");
        // Stopped half way, the one before is back in its place.
        std::fs::write(b.join("VERSION.txt"), "v8").unwrap();
        w.lock().unwrap().stop = true;
        assert!(one(&b, "layer", &pack, &w, &|| ()).is_err());
        assert!(crate::game::version(&b) == "v8" && b.join(LAYER).is_file() && b.join("shader-replace/x.dxil").is_file());
        for d in [a, b] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_file_with_another_sum_or_place_is_not_written() {
        let d = dir("sum");
        assert!(put(&d, "a.dll", b"abc", &sum(b"abd")).is_err() && !d.join("a.dll").exists());
        assert!(put(&d, "../a.dll", b"abc", &sum(b"abc")).is_err());
        assert!(put(&d, "C:/a.dll", b"abc", &sum(b"abc")).is_err());
        put(&d, "x/a.dll", b"abc", &sum(b"abc")).unwrap();
        assert!(inflate(&b"\x03\x00"[..], 1).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_piece_of_an_archive_is_fetched_and_unpacked() {
        let d = dir("fetch");
        let want = b"a library ".repeat(5000);
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
        z.write_all(&want).unwrap();
        let packed = z.finish().unwrap();
        let archive = d.join("a.zip");
        std::fs::write(&archive, [&b"before"[..], &packed, b"after"].concat()).unwrap();
        let url = format!("file:///{}", archive.to_string_lossy().replace('\\', "/"));
        let n = packed.len() as u64;
        let w = Work::default();
        let got = fetch(&d, &url, Some((6, 5 + n)), n, &w, &|| ()).unwrap();
        assert!(inflate(&got[..], want.len() as u64).unwrap() == want && state(&w).done == n);
        assert!(fetch(&d, &format!("{url}.none"), None, 1, &w, &|| ()).is_err());
        assert!(fetch(&d, "http://127.0.0.1:9/a", None, 1, &w, &|| ()).is_err(), "only https");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_card_gets_the_libraries_it_can_use() {
        let d = dir("need");
        let good = |card: &str| {
            let m = Machine { card: card.into(), ..Default::default() };
            look(&d, &m, &Pack::default()).into_iter().filter(|p| p.need == Need::Good).map(|p| p.id).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(good("NVIDIA GeForce RTX 3060"), "fsr dlss streamline xess");
        assert_eq!(good("NVIDIA GeForce GTX 1060 6GB"), "fsr streamline xess");
        assert_eq!(good("AMD Radeon RX 5700 XT"), "fsr xess");
        assert_eq!(good("Intel(R) Arc(TM) A770 Graphics"), "fsr xess");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn every_library_comes_from_its_maker_over_https() {
        let all = remotes();
        assert_eq!(all.len(), 15);
        for r in &all {
            let from = [
                "https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/",
                "https://github.com/libsdl-org/SDL/",
                "https://github.com/NVIDIA-RTX/Streamline/",
                "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/",
                "https://raw.githubusercontent.com/NVIDIA/DLSS/",
                "https://raw.githubusercontent.com/intel/xess/",
            ];
            assert!(from.iter().any(|f| r.url.starts_with(f)) && r.sha256.len() == 64, "{}", r.path);
        }
        let used: usize = ["d3d12", "pads", "fsr", "dlss", "streamline", "xess"].iter().map(|i| remote_of(i).len()).sum();
        assert_eq!(used, all.len());
    }
}
