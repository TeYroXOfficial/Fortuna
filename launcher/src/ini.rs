//! `key = value` files with comments (`settings.ini`, `bindings.ini`), kept as
//! their lines: a changed value replaces its one line and every comment stays.
//! The same rules as the layer's own writer (`larp-hle/src/settings/file.rs`).
use std::path::{Path, PathBuf};

pub struct Ini {
    path: PathBuf,
    bom: bool,
    newline: &'static str,
    lines: Vec<String>,
    read: Option<String>,
}

fn entry(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = t.split_once('=')?;
    Some((key.trim(), value.split([';', '#']).next().unwrap_or("").trim()))
}

impl Ini {
    pub fn open(path: &Path) -> Ini {
        let read = std::fs::read_to_string(path).ok();
        let mut ini = Ini { path: path.to_owned(), bom: false, newline: "\n", lines: Vec::new(), read: None };
        ini.parse(read);
        ini
    }

    /// A text that is in no file.
    pub fn of(text: &str) -> Ini {
        let mut ini = Ini { path: PathBuf::new(), bom: false, newline: "\n", lines: Vec::new(), read: None };
        ini.parse(Some(text.to_owned()));
        ini
    }

    /// [`Ini::save`], over `first` where there is no file yet.
    pub fn save_over(&mut self, first: &str, choices: &[(&str, &str, Option<&str>)]) -> std::io::Result<()> {
        self.refresh();
        if self.read.is_none() {
            std::fs::write(&self.path, first)?;
        }
        self.save(choices)
    }

    /// What stands where there is no file yet.
    pub fn or(mut self, first: &str) -> Ini {
        if self.read.is_none() {
            self.parse(Some(first.to_owned()));
            self.read = None;
        }
        self
    }

    fn parse(&mut self, read: Option<String>) {
        let text = read.as_deref().unwrap_or_default();
        self.bom = text.starts_with('\u{feff}');
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        self.newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        self.lines = text.lines().map(str::to_owned).collect();
        self.read = read;
    }

    /// Takes in what another program (the menu over the game) wrote since.
    pub fn refresh(&mut self) {
        let now = std::fs::read_to_string(&self.path).ok();
        if now != self.read {
            self.parse(now);
        }
    }

    /// The last line of a key is the one that counts.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().filter_map(|l| entry(l)).find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    pub fn entries(&self) -> Vec<(String, String)> {
        self.lines.iter().filter_map(|l| entry(l)).map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
    }

    fn put(&mut self, key: &str, value: &str, section: Option<&str>) {
        let line = format!("{key} = {value}");
        if let Some(i) = self.lines.iter().rposition(|l| entry(l).is_some_and(|(k, _)| k == key)) {
            self.lines[i] = line;
            return;
        }
        let Some(section) = section else {
            self.lines.push(line);
            return;
        };
        let header = format!("[{section}]");
        match self.lines.iter().position(|l| l.trim() == header) {
            Some(start) => {
                let end = self.lines[start + 1..]
                    .iter()
                    .position(|l| l.trim().starts_with('['))
                    .map_or(self.lines.len(), |n| start + 1 + n);
                let after = (start + 1..end).rev().find(|&i| entry(&self.lines[i]).is_some()).unwrap_or(start);
                self.lines.insert(after + 1, line);
            }
            None => self.lines.extend([String::new(), header, line]),
        }
    }

    fn text(&self) -> String {
        format!("{}{}{}", if self.bom { "\u{feff}" } else { "" }, self.lines.join(self.newline), self.newline)
    }

    /// Writes the choices over the newest text of the file, through a file of
    /// our own beside it, so that a crash never leaves half a file.
    pub fn save(&mut self, choices: &[(&str, &str, Option<&str>)]) -> std::io::Result<()> {
        self.refresh();
        for (key, value, section) in choices {
            self.put(key, value, *section);
        }
        let text = self.text();
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let new = self.path.with_extension(format!("ini.fortuna{}.new", std::process::id()));
        std::fs::write(&new, &text)?;
        std::fs::rename(&new, &self.path).inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })?;
        self.read = Some(text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, text: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("fortuna-{}-{name}.ini", std::process::id()));
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn a_choice_replaces_its_line_and_keeps_the_rest() {
        let p = temp("keep", "\u{feff}; top\r\n[picture]\r\n; about a\r\na = 1 ; note\r\n\r\n[untested]\r\nb = low\r\n");
        let mut ini = Ini::open(&p);
        assert_eq!((ini.get("a"), ini.get("b"), ini.get("c")), (Some("1"), Some("low"), None));
        ini.save(&[("a", "2", Some("picture")), ("c", "on", Some("picture")), ("d", "x", Some("new"))]).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert_eq!(text, "\u{feff}; top\r\n[picture]\r\n; about a\r\na = 2\r\nc = on\r\n\r\n[untested]\r\nb = low\r\n\r\n[new]\r\nd = x\r\n");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn another_writers_change_is_not_lost() {
        let p = temp("other", "[picture]\na = 1\nb = 1\n");
        let mut ini = Ini::open(&p);
        std::fs::write(&p, "[picture]\na = 1\nb = 9\n").unwrap();
        ini.save(&[("a", "2", Some("picture"))]).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[picture]\na = 2\nb = 9\n");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn the_last_line_of_a_key_counts() {
        let p = temp("last", "a = 1\na = 2\n");
        assert_eq!(Ini::open(&p).get("a"), Some("2"));
        std::fs::remove_file(p).unwrap();
    }
}
