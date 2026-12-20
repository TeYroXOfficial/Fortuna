//! Draws a panel into pixels: rounded cards, smoothed text, bars and the
//! moving charts. An edge is its place before scaling times the look's
//! scale.

use super::{Band, CELL_W, GLYPH_H, Look, Panel, Picture, Series, Tone, blend, face, font, palette, row_height, size, tone, top};

/// The panel's corners, before scaling. What lies outside them is not
/// copied onto the frame (`super::copy`).
pub(super) const CORNER: u32 = 12;

/// The text's size (an em), before scaling.
const EM: f32 = 19.0;

struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 3]>,
}

impl Canvas {
    /// Lays `colour` over a pixel by `cover` (0 to 1).
    fn lay(&mut self, x: i32, y: i32, colour: [u8; 3], cover: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || cover <= 0.0 {
            return;
        }
        let p = &mut self.pixels[y as usize * self.width as usize + x as usize];
        *p = if cover >= 1.0 { colour } else { blend(*p, colour, cover) };
    }

    /// A rectangle with edges between pixels and corners of radius `r`.
    fn round(&mut self, [x0, y0, x1, y1]: [f32; 4], r: f32, colour: [u8; 3], alpha: f32) {
        self.round_with([x0, y0, x1, y1], r, alpha, |_| colour);
    }

    fn round_with(&mut self, [x0, y0, x1, y1]: [f32; 4], r: f32, alpha: f32, colour: impl Fn(f32) -> [u8; 3]) {
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let along = |v: i32, a: f32, b: f32| ((v as f32 + 1.0).min(b) - (v as f32).max(a)).clamp(0.0, 1.0);
        for y in y0.floor().max(0.0) as i32..(y1.ceil() as i32).min(self.height as i32) {
            let cy = y as f32 + 0.5;
            let dy = (y0 + r - cy).max(cy - (y1 - r)).max(0.0);
            let c = colour((cy - y0) / (y1 - y0));
            let tall = along(y, y0, y1);
            // Between these the row is covered whole, corners or not.
            let (full0, full1) = ((x0 + r).ceil() as i32, (x1 - r).floor() as i32);
            // Those at once; only the ends of the row pixel by pixel.
            let (from, to) = (full0.clamp(0, self.width as i32), full1.clamp(0, self.width as i32));
            if from < to {
                let line = y as usize * self.width as usize;
                let span = &mut self.pixels[line + from as usize..line + to as usize];
                let cover = tall * alpha;
                if cover >= 1.0 {
                    span.fill(c);
                } else if cover > 0.0 {
                    span.iter_mut().for_each(|p| *p = blend(*p, c, cover));
                }
            }
            for x in x0.floor().max(0.0) as i32..(x1.ceil() as i32).min(self.width as i32) {
                if x >= from && x < to {
                    continue;
                }
                let cx = x as f32 + 0.5;
                let dx = (x0 + r - cx).max(cx - (x1 - r)).max(0.0);
                let cover = if dx > 0.0 && dy > 0.0 { (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) } else { tall * along(x, x0, x1) };
                self.lay(x, y, c, cover * alpha);
            }
        }
    }

    fn rect(&mut self, at: [f32; 4], colour: [u8; 3], alpha: f32) {
        self.round(at, 0.0, colour, alpha);
    }

    /// `text` with the pen's start at `x` and the baseline at `y`.
    fn text(&mut self, x: i32, y: i32, text: &[std::sync::Arc<face::Letter>], colour: [u8; 3]) {
        let mut pen = x;
        for l in text {
            for gy in 0..l.height {
                for gx in 0..l.width {
                    let c = l.cover[(gy * l.width + gx) as usize];
                    self.lay(pen + l.left + gx as i32, y - l.up + gy as i32, colour, f32::from(c) / 64.0);
                }
            }
            pen += l.step;
        }
    }
}

