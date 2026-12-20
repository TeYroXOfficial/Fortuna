//! Colours, type and the drawn parts of the window: the coast at dusk behind
//! the start page, and the few controls everything else is made of.
use eframe::egui::*;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

pub const NIGHT: Color32 = Color32::from_rgb(0x0B, 0x14, 0x20);
pub const DEEP: Color32 = Color32::from_rgb(0x10, 0x1D, 0x2C);
pub const LIFT: Color32 = Color32::from_rgb(0x18, 0x2A, 0x3D);
pub const LINE: Color32 = Color32::from_rgb(0x25, 0x3B, 0x52);
pub const IVORY: Color32 = Color32::from_rgb(0xF8, 0xEF, 0xE2);
pub const HAZE: Color32 = Color32::from_rgb(0x9D, 0xB0, 0xC3);
pub const CORAL: Color32 = Color32::from_rgb(0xFF, 0x6A, 0x4D);
pub const PINK: Color32 = Color32::from_rgb(0xFF, 0x3F, 0x86);
pub const SUN: Color32 = Color32::from_rgb(0xFF, 0xC9, 0x5C);
pub const PALM: Color32 = Color32::from_rgb(0x2F, 0xD0, 0xB0);

pub fn fonts(ctx: &Context) {
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("Fonts");
    let mut defs = FontDefinitions::default();
    let fallback = defs.families[&FontFamily::Proportional].clone();
    let mut add = |family: FontFamily, file: &[&str], axes: &[(&[u8; 4], f32)]| {
        let mut list = fallback.clone();
        if let Some(bytes) = file.iter().find_map(|f| std::fs::read(dir.join(f)).ok()) {
            let mut data = FontData::from_owned(bytes);
            data.tweak.coords = epaint::text::VariationCoords::new(axes.iter().copied());
            // Bahnschrift sits high in its line.
            data.tweak.y_offset_factor = if axes.is_empty() { 0.0 } else { 0.06 };
            let name = format!("{family:?}");
            defs.font_data.insert(name.clone(), Arc::new(data));
            list.insert(0, name);
        }
        defs.families.insert(family, list);
    };
    add(FontFamily::Proportional, &["bahnschrift.ttf", "segoeui.ttf"], &[(b"wght", 400.0), (b"wdth", 100.0)]);
    add(FontFamily::Name("bold".into()), &["bahnschrift.ttf", "segoeuib.ttf"], &[(b"wght", 620.0), (b"wdth", 100.0)]);
    add(FontFamily::Name("poster".into()), &["bahnschrift.ttf", "segoeuib.ttf"], &[(b"wght", 700.0), (b"wdth", 75.0)]);
    add(FontFamily::Name("icon".into()), &["SegoeIcons.ttf", "segmdl2.ttf"], &[]);
    ctx.set_fonts(defs);
}

pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn poster(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("poster".into()))
}
pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icon".into()))
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

/// A rectangle whose colour changes down it, at the given stops (0 to 1).
pub fn falling(p: &Painter, r: Rect, stops: &[(f32, Color32)]) {
    p.add(fall(r, stops));
}

fn fall(r: Rect, stops: &[(f32, Color32)]) -> Shape {
    let mut m = Mesh::default();
    for (i, (t, c)) in stops.iter().enumerate() {
        let y = lerp(r.top()..=r.bottom(), *t);
        m.colored_vertex(pos2(r.left(), y), *c);
        m.colored_vertex(pos2(r.right(), y), *c);
        if i > 0 {
            let n = i as u32 * 2;
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n + 1, n);
        }
    }
    Shape::mesh(m)
}

