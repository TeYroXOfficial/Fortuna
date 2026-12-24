//! New versions of this launcher, from the maker's server. A version is taken
//! only with a signature by the maker's release key, which the server does not
//! have: whoever holds the server can withhold a version, not make one.
use crate::parts::{self, Pack};
use crate::reports::{Server, connect};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The release key's public half, in hex; empty: no updates.
const KEY: &str = include_str!("../assets/wydania.txt");
/// Signed with the text, so that nothing else the key signs passes for one.
const CONTEXT: &[u8] = b"fortuna-wydanie-1\n";
const SIZE_MOST: u64 = 600 << 20;
const TOLD_MOST: usize = 64 << 10;
/// The version before, kept beside the launcher.
const OLD: &str = "fortuna-stara.exe";

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct Release {
    /// When it was made; the newer is the later.
    pub made: u64,
    pub version: String,
    pub size: u64,
    pub sha256: String,
    /// What is new, in the maker's words.
    #[serde(default)]
    pub notes: String,
}

/// What lies on the server beside the file.
#[derive(Serialize, Deserialize)]
struct Signed {
    info: String,
    sig: String,
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    (s.is_ascii() && s.len() % 2 == 0).then(|| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect())?
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn wanted() -> bool {
    unhex(KEY).is_some_and(|k| k.len() == 32)
}

/// The release in `text`, if the holder of `key` made it.
fn read(text: &[u8], key: &[u8]) -> Option<Release> {
    let s: Signed = serde_json::from_slice(text).ok()?;
    let said = [CONTEXT, s.info.as_bytes()].concat();
    UnparsedPublicKey::new(&ED25519, key).verify(&said, &unhex(&s.sig)?).ok()?;
    let r: Release = serde_json::from_str(&s.info).ok()?;
    (r.size > 0 && r.size <= SIZE_MOST && r.sha256.len() == 64).then_some(r)
}

/// How far the work on a new version is.
#[derive(Clone, Default)]
pub struct Job {
    /// A newer version the server has.
    pub found: Option<Release>,
    pub loading: bool,
    pub done: u64,
    pub failed: Option<String>,
    /// In its place: the launcher starts again as the new one.
    pub ready: bool,
}

pub type Work = Arc<Mutex<Job>>;

pub fn job(w: &Work) -> MutexGuard<'_, Job> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

fn ask(server: &Server) -> Result<Option<Release>, String> {
    let e = |e: std::io::Error| e.to_string();
    let mut t = connect(server)?;
    t.write_all(b"FOI1").and_then(|()| t.flush()).map_err(e)?;
    let mut n = [0; 4];
    t.read_exact(&mut n).map_err(e)?;
    let n = u32::from_le_bytes(n) as usize;
    if n == 0 {
        return Ok(None);
    }
    if n > TOLD_MOST {
        return Err("too long".into());
    }
    let mut text = vec![0; n];
    t.read_exact(&mut text).map_err(e)?;
    let key = unhex(KEY).ok_or("no key")?;
    read(&text, &key).map(Some).ok_or_else(|| "signature".into())
}

/// Looks beside the window's own work; what fails is no one's concern.
pub fn look(server: Server, mine: u64, w: Work, told: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        if let Ok(Some(r)) = ask(&server) {
            if r.made > mine {
                job(&w).found = Some(r);
                told();
            }
        }
    });
}

fn part_file(exe: &Path) -> PathBuf {
    exe.with_extension("pobierane")
}

/// `kept`: it is asked for by its number, not as the newest.
fn load(server: &Server, r: &Release, kept: bool, to: &Path, at: &dyn Fn(u64)) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    let mut f = std::fs::OpenOptions::new().create(true).truncate(false).read(true).append(true).open(to).map_err(e)?;
    let mut have = f.metadata().map_err(e)?.len();
    if have >= r.size {
        f.set_len(0).map_err(e)?;
        have = 0;
    }
    let mut t = connect(server)?;
    let ask = if kept { [&b"FOG1"[..], &r.made.to_le_bytes()].concat() } else { b"FOF1".to_vec() };
    t.write_all(&ask).and_then(|()| t.write_all(&have.to_le_bytes())).and_then(|()| t.flush()).map_err(e)?;
    let mut n = [0; 8];
    t.read_exact(&mut n).map_err(e)?;
    if u64::from_le_bytes(n) != r.size {
        return Err(crate::lang::tr("Serwer ma już inną wersję. Uruchom Fortunę jeszcze raz.", "The server has another version by now. Start Fortuna again.").into());
    }
    let mut b = vec![0; 128 << 10];
    while have < r.size {
        let most = b.len().min((r.size - have) as usize);
        let n = t.read(&mut b[..most]).map_err(e)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.to_string());
        }
        f.write_all(&b[..n]).map_err(e)?;
        have += n as u64;
        at(have);
    }
    f.sync_all().map_err(e)
}

