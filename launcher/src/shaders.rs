//! Getting the game's shaders ready before it starts: the layer's own
//! `prepare-shaders`, with the same variables as a start, so that what it
//! makes is what the game then finds.
use crate::game::{self, Config, LAYER, Machine};
use crate::lang::tr;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL: u32 = 0x0000_4000;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Progress {
    /// Shaders done, of those found.
    pub done: u64,
    /// Known once all of the game's files are looked through.
    pub total: u64,
    pub files: u64,
    pub found: u64,
}

impl Progress {
    /// Takes in a line of the layer's; whether it told anything.
    fn line(&mut self, l: &str) -> bool {
        let l = l.trim();
        if let Some((done, total)) = l.strip_prefix("PROGRESS ").and_then(|r| r.split_once('/')) {
            if let (Ok(d), Ok(t)) = (done.trim().parse(), total.trim().parse()) {
                (self.done, self.total) = (d, t);
                return true;
            }
        }
        if l.starts_with("containers") {
            let after = |word: &str| l.split_once(word).and_then(|(_, r)| r.trim_start().split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
            if let (Some(f), Some(u), Some(p)) = (after("files scanned:"), after("unique shaders:"), after("processed:")) {
                (self.files, self.found, self.done) = (f, u, p);
                return true;
            }
        }
        false
    }
}

#[derive(Default)]
struct Inner {
    progress: Progress,
    /// How many were done when, over the last half a minute.
    marks: Vec<(Instant, u64)>,
    child: Option<Child>,
    stopped: bool,
    over: Option<Result<(), String>>,
}

pub struct Preparing {
    inner: Arc<Mutex<Inner>>,
    pub since: Instant,
    /// What the shaders are made for: [`key`] at the start.
    pub key: String,
    /// The game starts when this is done.
    pub then_play: bool,
}

fn mark(marks: &mut Vec<(Instant, u64)>, at: Instant, done: u64) {
    if marks.last().is_none_or(|m| at - m.0 >= Duration::from_secs(1)) {
        marks.push((at, done));
        marks.retain(|m| at - m.0 <= Duration::from_secs(30));
    }
}

/// By the pace of the last half a minute: the game's last shaders are far
/// heavier than its first. Nothing before there is a pace to tell.
fn left(marks: &[(Instant, u64)], now: Instant, p: &Progress) -> Option<Duration> {
    let first = marks.first()?;
    let (time, made) = (now - first.0, p.done.checked_sub(first.1)?);
    (made > 0 && time >= Duration::from_secs(10) && p.total > p.done).then(|| time.mul_f64((p.total - p.done) as f64 / made as f64))
}

fn lock(i: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    i.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the shaders depend on. Another build, card or choice here, and they
/// are to be made again.
pub fn key(c: &Config, m: &Machine, version: &str) -> String {
    format!("{version}|{}|{}|{}|{}", m.card, c.amd_fast_fp, c.mesh, c.prepare)
}

impl Preparing {
    pub fn start(root: &Path, c: &Config, m: &Machine, version: &str, then_play: bool, told: impl Fn() + Send + 'static) -> Result<Preparing, String> {
        let game = Path::new(&c.game_exe);
        let dir = game.parent().filter(|_| game.is_file()).ok_or_else(|| tr("Najpierw wskaż grę.", "Choose the game first.").to_owned())?;
        let (env, _) = game::plan(root, c, m.native());
        let fail = |e: std::io::Error| format!("{}: {e}", tr("Nie można przygotować shaderów", "The shaders could not be prepared"));
        for d in ["data", "cache", "logs"] {
            std::fs::create_dir_all(root.join(d)).map_err(fail)?;
        }
        let log: PathBuf = root.join("logs").join(format!("shaders-{}.log", game::stamp()));
        let mut out = File::create(&log).map_err(fail)?;
        let mut child = Command::new(root.join(LAYER))
            .arg("prepare-shaders")
            .arg(dir)
            .args(["--prepare-mode", &c.prepare])
            .envs(env)
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(out.try_clone().map_err(fail)?)
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL)
            .spawn()
            .map_err(fail)?;
        let pipe = child.stdout.take().expect("asked for above");
        let inner = Arc::new(Mutex::new(Inner { child: Some(child), ..Default::default() }));
        let i = inner.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                let l = String::from_utf8_lossy(&l);
                let mut now = lock(&i);
                if now.progress.line(&l) {
                    let done = now.progress.done;
                    mark(&mut now.marks, Instant::now(), done);
                    drop(now);
                    told();
                } else {
                    drop(now);
                    let _ = writeln!(out, "{}", l.trim_end());
                }
            }
            // Its output ends when it does; no lock while waiting for it.
            let child = lock(&i).child.take();
            let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
            let mut i = lock(&i);
            i.over = Some(if i.stopped {
                Err(String::new())
            } else if code == Some(0) {
                Ok(())
            } else {
                Err(format!("{} {}", tr("Przygotowanie shaderów nie doszło do końca. Szczegóły:", "The shaders were not all prepared. Details:"), log.display()))
            });
            drop(i);
            told();
        });
        Ok(Preparing { inner, since: Instant::now(), key: key(c, m, version), then_play })
    }

    /// One that only shows `done/total`.
    pub fn pictured(p: &str) -> Preparing {
        let mut i = Inner::default();
        i.progress.line(&format!("PROGRESS {p}"));
        Preparing { inner: Arc::new(Mutex::new(i)), since: Instant::now(), key: String::new(), then_play: true }
    }

    pub fn progress(&self) -> Progress {
        lock(&self.inner).progress.clone()
    }

    pub fn left(&self) -> Option<Duration> {
        let i = lock(&self.inner);
        left(&i.marks, Instant::now(), &i.progress)
    }

    /// How it ended; an empty error is the player's own stop.
    pub fn over(&self) -> Option<Result<(), String>> {
        lock(&self.inner).over.clone()
    }

    /// What is done so far stays done.
    pub fn stop(&self) {
        let mut i = lock(&self.inner);
        i.stopped = true;
        if let Some(c) = &mut i.child {
            let _ = c.kill();
        }
    }
}

