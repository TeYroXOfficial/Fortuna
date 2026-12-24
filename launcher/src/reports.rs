//! Play times and crash reports for the maker of this build, sent only after
//! the player said yes. Kept in `reports` until the server has them.
use crate::game::{self, Config, Machine};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// `address:port#fingerprint`, as the server shows it; empty: no reports.
const SERVER: &str = include_str!("../assets/serwer.txt");
/// The most of a log that goes: its beginning and its end.
const HEAD: usize = 300 << 10;
const TAIL: usize = 6 << 20;
/// Kept while the server cannot be reached.
const WAITING_MOST: usize = 60;

#[derive(Clone, PartialEq, Debug)]
pub struct Server {
    host: String,
    print: [u8; 32],
}

fn parse(code: &str) -> Option<Server> {
    let (host, print) = code.trim().split_once('#')?;
    let (name, port) = host.rsplit_once(':')?;
    if name.is_empty() || port.parse::<u16>().is_err() || print.len() != 64 || !print.is_ascii() {
        return None;
    }
    let mut p = [0; 32];
    for (i, b) in p.iter_mut().enumerate() {
        *b = u8::from_str_radix(&print[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(Server { host: host.to_owned(), print: p })
}

/// The one built in, or the one in `serwer.txt` beside the launcher.
pub fn server(root: &Path) -> Option<Server> {
    std::fs::read_to_string(root.join("serwer.txt")).ok().and_then(|s| parse(&s)).or_else(|| parse(SERVER))
}

/// A number no one can guess or trace.
pub fn random() -> String {
    let mut b = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b).expect("Windows has random numbers");
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the server takes (`Session` of serwer/src/store.rs).
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Report {
    pub player: String,
    pub session: String,
    pub kind: String,
    pub nick: String,
    pub version: String,
    pub card: String,
    pub vram_gb: f32,
    pub ram_gb: f32,
    pub cpu: String,
    pub threads: u32,
    pub screen: String,
    pub console: String,
    pub windows: String,
    pub started: u64,
    pub played_s: u64,
    pub code: Option<i64>,
    pub crash: bool,
    pub reason: String,
    pub fps: f32,
    /// The slowest second in the world.
    pub fps_min: f32,
    /// What the picture was made with, in short, and every choice made.
    pub picture: String,
    pub settings: String,
    /// The choices changed while playing.
    pub changed: bool,
    pub note: String,
}

impl Report {
    pub fn new(root: &Path, c: &Config, m: &Machine, version: &str) -> Report {
        let (picture, settings) = chosen(root, c, m);
        Report {
            picture,
            settings,
            player: c.player.clone(),
            session: random(),
            kind: "start".into(),
            nick: c.nick.trim().to_owned(),
            version: version.to_owned(),
            card: m.card.clone(),
            vram_gb: m.vram_gb,
            ram_gb: m.ram_gb,
            cpu: m.cpu.clone(),
            threads: m.threads as u32,
            screen: format!("{}x{} {} Hz", m.screen.0, m.screen.1, m.screen.2),
            console: c.console.clone(),
            windows: windows(),
            started: game::now(),
            ..Default::default()
        }
    }
}

/// The choices the picture depends on, as `1920x1200, fsr quality`, and all
/// that are not left to the game.
pub fn chosen(root: &Path, c: &Config, m: &Machine) -> (String, String) {
    let ini = crate::ini::Ini::open(&game::settings_file(root));
    let size = c.size(m.native()).unwrap_or_else(|| "auto".into());
    let console = c.resolution == game::AS_CONSOLE;
    let now = |k: &str| ini.get(k).filter(|v| !matches!(*v, "default" | "off") && !console);
    let mut picture = format!("{size}, {}", now("upscaler").unwrap_or("skalowanie z gry"));
    if let Some(mode) = now("upscaler_mode") {
        picture += &format!(" {mode}");
    }
    if let Some(fg) = now("frame_generation") {
        picture += &format!(", klatki {fg}");
    }
    let own = [("resolution", size), ("shadows", c.shadows.clone()), ("anisotropy", c.anisotropy.clone()), ("mesh", c.mesh.clone()), ("amd_fast_fp", c.amd_fast_fp.clone()), ("stream_budget", c.stream_budget.to_string()), ("card_budget", c.card_budget.to_string()), ("windows_lends_gb", format!("{:.0}", m.lends_gb))];
    let mut all: Vec<String> = own.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={v}")).collect();
    all.extend(ini.entries().into_iter().filter(|(_, v)| v != "default").map(|(k, v)| format!("{k}={v}")));
    (picture, all.join(", ").chars().take(4000).collect())
}

fn windows() -> String {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    // SAFETY: plain data with its size set.
    let v = unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut v);
        v
    };
    format!("Windows {} ({})", if v.dwBuildNumber >= 22000 { 11 } else { v.dwMajorVersion }, v.dwBuildNumber)
}

/// The colours of a terminal taken out.
fn plain(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut i = s.chars();
    while let Some(c) = i.next() {
        if c == '\u{1b}' {
            for c in i.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            o.push(c);
        }
    }
    o
}

/// The names in a log that tell who the player is: the account's and the
/// computer's, and any folder under `Users`.
fn nameless(s: &str, names: &[String]) -> String {
    let mut o = s.to_owned();
    for n in names.iter().filter(|n| n.chars().count() >= 3) {
        let (low, find) = (o.to_ascii_lowercase(), n.to_ascii_lowercase());
        let mut new = String::with_capacity(o.len());
        let mut from = 0;
        for (at, _) in low.match_indices(&find) {
            new += &o[from..at];
            new += "***";
            from = at + find.len();
        }
        new += &o[from..];
        o = new;
    }
    let mut new = String::with_capacity(o.len());
    let mut rest = o.as_str();
    while let Some(at) = ["\\Users\\", "/Users/", "\\\\Users\\\\"].iter().filter_map(|u| rest.find(u).map(|i| i + u.len())).min() {
        new += &rest[..at];
        rest = rest[at..].trim_start_matches('\\');
        let end = rest.find(['\\', '/', '"', '\n', '\r']).unwrap_or(rest.len());
        new += "***";
        rest = &rest[end..];
    }
    new + rest
}

fn names() -> Vec<String> {
    let mut v: Vec<String> = ["USERNAME", "COMPUTERNAME"].iter().filter_map(|k| std::env::var(k).ok()).collect();
    v.extend(std::env::var("USERPROFILE").ok().and_then(|p| Some(Path::new(&p).file_name()?.to_string_lossy().into_owned())));
    v
}

/// A log ready to go: no colours, no names, its middle cut out if long.
fn log_text(file: &Path) -> Option<String> {
    let b = std::fs::read(file).ok()?;
    let b = if b.len() > HEAD + TAIL { [&b[..HEAD], b"\n\n[...]\n\n", &b[b.len() - TAIL..]].concat() } else { b };
    Some(nameless(&plain(&String::from_utf8_lossy(&b)), &names()))
}

fn bad(l: &str) -> bool {
    l.contains(" panicked at ") || l.contains(" ERROR ") || (l.contains(" WARN ") && ["device removed", "DEVICE_HUNG", "DEVICE_REMOVED", "0x887A000"].iter().any(|w| l.contains(w)))
}

/// What a log says of its end: what the card was at when it was lost, the
/// first panic, else the last grave line.
fn reason(log: &str) -> String {
    let stood = log.lines().find_map(|l| l.split_once("THE CARD STOPPED IN IT, in ")?.1.split_once("newest first ")?.1.split_once(']'));
    if let Some((what, _)) = stood {
        let what: String = what.trim_start_matches('[').chars().take(260).collect();
        return format!("0x887A0006 karta stanęła w: {what}");
    }
    let l = log.lines().find(|l| l.contains(" panicked at ")).or_else(|| log.lines().rfind(|l| bad(l))).unwrap_or("");
    // Without the time at its head.
    let l = if l.starts_with("20") { l.split_once(' ').map_or(l, |x| x.1) } else { l };
    l.trim().chars().take(300).collect()
}

fn code_name(code: i64) -> String {
    match code as u32 {
        0xC000_0005 => "0xC0000005: naruszenie pamięci (access violation)".into(),
        0xC000_0409 => "0xC0000409: program przerwał się sam (abort)".into(),
        0xC000_00FD => "0xC00000FD: przepełnienie stosu".into(),
        0xC000_0135 => "0xC0000135: brak pliku DLL".into(),
        c => format!("kod wyjścia {c:#X}"),
    }
}

/// The frame rate of the session: the mean of the minutes' lines.
fn fps(log: &str) -> f32 {
    let v: Vec<f32> = log.split("in the world ").skip(1).filter_map(|r| r.split_once(" fps")?.0.parse().ok()).collect();
    if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 }
}

