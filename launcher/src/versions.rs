//! The builds of the layer kept on this PC, and changing between them. One is
//! in use, in the root; each other lies whole in a folder of its own. They
//! are moved, not copied, so a change takes a moment and no room.
use crate::game::{LAYER, version};
use crate::lang::tr;
use crate::parts::Pack;
use std::path::{Path, PathBuf};

const KEPT: &str = "wersje";
/// One that is only being written there.
const HALF: &str = ".rozpakowywane";
/// The folders in which our earlier installs left the build before.
const EARLIER: &str = "powrot-";
const SHADERS: &str = "shader-replace";
const NUMBER: &str = "VERSION.txt";
/// What belongs to one build and to no other. The number goes last into the
/// root, as it says that the rest is there.
const OWN: [&str; 4] = [SHADERS, "BUILD-COMMIT.txt", LAYER, NUMBER];

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    /// In the root: the one the game starts with.
    InUse,
    Folder(PathBuf),
    /// Inside this launcher.
    Carried,
}

#[derive(Clone, Debug)]
pub struct Version {
    pub name: String,
    pub place: Place,
    pub bytes: u64,
    /// When its program was written, Unix time.
    pub made: u64,
}

fn whole(dir: &Path) -> bool {
    dir.join(LAYER).is_file() && dir.join(SHADERS).is_dir() && !version(dir).is_empty()
}

fn size(at: &Path) -> u64 {
    if at.is_dir() {
        std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| size(&e.path())).sum()
    } else {
        at.metadata().map_or(0, |m| m.len())
    }
}

fn folders(root: &Path) -> Vec<PathBuf> {
    let under = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    let mut all = under(&root.join(KEPT));
    all.retain(|p| p.file_name().is_some_and(|n| n != HALF));
    all.extend(under(root).into_iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(EARLIER))));
    all
}

/// The numbers in a name, so that max9 comes before max10.
fn numbers(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

/// Every version that can be used here, the newest first.
pub fn look(root: &Path, pack: &Pack) -> Vec<Version> {
    let one = |dir: &Path, place| Version {
        name: version(dir),
        place,
        bytes: OWN.iter().map(|n| size(&dir.join(n))).sum(),
        made: dir.join(LAYER).metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()),
    };
    let mut all = Vec::new();
    if root.join(LAYER).is_file() {
        all.push(one(root, Place::InUse));
    }
    all.extend(folders(root).into_iter().filter(|d| whole(d)).map(|d| one(&d, Place::Folder(d.clone()))));
    if pack.full() && !all.iter().any(|v| v.name == pack.version) {
        all.push(Version { name: pack.version.clone(), place: Place::Carried, bytes: 0, made: pack.made });
    }
    all.sort_by(|a, b| numbers(&b.name).cmp(&numbers(&a.name)).then_with(|| a.name.cmp(&b.name)));
    all
}

/// Moves one build's files; all of them or, after a failure, none.
fn carry(from: &Path, to: &Path) -> Result<(), String> {
    let mut done: Vec<&str> = Vec::new();
    for name in OWN.into_iter().filter(|n| from.join(n).exists()) {
        let end = if to.join(name).exists() { Err(tr("plik już tam jest", "the file is already there").to_owned()) } else { std::fs::rename(from.join(name), to.join(name)).map_err(|e| e.to_string()) };
        if let Err(e) = end {
            for back in done.iter().rev() {
                let _ = std::fs::rename(to.join(back), from.join(back));
            }
            return Err(format!("{name}: {e}"));
        }
        done.push(name);
    }
    Ok(())
}

/// A folder in [`KEPT`] that is not there yet, for a version of this name.
fn free(root: &Path, name: &str) -> PathBuf {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    let name = name.trim_matches('.');
    let name = if name.is_empty() { "bez-numeru" } else { name };
    let kept = root.join(KEPT);
    (1..).map(|i| kept.join(if i == 1 { name.to_owned() } else { format!("{name}-{i}") })).find(|d| !d.exists()).unwrap()
}

/// Keeps the build in `pack` here too, beside the one in use.
pub fn add(root: &Path, pack: &Pack) -> Result<(), String> {
    if !pack.full() {
        return Err(tr("ta wersja nie jest kompletna", "this version is not complete").into());
    }
    let half = root.join(KEPT).join(HALF);
    let _ = std::fs::remove_dir_all(&half);
    std::fs::create_dir_all(&half).map_err(|e| e.to_string())?;
    let end = pack.write_out(&OWN, &half).and_then(|()| {
        if !whole(&half) {
            return Err(tr("ta wersja nie jest kompletna", "this version is not complete").into());
        }
        std::fs::rename(&half, free(root, &pack.version)).map_err(|e| e.to_string())
    });
    if end.is_err() {
        let _ = std::fs::remove_dir_all(&half);
    }
    end
}

