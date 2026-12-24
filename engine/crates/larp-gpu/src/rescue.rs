//! One more try for memory the host refused.
//!
//! D3D12 answers a texture or a heap it has no memory for with
//! `E_OUTOFMEMORY`, or with the system's own "not enough memory" or "commit
//! limit" on a PC whose page file is full. A heap of placed buffers then
//! paused its kind's growth for a second, and a texture, a heap of the
//! placed textures or the alias pool's heap was given up at once: the
//! title's texture went without a host copy. Here the layer first lets go
//! of what it keeps and nothing uses ([`free_now`]), then asks exactly once
//! more ([`once_more`]).
//!
//! What it lets go of: the empty heaps kept for the next placed buffers
//! (`crate::heaps`), one of the card's memory of each of its kinds and up
//! to four of each of the PC's three (uploads up to eight). No piece of such
//! a heap is taken, so no buffer lies in it and no submission names it: a
//! piece is given back only once the host destroyed its buffer, after the
//! submissions that used it ran.
//!
//! Only an out-of-memory answer gets the second try; any other refusal is
//! as before. Not under Wine, where vkd3d-proton answers for memory its own
//! way. `LARP_OOM_RESCUE=0` turns it off.
//!
//! Ported from Voidopcode / Vilocity (9838e8cff8; GPL-3.0-or-later), here for committed buffers too.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Once, OnceLock};

use windows::core::HRESULT;

/// `E_OUTOFMEMORY`, and the system's `ERROR_NOT_ENOUGH_MEMORY` (8) and
/// `ERROR_COMMITMENT_LIMIT` (1455) as the host passes them on.
const OUT_OF_MEMORY: [i32; 3] = [crate::object::E_OUTOFMEMORY, 0x8007_0008_u32 as i32, 0x8007_05AF_u32 as i32];

/// Whether `code` is the host saying it has no memory for what was asked.
pub(crate) fn out_of_memory(code: HRESULT) -> bool {
    OUT_OF_MEMORY.contains(&code.0)
}

/// `LARP_OOM_RESCUE` read: on unless an off word.
fn switch_on(asked: Option<bool>) -> bool {
    asked != Some(false)
}

fn asked() -> Option<bool> {
    let word = std::env::var("LARP_OOM_RESCUE").ok()?;
    Some(!matches!(word.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_on(asked()) && !crate::host::on_wine();
        tracing::info!(
            on,
            "out of memory: what the layer keeps and nothing uses is let go of, and the host asked once more \
             (LARP_OOM_RESCUE; never under Wine)"
        );
        on
    })
}

/// What the layer keeps and nothing uses, let go of now (module comment):
/// the bytes.
fn free_now() -> u64 {
    crate::heaps::let_go_of_empty()
}

/// Rescues since the start: the second try made it; it was refused too.
static COUNT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// `make`, the creation of `what`; refused for want of memory, what
/// [`free_now`] lets go of goes first and `make` is asked exactly once more.
/// The caller holds none of `crate::heaps`' locks.
pub(crate) fn once_more<T>(what: &str, make: impl FnMut() -> windows::core::Result<T>) -> windows::core::Result<T> {
    let (made, freed) = try_twice(on(), |e: &windows::core::Error| out_of_memory(e.code()), free_now, make);
    if let Some(freed) = freed {
        let again = made.is_err();
        let n = COUNT[usize::from(again)].fetch_add(1, Relaxed) + 1;
        static SAID: [Once; 2] = [const { Once::new() }; 2];
        SAID[usize::from(again)].call_once(|| {
            tracing::warn!(
                what,
                freed_mb = freed >> 20,
                made = !again,
                "out of memory: the layer let go of what it keeps and nothing uses, and asked once more (said once \
                 each way)"
            );
        });
        tracing::debug!(what, freed_mb = freed >> 20, made = !again, n, "out of memory: asked once more");
    }
    made
}

/// [`once_more`] apart from the host: `make`, and where `on` and `short`
/// says its refusal was for want of memory, `free` and `make` once more.
/// With what `free` let go of where it ran.
fn try_twice<T, E>(
    on: bool,
    short: impl Fn(&E) -> bool,
    free: impl FnOnce() -> u64,
    mut make: impl FnMut() -> Result<T, E>,
) -> (Result<T, E>, Option<u64>) {
    match make() {
        Err(e) if on && short(&e) => {
            let freed = free();
            (make(), Some(freed))
        }
        made => (made, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A maker that answers each call from `answers` in turn, counting its calls.
    fn maker(answers: Vec<Result<u32, i32>>) -> (impl FnMut() -> Result<u32, i32>, std::rc::Rc<std::cell::Cell<u32>>) {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = calls.clone();
        let mut answers = answers.into_iter();
        (
            move || {
                seen.set(seen.get() + 1);
                answers.next().expect("asked more often than it should be")
            },
            calls,
        )
    }

    const SHORT: i32 = 1;
    const OTHER: i32 = 2;
    fn short(e: &i32) -> bool {
        *e == SHORT
    }

    #[test]
    fn a_refusal_for_want_of_memory_frees_once_and_asks_exactly_once_more() {
        let freed = std::cell::Cell::new(0);
        let (make, calls) = maker(vec![Err(SHORT), Ok(7)]);
        let made = try_twice(true, short, || { freed.set(freed.get() + 1); 64 << 20 }, make);
        assert_eq!(made, (Ok(7), Some(64 << 20)));
        assert_eq!((calls.get(), freed.get()), (2, 1));

        // Refused again: the second refusal is the answer, no third try.
        let (make, calls) = maker(vec![Err(SHORT), Err(SHORT)]);
        assert_eq!(try_twice(true, short, || 0, make), (Err(SHORT), Some(0)));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn anything_else_is_as_before() {
        let free = || -> u64 { panic!("nothing is let go of") };
        // Made at once.
        let (make, calls) = maker(vec![Ok(1)]);
        assert_eq!(try_twice(true, short, free, make), (Ok(1), None));
        assert_eq!(calls.get(), 1);
        // Refused for another reason.
        let (make, calls) = maker(vec![Err(OTHER)]);
        assert_eq!(try_twice(true, short, free, make), (Err(OTHER), None));
        assert_eq!(calls.get(), 1);
        // Turned off.
        let (make, calls) = maker(vec![Err(SHORT)]);
        assert_eq!(try_twice(false, short, free, make), (Err(SHORT), None));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn the_hosts_out_of_memory_answers() {
        for code in [0x8007_000E_u32, 0x8007_0008, 0x8007_05AF] {
            assert!(out_of_memory(HRESULT(code as i32)), "{code:#x}");
        }
        // Invalid argument, device removed, device hung: not memory.
        for code in [0x8007_0057_u32, 0x887A_0005, 0x887A_0006] {
            assert!(!out_of_memory(HRESULT(code as i32)), "{code:#x}");
        }
    }

    #[test]
    fn the_switch_is_on_unless_turned_off() {
        assert!(switch_on(None));
        assert!(switch_on(Some(true)));
        assert!(!switch_on(Some(false)));
    }
}