/// The same from left to right.
fn rightwards(p: &Painter, r: Rect, a: Color32, b: Color32) {
    let mut m = Mesh::default();
    for (x, c) in [(r.left(), a), (r.right(), b)] {
        m.colored_vertex(pos2(x, r.top()), c);
        m.colored_vertex(pos2(x, r.bottom()), c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 3, 2);
    p.add(Shape::mesh(m));
}

/// A rounded bar filled from coral to pink.
pub fn ember(p: &Painter, r: Rect, radius: f32, glow: f32) {
    const N: usize = 9;
    let (a, b) = (mix(CORAL, SUN, glow * 0.35), mix(PINK, CORAL, glow * 0.25));
    let mut m = Mesh::default();
    let at = |x: f32| mix(a, b, (x - r.left()) / r.width());
    m.colored_vertex(r.center(), at(r.center().x));
    for (cx, cy, from) in [
        (r.right() - radius, r.bottom() - radius, 0.0),
        (r.left() + radius, r.bottom() - radius, 0.25),
        (r.left() + radius, r.top() + radius, 0.5),
        (r.right() - radius, r.top() + radius, 0.75),
    ] {
        for i in 0..N {
            let w = TAU * (from + 0.25 * i as f32 / (N - 1) as f32);
            let x = cx + radius * w.cos();
            m.colored_vertex(pos2(x, cy + radius * w.sin()), at(x));
        }
    }
    let n = (4 * N) as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
}

/// The same numbers every time, from a seed.
fn dice(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    (x & 0xffff) as f32 / 65535.0
}

/// The coast at dusk. What stands still (the sky, the sun, the towers and
/// their windows, the water) is made into one mesh once.
#[derive(Default)]
pub struct Coast {
    still: Option<(Rect, f32, Arc<Mesh>)>,
}

impl Coast {
    /// `t`: seconds, standing still when animations are off.
    pub fn draw(&mut self, p: &Painter, r: Rect, t: f32) {
        let ppp = p.pixels_per_point();
        if self.still.as_ref().is_none_or(|s| s.0 != r || s.1 != ppp) {
            let mut shapes = Vec::new();
            still(&mut shapes, r);
            let options = epaint::TessellationOptions { prerasterized_discs: false, ..Default::default() };
            let mut maker = epaint::Tessellator::new(ppp, options, [1, 1], Vec::new());
            let mut mesh = Mesh::default();
            for s in shapes {
                maker.tessellate_shape(s, &mut mesh);
            }
            self.still = Some((r, ppp, Arc::new(mesh)));
        }
        p.add(Shape::Mesh(self.still.as_ref().unwrap().2.clone()));
        moving(p, r, t);
    }
}

fn sea(r: Rect) -> f32 {
    r.top() + r.height() * 0.66
}

fn sun(r: Rect) -> (Pos2, f32) {
    (pos2(r.left() + r.width() * 0.655, sea(r) - r.height() * 0.17), r.height() * 0.275)
}

fn moving(p: &Painter, r: Rect, t: f32) {
    let sea = sea(r);
    let water = Rect::from_min_max(pos2(r.left(), sea), r.max);
    let (c, rad) = sun(r);
    for i in 0..70 {
        let (x, y) = (dice(i * 3 + 1), dice(i * 3 + 2));
        let blink = 0.55 + 0.45 * (t * (0.4 + dice(i)) + 9.0 * dice(i + 400)).sin();
        let a = (1.0 - y) * blink * 150.0;
        p.circle_filled(pos2(r.left() + x * r.width(), r.top() + y * r.height() * 0.3), 0.5 + dice(i + 90) * 0.8, Color32::from_white_alpha(a as u8));
    }
    for i in 0..46u32 {
        let d = (i as f32 / 46.0).powf(1.5);
        let y = sea + 2.0 + d * water.height() * 0.92;
        let sway = (t * (1.3 + 1.2 * dice(i)) + i as f32 * 1.7).sin();
        let half = rad * (0.95 - 0.35 * d) * (0.35 + 0.65 * dice(i + 60)) * (1.0 + 0.16 * sway);
        let x = c.x + (dice(i + 33) - 0.5) * rad * 0.7 + sway * (6.0 + 16.0 * d);
        let col = mix(Color32::from_rgb(0xFF, 0xD5, 0x80), PINK, d * 1.3).gamma_multiply((0.75 - 0.7 * d).max(0.0));
        // Between the pixels: rounded to whole ones it steps a few times a
        // second, however many frames are drawn.
        let bar = Rect::from_center_size(pos2(x, y), vec2(half * 2.0, 1.2 + 2.6 * d));
        p.add(epaint::RectShape::filled(bar, 1.0, col).with_round_to_pixels(false));
    }

    let ink = Color32::from_rgb(0x0D, 0x0E, 0x1E);
    palm(p, pos2(r.right() - r.width() * 0.055, r.bottom() + 30.0), r.height() * 0.80, -0.16, ink, t);
    palm(p, pos2(r.right() - r.width() * 0.145, r.bottom() + 40.0), r.height() * 0.56, 0.13, ink, t + 2.0);
}

fn still(p: &mut Vec<Shape>, r: Rect) {
    let sea = sea(r);
    let sky = Rect::from_min_max(r.min, pos2(r.right(), sea));
    p.push(fall(sky, &[
        (0.0, Color32::from_rgb(0x12, 0x1C, 0x3A)),
        (0.34, Color32::from_rgb(0x4A, 0x2A, 0x66)),
        (0.62, Color32::from_rgb(0xC2, 0x3F, 0x7C)),
        (0.84, Color32::from_rgb(0xFF, 0x7B, 0x57)),
        (1.0, Color32::from_rgb(0xFF, 0xC0, 0x6A)),
    ]));
    // The sun, cut by bands that thicken towards the water.
    let (c, rad) = sun(r);
    for i in (1..=7).rev() {
        p.push(Shape::circle_filled(c, rad * (1.0 + 0.085 * i as f32), Color32::from_rgba_unmultiplied(0xFF, 0xB0, 0x70, 9)));
    }
    const ROWS: usize = 150;
    let mut m = Mesh::default();
    for i in 0..ROWS {
        // Closer together at the poles, where the edge turns fastest.
        let at = |i: usize| 0.5 - 0.5 * (PI * i as f32 / ROWS as f32).cos();
        let (a, b) = (at(i), at(i + 1));
        let band = (a - 0.46) * 11.0;
        if band > 0.0 && band.fract() < 0.10 + 0.40 * ((a - 0.46) / 0.54) {
            continue;
        }
        let n = m.vertices.len() as u32;
        for v in [a, b] {
            let y = c.y - rad + 2.0 * rad * v;
            let half = (rad * rad - (y - c.y).powi(2)).max(0.0).sqrt();
            let col = mix(Color32::from_rgb(0xFF, 0xE0, 0x8A), Color32::from_rgb(0xFF, 0x4F, 0x7B), v * 1.1 - 0.05);
            m.colored_vertex(pos2(c.x - half, y), col);
            m.colored_vertex(pos2(c.x + half, y), col);
        }
        m.add_triangle(n, n + 1, n + 2);
        m.add_triangle(n + 1, n + 3, n + 2);
    }
    p.push(Shape::mesh(m));

    // Two rows of towers, the far one paler in the haze.
    for (row, (col, most, step)) in [(Color32::from_rgb(0x8E, 0x3A, 0x6E), 0.20, 34.0), (Color32::from_rgb(0x2A, 0x1C, 0x3F), 0.15, 46.0)].into_iter().enumerate() {
        let mut x = r.left() - 10.0;
        let mut i = row as u32 * 1000 + 7;
        while x < r.right() {
            let w = step * (0.5 + 0.8 * dice(i));
            let place = (x - r.left()) / r.width();
            // High at the left, low in front of the sun, a few at the right.
            let shape = 0.30 + 0.85 * (-((place - 0.30) / 0.17).powi(2)).exp() + 0.75 * (-((place - 0.94) / 0.08).powi(2)).exp();
            let h = r.height() * most * shape * (0.45 + 0.75 * dice(i + 500));
            let b = Rect::from_min_max(pos2(x, sea - h), pos2(x + w, sea));
            p.push(Shape::rect_filled(b, 0.0, col));
            if dice(i + 900) > 0.72 {
                p.push(Shape::rect_filled(Rect::from_min_max(pos2(b.center().x - 0.8, b.top() - h * 0.22), pos2(b.center().x + 0.8, b.top())), 0.0, col));
            }
            if row == 1 {
                for (k, yy) in (0..((h - 8.0) / 8.0).max(0.0) as u32).enumerate() {
                    for xx in 0..((w - 6.0) / 7.0).max(0.0) as u32 {
                        let s = i * 331 + k as u32 * 37 + xx * 11;
                        if dice(s) > 0.70 {
                            let a = 120.0 + 100.0 * dice(s + 5);
                            p.push(Shape::rect_filled(Rect::from_min_size(pos2(x + 4.0 + xx as f32 * 7.0, b.top() + 6.0 + yy as f32 * 8.0), vec2(2.6, 3.4)), 0.0, Color32::from_rgba_unmultiplied(0xFF, 0xD0, 0x80, a as u8)));
                        }
                    }
                }
            }
            x += w + 2.0;
            i += 1;
        }
    }

    // The water and the sun's road on it.
    let water = Rect::from_min_max(pos2(r.left(), sea), r.max);
    p.push(fall(water, &[
        (0.0, Color32::from_rgb(0xD9, 0x5C, 0x74)),
        (0.10, Color32::from_rgb(0x7C, 0x35, 0x6E)),
        (0.42, Color32::from_rgb(0x24, 0x24, 0x4C)),
        (1.0, NIGHT),
    ]));
}

fn palm(p: &Painter, foot: Pos2, tall: f32, lean: f32, ink: Color32, t: f32) {
    let wind = (t * 0.8).sin() * 0.026 + (t * 1.9).sin() * 0.006;
    let spine = |v: f32| pos2(foot.x + tall * (lean + wind) * v * v, foot.y - tall * v);
    let mut m = Mesh::default();
    for i in 0..=26 {
        let v = i as f32 / 26.0;
        let w = tall * (0.017 - 0.008 * v) * if i % 2 == 0 { 1.0 } else { 0.84 };
        let c = spine(v);
        m.colored_vertex(pos2(c.x - w, c.y), ink);
        m.colored_vertex(pos2(c.x + w, c.y), ink);
        if i > 0 {
            let n = i * 2;
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n + 1, n);
        }
    }
    let top = spine(1.0);
    for f in 0..12u32 {
        // Out to both sides, with few straight up.
        let u = (f as f32 + 0.5) / 12.0 * 2.0 - 1.0;
        let a = -PI / 2.0 + u.signum() * (0.14 + 1.55 * u.abs().powf(0.8)) + (dice(f + 70) - 0.5) * 0.16;
        let len = tall * (0.27 + 0.10 * dice(f + 20));
        let sway = (t * 1.5 + f as f32).sin() * 0.045 + wind * 2.0;
        let dir = Vec2::angled(a + sway);
        // A frond rises, then hangs: the flatter it leaves, the more it hangs.
        let hang = len * (0.62 + 0.18 * dir.x.abs());
        let curl = dir.x.signum() * len * 0.30 * (1.0 - dir.x.abs());
        let at = |v: f32| top + dir * len * v + vec2(curl * v * v, hang * v * v);
        const LEAVES: usize = 19;
        for i in 1..=LEAVES {
            let v = i as f32 / LEAVES as f32;
            let (c, along) = (at(v), (at(v) - at(v - 0.04)).normalized());
            let leaf = len * 0.27 * (PI * (0.16 + 0.80 * v)).sin().max(0.12);
            let base = along * (len / LEAVES as f32) * 0.40;
            for side in [-1.0, 1.0] {
                let tip = c + along * leaf * 0.50 + along.rot90() * side * leaf * 0.40 + vec2(0.0, leaf * 0.50);
                let n = m.vertices.len() as u32;
                m.colored_vertex(c - base, ink);
                m.colored_vertex(c + base, ink);
                m.colored_vertex(tip, ink);
                m.add_triangle(n, n + 1, n + 2);
            }
        }
    }
    p.add(Shape::mesh(m));
}