fn sum(file: &Path) -> std::io::Result<String> {
    let mut f = File::open(file)?;
    f.seek(SeekFrom::Start(0))?;
    let mut c = ring::digest::Context::new(&ring::digest::SHA256);
    let mut b = vec![0; 1 << 20];
    loop {
        match f.read(&mut b)? {
            0 => return Ok(hex(c.finish().as_ref())),
            n => c.update(&b[..n]),
        }
    }
}

/// Puts `new` in the place of `exe`, which may be running: Windows lets a
/// running program be renamed, not overwritten.
fn swap(exe: &Path, new: &Path) -> Result<(), String> {
    let old = exe.with_file_name(OLD);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| e.to_string())?;
    std::fs::rename(new, exe).map_err(|e| {
        // Back as it was.
        let _ = std::fs::rename(&old, exe);
        e.to_string()
    })
}

/// All of `r` in `part`, with the sum it must have.
fn whole(server: &Server, r: &Release, kept: bool, part: &Path, at: &dyn Fn(u64)) -> Result<(), String> {
    // A connection that breaks goes on from where it was.
    let mut end = Ok(());
    for _ in 0..4 {
        end = load(server, r, kept, part, at);
        if end.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    end?;
    if sum(part).map_err(|e| e.to_string())? != r.sha256 {
        let _ = std::fs::remove_file(part);
        return Err(crate::lang::tr("Pobrany plik jest uszkodzony. Spróbuj jeszcze raz.", "The file came damaged. Try again.").into());
    }
    Ok(())
}

fn bring(server: &Server, r: &Release, exe: &Path, at: &dyn Fn(u64)) -> Result<(), String> {
    let part = part_file(exe);
    whole(server, r, false, &part, at)?;
    swap(exe, &part)
}

/// The releases the server keeps, the newest first.
fn ask_all(server: &Server) -> Result<Vec<Release>, String> {
    let e = |e: std::io::Error| e.to_string();
    let mut t = connect(server)?;
    t.write_all(b"FOL1").and_then(|()| t.flush()).map_err(e)?;
    let number = |t: &mut dyn Read| {
        let mut n = [0; 4];
        t.read_exact(&mut n).map(|()| u32::from_le_bytes(n) as usize).map_err(e)
    };
    let many = number(&mut t)?;
    if many > 200 {
        return Err("too long".into());
    }
    let key = unhex(KEY).ok_or("no key")?;
    let mut all: Vec<Release> = Vec::new();
    for _ in 0..many {
        let n = number(&mut t)?;
        if n > TOLD_MOST {
            return Err("too long".into());
        }
        let mut text = vec![0; n];
        t.read_exact(&mut text).map_err(e)?;
        // One not signed by the maker is passed over; of two builds with one
        // name the later counts.
        if let Some(r) = read(&text, &key).filter(|r| !all.iter().any(|o| o.version == r.version)) {
            all.push(r);
        }
    }
    Ok(all)
}

/// The releases on the server, for the page of versions.
#[derive(Clone, Default)]
pub struct Shelf {
    pub asked: bool,
    pub asking: bool,
    pub list: Vec<Release>,
    pub failed: Option<String>,
    /// The one being brought, and how much of it is here.
    pub loading: Option<Release>,
    pub done: u64,
    /// How the last one ended, until the window has said it.
    pub over: Option<Result<String, String>>,
}

pub type OnShelf = Arc<Mutex<Shelf>>;

pub fn shelf(s: &OnShelf) -> MutexGuard<'_, Shelf> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn look_all(server: Server, s: OnShelf, told: impl Fn() + Send + 'static) {
    (shelf(&s).asked, shelf(&s).asking, shelf(&s).failed) = (true, true, None);
    std::thread::spawn(move || {
        let end = ask_all(&server);
        let mut j = shelf(&s);
        j.asking = false;
        match end {
            Ok(l) => j.list = l,
            Err(e) => j.failed = Some(e),
        }
        drop(j);
        told();
    });
}

