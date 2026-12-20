//! Polish and English side by side: every text is written once in each, where
//! it is shown.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static POLISH: AtomicBool = AtomicBool::new(true);

pub fn polish() -> bool {
    POLISH.load(Relaxed)
}

pub fn tr<'a>(pl: &'a str, en: &'a str) -> &'a str {
    if polish() { pl } else { en }
}

/// `pl`, `en`, or anything else for what Windows speaks.
pub fn choose(setting: &str) {
    static SYSTEM: OnceLock<bool> = OnceLock::new();
    POLISH.store(wanted(setting, *SYSTEM.get_or_init(system_is_polish)), Relaxed);
}

fn wanted(setting: &str, system: bool) -> bool {
    match setting {
        "pl" => true,
        "en" => false,
        _ => system,
    }
}

/// Windows may show its menus in English on a Polish PC, so the region
/// counts as much as the language of the menus.
fn system_is_polish() -> bool {
    use windows_sys::Win32::Globalization::{GetUserDefaultLocaleName, GetUserDefaultUILanguage};
    let mut name = [0u16; 85];
    // SAFETY: the buffer's length is given; the other call takes nothing.
    let (menus, n) = unsafe { (GetUserDefaultUILanguage(), GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32)) };
    const LANG_POLISH: u16 = 0x15;
    menus & 0x3ff == LANG_POLISH || (n > 2 && String::from_utf16_lossy(&name[..2]).eq_ignore_ascii_case("pl"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_beats_the_system() {
        assert!(wanted("pl", false) && !wanted("en", true));
        assert!(wanted("", true) && !wanted("", false));
    }
}
