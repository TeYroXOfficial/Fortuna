//! The game's saves: those of this build, those other launchers on this PC
//! have, and copying theirs here. Every launcher of this family keeps them
//! alike (`crates/larp-hle/src/modules/xgamesave.rs`):
//! `data/7952987A/saves/<player>/<service>/<container>~<hash>/v<N>/`, where
//! the highest complete `v<N>` counts. Others' folders are only read. What
//! was here before a copy is moved aside, never deleted.
use crate::game::{TITLE_ID, settings_file, stamp};
use crate::lang::tr;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Where what was here before a copy is kept, beside `saves`.
pub const KEPT: &str = "save-backups";
/// The game's own settings, which are kept in a save too.
const PROFILE: &str = "SettingsProfileSettings";

/// One save of the game, in its newest complete version.
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    /// As the game calls it: `SARC0015`.
    pub name: String,
    /// What the game shows in its list, in the player's language.
    pub title: String,
    /// When it was saved, in seconds since 1970.
    pub at: u64,
    dir: PathBuf,
}

impl Save {
    /// A place in the story, and not the game's notes for itself.
    pub fn story(&self) -> bool {
        self.name.starts_with("SARC") || (self.name != "Player" && self.name != PROFILE)
    }
}

/// A folder of saves.
#[derive(Clone, Debug)]
pub struct Place {
    pub name: String,
    /// The `saves` folder.
    pub dir: PathBuf,
    pub saves: Vec<Save>,
}

impl Place {
    pub fn newest(&self) -> Option<&Save> {
        self.saves.iter().filter(|s| s.story()).max_by_key(|s| s.at)
    }

    pub fn count(&self) -> usize {
        self.saves.iter().filter(|s| s.story()).count()
    }
}

/// What the page shows.
#[derive(Clone, Default, Debug)]
pub struct Found {
    pub own: Option<Place>,
    pub others: Vec<Place>,
    pub kept: Vec<Place>,
}

fn title_dir(root: &Path) -> PathBuf {
    settings_file(root).parent().map(Path::to_owned).unwrap_or_else(|| root.join("data").join(TITLE_ID))
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| plain_dir(p)).collect();
    v.sort();
    v
}

/// A folder, and not a link to somewhere else.
fn plain_dir(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    p.symlink_metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
}

/// The length-prefixed texts of a manifest: the container's name, its display
/// name, then each blob's.
fn manifest(bytes: &[u8]) -> Option<Vec<String>> {
    let (mut out, mut rest) = (Vec::new(), bytes);
    while !rest.is_empty() {
        let (n, tail) = rest.split_first_chunk::<4>()?;
        let n = u32::from_le_bytes(*n) as usize;
        out.push(String::from_utf8(tail.get(..n)?.to_vec()).ok()?);
        rest = &tail[n..];
    }
    (out.len() >= 2).then_some(out)
}

/// The save in a container's version folder, if it is whole.
fn version(dir: &Path) -> Option<Save> {
    let names = manifest(&std::fs::read(dir.join("manifest")).ok()?)?;
    let blobs = names.len() - 2;
    // Written before the manifest since some version; older ones have none.
    if std::fs::read(dir.join("blobs")).is_ok_and(|b| b != (blobs as u32).to_le_bytes()) {
        return None;
    }
    if !(0..blobs).all(|b| dir.join(b.to_string()).symlink_metadata().is_ok_and(|m| m.is_file())) {
        return None;
    }
    let head = names.iter().skip(2).position(|n| n == "Save Game Header").and_then(|i| std::fs::read(dir.join(i.to_string())).ok()).unwrap_or_default();
    let written = dir.join("manifest").metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    // The header: at 16 when it was saved, from 36 what the game calls it.
    let at = head.get(16..20).map(|b| u64::from(u32::from_le_bytes(b.try_into().unwrap()))).filter(|t| (1_700_000_000..4_000_000_000).contains(t)).unwrap_or(written);
    let title: Vec<u16> = head.get(36..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).take(120).collect();
    let title = String::from_utf16_lossy(&title).trim().to_owned();
    Some(Save { title: if title.is_empty() { names[1].clone() } else { title }, name: names[0].clone(), at, dir: dir.to_owned() })
}

fn newest_version(container: &Path) -> Option<Save> {
    let number = |p: &PathBuf| p.file_name()?.to_str()?.strip_prefix('v')?.parse::<u64>().ok();
    let mut v: Vec<(u64, PathBuf)> = folders(container).into_iter().filter_map(|p| Some((number(&p)?, p))).collect();
    v.sort();
    v.into_iter().rev().find_map(|(_, p)| version(&p))
}

/// The player's folders in `saves`: `<player>/<service>`.
fn providers(saves: &Path) -> Vec<PathBuf> {
    folders(saves).iter().flat_map(|u| folders(u)).collect()
}

