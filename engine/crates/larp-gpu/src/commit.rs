//! Memory Windows cannot give at once. A commit fails with
//! `ERROR_COMMITMENT_LIMIT` when RAM and page file are both handed out, and
//! also while Windows is still making the page file bigger: it does that in
//! the background, and the asker is told no meanwhile. The title takes a
//! refused allocation for the end of memory and stops, so a refusal is
//! asked again for a short while first (as Firefox does on Windows).
//! `LARP_COMMIT_WAIT=0`: the first refusal counts.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// Windows' word for no room in RAM and page file together.
pub const COMMITMENT_LIMIT: u32 = 1455;

const STEP: Duration = Duration::from_millis(50);
/// Asked again this often, one second in all.
const TRIES: u32 = 20;
/// After a wait that did not help, one more try only for this long: a PC
/// that is really out of memory must not stand still for a second at every
/// allocation.
const HOPELESS_MS: u64 = 10_000;

/// Refusals waited out, waits that did not help, the longest wait in ms.
static COUNT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// When the last wait ended without memory, in ms of [`now`]; 0: never.
static GAVE_UP: AtomicU64 = AtomicU64::new(0);

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_COMMIT_WAIT").is_none_or(|v| v != "0"))
}

/// Milliseconds since Windows started. Takes nothing from the heap.
fn now() -> u64 {
    // SAFETY: reads a counter.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }.max(1)
}

fn tries(now: u64, gave_up: u64) -> u32 {
    if gave_up != 0 && now.saturating_sub(gave_up) < HOPELESS_MS { 1 } else { TRIES }
}

/// Asks again while `again` says the last refusal was for want of memory.
/// Neither allocates nor logs: the global allocator comes here too.
fn wait_for<T>(mut ask: impl FnMut() -> Option<T>, again: impl Fn() -> bool, sleep: impl Fn()) -> Option<T> {
    let start = now();
    for _ in 0..tries(start, GAVE_UP.load(Relaxed)) {
        if !again() {
            return None;
        }
        sleep();
        if let Some(got) = ask() {
            COUNT[0].fetch_add(1, Relaxed);
            COUNT[2].fetch_max(now().saturating_sub(start), Relaxed);
            return Some(got);
        }
    }
    COUNT[1].fetch_add(1, Relaxed);
    GAVE_UP.store(now(), Relaxed);
    None
}

/// `ask`, a commit of memory with Windows' error for a refusal, and again
/// for up to a second while that is [`COMMITMENT_LIMIT`].
pub fn patiently<T>(mut ask: impl FnMut() -> Result<T, u32>) -> Result<T, u32> {
    let mut error = match ask() {
        Err(COMMITMENT_LIMIT) if enabled() => COMMITMENT_LIMIT,
        other => return other,
    };
    let last = std::cell::Cell::new(error);
    let got = wait_for(|| ask().map_err(|e| last.set(e)).ok(), || last.get() == COMMITMENT_LIMIT, || std::thread::sleep(STEP));
    error = last.get();
    got.ok_or(error)
}

/// `VirtualAlloc` with `MEM_COMMIT` of `[at, at + len)`, asked [`patiently`].
///
/// # Safety
/// The range is the caller's to commit, as for `VirtualAlloc`.
pub unsafe fn commit(at: usize, len: usize, protect: u32) -> Result<(), u32> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, VirtualAlloc};
    // SAFETY: the caller's word; the error is read before anything else runs.
    patiently(|| unsafe { if VirtualAlloc(at as *const _, len, MEM_COMMIT, protect).is_null() { Err(GetLastError()) } else { Ok(()) } })
}

/// For the global allocator, after `ask` was refused `size` bytes: again
/// while Windows is short of memory, since the process ends otherwise. A
/// size that is absurd in itself is refused at once.
pub fn heap_again(size: usize, ask: impl FnMut() -> *mut u8) -> *mut u8 {
    let mut ask = ask;
    if !enabled() || size > 4 << 30 {
        return std::ptr::null_mut();
    }
    let short = || crate::host::available_commit_headroom().is_some_and(|left| left < size as u64 + (512 << 20));
    wait_for(|| Some(ask()).filter(|p| !p.is_null()), short, || std::thread::sleep(STEP)).unwrap_or(std::ptr::null_mut())
}

/// For the log, once more has happened since the last call.
pub(crate) fn report() {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let [helped, failed, longest] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    if SAID.swap(helped + failed, Relaxed) == helped + failed {
        return;
    }
    tracing::warn!(
        helped, failed, longest_ms = longest, commit_left_mb = ?crate::host::available_commit_headroom().map(|b| b >> 20),
        "Windows had no memory to give and was asked again: RAM and page file are full, a page file of at least 12 GB helps"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_waited_out_and_other_errors_are_not() {
        let asked = std::cell::Cell::new(0);
        let ask = |fails: u32, error: u32| {
            asked.set(0);
            patiently(|| {
                asked.set(asked.get() + 1);
                if asked.get() <= fails { Err(error) } else { Ok(asked.get()) }
            })
        };
        assert_eq!((ask(0, 8), ask(3, COMMITMENT_LIMIT)), (Ok(1), Ok(4)));
        assert_eq!((ask(9, 8), asked.get()), (Err(8), 1), "no address space: asking again is no help");
        assert_eq!((tries(50_000, 0), tries(50_000, 49_000), tries(70_000, 49_000)), (TRIES, 1, TRIES));
        // Memory is there: a null for another reason is not waited on.
        assert!(heap_again(64, std::ptr::null_mut).is_null() && heap_again(usize::MAX, || unreachable!()).is_null());
    }
}