/// A chart's lines over its frame: each line from its points, oldest
/// first, smoothed, the first with a glow below it.
fn chart(c: &mut Canvas, [x0, y0, x1, y1]: [f32; 4], series: &[Series], scale: f32) {
    let (w, h) = (x1 - x0, y1 - y0);
    let full = f32::from(u16::MAX);
    for (n, s) in series.iter().enumerate().rev() {
        let at = |p: &(i32, u16, u8)| (x0 + p.0 as f32 / full * w, y1 - f32::from(p.1) / full * h);
        let mut i = 0;
        for x in x0.ceil() as i32..x1.floor() as i32 {
            let (a, b) = (x as f32, x as f32 + 1.0);
            while i + 1 < s.points.len() && at(&s.points[i + 1]).0 < a {
                i += 1;
            }
            // Where the line runs over this column: its ends in it, and
            // every point between.
            let (mut high, mut low, mut mark) = (f32::MAX, f32::MIN, 0u8);
            let mut see = |y: f32| (high, low) = (high.min(y), low.max(y));
            for pair in s.points[i.min(s.points.len().saturating_sub(1))..].windows(2) {
                let ((ax, ay), (bx, by)) = (at(&pair[0]), at(&pair[1]));
                if ax >= b {
                    break;
                }
                if bx < a || bx <= ax {
                    continue;
                }
                let y = |x: f32| ay + (by - ay) * ((x - ax) / (bx - ax)).clamp(0.0, 1.0);
                see(y(a.max(ax)));
                see(y(b.min(bx)));
                mark = mark.max(pair[1].2);
            }
            if high > low {
                continue;
            }
            let colour = match mark {
                0 => s.colour,
                1 => palette().warn,
                _ => palette().danger,
            };
            let half = 0.85 * scale.max(0.7);
            let (t, d) = (high - half, low + half);
            if n == 0 {
                for y in low as i32..y1 as i32 {
                    let deep = (y as f32 - low) / (y1 - y0).max(1.0);
                    c.lay(x, y, colour, 0.30 * (1.0 - deep).max(0.0).powi(2) + 0.04);
                }
            }
            for y in t.floor() as i32..=d.ceil() as i32 {
                if (y as f32) < y0 - 1.0 || y as f32 > y1 {
                    continue;
                }
                let cover = ((y as f32 + 1.0).min(d) - (y as f32).max(t)).clamp(0.0, 1.0);
                c.lay(x, y, colour, cover);
            }
        }
    }
}

