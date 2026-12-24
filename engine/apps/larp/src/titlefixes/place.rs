//! What the fixes in this folder place their changes with: the names PengVIn's modules use, over this
//! layer's own detours (`larp_loader`). Nothing is written before every byte of a group was compared,
//! and a group that cannot be finished is taken back.

/// Bytes of the title a fix relies on: where in the image, and what is expected there.
pub struct Site {
    pub at: usize,
    pub what: &'static str,
    pub bytes: &'static [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patched {
    Done,
    Differs,
}

/// Whether the image holds the site's bytes.
///
/// # Safety
/// The image of `size` bytes is mapped at `base`.
pub unsafe fn matches(base: usize, size: usize, site: &Site) -> Patched {
    let fits = site.at.checked_add(site.bytes.len()).is_some_and(|end| end <= size);
    // SAFETY: inside the image, by the check and the contract.
    if fits && unsafe { std::slice::from_raw_parts((base + site.at) as *const u8, site.bytes.len()) } == site.bytes {
        Patched::Done
    } else {
        Patched::Differs
    }
}

/// The sites whose bytes are not the ones expected, each as a line for the log.
///
/// # Safety
/// The image of `size` bytes is mapped at `base`.
pub unsafe fn differing(base: usize, size: usize, sites: &[&Site]) -> Vec<String> {
    sites
        .iter()
        // SAFETY: by contract.
        .filter(|site| unsafe { matches(base, size, site) } != Patched::Done)
        .map(|site| format!("+{:#x} ({})", site.at, site.what))
        .collect()
}

/// `jmp [rip+0]` and the address: leaves every register as it is.
pub fn absolute_jump(to: usize) -> [u8; 14] {
    let mut jump = [0; 14];
    jump[..2].copy_from_slice(&[0xFF, 0x25]);
    jump[6..].copy_from_slice(&to.to_le_bytes());
    jump
}

pub mod detour {
    pub use larp_loader::{DetourError, call_site, call_stub, detour, jump_stub, patch};

    /// Puts `original` back over what a patch of the same length left at `target`.
    ///
    /// # Safety
    /// As [`patch`]; `original` is what stood there.
    pub unsafe fn restore_bytes(target: usize, original: &[u8]) -> Result<(), DetourError> {
        // SAFETY: mapped code, by contract.
        let now = unsafe { std::slice::from_raw_parts(target as *const u8, original.len()) }.to_vec();
        // SAFETY: as this function's contract.
        unsafe { patch(target, &now, original) }
    }
}

pub mod replace {
    use super::detour::{DetourError, call_site, patch, restore_bytes};

    /// The most bytes of an entry the loader writes over; the rest is only compared.
    const MOST_WRITTEN: usize = 19;