/// Brings the layer of an older release into the versions kept in `root`.
/// The launcher itself stays as it is.
fn keep(server: &Server, r: &Release, root: &Path, at: &dyn Fn(u64)) -> Result<(), String> {
    let part = root.join(format!("fortuna-{}.pobierane", r.made));
    whole(server, r, true, &part, at)?;
    let end = crate::versions::add(root, &Pack::of(&part));
    let _ = std::fs::remove_file(&part);
    end
}

pub fn take_older(server: Server, r: Release, root: PathBuf, s: OnShelf, told: impl Fn() + Send + 'static) {
    {
        let mut j = shelf(&s);
        if j.loading.is_some() {
            return;
        }
        (j.loading, j.done, j.over) = (Some(r.clone()), 0, None);
    }
    std::thread::spawn(move || {
        let at = |n| {
            shelf(&s).done = n;
            told();
        };
        let end = keep(&server, &r, &root, &at);
        let mut j = shelf(&s);
        (j.loading, j.over) = (None, Some(end.map(|()| r.version)));
        drop(j);
        told();
    });
}

pub fn take(server: Server, w: Work, told: impl Fn() + Send + 'static) {
    let Some(r) = job(&w).found.clone() else { return };
    {
        let mut j = job(&w);
        if j.loading || j.ready {
            return;
        }
        (j.loading, j.done, j.failed) = (true, 0, None);
    }
    std::thread::spawn(move || {
        let at = |n| {
            job(&w).done = n;
            told();
        };
        let end = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| bring(&server, &r, &exe, &at));
        let mut j = job(&w);
        j.loading = false;
        match end {
            Ok(()) => j.ready = true,
            Err(e) => j.failed = Some(e),
        }
        drop(j);
        told();
    });
}

/// Starts the new one in this one's place; this one is to close then.
pub fn again() -> Result<(), String> {
    let me = std::env::args_os().skip(1).filter(|a| a != "--updated" && a != "--update" && a != "--play");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // (After the swap Windows may call this program by its new name.)
    let exe = if exe.file_name().is_some_and(|n| n == OLD) { exe.with_file_name(own_name()) } else { exe };
    std::process::Command::new(exe).args(me).arg("--updated").spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn own_name() -> String {
    std::env::args_os().next().and_then(|a| Some(Path::new(&a).file_name()?.to_string_lossy().into_owned())).map_or("fortuna.exe".into(), |n| if n.to_lowercase().ends_with(".exe") { n } else { n + ".exe" })
}

// ---- the maker's side ----

/// The release key in `file`, made there when there is none, with its public
/// half beside it.
fn release_key(file: &Path) -> Result<Ed25519KeyPair, String> {
    if !file.exists() {
        let new = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).map_err(|e| e.to_string())?;
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(file, new.as_ref()).map_err(|e| e.to_string())?;
    }
    let b = std::fs::read(file).map_err(|e| e.to_string())?;
    let k = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&b).map_err(|e| e.to_string())?;
    std::fs::write(file.with_extension("publiczny.txt"), hex(k.public_key().as_ref())).map_err(|e| e.to_string())?;
    Ok(k)
}

fn sign(k: &Ed25519KeyPair, r: &Release) -> Result<Vec<u8>, String> {
    let info = serde_json::to_string(r).map_err(|e| e.to_string())?;
    let sig = hex(k.sign(&[CONTEXT, info.as_bytes()].concat()).as_ref());
    serde_json::to_vec(&Signed { info, sig }).map_err(|e| e.to_string())
}