/// The slowest second; where the log does not tell it, the slowest minute.
fn fps_min(log: &str) -> f32 {
    let least = |mark: &str| log.split(mark).skip(1).filter_map(|r| r.split_once(" fps")?.0.parse::<f32>().ok()).reduce(f32::min);
    least("slowest second ").or_else(|| least("in the world ")).unwrap_or(0.0)
}

fn folder(root: &Path) -> PathBuf {
    root.join("reports")
}

fn open_file(root: &Path) -> PathBuf {
    folder(root).join("open.json")
}

fn put(root: &Path, r: &Report, log: Option<&str>) -> std::io::Result<()> {
    let dir = folder(root);
    std::fs::create_dir_all(&dir)?;
    if waiting(root).len() >= WAITING_MOST {
        return Ok(());
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let name = dir.join(format!("{at:024}"));
    if let Some(t) = log {
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(t.as_bytes())?;
        std::fs::write(name.with_extension("gz"), z.finish()?)?;
    }
    // The last, and whole at once: the sender looks for these.
    std::fs::write(name.with_extension("new"), serde_json::to_vec(r)?)?;
    std::fs::rename(name.with_extension("new"), name.with_extension("json"))
}

fn waiting(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(folder(root))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.file_stem().is_some_and(|s| s != "open"))
        .collect();
    v.sort();
    v
}