/// The player's folder with the newest save, and what is in it.
fn read(saves: &Path) -> Option<(PathBuf, Vec<Save>)> {
    providers(saves)
        .into_iter()
        .map(|p| {
            let mut list: Vec<Save> = folders(&p).iter().filter_map(|c| newest_version(c)).collect();
            list.sort_by_key(|s| std::cmp::Reverse(s.at));
            (p, list)
        })
        .filter(|(_, l)| !l.is_empty())
        .max_by_key(|(_, l)| l.iter().filter(|s| s.story()).map(|s| s.at).max())
}

fn place(name: String, dir: PathBuf) -> Option<Place> {
    let (_, saves) = read(&dir)?;
    saves.iter().any(Save::story).then_some(Place { name, dir, saves })
}

/// The `saves` folders a launcher's folder may hold, or that it is itself.
fn inside(dir: &Path) -> Vec<PathBuf> {
    let data = Path::new("data").join(TITLE_ID).join("saves");
    let mut v = vec![dir.join(&data), dir.join(TITLE_ID).join("saves"), dir.join("saves")];
    if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("saves")) {
        v.push(dir.to_owned());
    }
    v.retain(|p| plain_dir(p));
    v
}

/// A launcher's name from its folder's.
fn known(dir: &Path) -> String {
    let n = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match n.to_lowercase().as_str() {
        "victory" => "VIctory".into(),
        "revictory" => "ReVictory".into(),
        "larp" => "Larp".into(),
        "darner" => "Darner".into(),
        "app.skuza.vodka" => "Vodka".into(),
        "app.vglalala.vodka-rdna" => "Vodka RDNA".into(),
        "app.projectkovak.launcher" => "Kovak".into(),
        _ => n,
    }
}

/// Looks beside this build, in both application folders and where people
/// unpack things. One level deep, so that it takes a moment and not minutes.
pub fn look(root: &Path) -> Found {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut around: Vec<PathBuf> = Vec::new();
    around.extend(root.parent().map(Path::to_owned));
    around.extend(root.parent().and_then(Path::parent).map(Path::to_owned));
    around.extend(env("LOCALAPPDATA"));
    around.extend(env("APPDATA"));
    if let Some(home) = env("USERPROFILE") {
        around.extend(["Desktop", "Downloads", "Documents"].map(|d| home.join(d)));
    }
    look_in(root, &around)
}

fn look_in(root: &Path, around: &[PathBuf]) -> Found {
    let data = title_dir(root);
    let own = data.join("saves");
    let mut seen: HashSet<PathBuf> = own.canonicalize().into_iter().collect();
    let mut others = Vec::new();
    for dir in around.iter().flat_map(|a| folders(a)) {
        for s in inside(&dir) {
            if s.canonicalize().is_ok_and(|c| seen.insert(c)) {
                others.extend(place(known(&dir), s));
            }
        }
    }
    others.sort_by_key(|p| std::cmp::Reverse(p.newest().map(|s| s.at)));
    let kept = folders(&data.join(KEPT)).into_iter().rev().filter_map(|d| place(d.file_name()?.to_string_lossy().into_owned(), d)).collect();
    Found { own: place(String::new(), own), others, kept }
}

/// The saves in a folder the player pointed at, or a folder or two below.
pub fn pointed(dir: &Path) -> Option<Place> {
    let mut level = vec![dir.to_owned()];
    for _ in 0..3 {
        let best = level.iter().flat_map(|d| inside(d).into_iter().map(|s| (known(d), s))).filter_map(|(n, s)| place(n, s)).max_by_key(|p| p.newest().map(|s| s.at));
        if best.is_some() {
            return best;
        }
        level = level.iter().flat_map(|d| folders(d)).take(400).collect();
    }
    None
}

fn copy_version(s: &Save, to: &Path) -> std::io::Result<()> {
    let (version, container) = (s.dir.file_name(), s.dir.parent().and_then(Path::file_name));
    let (Some(version), Some(container)) = (version, container) else { return Err(std::io::ErrorKind::InvalidInput.into()) };
    let out = to.join(container).join(version);
    std::fs::create_dir_all(&out)?;
    for e in std::fs::read_dir(&s.dir)? {
        let e = e?;
        if e.file_type()?.is_file() {
            let new = out.join(e.file_name());
            std::fs::copy(e.path(), &new)?;
            // Read back: a save is too dear to trust a bad disk with.
            if std::fs::read(e.path())? != std::fs::read(&new)? {
                return Err(std::io::Error::other(tr("kopia różni się od oryginału", "the copy differs from the original")));
            }
        }
    }
    Ok(())
}

