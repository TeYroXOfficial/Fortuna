//! Letters of a font of Windows' own for the panels, smoothed by GDI and
//! kept once made. Where GDI gives none, the panels fall back on the
//! pixels of [`super::font`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Gdi::*;
use windows::core::{PCWSTR, w};

/// A letter: how much of each of its pixels is covered (0 to 64), where its
/// box lies from the pen on the baseline, and how far the pen moves on.
pub(super) struct Letter {
    pub left: i32,
    /// Up from the baseline to the box's top row.
    pub up: i32,
    pub width: u32,
    pub height: u32,
    pub step: i32,
    pub cover: Vec<u8>,
}

type Key = (char, u16, bool);
static LETTERS: Mutex<Option<HashMap<Key, Option<Arc<Letter>>>>> = Mutex::new(None);

/// The letters of `text` at `px` pixels an em; `None` if one is missing.
pub(super) fn letters(text: &str, px: u32, bold: bool) -> Option<Vec<Arc<Letter>>> {
    let px = px.clamp(6, 400) as u16;
    let mut held = LETTERS.lock().unwrap_or_else(|e| e.into_inner());
    let made = held.get_or_insert_default();
    if text.chars().any(|c| !made.contains_key(&(c, px, bold))) {
        // The plain letters together: a size is asked for whole soon after.
        let mut wanted: Vec<char> = (' '..='~').chain(text.chars()).filter(|&c| !made.contains_key(&(c, px, bold))).collect();
        wanted.dedup();
        for (c, letter) in wanted.iter().zip(draw(&wanted, px, bold)) {
            made.insert((*c, px, bold), letter.map(Arc::new));
        }
    }
    text.chars().map(|c| made.get(&(c, px, bold)).cloned().flatten()).collect()
}

/// The letters of the first of the fonts that has each, the figures all as
/// wide as the widest, so that a running number keeps still.
fn draw(wanted: &[char], px: u16, bold: bool) -> Vec<Option<Letter>> {
    let mut all: Vec<Option<Letter>> = wanted.iter().map(|_| None).collect();
    for name in [w!("Bahnschrift"), w!("Segoe UI"), w!("Arial")] {
        let left: Vec<usize> = (0..wanted.len()).filter(|&i| all[i].is_none()).collect();
        if left.is_empty() {
            break;
        }
        let chars: Vec<char> = left.iter().map(|&i| wanted[i]).collect();
        for (i, letter) in left.into_iter().zip(draw_in(name, &chars, px, bold)) {
            all[i] = letter;
        }
    }
    let figures = || wanted.iter().enumerate().filter(|(_, c)| c.is_ascii_digit()).map(|(i, _)| i);
    let widest = figures().filter_map(|i| all[i].as_ref()).map(|l| l.step).max().unwrap_or(0);
    for i in figures() {
        if let Some(l) = &mut all[i] {
            l.left += (widest - l.step) / 2;
            l.step = widest;
        }
    }
    all
}

fn draw_in(name: PCWSTR, wanted: &[char], px: u16, bold: bool) -> Vec<Option<Letter>> {
    // SAFETY: a memory context and a font of our own, both given back below;
    // the font is deselected before it is deleted.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return wanted.iter().map(|_| None).collect();
        }
        let font = CreateFontW(
            -i32::from(px),
            0,
            0,
            0,
            if bold { 600 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_ONLY_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            u32::from(FF_DONTCARE.0),
            name,
        );
        let old = SelectObject(dc, font.into());
        let all = wanted.iter().map(|&c| outline(dc, c)).collect();
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        all
    }
}

/// # Safety
/// `dc` must be a live context with a TrueType font selected.
unsafe fn outline(dc: HDC, c: char) -> Option<Letter> {
    let one = FIXED { fract: 0, value: 1 };
    let zero = FIXED { fract: 0, value: 0 };
    let same = MAT2 { eM11: one, eM12: zero, eM21: zero, eM22: one };
    let mut m = GLYPHMETRICS::default();
    let c = u32::from(c);
    if c > 0xFFFF {
        return None;
    }
    // A font without the letter would draw an empty box.
    let text = [c as u16, 0];
    let mut index = [0u16; 1];
    // SAFETY: one letter in, one index out.
    let found = unsafe { GetGlyphIndicesW(dc, PCWSTR(text.as_ptr()), 1, index.as_mut_ptr(), GGI_MARK_NONEXISTING_GLYPHS) };
    if found != 1 || index[0] == 0xFFFF {
        return None;
    }
    // SAFETY: asks for the size first, then fills a buffer of that size.
    let (len, data) = unsafe {
        let len = GetGlyphOutlineW(dc, c, GGO_GRAY8_BITMAP, &mut m, 0, None, &same);
        if len == u32::MAX || len > 1 << 20 {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        if len > 0 && GetGlyphOutlineW(dc, c, GGO_GRAY8_BITMAP, &mut m, len, Some(data.as_mut_ptr().cast()), &same) == u32::MAX {
            return None;
        }
        (len as usize, data)
    };
    let step = i32::from(m.gmCellIncX);
    if len == 0 {
        return Some(Letter { left: 0, up: 0, width: 0, height: 0, step, cover: Vec::new() });
    }
    // Rows are padded to four bytes.
    let (width, height) = (m.gmBlackBoxX as usize, m.gmBlackBoxY as usize);
    let pitch = width.next_multiple_of(4);
    if pitch * height > len {
        return None;
    }
    let cover = (0..height).flat_map(|y| data[y * pitch..y * pitch + width].iter().copied()).collect();
    Some(Letter { left: m.gmptGlyphOrigin.x, up: m.gmptGlyphOrigin.y, width: width as u32, height: height as u32, step, cover })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_ink_and_figures_one_width() {
        let l = letters("0123456789Hz ", 19, false).expect("Windows has a font");
        assert!(l[..10].iter().all(|d| d.step == l[0].step), "a running figure must not shake");
        assert!(l[10].cover.iter().any(|&c| c == 64) && l[10].width > 4);
        assert!(l[12].cover.is_empty() && l[12].step > 0);
        assert!(l.iter().all(|l| l.cover.len() == (l.width * l.height) as usize && l.cover.iter().all(|&c| c <= 64)));
        assert!(letters("ż\u{00B7}\u{2192}", 19, true).is_some());
    }
}