/// Puts the build in use into a folder of its own and gives that back.
pub fn set_aside(root: &Path) -> Result<PathBuf, String> {
    let dir = free(root, &version(root));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if let Err(e) = carry(root, &dir) {
        let _ = std::fs::remove_dir(&dir);
        return Err(e);
    }
    Ok(dir)
}

/// Puts back what [`set_aside`] took, in the place of a build that did not
/// come whole.
pub fn put_back(root: &Path, dir: &Path) -> Result<(), String> {
    for name in OWN {
        let at = root.join(name);
        if at.is_dir() {
            std::fs::remove_dir_all(&at).map_err(|e| format!("{name}: {e}"))?;
        } else if at.exists() {
            std::fs::remove_file(&at).map_err(|e| format!("{name}: {e}"))?;
        }
    }
    carry(dir, root)?;
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

/// Makes the build in `dir` the one in use; the one before is kept.
pub fn switch(root: &Path, dir: &Path) -> Result<(), String> {
    if !whole(dir) {
        return Err(tr("ta wersja nie jest kompletna", "this version is not complete").into());
    }
    let before = if OWN.iter().any(|n| root.join(n).exists()) { Some(set_aside(root)?) } else { None };
    if let Err(e) = carry(dir, root) {
        if let Some(b) = before {
            carry(&b, root)?;
            let _ = std::fs::remove_dir(&b);
        }
        return Err(e);
    }
    // (Only if nothing else is in it.)
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fortuna-versions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn build(at: &Path, name: &str) {
        std::fs::create_dir_all(at.join(SHADERS).join("no-ray")).unwrap();
        for (f, t) in [(LAYER, name), (NUMBER, name), ("shader-replace/a.dxil", name), ("shader-replace/no-ray/b.dxil", name)] {
            std::fs::write(at.join(f), t).unwrap();
        }
    }

    fn is(at: &Path, name: &str) -> bool {
        [LAYER, NUMBER, "shader-replace/a.dxil", "shader-replace/no-ray/b.dxil"].iter().all(|f| std::fs::read_to_string(at.join(f)).is_ok_and(|t| t == name))
    }

    #[test]
    fn versions_change_places_whole_and_back() {
        let r = dir("switch");
        build(&r, "v0.8.8-max36");
        build(&r.join("powrot-max9"), "v0.8.8-max9");
        std::fs::write(r.join("shader-replace/only-36.dxil"), "x").unwrap();
        std::fs::write(r.join("settings"), "mine").unwrap();
        let names = |r: &Path| look(r, &Pack::default()).into_iter().map(|v| (v.name, v.place == Place::InUse)).collect::<Vec<_>>();
        assert_eq!(names(&r), [("v0.8.8-max36".to_owned(), true), ("v0.8.8-max9".to_owned(), false)]);

        switch(&r, &r.join("powrot-max9")).unwrap();
        assert!(is(&r, "v0.8.8-max9") && !r.join("shader-replace/only-36.dxil").exists() && !r.join("powrot-max9").exists());
        assert_eq!(names(&r), [("v0.8.8-max36".to_owned(), false), ("v0.8.8-max9".to_owned(), true)]);

        switch(&r, &r.join("wersje/v0.8.8-max36")).unwrap();
        assert!(is(&r, "v0.8.8-max36") && r.join("shader-replace/only-36.dxil").exists() && is(&r.join("wersje/v0.8.8-max9"), "v0.8.8-max9"));
        assert_eq!(std::fs::read_to_string(r.join("settings")).unwrap(), "mine");
        std::fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn a_change_that_fails_leaves_the_version_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let r = dir("fails");
        build(&r, "v2");
        let other = r.join("wersje/v1");
        build(&other, "v1");
        std::fs::remove_dir_all(other.join(SHADERS)).unwrap();
        assert!(switch(&r, &other).is_err() && is(&r, "v2"), "not whole");
        build(&other, "v1");
        // Held open without leave to move it, as a running program is not,
        // but as a virus scanner may.
        for held in [r.join(LAYER), other.join(LAYER)] {
            let f = std::fs::OpenOptions::new().read(true).share_mode(1).open(&held).unwrap();
            assert!(switch(&r, &other).is_err(), "{held:?}");
            drop(f);
            assert!(is(&r, "v2") && is(&other, "v1") && look(&r, &Pack::default()).len() == 2);
        }
        switch(&r, &other).unwrap();
        assert!(is(&r, "v1"));
        std::fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn a_half_brought_version_gives_way_to_the_one_before() {
        let r = dir("back");
        build(&r, "v2");
        let kept = set_aside(&r).unwrap();
        assert!(!r.join(LAYER).exists() && is(&kept, "v2"));
        std::fs::create_dir_all(r.join(SHADERS)).unwrap();
        std::fs::write(r.join("shader-replace/new.dxil"), "half").unwrap();
        put_back(&r, &kept).unwrap();
        assert!(is(&r, "v2") && !r.join("shader-replace/new.dxil").exists() && !kept.exists());
        std::fs::remove_dir_all(r).unwrap();
    }
}