impl Drop for Preparing {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layers_lines_tell_how_far_it_is() {
        let mut p = Progress::default();
        assert!(!p.line("cache_dir    J:/x") && !p.line("PROGRESS ?/?") && !p.line("containers   scanning for shaders"));
        assert!(p.line("containers   scanning for shaders (files scanned: 12, unique shaders: 345, processed: 67)\r"));
        assert_eq!(p, Progress { done: 67, total: 0, files: 12, found: 345 });
        assert!(p.line("PROGRESS 400/19062\r"));
        assert_eq!((p.done, p.total), (400, 19062));
    }

    #[test]
    fn the_time_left_follows_the_last_half_a_minute() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut m = Vec::new();
        for i in 0..20 {
            mark(&mut m, t + s(i), i * 1000);
        }
        for i in 20..=60 {
            mark(&mut m, t + s(i), 20_000 + i);
        }
        let p = Progress { done: 20_060, total: 20_120, ..Default::default() };
        assert_eq!(left(&m, t + s(60), &p), Some(s(60)));
        assert!(m.len() == 31 && left(&m[..1], t + s(31), &p).is_none() && left(&[], t, &p).is_none());
    }

    #[test]
    fn another_choice_asks_for_other_shaders() {
        let (mut c, m) = (Config::default(), Machine::default());
        let k = key(&c, &m, "v1");
        assert!(k == key(&c, &m, "v1") && k != key(&c, &m, "v2"));
        c.mesh = "0".into();
        assert!(k != key(&c, &m, "v1"));
    }

    /// The real layer on the real game, in a folder that has the layer:
    /// `FORTUNA_TRY_ROOT`, `FORTUNA_TRY_GAME`. Stopped once, then finished.
    #[test]
    #[ignore]
    fn real_shaders_are_made_and_a_stop_keeps_what_is_done() {
        let var = |k: &str| std::env::var(k).unwrap();
        let root = PathBuf::from(var("FORTUNA_TRY_ROOT"));
        let c = Config { game_exe: var("FORTUNA_TRY_GAME"), mesh: "0".into(), ..Default::default() };
        let run = |stop: bool| {
            let p = Preparing::start(&root, &c, &Machine::default(), "v", false, || ()).unwrap();
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let now = p.progress();
                if stop && now.total > 0 && now.done > now.total / 3 {
                    p.stop();
                }
                if let Some(end) = p.over() {
                    println!("{end:?} {now:?} after {:?}, left {:?}", p.since.elapsed(), p.left());
                    return (end, now);
                }
            }
        };
        assert_eq!(run(true).0, Err(String::new()));
        let (end, p) = run(false);
        assert!(end.is_ok() && p.total > 20_000 && p.done == p.total, "{end:?} {p:?}");
    }
}