/// The player said no: what waits is deleted.
pub fn clear(root: &Path) {
    let _ = std::fs::remove_dir_all(folder(root));
}

pub fn began(root: &Path, r: &Report, log: &Path) {
    let _ = std::fs::create_dir_all(folder(root));
    let _ = std::fs::write(open_file(root), serde_json::to_vec(&(r, log)).unwrap_or_default());
    let _ = put(root, r, None);
}

fn close(root: &Path, mut r: Report, log: &Path, code: Option<i64>, kind: &str, stopped: bool, played: u64) {
    let text = log_text(log).unwrap_or_default();
    (r.kind, r.code, r.played_s, r.fps, r.fps_min) = (kind.into(), code, played, fps(&text), fps_min(&text));
    // The game's own panel writes the same file.
    let (picture, settings) = chosen(root, &Config::load(root), &Machine::read());
    if kind == "end" && settings != r.settings {
        (r.picture, r.settings, r.changed) = (picture, settings, true);
    }
    let said = reason(&text);
    let whole = text.contains("title: ending");
    r.crash = !stopped
        && match code {
            Some(c) => c != 0,
            // No one saw it end: what the log says counts.
            None => !whole && !said.is_empty(),
        };
    if r.crash {
        r.reason = if said.is_empty() { code.map(code_name).unwrap_or_default() } else { said };
    }
    // A log that stops in the middle may be a frozen computer.
    let cut = code.is_none() && !whole;
    let _ = put(root, &r, (r.crash || cut).then_some(text.as_str()));
    let _ = std::fs::remove_file(open_file(root));
}

/// `stopped`: the player ended the game from here.
pub fn over(root: &Path, log: &Path, code: Option<i32>, stopped: bool, played: Duration) {
    if let Some((r, _)) = read_open(root) {
        close(root, r, log, Some(code.map_or(-1, i64::from)), "end", stopped, played.as_secs());
    }
}

fn read_open(root: &Path) -> Option<(Report, PathBuf)> {
    serde_json::from_slice(&std::fs::read(open_file(root)).ok()?).ok()
}

/// A session whose end the launcher did not see: it was closed, or the
/// computer went down. Not while the game runs.
pub fn lost(root: &Path) {
    if let Some((r, log)) = read_open(root) {
        let end = std::fs::metadata(&log).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(r.started, |d| d.as_secs());
        let played = end.saturating_sub(r.started);
        close(root, r, &log, None, "lost", false, played);
    }
}

/// The newest log, sent because the player asks for it.
pub fn by_hand(root: &Path, mut r: Report, note: &str) -> Result<(), String> {
    let log = std::fs::read_dir(root.join("logs"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            n.ends_with(".log") && (n.starts_with("larp-") || n.starts_with("dred-"))
        })
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .ok_or_else(|| crate::lang::tr("Nie ma jeszcze żadnego logu", "There is no log yet").to_owned())?;
    let text = log_text(&log).ok_or_else(|| crate::lang::tr("Nie można odczytać logu", "The log cannot be read").to_owned())?;
    (r.kind, r.note, r.fps, r.fps_min, r.reason) = ("log".into(), note.trim().to_owned(), fps(&text), fps_min(&text), reason(&text));
    put(root, &r, Some(&text)).map_err(|e| e.to_string())
}

// ---- the way there ----

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

/// Trusts the one certificate whose SHA-256 is known.
#[derive(Debug)]
struct Pinned([u8; 32], rustls::crypto::WebPkiSupportedAlgorithms);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        if ring::digest::digest(&ring::digest::SHA256, cert).as_ref() == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure))
        }
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(&self, m: &[u8], cert: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, cert, d, &self.1)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.1.supported_schemes()
    }
}