/// Darkens the left of the scene for the words on it.
pub fn shade(p: &Painter, r: Rect) {
    let ink = Color32::from_rgb(0x0A, 0x10, 0x1E);
    let left = Rect::from_min_max(r.min, pos2(r.left() + r.width() * 0.62, r.bottom()));
    rightwards(p, left, ink.gamma_multiply(0.86), Color32::TRANSPARENT);
    let low = Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * 0.45), r.max);
    falling(p, low, &[(0.0, Color32::TRANSPARENT), (1.0, ink.gamma_multiply(0.92))]);
}

/// One line of text; gives back its size.
pub fn say(p: &Painter, at: Pos2, anchor: Align2, s: &str, font: FontId, col: Color32) -> Rect {
    p.text(at, anchor, s, font, col)
}

/// Capital letters with room between them.
pub fn spaced(p: &Painter, at: Pos2, s: &str, font: FontId, col: Color32, gap: f32) -> Rect {
    let mut job = text::LayoutJob::default();
    job.append(s, 0.0, TextFormat { font_id: font, extra_letter_spacing: gap, color: col, ..Default::default() });
    let g = p.layout_job(job);
    let r = Rect::from_min_size(at, g.size());
    p.galley(at, g, col);
    r
}

fn ring(ui: &Ui, r: Rect, resp: &Response, radius: f32) {
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand(2.0), radius + 2.0, Stroke::new(2.0, PALM), StrokeKind::Outside);
    }
}