/// A name in `dir` nothing has yet.
fn free(dir: &Path) -> PathBuf {
    let name = stamp();
    (1..).map(|n| dir.join(if n == 1 { name.clone() } else { format!("{name}-{n}") })).find(|p| !p.exists()).unwrap()
}

/// Puts the saves of `from` in place of this build's. The ones here are
/// moved to [`KEPT`]; the game's own settings stay as they are here. Gives
/// back where the old ones went.
pub fn take(root: &Path, from: &Path) -> Result<Option<PathBuf>, String> {
    let data = title_dir(root);
    let saves = data.join("saves");
    let fail = |e: std::io::Error| format!("{}: {e}", tr("Nie skopiowano save'ów", "The saves were not copied"));
    let (provider, list) = read(from).ok_or_else(|| tr("Nie ma tam żadnego całego save'a.", "There is no complete save there.").to_owned())?;
    let here = read(&saves);
    // The player's folder this build already reads, else the one there.
    let like = here.as_ref().map_or(&provider, |h| &h.0);
    let inner: PathBuf = like.components().rev().take(2).collect::<Vec<_>>().into_iter().rev().collect();
    let profile = here.as_ref().and_then(|h| h.1.iter().find(|s| s.name == PROFILE));

    let new = free(&data.join("save-new"));
    let made = (|| {
        for s in list.iter().filter(|s| profile.is_none() || s.name != PROFILE).chain(profile) {
            copy_version(s, &new.join(&inner))?;
        }
        Ok(())
    })();
    // Our own unfinished copy.
    let clear = || {
        let _ = std::fs::remove_dir_all(&new);
        let _ = std::fs::remove_dir(data.join("save-new"));
    };
    if let Err(e) = made {
        clear();
        return Err(fail(e));
    }
    let mut old = None;
    if saves.exists() {
        let aside = free(&data.join(KEPT));
        if let Err(e) = std::fs::create_dir_all(data.join(KEPT)).and_then(|()| std::fs::rename(&saves, &aside)) {
            clear();
            return Err(fail(e));
        }
        old = Some(aside);
    }
    if let Err(e) = std::fs::rename(&new, &saves) {
        if let Some(o) = &old {
            let _ = std::fs::rename(o, &saves);
        }
        clear();
        return Err(fail(e));
    }
    clear();
    Ok(old)
}