#[allow(deprecated)] // (Of ring's provider: that it has no post-quantum exchange.)
pub fn connect(s: &Server) -> Result<rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>, String> {
    use std::net::ToSocketAddrs;
    let e = |e: std::io::Error| e.to_string();
    let p = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(Pinned(s.print, p.signature_verification_algorithms));
    let tls = rustls::ClientConfig::builder_with_provider(p)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let name = ServerName::try_from("fortuna").map_err(|e| e.to_string())?;
    let c = rustls::ClientConnection::new(Arc::new(tls), name).map_err(|e| e.to_string())?;
    let at = s.host.to_socket_addrs().map_err(e)?.next().ok_or("no address")?;
    let tcp = std::net::TcpStream::connect_timeout(&at, Duration::from_secs(8)).map_err(e)?;
    tcp.set_read_timeout(Some(Duration::from_secs(20))).map_err(e)?;
    tcp.set_write_timeout(Some(Duration::from_secs(20))).map_err(e)?;
    Ok(rustls::StreamOwned::new(c, tcp))
}

fn send(s: &Server, head: &[u8], log: &[u8]) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    let mut t = connect(s)?;
    t.write_all(b"FOR1").map_err(e)?;
    for part in [head, log] {
        t.write_all(&(part.len() as u32).to_le_bytes()).map_err(e)?;
        t.write_all(part).map_err(e)?;
    }
    t.flush().map_err(e)?;
    let mut ok = [0; 2];
    t.read_exact(&mut ok).map_err(e)?;
    if &ok == b"ok" { Ok(()) } else { Err("refused".into()) }
}