/// The parts of a page. Gives back the one clicked.
pub fn tab_row(ui: &mut Ui, now: Option<usize>, names: &[&str]) -> Option<usize> {
    let mut hit = None;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.bottom() - 1.0, Stroke::new(1.0, LINE));
    let mut x = r.left();
    let mut under = None;
    for (i, name) in names.iter().enumerate() {
        let on = now == Some(i);
        let g = ui.painter().layout_no_wrap((*name).to_owned(), bold(14.5), Color32::PLACEHOLDER);
        let b = Rect::from_min_size(pos2(x, r.top()), vec2(g.size().x + 8.0, r.height()));
        x = b.right() + 20.0;
        let resp = ui.interact(b, ui.scope_id().with(("tab", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let lit = ui.ctx().animate_bool_with_time(resp.id, on || resp.hovered(), 0.12);
        ring(ui, b.shrink2(vec2(0.0, 4.0)), &resp, 6.0);
        ui.painter().galley(pos2(b.left() + 4.0, b.center().y - g.size().y / 2.0 - 1.0), g, mix(HAZE, IVORY, lit));
        if on {
            under = Some(b);
        }
        if resp.clicked() && !on {
            hit = Some(i);
        }
    }
    if let Some(b) = under {
        // The line slides to the tab chosen.
        let x = ui.ctx().animate_value_with_time(ui.scope_id().with("tab line"), b.left(), 0.14);
        let w = ui.ctx().animate_value_with_time(ui.scope_id().with("tab width"), b.width(), 0.14);
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, r.bottom() - 3.0), vec2(w, 3.0)), 1.5, CORAL);
    }
    hit
}