/// `dir` gets what goes on the server: the full launcher and its signed note.
pub fn release(root: &Path, dir: &Path, key: &Path, notes: &str) -> Result<(), String> {
    let k = release_key(key)?;
    if unhex(KEY).as_deref() != Some(k.public_key().as_ref()) {
        return Err("this launcher was built with another release key".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (exe, me) = (dir.join("fortuna.exe"), std::env::current_exe().map_err(|e| e.to_string())?);
    let size = parts::make_full(root, &me, &exe, Some(crate::game::now()))?;
    let p = Pack::of(&exe);
    let r = Release { made: p.made, version: p.version.clone(), size, sha256: sum(&exe).map_err(|e| e.to_string())?, notes: notes.trim().chars().take(600).collect() };
    std::fs::write(dir.join("wydanie.json"), sign(&k, &r)?).map_err(|e| e.to_string())
}

/// Only the key, for the first build.
pub fn new_key(key: &Path) -> Result<(), String> {
    release_key(key).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fortuna-updates-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_the_makers_own_release_is_taken() {
        let d = dir("sign");
        let (a, b) = (release_key(&d.join("a.der")).unwrap(), release_key(&d.join("b.der")).unwrap());
        assert_eq!(release_key(&d.join("a.der")).unwrap().public_key().as_ref(), a.public_key().as_ref());
        let r = Release { made: 5, version: "v".into(), size: 10, sha256: "0".repeat(64), notes: String::new() };
        let t = sign(&a, &r).unwrap();
        let public = a.public_key().as_ref();
        assert_eq!(read(&t, public), Some(r.clone()));
        assert_eq!(read(&t, b.public_key().as_ref()), None);
        let changed = String::from_utf8(t).unwrap().replace("\\\"made\\\":5", "\\\"made\\\":6");
        assert!(changed.contains("6"));
        assert_eq!(read(changed.as_bytes(), public), None);
        assert_eq!(read(&sign(&a, &Release { size: SIZE_MOST + 1, ..r }).unwrap(), public), None);
        assert_eq!(read(b"{}", public), None);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_swap_keeps_the_old_and_a_failed_one_changes_nothing() {
        let d = dir("swap");
        let (exe, new) = (d.join("fortuna.exe"), d.join("fortuna.pobierane"));
        std::fs::write(&exe, "1").unwrap();
        assert!(swap(&exe, &new).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"1");
        for n in ["2", "3"] {
            std::fs::write(&new, n).unwrap();
            swap(&exe, &new).unwrap();
        }
        assert_eq!((std::fs::read(&exe).unwrap(), std::fs::read(d.join(OLD)).unwrap()), (b"3".to_vec(), b"2".to_vec()));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The server built in answers, with its own certificate. Sends nothing.
    #[test]
    #[ignore]
    fn the_server_built_in_answers() {
        let s = crate::reports::server(Path::new("nowhere")).expect("a code");
        let t = std::time::Instant::now();
        let r = ask(&s).unwrap();
        println!("release {r:?} in {:?}", t.elapsed());
    }

    /// Against a running server with two releases or more; the oldest is
    /// brought beside the newest: FORTUNA_TEST_SERVER=its code.
    #[test]
    #[ignore]
    fn an_older_release_comes_from_a_real_server() {
        let d = dir("older");
        std::fs::write(d.join("serwer.txt"), std::env::var("FORTUNA_TEST_SERVER").unwrap()).unwrap();
        let s = crate::reports::server(&d).unwrap();
        let all = ask_all(&s).unwrap();
        println!("{:?}", all.iter().map(|r| &r.version).collect::<Vec<_>>());
        assert!(all.len() > 1 && all[0].made > all[1].made && ask(&s).unwrap().as_ref() == all.first());
        let r = all.last().unwrap();
        keep(&s, r, &d, &|_| ()).unwrap();
        let here = crate::versions::look(&d, &Pack::default());
        assert!(here.len() == 1 && here[0].name == r.version);
        assert!(!d.join(format!("fortuna-{}.pobierane", r.made)).exists());
        assert!(keep(&s, &Release { made: 1, ..r.clone() }, &d, &|_| ()).is_err(), "not on the server");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Against a running server with a release in its folder:
    /// FORTUNA_TEST_SERVER=its code.
    #[test]
    #[ignore]
    fn a_release_comes_from_a_real_server() {
        let d = dir("take");
        std::fs::write(d.join("serwer.txt"), std::env::var("FORTUNA_TEST_SERVER").unwrap()).unwrap();
        let s = crate::reports::server(&d).unwrap();
        let r = ask(&s).unwrap().expect("a release");
        let exe = d.join("fortuna.exe");
        std::fs::write(&exe, "old").unwrap();
        // Half of it came before; wrong bytes there are found out.
        std::fs::write(part_file(&exe), vec![0u8; 1000]).unwrap();
        assert!(bring(&s, &r, &exe, &|_| ()).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        load(&s, &r, false, &part_file(&exe), &|_| ()).unwrap();
        let whole = std::fs::read(part_file(&exe)).unwrap();
        std::fs::write(part_file(&exe), &whole[..whole.len() / 2]).unwrap();
        bring(&s, &r, &exe, &|_| ()).unwrap();
        assert_eq!(sum(&exe).unwrap(), r.sha256);
        assert_eq!(Pack::of(&exe).made, r.made);
        std::fs::remove_dir_all(d).unwrap();
    }
}