/// Sends what waits, the oldest first, beside the window's own work. What
/// does not get there stays for the next time.
pub fn flush(root: &Path, server: Server) -> std::thread::JoinHandle<usize> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let root = root.to_owned();
    std::thread::spawn(move || {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mut sent, mut failed) = (0, 0);
        for f in waiting(&root) {
            let Ok(head) = std::fs::read(&f) else { continue };
            let gz = f.with_extension("gz");
            let log = std::fs::read(&gz).unwrap_or_default();
            if send(&server, &head, &log).is_ok() {
                sent += 1;
            } else {
                // One the server will never take must not stay for ever.
                let old = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > Duration::from_secs(30 * 86400));
                if !old {
                    // One refused must not hold the rest.
                    failed += 1;
                    if failed == 3 {
                        break;
                    }
                    continue;
                }
            }
            let _ = std::fs::remove_file(&f);
            let _ = std::fs::remove_file(&gz);
        }
        sent
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fortuna-reports-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("logs")).unwrap();
        d
    }

    #[test]
    fn a_server_code_is_whole_or_nothing() {
        let p = "ab".repeat(32);
        assert_eq!(parse(&format!(" 203.0.113.7:47600#{p}\n")), Some(Server { host: "203.0.113.7:47600".into(), print: [0xab; 32] }));
        for x in ["", "a:1#", "a#b", &format!("a:99999#{p}"), &format!(":1#{p}"), &format!("a:1#{}", "ą".repeat(32))] {
            assert_eq!(parse(x), None, "{x}");
        }
    }

    #[test]
    fn a_log_goes_without_names() {
        let t = nameless("home C:\\Users\\Jan Nowak\\x user=JNOWAK \"C:/Users/inny/y\" D:\\gry", &["jnowak".into(), "PC".into()]);
        assert_eq!(t, "home C:\\Users\\***\\x user=*** \"C:/Users/***/y\" D:\\gry");
        assert!(!nameless("C:\\\\Users\\\\Jan\\\\x", &[]).contains("Jan"));
        assert_eq!(plain("\u{1b}[2m2026\u{1b}[0m a"), "2026 a");
    }

    #[test]
    fn a_log_tells_its_reason_and_rate() {
        let t = "2026-12-17T10:08:08Z  INFO a: device removed is watched for\nthread 'x' panicked at crates\\a.rs:7:62:\n2026-12-17T10:08:09Z ERROR b: later\nminute 1: in the world 40.0 fps with\nminute 2: in the world 50.0 fps with";
        assert_eq!(reason(t), "thread 'x' panicked at crates\\a.rs:7:62:");
        assert_eq!((fps(t), fps_min(t)), (45.0, 40.0));
        assert_eq!(fps_min("in the world 40.0 fps with 1 ms, slowest second 22.5 fps\nin the world 50.0 fps with 1 ms, slowest second 31.0 fps"), 22.5);
        assert_eq!(reason("2026-12-17T10:08:09Z ERROR b: later"), "ERROR b: later");
        let lost = "a ERROR larp_gpu::host: list 3 (4 of 5 as they run): THE CARD STOPPED IN IT, in 2 stretches begun and not done (from 7), newest first [\"compute 1=CS_A\", \"x\"], pipelines []\nb ERROR c: later";
        assert_eq!(reason(lost), "0x887A0006 karta stanęła w: \"compute 1=CS_A\", \"x\"");
        assert_eq!(reason("2026-12-17T10:08:08Z  INFO a: device removed is watched for"), "");
    }

    #[test]
    fn a_crash_takes_its_log_and_a_good_end_does_not() {
        let r = root("ends");
        let log = r.join("logs").join("larp-1.log");
        let last = || {
            let f = waiting(&r).pop().unwrap();
            (serde_json::from_slice::<Report>(&std::fs::read(&f).unwrap()).unwrap(), f.with_extension("gz").exists())
        };
        let new = || Report { player: random(), session: random(), kind: "start".into(), started: game::now() - 50, ..Default::default() };
        std::fs::write(&log, "fine\ntitle: ending").unwrap();
        for (code, stopped, crash) in [(Some(0), false, false), (Some(1), true, false), (Some(-1073741819), false, true)] {
            began(&r, &new(), &log);
            over(&r, &log, code, stopped, Duration::from_secs(60));
            let (e, has) = last();
            assert_eq!((e.kind.as_str(), e.crash, has, e.played_s), ("end", crash, crash, 60), "{code:?}");
            assert!(!open_file(&r).exists());
        }
        assert!(last().0.reason.starts_with("0xC0000005"));
        // The launcher closed itself, or the computer went down in the game.
        for (text, kept) in [("fine\ntitle: ending", false), ("cut off", true)] {
            std::fs::write(&log, text).unwrap();
            began(&r, &new(), &log);
            lost(&r);
            let (e, has) = last();
            assert_eq!((e.kind.as_str(), e.crash, has), ("lost", false, kept));
        }
        clear(&r);
        assert!(waiting(&r).is_empty());
        std::fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn the_choices_are_told_in_short_and_in_full() {
        let r = root("chosen");
        let d = r.join("data").join("x");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.ini"), "upscaler = fsr\nupscaler_mode = quality\nframe_generation = off\nwater = default\n").unwrap();
        let mut c = Config { resolution: "1920x1200".into(), ..Default::default() };
        let (short, all) = chosen(&r, &c, &Machine::default());
        assert_eq!(short, "1920x1200, fsr quality");
        assert!(all.contains("resolution=1920x1200") && all.contains("upscaler_mode=quality") && !all.contains("water"), "{all}");
        c.resolution = game::AS_CONSOLE.into();
        assert!(chosen(&r, &c, &Machine::default()).0.ends_with("skalowanie z gry"));
        std::fs::remove_dir_all(r).unwrap();
    }

    /// Against a running server: FORTUNA_TEST_SERVER=its code.
    #[test]
    #[ignore]
    fn reports_reach_a_real_server() {
        let s = parse(&std::env::var("FORTUNA_TEST_SERVER").unwrap()).unwrap();
        let r = root("send");
        let log = r.join("logs").join("larp-1.log");
        let m = Machine::read();
        for (nick, card, text, code) in [
            ("Tester", m.card.as_str(), "x\n2026-12-20T13:00:00Z ERROR larp_gpu::host: device removed at frame 812 (0x887A0006)\nin the world 41.5 fps", 1),
            ("Kolega", "AMD Radeon RX 5700 XT", "thread 'main' panicked at crates\\larp-gpu\\src\\draw.rs:12:3:\nin the world 33.0 fps", 101),
            ("", "NVIDIA GeForce RTX 3070", "in the world 58.0 fps\ntitle: ending", 0),
        ] {
            let c = Config { player: random(), nick: nick.into(), ..Default::default() };
            std::fs::write(&log, text).unwrap();
            let mut x = Report::new(&r, &c, &m, "v-test");
            (x.card, x.started) = (card.into(), game::now() - 4000);
            began(&r, &x, &log);
            over(&r, &log, Some(code), false, Duration::from_secs(3700));
        }
        let wrong = Server { print: [1; 32], ..s.clone() };
        assert_eq!(flush(&r, wrong).join().unwrap(), 0, "another server's certificate");
        assert_eq!(waiting(&r).len(), 6);
        assert_eq!(flush(&r, s).join().unwrap(), 6);
        assert!(waiting(&r).is_empty());
        std::fs::remove_dir_all(r).unwrap();
    }
}