    /// A function replaced whole.
    pub struct Entry<'a> {
        pub name: &'a str,
        pub at: usize,
        pub expected: &'a [u8],
        pub with: usize,
    }

    /// One direct call aimed elsewhere.
    pub struct Call<'a> {
        pub name: &'a str,
        pub at: usize,
        pub expected: [u8; 5],
        pub with: usize,
    }

    #[derive(Debug)]
    pub enum ReplaceError {
        /// The title's code is as it was.
        Code { name: String, source: DetourError },
        /// Some of the group's changes stay in the title's code.
        NotPutBack { name: String, source: DetourError },
    }

    impl std::fmt::Display for ReplaceError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Code { name, source } => write!(f, "{name}: {source}"),
                Self::NotPutBack { name, source } => {
                    write!(f, "{name}: {source}, and what was already written could not be taken back")
                }
            }
        }
    }

    impl std::error::Error for ReplaceError {}

    fn code(name: &str, source: DetourError) -> ReplaceError {
        ReplaceError::Code { name: name.to_owned(), source }
    }

    /// Replaces the function at `at`, whose first bytes are `expected` (compared whole).
    ///
    /// # Safety
    /// As [`larp_loader::replace`].
    pub unsafe fn replace(name: &str, at: usize, expected: &[u8], with: usize) -> Result<(), ReplaceError> {
        // SAFETY: mapped code, by contract.
        if unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) } != expected {
            return Err(code(name, DetourError::OtherCode(at)));
        }
        // SAFETY: as this function's contract. What the jump leaves of the entry is never run.
        unsafe { larp_loader::replace(at, &expected[..expected.len().min(MOST_WRITTEN)], with) }.map_err(|e| code(name, e))
    }

    /// Whether every entry and call holds the bytes expected of it.
    ///
    /// # Safety
    /// They lie in mapped code.
    pub unsafe fn check_all(entries: &[Entry], calls: &[Call]) -> Result<(), ReplaceError> {
        let entries = entries.iter().map(|e| (e.name, e.at, e.expected));
        for (name, at, expected) in entries.chain(calls.iter().map(|c| (c.name, c.at, &c.expected[..]))) {
            // SAFETY: mapped code, by contract.
            if unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) } != expected {
                return Err(code(name, DetourError::OtherCode(at)));
            }
        }
        Ok(())
    }

    /// Runs the steps in order; the first that fails has the ones before it taken back.
    unsafe fn all_or_none<'a>(
        steps: impl Iterator<Item = (&'a str, usize, Vec<u8>, Box<dyn FnOnce() -> Result<(), DetourError> + 'a>)>,
    ) -> Result<(), ReplaceError> {
        let mut written: Vec<(usize, Vec<u8>)> = Vec::new();
        for (name, at, old, step) in steps {
            if let Err(source) = step() {
                let mut back = true;
                for (at, old) in written.into_iter().rev() {
                    // SAFETY: bytes this group wrote a moment ago, before the title runs.
                    back &= unsafe { restore_bytes(at, &old) }.is_ok();
                }
                let name = name.to_owned();
                return Err(if back { ReplaceError::Code { name, source } } else { ReplaceError::NotPutBack { name, source } });
            }
            written.push((at, old));
        }
        Ok(())
    }

    /// Replaces every entry and call, or none.
    ///
    /// # Safety
    /// As [`replace`] and [`call_site`] for each.
    pub unsafe fn replace_all(entries: &[Entry], calls: &[Call]) -> Result<(), ReplaceError> {
        // SAFETY: as this function's contract.
        unsafe {
            check_all(entries, calls)?;
            let functions = entries.iter().map(|e| {
                let head = &e.expected[..e.expected.len().min(MOST_WRITTEN)];
                let step: Box<dyn FnOnce() -> _> = Box::new(move || larp_loader::replace(e.at, head, e.with));
                (e.name, e.at, head.to_vec(), step)
            });
            let calls = calls.iter().map(|c| {
                let step: Box<dyn FnOnce() -> _> = Box::new(move || call_site(c.at, &c.expected, c.with));
                (c.name, c.at, c.expected.to_vec(), step)
            });
            all_or_none(functions.chain(calls))
        }
    }

    /// Writes every change over what is there, or none. The caller compared the code.
    ///
    /// # Safety
    /// As [`patch`] for each.
    pub unsafe fn patch_group<'a>(
        name: &str,
        changes: impl IntoIterator<Item = (usize, &'a [u8])>,
    ) -> Result<(), ReplaceError> {
        let steps = changes.into_iter().map(|(at, new)| {
            // SAFETY: mapped code, by contract.
            let old = unsafe { std::slice::from_raw_parts(at as *const u8, new.len()) }.to_vec();
            let was = old.clone();
            // SAFETY: as this function's contract.
            let step: Box<dyn FnOnce() -> _> = Box::new(move || unsafe { patch(at, &was, new) });
            (name, at, old, step)
        });
        // SAFETY: as this function's contract.
        unsafe { all_or_none(steps) }
    }
}