/// Draws `panel` as `look` has it. `slide` moves the selected row's mark
/// from its place, before scaling: the menu's on its way to a new row.
pub(super) fn raster(panel: &Panel, look: Look, slide: f32) -> Picture {
    let p = palette();
    let (w, h) = size(panel, &look);
    let px = |v: u32| v as f32 * look.scale;
    let (width, height) = (look.px(w).max(1), look.px(h).max(1));
    let one = look.scale.max(1.0).round();
    let (wf, hf) = (width as f32, height as f32);
    let corner = px(CORNER);
    let mut c = Canvas { width, height, pixels: vec![p.border_strong; (width * height) as usize] };
    c.round_with([one, one, wf - one, hf - one], corner - one, 1.0, |v| blend(p.bg_elevated, p.bg, (v * 3.0).min(1.0)));

    let mut y = top(panel, &look);
    let (left, right) = (px(look.margin), px(w - look.margin));
    for (index, row) in panel.rows.iter().enumerate() {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y), px(y + rh));
        // Text: where it starts, top before scaling, its size (1, or 2 for
        // a head row's first span), bold.
        let mut texts: Vec<(&super::Span, u32, u32)> = Vec::new();
        match &row.band {
            Band::Title => {
                c.rect([one, y1 - one, wf - one, y1], p.border, 1.0);
                texts.extend(row.spans.iter().map(|s| (s, y + (rh - GLYPH_H) / 2, 1)));
            }
            Band::Rule => c.rect([left, px(y + rh / 2), right, px(y + rh / 2) + one], p.border, 1.0),
            Band::Chart { series, guides } => {
                let frame = [left, px(y + 4), right, px(y + rh - 4)];
                c.round(frame, px(8), p.bg, 1.0);
                let inner = [left, px(y + 10), right, px(y + rh - 5)];
                let tall = inner[3] - inner[1];
                for &(at, _) in guides {
                    let gy = (inner[3] - f32::from(at) / f32::from(u16::MAX) * tall).round();
                    let mut x = inner[0] + px(6);
                    while x < inner[2] - px(6) {
                        c.rect([x, gy, (x + px(3)).min(inner[2]), gy + one], p.border_strong, 1.0);
                        x += px(7);
                    }
                }
                chart(&mut c, inner, series, look.scale);
                let em = (EM * 0.72 * look.scale).round() as u32;
                for (n, (at, name)) in guides.iter().enumerate() {
                    let gy = inner[3] - f32::from(*at) / f32::from(u16::MAX) * tall;
                    if let Some(t) = face::letters(name, em, true) {
                        // The lower of two stands under its line.
                        let baseline = if n + 1 < guides.len() { gy + px(13) } else { gy - px(4) }.round() as i32;
                        // A dark edge keeps it readable over the line.
                        let x = (inner[0] + px(8)).round() as i32;
                        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                            c.text(x + dx, baseline + dy, &t, p.bg);
                        }
                        c.text(x, baseline, &t, p.fg_muted);
                    }
                }
            }
            Band::Section => {
                // A card from here to the next section (or the panel's end).
                let rest: u32 = panel.rows[index + 1..].iter().take_while(|r| r.band != Band::Section).map(|r| row_height(&r.band, &look)).sum();
                let side = px(look.margin / 2);
                let card = [side, y0 + px(8), wf - side, px(y + rh + rest) + px(4)];
                c.round(card, px(10), p.border, 1.0);
                c.round([card[0] + one, card[1] + one, card[2] - one, card[3] - one], px(10) - one, p.surface, 1.0);
                texts.extend(row.spans.iter().map(|s| (s, y + 5 + (rh - GLYPH_H) / 2, 1)));
            }
            Band::Meter { parts, mark, thick } => {
                let (t, b) = (px(y + 2), px(y + 2 + u32::from(*thick)).max(px(y + 2) + 1.0));
                let r = (b - t) / 2.0;
                c.round([left, t, right, b], r, p.border, 1.0);
                let along = |at: u64| left + at as f32 / f32::from(u16::MAX) * (right - left);
                let total: u64 = parts.iter().map(|p| u64::from(p.0)).sum::<u64>().min(u64::from(u16::MAX));
                // From the whole down to the first part, so that only the
                // outer ends are round.
                let mut end = total;
                for (n, &(len, colour)) in parts.iter().enumerate().rev() {
                    let begin = parts[..n].iter().map(|p| u64::from(p.0)).sum::<u64>();
                    if len > 0 && end > 0 {
                        let stop = along((begin + u64::from(len)).min(end));
                        c.round([left, t, stop.max(left + 2.0 * r), b], r, colour, 1.0);
                    }
                    end = end.min(begin);
                }
                if let Some(mark) = mark {
                    let x = along(u64::from(*mark)).min(right - one);
                    c.rect([x - one, y0, x + one, b + px(2)], p.fg, 1.0);
                }
            }
            Band::Selected | Band::Slider { .. } | Band::Plain | Band::Head => {
                if matches!(row.band, Band::Selected | Band::Slider { selected: true, .. }) {
                    let (t, b) = (y0 + slide * look.scale, y1 + slide * look.scale);
                    let side = px(look.margin / 2);
                    c.round([side, t, wf - side, b], px(8), p.selected_band(), 1.0);
                    c.round([side + px(3), t + px(6), side + px(6), b - px(6)], px(2), p.accent, 1.0);
                }
                if let Band::Slider { start, end, mark, .. } = row.band {
                    let edge = |col| px(look.margin + u32::from(col) * CELL_W);
                    let (a, b, mid) = (edge(start), edge(end), px(y + rh / 2));
                    let x = a + (b - a) * f32::from(mark) / f32::from(u16::MAX);
                    c.round([a, mid - px(3), b, mid + px(3)], px(3), p.border_strong, 1.0);
                    c.round([a, mid - px(3), x, mid + px(3)], px(3), p.value, 1.0);
                    c.round([x - px(8), mid - px(8), x + px(8), mid + px(8)], px(8), p.fg, 1.0);
                }
                let head = row.band == Band::Head;
                // In a head row the first span is twice the size and the
                // others stand on its baseline (14 of 18 rows down).
                let first = y + rh.saturating_sub(GLYPH_H * if head { 2 } else { 1 }) / 2;
                texts.extend(row.spans.iter().enumerate().map(|(n, s)| match (head, n) {
                    (true, 0) => (s, first, 2),
                    (true, _) => (s, first + 14, 1),
                    (false, _) => (s, first, 1),
                }));
            }
        }
        for (span, at, big) in texts {
            draw_text(&mut c, panel, &look, row, span, at, big);
        }
        y += rh;
    }
    Picture { width, height, pixels: c.pixels }
}