/// A row of choices where one is lit. Gives back the one clicked.
pub fn segments(ui: &mut Ui, id: Id, now: Option<usize>, names: &[String]) -> Option<usize> {
    let font = text(13.5);
    let widths: Vec<f32> = names.iter().map(|n| ui.painter().layout_no_wrap(n.clone(), font.clone(), IVORY).size().x + 22.0).collect();
    let (r, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 6.0, 32.0), Sense::hover());
    ui.painter().rect(r, 8.0, NIGHT, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let mut x = r.left() + 3.0;
    let mut hit = None;
    for (i, (name, w)) in names.iter().zip(widths).enumerate() {
        let b = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(w, 26.0));
        x += w;
        let resp = ui.interact(b, id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = now == Some(i);
        if on {
            ui.painter().rect_filled(b, 6.0, PALM);
        } else if resp.hovered() {
            ui.painter().rect_filled(b, 6.0, LIFT);
        }
        ring(ui, b, &resp, 6.0);
        ui.painter().text(b.center(), Align2::CENTER_CENTER, name, font.clone(), if on { NIGHT } else if resp.hovered() { IVORY } else { HAZE });
        if resp.clicked() && !on {
            hit = Some(i);
        }
    }
    hit
}

/// A choice from a longer list.
pub fn pick(ui: &mut Ui, id: Id, shown: &str, names: &[String], now: Option<usize>) -> Option<usize> {
    let mut hit = None;
    ComboBox::from_id_salt(id)
        .width(184.0)
        .height(330.0)
        .selected_text(RichText::new(shown).font(text(13.5)).color(IVORY))
        .show_ui(ui, |ui| {
            for (i, n) in names.iter().enumerate() {
                if ui.selectable_label(now == Some(i), RichText::new(n).font(text(13.5))).clicked() {
                    hit = Some(i);
                }
            }
        });
    hit.filter(|&i| now != Some(i))
}