/// A copy of this build's saves as they are now.
pub fn keep(root: &Path) -> Result<PathBuf, String> {
    let data = title_dir(root);
    let fail = |e: std::io::Error| format!("{}: {e}", tr("Nie zrobiono kopii", "No copy was made"));
    let (provider, list) = read(&data.join("saves")).ok_or_else(|| tr("Nie ma jeszcze żadnego save'a.", "There is no save yet.").to_owned())?;
    let inner: PathBuf = provider.components().rev().take(2).collect::<Vec<_>>().into_iter().rev().collect();
    let to = free(&data.join(KEPT));
    for s in &list {
        if let Err(e) = copy_version(s, &to.join(&inner)) {
            let _ = std::fs::remove_dir_all(&to);
            return Err(fail(e));
        }
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("fortuna-saves-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write(launcher: &Path, user: &str, name: &str, n: u64, at: u32, title: &str, body: &[u8]) -> PathBuf {
        let v = launcher.join("data").join(TITLE_ID).join("saves").join(user).join("svc").join(format!("{name}~0")).join(format!("v{n}"));
        std::fs::create_dir_all(&v).unwrap();
        let mut m = Vec::new();
        for s in [name, name, "Save Game Data", "Save Game Header"] {
            m.extend((s.len() as u32).to_le_bytes());
            m.extend(s.as_bytes());
        }
        let mut head = vec![0u8; 36];
        head[16..20].copy_from_slice(&at.to_le_bytes());
        head.extend(title.encode_utf16().chain([0, 0x41]).flat_map(u16::to_le_bytes));
        std::fs::write(v.join("0"), body).unwrap();
        std::fs::write(v.join("1"), head).unwrap();
        std::fs::write(v.join("blobs"), 2u32.to_le_bytes()).unwrap();
        std::fs::write(v.join("manifest"), m).unwrap();
        v
    }

    fn body(launcher: &Path, name: &str) -> Vec<u8> {
        let (_, list) = read(&launcher.join("data").join(TITLE_ID).join("saves")).unwrap();
        std::fs::read(list.iter().find(|s| s.name == name).unwrap().dir.join("0")).unwrap()
    }

    #[test]
    fn the_newest_whole_version_is_the_save() {
        let d = Dir::new("version");
        write(&d.0, "u", "SARC0015", 9, 1_797_000_000, "Hej, świecie", b"nine");
        let torn = write(&d.0, "u", "SARC0015", 10, 1_797_000_100, "x", b"ten");
        std::fs::remove_file(torn.join("0")).unwrap();
        let p = pointed(&d.0).unwrap();
        assert_eq!((p.saves.len(), p.saves[0].title.as_str(), p.saves[0].at), (1, "Hej, świecie", 1_797_000_000));
        assert_eq!(std::fs::read(p.saves[0].dir.join("0")).unwrap(), b"nine");
    }

    #[test]
    fn a_copy_replaces_the_saves_here_and_keeps_the_old_ones() {
        let d = Dir::new("take");
        let (ours, theirs) = (d.0.join("ours"), d.0.join("theirs"));
        write(&ours, "me", "SARC0015", 600, 1_797_000_000, "old", b"old");
        write(&ours, "me", PROFILE, 3, 1_797_000_000, "s", b"my settings");
        write(&theirs, "them", "SARC0015", 5, 1_797_000_500, "new", b"new");
        write(&theirs, "them", "SARC0001", 1, 1_797_000_400, "manual", b"manual");
        write(&theirs, "them", "Player", 1, 1_797_000_500, "p", b"p");
        write(&theirs, "them", PROFILE, 8, 1_797_000_500, "s", b"their settings");
        let before = std::fs::read_dir(theirs.join("data").join(TITLE_ID).join("saves").join("them").join("svc")).unwrap().count();

        let f = look_in(&ours, &[d.0.clone()]);
        assert_eq!((f.others.len(), f.others[0].name.as_str(), f.others[0].count()), (1, "theirs", 2));
        let old = take(&ours, &f.others[0].dir).unwrap().unwrap();
        assert_eq!((body(&ours, "SARC0015"), body(&ours, "SARC0001"), body(&ours, PROFILE)), (b"new".to_vec(), b"manual".to_vec(), b"my settings".to_vec()));
        // Under the player this build knows, and nothing left lying about.
        let data = ours.join("data").join(TITLE_ID);
        assert!(data.join("saves").join("me").join("svc").is_dir() && !data.join("saves").join("them").exists() && !data.join("save-new").exists());
        assert_eq!(std::fs::read_dir(theirs.join("data").join(TITLE_ID).join("saves").join("them").join("svc")).unwrap().count(), before);

        // And back again from what was kept.
        let f = look_in(&ours, &[]);
        assert_eq!((f.kept.len(), &f.kept[0].dir), (1, &old));
        take(&ours, &old).unwrap();
        assert_eq!(body(&ours, "SARC0015"), b"old");
        assert_eq!(look_in(&ours, &[]).kept.len(), 2);
    }

    #[test]
    fn a_first_copy_needs_nothing_here_and_a_bad_one_changes_nothing() {
        let d = Dir::new("first");
        let (ours, theirs) = (d.0.join("ours"), d.0.join("theirs"));
        std::fs::create_dir_all(&ours).unwrap();
        assert!(take(&ours, &theirs.join("data")).is_err() && keep(&ours).is_err());
        write(&theirs, "them", "SARC0000", 1, 1_797_000_500, "new", b"new");
        assert_eq!(take(&ours, &theirs.join("data").join(TITLE_ID).join("saves")).unwrap(), None);
        assert_eq!(body(&ours, "SARC0000"), b"new");
        assert!(take(&ours, &d.0.join("nothing")).is_err());
        assert_eq!(body(&ours, "SARC0000"), b"new");
        keep(&ours).unwrap();
        assert_eq!(look_in(&ours, &[]).kept.len(), 1);
    }

    /// With the saves and the trainer of a real PC, into a folder of its own:
    /// `FORTUNA_TRY_ROOT`, `FORTUNA_TRY_MOD`.
    #[test]
    #[ignore]
    fn real_saves_and_a_real_trainer_go_into_an_empty_folder() {
        let d = Dir::new("real");
        let root = PathBuf::from(std::env::var_os("FORTUNA_TRY_ROOT").unwrap());
        let f = look(&root);
        for p in f.own.iter().chain(&f.others) {
            println!("{} | {} | {}", p.name, p.count(), p.dir.display());
            for s in &p.saves {
                println!("    {} {} {}", s.name, crate::game::when(s.at), s.title);
            }
            take(&d.0, &p.dir).unwrap();
            let got = look_in(&d.0, &[]).own.unwrap();
            let key = |p: &Place| p.saves.iter().filter(|s| s.name != PROFILE).map(|s| (s.name.clone(), s.at, s.title.clone())).collect::<HashSet<_>>();
            assert_eq!(key(&got), key(p));
        }
        println!("{:?}", crate::mods::add(&d.0, Path::new(&std::env::var_os("FORTUNA_TRY_MOD").unwrap())).unwrap());
        println!("{:?}", crate::mods::look(&d.0));
    }
}