fn draw_text(c: &mut Canvas, panel: &Panel, look: &Look, row: &super::Row, span: &super::Span, at: u32, big: u32) {
    let colour = tone(span.tone);
    let baseline = ((at + 14 * big) as f32 * look.scale).round() as i32;
    let bold = big == 2 || matches!(span.tone, Tone::Heading | Tone::Pill(_)) || row.band == Band::Section;
    let em = EM * look.scale * big as f32 * if row.band == Band::Section { 0.74 } else { 1.0 };
    let len = span.text.chars().count() as u32;
    let column = u32::from(span.column);
    // What is past the edge is cut.
    let shown: String = span.text.chars().take((u32::from(panel.columns).saturating_sub(column) / big) as usize).collect();
    let text = shown.trim();
    if text.is_empty() {
        return;
    }
    let cells = |n: u32| ((look.margin + n * CELL_W) as f32 * look.scale).round() as i32;
    let Some(letters) = face::letters(text, em.round() as u32, bold) else {
        pixels(c, look, span, at, big, u32::from(panel.columns), colour);
        return;
    };
    let wide: i32 = letters.iter().map(|l| l.step).sum();
    let pill = matches!(span.tone, Tone::Pill(_));
    let pad = look.px(9) as i32;
    // Text that ends at the panel's right edge ends there by its own width.
    let lead = shown.chars().take_while(|&c| c == ' ').count() as u32;
    let to_right = column > 0 && column + len * big == u32::from(panel.columns) && !shown.ends_with(' ');
    let mut x = if to_right { cells(u32::from(panel.columns)) - wide - if pill { pad - look.px(2) as i32 } else { 0 } } else { cells(column + lead) };
    if pill && column == 0 {
        x += pad - look.px(2) as i32;
    }
    if let Tone::Pill(fill) = span.tone {
        let mid = baseline as f32 - 6.8 * look.scale;
        let half = 9.5 * look.scale;
        c.round([(x - pad) as f32, mid - half, (x + wide + pad) as f32, mid + half], half, fill, 1.0);
    }
    c.text(x, baseline, &letters, colour);
}

/// The text in the overlay's own pixels, on the grid, where Windows gives
/// no letters.
fn pixels(c: &mut Canvas, look: &Look, span: &super::Span, at: u32, big: u32, columns: u32, colour: [u8; 3]) {
    let k = look.scale * big as f32;
    for (i, ch) in span.text.chars().enumerate() {
        let column = u32::from(span.column) + i as u32 * big;
        if column + big > columns {
            break;
        }
        if ch == ' ' {
            continue;
        }
        let x0 = (look.margin + column * CELL_W + big) as f32 * look.scale;
        let y0 = at as f32 * look.scale;
        for (gy, line) in font::glyph(ch).iter().enumerate() {
            for (gx, _) in line.iter().enumerate().filter(|(_, on)| **on) {
                let (x, y) = (x0 + gx as f32 * k, y0 + gy as f32 * k);
                c.rect([x, y, x + k, y + k], colour, 1.0);
            }
        }
    }
}

/// The rows to copy of a picture `height` high with corners of radius `r`:
/// from and to, and how far in from either side.
pub(super) fn strips(height: u32, r: u32) -> Vec<(u32, u32, u32)> {
    let r = r.min(height / 2);
    let mut out: Vec<(u32, u32, u32)> = Vec::new();
    for y in 0..height {
        let d = y.min(height - 1 - y);
        let inset = if d < r {
            let (rf, dy) = (r as f32, (r - d) as f32 - 0.5);
            (rf - (rf * rf - dy * dy).max(0.0).sqrt()).round() as u32
        } else {
            0
        };
        match out.last_mut() {
            Some(last) if last.2 == inset => last.1 = y + 1,
            _ => out.push((y, y + 1, inset)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_cover_every_row_once_and_are_few() {
        for (height, r) in [(400, 12), (400, 0), (30, 15), (31, 40), (7, 3), (1, 12)] {
            let s = strips(height, r);
            assert_eq!((s[0].0, s.last().unwrap().1), (0, height), "{height} {r}");
            assert!(s.windows(2).all(|p| p[0].1 == p[1].0 && p[0].2 != p[1].2), "{s:?}");
            assert!(s.len() <= 2 * r as usize + 1);
            let flip: Vec<_> = s.iter().rev().map(|&(a, b, i)| (height - b, height - a, i)).collect();
            assert_eq!(s, flip);
        }
        assert_eq!(strips(400, 0), [(0, 400, 0)]);
    }

    #[test]
    fn a_chart_draws_its_line_where_its_points_are() {
        let mut c = Canvas { width: 100, height: 50, pixels: vec![[0; 3]; 5000] };
        let half = u16::MAX / 2;
        let s = [Series { points: vec![(-5000, half, 0), (i32::from(u16::MAX), half, 0)], colour: [200, 0, 0] }];
        chart(&mut c, [0.0, 0.0, 100.0, 50.0], &s, 1.0);
        let at = |x: usize, y: usize| c.pixels[y * 100 + x][0];
        assert!(at(50, 24) > 150 || at(50, 25) > 150);
        assert_eq!(at(50, 10), 0);
        assert!(at(50, 30) > at(50, 45) && at(50, 45) > 0);
    }
}
