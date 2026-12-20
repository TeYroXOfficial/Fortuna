//! The lighting grid of the title's global illumination.
//!
//! The title keeps a row of 0x100 bytes for each quality of its global
//! illumination, low to ultra, and reads it while it runs. The first two words
//! differ: (32, 2), (32, 4), (32, 4) below ultra and (8, 1) on ultra. With the
//! coarse grids indirect light flickers where surfaces meet although nothing
//! moves. Found by Jaerin (VODKA #1123), who measured each group of values.
//! The fine grid is too large for the title's buffers at a render size above
//! about 2704x1520: the lower part of the picture loses its indirect light.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const ROW: usize = 0x100;
const SHIPPED: [[u32; 2]; 3] = [[32, 2], [32, 4], [32, 4]];
const FINE: [u32; 2] = [8, 1];

static TABLE: AtomicUsize = AtomicUsize::new(0);

/// The table's first two words of each row below ultra.
///
/// # Safety
/// `table` is the title's mapped, writable table.
unsafe fn words(table: usize, row: usize) -> [&'static AtomicU32; 2] {
    // SAFETY: the caller's promise; the words are aligned.
    [0, 4].map(|at| unsafe { &*((table + row * ROW + at) as *const AtomicU32) })
}

/// Names the title's table, if it holds what the title ships.
///
/// # Safety
/// `table` is the mapped, writable table of the build it is known for.
pub unsafe fn hooked(table: usize) -> Result<(), String> {
    for (row, shipped) in SHIPPED.iter().enumerate() {
        // SAFETY: the caller's promise.
        let found = unsafe { words(table, row) }.map(|w| w.load(Ordering::Relaxed));
        if found != *shipped {
            return Err(format!("row {row} holds {found:?}, not {shipped:?}"));
        }
    }
    TABLE.store(table, Ordering::Release);
    Ok(())
}

/// Gives the qualities below ultra its grid, or their own again. False
/// without the table.
pub fn fine(on: bool) -> bool {
    let table = TABLE.load(Ordering::Acquire);
    if table == 0 {
        return false;
    }
    for (row, shipped) in SHIPPED.iter().enumerate() {
        let to = if on { FINE } else { *shipped };
        // SAFETY: `hooked`'s caller promised the table.
        for (word, value) in unsafe { words(table, row) }.into_iter().zip(to) {
            word.store(value, Ordering::Relaxed);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_grids_below_ultra_change_and_come_back() {
        let table: &'static mut [u32] = Box::leak(vec![0xa5a5_a5a5u32; ROW].into_boxed_slice());
        let at = table.as_ptr() as usize;
        // SAFETY: the test's own four rows.
        assert!(unsafe { hooked(at) }.is_err());
        assert!(!fine(true));
        for (row, shipped) in SHIPPED.iter().enumerate() {
            table[row * ROW / 4..row * ROW / 4 + 2].copy_from_slice(shipped);
        }
        let before = table.to_vec();
        // SAFETY: as above.
        unsafe { hooked(at) }.unwrap();
        let read = || (0..ROW).map(|i| unsafe { std::ptr::read_volatile((at as *const u32).add(i)) }).collect::<Vec<_>>();
        assert!(fine(true));
        let changed: Vec<_> = read().iter().zip(&before).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, _))| (i, *a)).collect();
        assert_eq!(changed, [(0, 8), (1, 1), (64, 8), (65, 1), (128, 8), (129, 1)]);
        assert!(fine(false));
        assert_eq!(read(), before);
        TABLE.store(0, Ordering::Release);
    }
}