/// A quiet button: an outline and a few words.
pub fn button(ui: &mut Ui, glyph: &str, label: &str, col: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(label.to_owned(), text(14.0), col);
    let lead = if glyph.is_empty() { 0.0 } else { 24.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + lead + 28.0, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let fill = if resp.hovered() { LIFT } else { DEEP.gamma_multiply(0.85) };
    ui.painter().rect(r, 8.0, fill, Stroke::new(1.0, if resp.hovered() { mix(LINE, HAZE, 0.5) } else { LINE }), StrokeKind::Inside);
    ring(ui, r, &resp, 8.0);
    if lead > 0.0 {
        ui.painter().text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, glyph, icon(15.0), col);
    }
    ui.painter().galley(pos2(r.left() + 14.0 + lead, r.center().y - g.size().y / 2.0), g, col);
    resp
}

/// The one loud button of the window.
pub fn loud(ui: &mut Ui, r: Rect, label: &str, glyph: &str, live: bool) -> Response {
    let resp = ui.interact(r, Id::unique("play"), if live { Sense::click() } else { Sense::hover() });
    let warm = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() && live, 0.16);
    let r = r.translate(vec2(0.0, if resp.is_pointer_button_down_on() { 1.5 } else { 0.0 }));
    if live {
        for i in 1..=5 {
            let g = i as f32 * (3.0 + 2.0 * warm);
            ui.painter().rect_filled(r.expand(g), 14.0 + g, PINK.gamma_multiply(0.05 + 0.02 * warm));
        }
        ember(ui.painter(), r, 14.0, warm);
    } else {
        ui.painter().rect(r, 14.0, LIFT, Stroke::new(1.0, LINE), StrokeKind::Inside);
    }
    ring(ui, r, &resp, 14.0);
    let ink = if live { Color32::from_rgb(0x2A, 0x08, 0x16) } else { HAZE };
    let g = ui.painter().layout_no_wrap(label.to_owned(), poster(30.0), ink);
    let w = g.size().x + 36.0;
    let x = r.center().x - w / 2.0;
    ui.painter().text(pos2(x, r.center().y), Align2::LEFT_CENTER, glyph, icon(22.0), ink);
    ui.painter().galley(pos2(x + 36.0, r.center().y - g.size().y / 2.0), g, ink);
    if live { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}
