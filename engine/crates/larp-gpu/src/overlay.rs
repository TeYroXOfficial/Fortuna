//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`larp_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in the top left corner, the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, and the performance
//! advisor's alert or limiter bar ([`advisor`]) under it, each shown and
//! hidden on its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is opaque, its corners rounded by what is copied. It is drawn into pixels on the processor once per
//! change of its content, into an upload buffer of its own, and each
//! present while it shows copies that buffer into the back buffer
//! (`CopyTextureRegion`), on either path a picture reaches the swap chain
//! by (`Host::present`, and frame generation's own presents). With none
//! shown, the present reads one flag and nothing else is done; nothing runs
//! on the recording threads. The performance panel is rasterized and
//! uploaded by its own worker, so a present only records the copy.

pub mod advisor;
mod face;
mod font;
pub mod mode;
mod paint;
pub mod perf;

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// The colour of a span of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
    /// A rounded tag of this colour behind the text, the text in the
    /// panel's background colour (a status badge).
    Pill([u8; 3]),
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// The row the cursor is on.
    Selected,
    /// A menu row with an inline track between two grid columns. The mark
    /// is in 65,535ths of the track.
    Slider { selected: bool, start: u16, end: u16, mark: u16 },
    /// A thin row with a line across.
    Rule,
    /// A chart four rows high: lines over a dark field, and dashed guides
    /// across at the heights given (65,535 the field's), each with a name.
    /// Its spans are not drawn.
    Chart { series: Vec<Series>, guides: Vec<(u16, String)> },
    /// A section's name in the accent colour, then a line to the right edge.
    Section,
    /// A row of two lines' height whose first span is drawn at twice the
    /// size (each of its characters takes two columns); the other spans
    /// stand on its baseline.
    Head,
    /// A thin bar across the row, `thick` pixels high before scaling, a
    /// pixel below the row's top: a dim track, the parts laid on it from
    /// the left (each's length in 65,535ths of the track, and its colour),
    /// and a light mark across the row's height at `mark` (the same
    /// scale). The row is three pixels higher than the bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// A line of a chart: its points, oldest first, each along the field (0 to
/// 65,535, less for one that left it), its height (65,535 the field's) and
/// what it is (0 as usual, 1 slow, 2 a hitch), which colours the line to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub points: Vec<(i32, u16, u8)>,
    pub colour: [u8; 3],
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]), the middle of its top ([`show_at_top`]) and,
/// under that, the advisor's ([`show_alert`]): never over the F9 panel,
/// made smaller to fit, and not drawn while the settings menu shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
    /// In the middle of the top too, below the panel at [`Place::Top`]
    /// while that one shows (the startup progress bar is never covered).
    Alert = 3,
}

const PLACES: [Place; 4] = [Place::Middle, Place::Corner, Place::Top, Place::Alert];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static SLOTS: [Slot; 4] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 4];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Panel) {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    mark_shown(place);
}

fn mark_shown(place: Place) {
    let slot = &SLOTS[place as usize];
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    put(Place::Middle, panel);
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    take_away(Place::Middle);
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(panel: Panel) {
    put(Place::Corner, panel);
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// F9 size relative to the monitor's text scale. At 96 DPI, 50% of the
/// normal 0.75 scale would be below the renderer's 0.5 glyph scale floor.
static PANEL_PERCENT: AtomicU32 = AtomicU32::new(100);

/// Resize the F9 panel on its next drawing, within 75% to 200%.
pub fn ask_panel_scale(percent: u32) {
    PANEL_PERCENT.store(percent.clamp(75, 200), Ordering::Relaxed);
}

/// The requested F9 size before fitting the panel to the output.
pub fn panel_scale() -> u32 {
    PANEL_PERCENT.load(Ordering::Relaxed)
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub(crate) fn show_at_top(panel: Panel) {
    put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// Shows the advisor's `panel` under the top's from the next present on.
pub(crate) fn show_alert(panel: Panel) {
    put(Place::Alert, panel);
}

/// Shows no advisor panel from the next present on.
pub(crate) fn hide_alert() {
    take_away(Place::Alert);
}

/// The card's busy share of the last second, percent.
pub(crate) fn gpu_busy() -> Option<f32> {
    perf::gpu_busy()
}

/// Whether the settings menu shows (its panel in the middle).
pub(crate) fn menu_shown() -> bool {
    SLOTS[Place::Middle as usize].shown.load(Ordering::Acquire)
}

/// Whether a panel is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A cell of the grid before scaling: the smoothed glyph (10 x 18) and a
/// pixel of space on either side and below it.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
/// Rows' heights before scaling, and the panel's margin.
const ROW_H: u32 = 26;
const TITLE_H: u32 = 34;
const RULE_H: u32 = 12;
const MARGIN: u32 = 20;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
}

impl Look {
    /// The settings menu's, at a whole scale.
    fn menu(scale: u32) -> Look {
        Look { scale: scale as f32, margin: MARGIN, row: ROW_H }
    }

    /// The corner and top banner panels: closer set, with a crisp launcher card border.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 12, row: 22 }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

/// Theme palette for all in-game overlays (F9 performance HUD, F10 settings
/// menu, and pipeline compilation banner). Mirrors the VODKA launcher's CSS
/// design tokens (`launcher/src/theme.css`), defaulting to **Ember** (dark
/// volcanic charcoal & orange) and overridable via `LARP_OVERLAY_THEME`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayPalette {
    bg: [u8; 3],
    bg_elevated: [u8; 3],
    surface: [u8; 3],
    surface_hover: [u8; 3],
    border: [u8; 3],
    border_strong: [u8; 3],
    /// A value as it stands, and a chart's first line.
    value: [u8; 3],
    fg: [u8; 3],
    fg_muted: [u8; 3],
    fg_subtle: [u8; 3],
    accent: [u8; 3],
    ok: [u8; 3],
    warn: [u8; 3],
    danger: [u8; 3],
}

fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round().clamp(0.0, 255.0) as u8)
}

fn parse_hex_rgb(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

impl OverlayPalette {
    /// The default, the launcher's own: night blue, ivory text, a coral
    /// accent and palm green figures.
    const FORTUNA: Self = Self {
        bg: [0x0b, 0x14, 0x20],
        bg_elevated: [0x12, 0x20, 0x31],
        surface: [0x10, 0x1d, 0x2c],
        surface_hover: [0x18, 0x2a, 0x3d],
        border: [0x1e, 0x31, 0x45],
        border_strong: [0x34, 0x4f, 0x6b],
        value: [0x2f, 0xd0, 0xb0],
        fg: [0xf8, 0xef, 0xe2],
        fg_muted: [0x9d, 0xb0, 0xc3],
        fg_subtle: [0x5f, 0x76, 0x8d],
        accent: [0xff, 0x6a, 0x4d],
        ok: [0x2f, 0xd0, 0xb0],
        warn: [0xff, 0xc9, 0x5c],
        danger: [0xff, 0x3f, 0x86],
    };

    /// Deep navy, a violet accent, soft status colours.
    const NOVA: Self = Self {
        bg: [0x0b, 0x0e, 0x16],
        bg_elevated: [0x10, 0x14, 0x20],
        surface: [0x16, 0x1b, 0x2a],
        surface_hover: [0x20, 0x27, 0x3b],
        border: [0x22, 0x29, 0x3d],
        border_strong: [0x34, 0x3e, 0x5a],
        fg: [0xee, 0xf1, 0xfb],
        fg_muted: [0x93, 0x9d, 0xba],
        fg_subtle: [0x5a, 0x64, 0x82],
        accent: [0x8b, 0x7b, 0xff],
        value: [0x8b, 0x7b, 0xff],
        ok: [0x34, 0xd3, 0x99],
        warn: [0xfb, 0xbf, 0x24],
        danger: [0xf8, 0x71, 0x71],
    };

    const EMBER: Self = Self {
        bg: [0x0c, 0x0b, 0x0a],
        bg_elevated: [0x14, 0x12, 0x10],
        surface: [0x1c, 0x19, 0x17],
        surface_hover: [0x26, 0x22, 0x1f],
        border: [0x2a, 0x25, 0x22],
        border_strong: [0x43, 0x3b, 0x35],
        fg: [0xf5, 0xf2, 0xee],
        fg_muted: [0xa8, 0x9f, 0x96],
        fg_subtle: [0x73, 0x6a, 0x62],
        accent: [0xf9, 0x73, 0x16],
        value: [0xf9, 0x73, 0x16],
        ok: [0x4a, 0xde, 0x80],
        warn: [0xfb, 0xbf, 0x24],
        danger: [0xf8, 0x71, 0x71],
    };

    const OBSIDIAN: Self = Self {
        bg: [0x0c, 0x0c, 0x0c],
        bg_elevated: [0x12, 0x12, 0x12],
        surface: [0x18, 0x18, 0x18],
        surface_hover: [0x22, 0x22, 0x22],
        border: [0x26, 0x26, 0x26],
        border_strong: [0x3e, 0x3e, 0x3e],
        fg: [0xf2, 0xf2, 0xf2],
        fg_muted: [0xa3, 0xa3, 0xa3],
        fg_subtle: [0x6e, 0x6e, 0x6e],
        accent: [0xf5, 0xf5, 0xf5],
        value: [0xf5, 0xf5, 0xf5],
        ok: [0x7f, 0xa6, 0x8a],
        warn: [0xbf, 0xa0, 0x6c],
        danger: [0xbf, 0x75, 0x75],
    };

    const PAPER: Self = Self {
        bg: [0xf7, 0xf6, 0xf3],
        bg_elevated: [0xfd, 0xfd, 0xfc],
        surface: [0xef, 0xed, 0xe8],
        surface_hover: [0xe5, 0xe2, 0xdb],
        border: [0xde, 0xdb, 0xd4],
        border_strong: [0xb5, 0xb0, 0xa6],
        fg: [0x14, 0x14, 0x13],
        fg_muted: [0x52, 0x50, 0x4c],
        fg_subtle: [0x82, 0x7f, 0x78],
        accent: [0x14, 0x14, 0x13],
        value: [0x14, 0x14, 0x13],
        ok: [0x3f, 0x6b, 0x4b],
        warn: [0x8f, 0x6c, 0x2e],
        danger: [0x94, 0x3d, 0x3d],
    };

    const ZINC: Self = Self {
        bg: [0x18, 0x18, 0x1b],
        bg_elevated: [0x1f, 0x1f, 0x23],
        surface: [0x27, 0x27, 0x2c],
        surface_hover: [0x31, 0x31, 0x38],
        border: [0x32, 0x32, 0x3a],
        border_strong: [0x4d, 0x4d, 0x59],
        fg: [0xf4, 0xf4, 0xf6],
        fg_muted: [0xa1, 0xa1, 0xaa],
        fg_subtle: [0x71, 0x71, 0x7a],
        accent: [0xf4, 0xf4, 0xf6],
        value: [0xf4, 0xf4, 0xf6],
        ok: [0x7e, 0xa6, 0x8d],
        warn: [0xc2, 0xa4, 0x6e],
        danger: [0xc2, 0x78, 0x7c],
    };

    const CHALK: Self = Self {
        bg: [0xe6, 0xe6, 0xe4],
        bg_elevated: [0xf0, 0xf0, 0xee],
        surface: [0xdc, 0xdc, 0xd9],
        surface_hover: [0xd0, 0xd0, 0xcc],
        border: [0xc4, 0xc4, 0xc0],
        border_strong: [0x92, 0x92, 0x8d],
        fg: [0x17, 0x17, 0x17],
        fg_muted: [0x4a, 0x4a, 0x48],
        fg_subtle: [0x72, 0x72, 0x6f],
        accent: [0x1a, 0x1a, 0x1a],
        value: [0x1a, 0x1a, 0x1a],
        ok: [0x38, 0x61, 0x44],
        warn: [0x87, 0x64, 0x28],
        danger: [0x8c, 0x38, 0x38],
    };

    const INK: Self = Self {
        bg: [0x00, 0x00, 0x00],
        bg_elevated: [0x08, 0x08, 0x08],
        surface: [0x11, 0x11, 0x11],
        surface_hover: [0x1d, 0x1d, 0x1d],
        border: [0x2c, 0x2c, 0x2c],
        border_strong: [0x68, 0x68, 0x68],
        fg: [0xff, 0xff, 0xff],
        fg_muted: [0xc2, 0xc2, 0xc2],
        fg_subtle: [0x80, 0x80, 0x80],
        accent: [0xff, 0xff, 0xff],
        value: [0xff, 0xff, 0xff],
        ok: [0xff, 0xff, 0xff],
        warn: [0xb8, 0xb8, 0xb8],
        danger: [0xff, 0xff, 0xff],
    };

    fn from_preset(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "fortuna" => Some(Self::FORTUNA),
            "nova" => Some(Self::NOVA),
            "ember" => Some(Self::EMBER),
            "obsidian" => Some(Self::OBSIDIAN),
            "paper" => Some(Self::PAPER),
            "zinc" => Some(Self::ZINC),
            "chalk" => Some(Self::CHALK),
            "ink" => Some(Self::INK),
            _ => None,
        }
    }

    fn parse(spec: &str) -> Self {
        let mut p = Self::FORTUNA;
        for part in spec.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((key, val)) = part.split_once('=') {
                if key.eq_ignore_ascii_case("preset") {
                    if let Some(preset) = Self::from_preset(val) {
                        p = preset;
                    }
                    continue;
                }
                let Some(rgb) = parse_hex_rgb(val) else { continue };
                match key.trim().to_ascii_lowercase().as_str() {
                    "bg" => p.bg = rgb,
                    "bg-elevated" => p.bg_elevated = rgb,
                    "surface" => p.surface = rgb,
                    "surface-hover" => p.surface_hover = rgb,
                    "border" => p.border = rgb,
                    "border-strong" => p.border_strong = rgb,
                    "fg" => p.fg = rgb,
                    "fg-muted" => p.fg_muted = rgb,
                    "fg-subtle" => p.fg_subtle = rgb,
                    "accent" => (p.accent, p.value) = (rgb, rgb),
                    "value" => p.value = rgb,
                    "ok" => p.ok = rgb,
                    "warn" => p.warn = rgb,
                    "danger" => p.danger = rgb,
                    _ => {}
                }
            } else if let Some(preset) = Self::from_preset(part) {
                p = preset;
            }
        }
        p
    }

    fn selected_band(&self) -> [u8; 3] {
        blend(self.surface, self.accent, 0.20)
    }

    fn text(&self) -> [u8; 3] {
        blend(self.fg, self.fg_muted, 0.12)
    }
}

fn palette() -> &'static OverlayPalette {
    static PALETTE: OnceLock<OverlayPalette> = OnceLock::new();
    PALETTE.get_or_init(|| {
        std::env::var("LARP_OVERLAY_THEME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| OverlayPalette::parse(&s))
            .unwrap_or(OverlayPalette::FORTUNA)
    })
}

pub fn accent_rgb() -> [u8; 3] {
    palette().accent
}

pub(crate) fn value_rgb() -> [u8; 3] {
    palette().value
}

pub fn ok_rgb() -> [u8; 3] {
    palette().ok
}

pub fn warn_rgb() -> [u8; 3] {
    palette().warn
}

pub(crate) fn danger_rgb() -> [u8; 3] {
    palette().danger
}

pub(crate) fn free_rgb() -> [u8; 3] {
    palette().border_strong
}

pub(crate) fn other_rgb() -> [u8; 3] {
    palette().fg_subtle
}

pub(crate) fn unnamed_rgb() -> [u8; 3] {
    palette().surface_hover
}

fn tone(t: Tone) -> [u8; 3] {
    let p = palette();
    match t {
        Tone::Heading => p.fg,
        Tone::Text => p.text(),
        Tone::Dim => p.fg_muted,
        Tone::Value => p.value,
        Tone::Fixed => p.warn,
        Tone::Now => p.ok,
        Tone::Later => p.warn,
        Tone::Rgb(colour) => colour,
        Tone::Pill(_) => p.bg,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => TITLE_H,
        Band::Rule => RULE_H,
        Band::Head => 2 * look.row,
        Band::Chart { .. } => 4 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick) + 6,
        Band::Plain | Band::Selected | Band::Slider { .. } => look.row,
        Band::Section => look.row + 6,
    }
}

/// Where the first row starts before scaling: a title row against the
/// border, any other a margin below it.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| r.band == Band::Title) { 1 } else { look.margin }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let height = top(panel, look) + look.margin + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// The largest whole scale at which the menu's panel fits the output, from
/// one for each 1080 rows of it; 0 if it does not fit at 1.
fn scale(panel: &Panel, width: u32, height: u32) -> u32 {
    let (w, h) = size(panel, &Look::menu(1));
    let mut s = (height / 1080).max(1);
    while s > 0 && (w * s > width || h * s > height) {
        s -= 1;
    }
    s
}

/// The pointer's fractional column on the settings slider row. During a
/// drag keep tracking horizontally even if the pointer leaves the row.
/// The cursor is normalized to the client area, which may stretch the output.
pub fn menu_slider_column(output: (u32, u32), cursor: [f32; 2], dragging: bool) -> Option<f32> {
    let slot = &SLOTS[Place::Middle as usize];
    if !slot.shown.load(Ordering::Acquire) {
        return None;
    }
    let guard = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
    slider_column(&guard.as_ref()?.1, output, cursor, dragging)
}

fn slider_column(panel: &Panel, (width, height): (u32, u32), [x, y]: [f32; 2], dragging: bool) -> Option<f32> {
    let s = scale(panel, width, height);
    if s == 0 {
        return None;
    }
    let look = Look::menu(s);
    let (w, h) = size(panel, &look);
    let local = |v: f32, output, extent| (v * output as f32 - ((output - extent * s) / 2) as f32) / s as f32;
    let y = local(y, height, h);
    let mut at = top(panel, &look);
    for row in &panel.rows {
        let bottom = at + row_height(&row.band, &look);
        if matches!(row.band, Band::Slider { .. }) && (dragging || (at as f32..bottom as f32).contains(&y)) {
            return Some((local(x, width, w) - look.margin as f32) / CELL_W as f32);
        }
        at = bottom;
    }
    None
}

/// A panel drawn: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

fn raster(panel: &Panel, look: Look) -> Picture {
    paint::raster(panel, look, 0.0)
}

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one. HDR10 uploads use the paper white bits
/// captured with the output, including when a worker draws the panel later.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode_with_white(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize, pq_white: Option<u32>) {
    let pq = pq_white.map(f32::from_bits);
    let mut pq_cache: std::collections::HashMap<[u8; 3], u32> = std::collections::HashMap::new();
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    // Every 8-bit level once; the pixels are drawn many times a second.
    let levels: Vec<u16> = if matches!(texel, Texel::Rgba16f) { (0..=255).map(|v| half(linear(v))).collect() } else { Vec::new() };
    let one = half(1.0);
    let mut last: Option<([u8; 3], u32)> = None;
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = match pq {
                            Some(white) => match last {
                                Some((seen, word)) if seen == [r, g, b] => word,
                                _ => {
                                    let word = *pq_cache.entry([r, g, b]).or_insert_with(|| crate::hdr::pq_word([r, g, b], white));
                                    last = Some(([r, g, b], word));
                                    word
                                }
                            },
                            None => ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30,
                        };
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [levels[usize::from(r)], levels[usize::from(g)], levels[usize::from(b)], one];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// Snapshot the new panel under the same lock as its generation. Fitting,
/// rasterizing and uploading all happen after releasing the lock.
fn changed_panel(place: Place, drawn: u64) -> Option<(u64, Panel)> {
    let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
    let (number, panel) = panel.as_ref()?;
    (*number != drawn).then(|| (*number, panel.clone()))
}

/// For previews and tests: the settings menu's panel as last shown.
#[doc(hidden)]
pub fn menu_panel() -> Option<Panel> {
    SLOTS[Place::Middle as usize].panel.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, p)| p.clone())
}

/// For previews: `panel` drawn as the menu (`corner` false) or the corner
/// panel at a whole `scale`, written to `path` as a PNG.
#[doc(hidden)]
pub fn preview_png(panel: &Panel, corner: bool, scale: u32, path: &std::path::Path) -> std::io::Result<()> {
    let look = if corner { Look::corner(scale as f32) } else { Look::menu(scale) };
    let picture = raster(panel, look);
    std::fs::write(path, png(picture.width, picture.height, &picture.pixels))
}

/// An RGB picture as a PNG with stored (uncompressed) deflate blocks.
fn png(width: u32, height: u32, pixels: &[[u8; 3]]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let sum = crc(&out[start..]);
        out.extend(sum.to_be_bytes());
    }
    let mut raw = Vec::with_capacity((width * 3 + 1) as usize * height as usize);
    for row in pixels.chunks(width as usize) {
        raw.push(0);
        raw.extend(row.iter().flatten());
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        z.extend(len.to_le_bytes());
        z.extend((!len).to_le_bytes());
        z.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

pub(crate) use copy::record;
use copy::{Output as CornerOutput, Prepared, prepare_corner};

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::Mutex;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use std::time::Instant;

    use super::{Band, Look, PLACES, Panel, Picture, Place, SLOTS, Texel, changed_panel, encode_with_white, paint, perf, raster, row_height, scale, size, top};

    /// A place's drawn panel: an upload buffer laid out as a texture of the
    /// back buffer's format, for one output, and the number of the panel in
    /// it. A changed panel is drawn into a new buffer; the one before lives
    /// on with the lists that copy from it.
    struct Drawn {
        output: Output,
        panel: Option<Prepared>,
        number: u64,
        /// The panel of `number`, kept to fit it again when the room
        /// around it changes (the advisor's, [`Place::Alert`]).
        source: Panel,
        /// The room `look` was fitted to; [`Room::default`] but for the
        /// advisor's.
        room: Room,
        /// The look `panel` is drawn at; `None` when `source` fits nowhere.
        /// Kept, so a panel that fits nowhere costs nothing at each present
        /// until it, the output or its room changes.
        look: Option<Look>,
    }

    /// What the advisor's panel keeps clear of, in the output's pixels,
    /// from the panels recorded before it in the same present: the F9
    /// panel's right and bottom edges, and the bottom of the top's panel
    /// (0 for a panel not drawn).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Room {
        reserve_alert: bool,
        corner_right: u32,
        corner_bottom: u32,
        top_bottom: u32,
    }

    /// Both drawing paths key their uploads by the same snapshot. A size or
    /// HDR paper white change also prevents publishing a stale F9 upload.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Output {
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        panel_percent: Option<u32>,
        pq_white: Option<u32>,
    }

    impl Output {
        /// An existing HDR upload can stay visible while F9 redraws at a new
        /// brightness. A resize, scale change or SDR transition must discard it.
        pub(super) fn only_white_changed(self, next: Self) -> bool {
            self.pq_white.is_some() && next.pq_white.is_some()
                && self != next && Self { pq_white: next.pq_white, ..self } == next
        }

        fn new(place: Place, width: u32, height: u32, format: DXGI_FORMAT, hdr_white: Option<f32>) -> Self {
            let panel_percent = (place == Place::Corner).then(super::panel_scale);
            let pq_white = if format == DXGI_FORMAT_R10G10B10A2_UNORM { hdr_white.map(f32::to_bits) } else { None };
            Self { width, height, format, panel_percent, pq_white }
        }
    }

    #[derive(Clone)]
    pub(super) struct Prepared {
        buffer: ID3D12Resource,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        inset: u32,
        /// The corners' radius in its pixels.
        round: u32,
    }

    /// The menu's selected row on its way: the top it shows at and goes to
    /// (before scaling), since when, and when it was last asked.
    #[derive(Clone, Copy)]
    struct Glide {
        from: f32,
        to: f32,
        since: Instant,
        seen: Instant,
        /// How far from its place it was last drawn.
        drawn: f32,
    }

    const GLIDE_S: f32 = 0.13;

    impl Glide {
        fn offset(&self, now: Instant) -> f32 {
            let t = (now.duration_since(self.since).as_secs_f32() / GLIDE_S).min(1.0);
            (self.from - self.to) * (1.0 - t).powi(3)
        }
    }

    static GLIDE: Mutex<Option<Glide>> = Mutex::new(None);

    /// How far from its row the menu's mark is drawn now, and whether that
    /// differs from the last drawing.
    fn glide(glide: &mut Option<Glide>, to: Option<f32>, now: Instant) -> (f32, bool) {
        let Some(to) = to else {
            *glide = None;
            return (0.0, false);
        };
        let g = glide.get_or_insert(Glide { from: to, to, since: now, seen: now, drawn: 0.0 });
        if now.duration_since(g.seen).as_secs_f32() > 0.5 {
            // The menu was away: nothing to come from.
            *g = Glide { from: to, to, since: now, seen: now, drawn: g.drawn };
        } else if g.to != to {
            *g = Glide { from: g.to + g.offset(now), to, since: now, ..*g };
        }
        g.seen = now;
        let offset = g.offset(now);
        let changed = offset != g.drawn;
        g.drawn = offset;
        (offset, changed)
    }

    /// The top of the selected row, before scaling.
    fn selected(panel: &Panel, look: &Look) -> Option<f32> {
        let mut y = top(panel, look);
        for row in &panel.rows {
            if matches!(row.band, Band::Selected | Band::Slider { selected: true, .. }) {
                return Some(y as f32);
            }
            y += row_height(&row.band, look);
        }
        None
    }

    /// Between the corner's panel and the output's edges, before scaling.
    const CORNER_INSET: u32 = 16;

    /// Account for monitor DPI and stretching the back buffer into the
    /// window. Keep the original eighths at 100%. Sixteenths give exact
    /// 75% and 125% steps at 96 DPI.
    fn scale_for(dpi: u32, client_height: u32, back_height: u32, percent: u32) -> f32 {
        const AT_96_DPI: f32 = 0.75;
        let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
        let asked = percent as f32 / 100.0;
        let steps = if percent == 100 { 8.0 } else { 16.0 };
        ((dpi as f32 / 96.0 * AT_96_DPI * stretch * asked * steps).round() / steps).clamp(0.5, 4.0)
    }

    static DRAWN: [Mutex<Option<Drawn>>; 4] = [const { Mutex::new(None) }; 4];

    fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            _ => return None,
        })
    }

    fn corner_look(panel: &Panel, output: Output) -> Option<Look> {
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
        fit_corner(panel, output, dpi, client_height)
    }

    fn fit_corner(panel: &Panel, output: Output, dpi: u32, client_height: u32) -> Option<Look> {
        let Output { width, height, panel_percent, .. } = output;
        let at = |percent| scale_for(dpi, client_height, height, percent);
        let mut look = Look::corner(at(panel_percent.unwrap_or(100)));
        let (w, h) = size(panel, &look);
        let fits = |look: Look| {
            look.px(w + 2 * CORNER_INSET) <= width && look.px(h + 2 * CORNER_INSET) <= height
        };
        if fits(look) {
            return Some(look);
        }

        // Only F9 can shrink. Try smaller presets first, then take smaller
        // steps for tall panels on small outputs at high desktop DPI.
        let requested = panel_percent?;
        for percent in [150, 125, 100, 75] {
            if percent < requested {
                look = Look::corner(at(percent));
                if fits(look) {
                    return Some(look);
                }
            }
        }
        while look.scale > 0.5 {
            look.scale -= 1.0 / 16.0;
            if fits(look) {
                return Some(look);
            }
        }
        None
    }

    /// Where the advisor's panel goes, in the order tried.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Spot {
        /// In the middle under the top's panel, moved right of the F9 panel
        /// it would cover.
        Beside,
        /// Below the F9 panel.
        Under,
    }

    const SPOTS: [Spot; 2] = [Spot::Beside, Spot::Under];

    /// If even the smallest three-line alert cannot fit beside F9, borrow
    /// just enough of F9's top inset to fit it underneath. Keep F9's text
    /// size and upload unchanged, including on the off-present worker path.
    fn corner_y(width: u32, height: u32, w: u32, h: u32, inset: u32, reserve_alert: bool) -> u32 {
        if !reserve_alert {
            return inset;
        }
        let small = Look::corner(0.5);
        let pad = small.px(CORNER_INSET);
        let alert_w = small.px(2 * small.margin + u32::from(super::advisor::ALERT_COLUMNS) * super::CELL_W);
        if inset + w + alert_w + 2 * pad <= width {
            return inset;
        }
        let alert_h = small.px(2 * small.margin + 3 * small.row);
        inset.min(height.saturating_sub(h + alert_h + pad))
    }

    /// The advisor's look: the top's own size (100% of the desktop's text
    /// scale), else smaller down to the glyph floor, at the first of
    /// [`SPOTS`] it fits at some size. `None` if it fits nowhere.
    fn fit_alert(panel: &Panel, output: Output, room: Room, dpi: u32, client_height: u32) -> Option<Look> {
        let start = Look::corner(scale_for(dpi, client_height, output.height, 100));
        let (w, h) = size(panel, &start);
        for spot in SPOTS {
            let mut look = start;
            loop {
                let (pw, ph, pad) = (look.px(w), look.px(h), look.px(CORNER_INSET));
                if place_alert(output.width, output.height, room, spot, pw, ph, pad).is_some() {
                    return Some(look);
                }
                if look.scale <= 0.5 {
                    break;
                }
                look.scale = (look.scale - 1.0 / 16.0).max(0.5);
            }
        }
        None
    }

    /// Where the advisor's panel of `w` x `h` pixels goes in a `width` x
    /// `height` output at `spot`, `pad` from its edges; `None` if it does
    /// not fit there.
    fn place_alert(width: u32, height: u32, room: Room, spot: Spot, w: u32, h: u32, pad: u32) -> Option<(u32, u32)> {
        let mut y = if room.top_bottom > 0 { room.top_bottom + pad / 2 } else { pad };
        let mut left = pad;
        let right = width.checked_sub(pad)?;
        if room.corner_bottom > y {
            match spot {
                Spot::Beside => left = room.corner_right + pad,
                Spot::Under => y = room.corner_bottom + pad / 2,
            }
        }
        if left + w > right || y + h + pad / 2 > height {
            return None;
        }
        Some((((width - w) / 2).clamp(left, right - w), y))
    }

    /// The first of [`SPOTS`] where the advisor's panel fits, and its place.
    fn alert_at(width: u32, height: u32, room: Room, w: u32, h: u32, pad: u32) -> Option<(Spot, u32, u32)> {
        SPOTS.into_iter().find_map(|spot| place_alert(width, height, room, spot, w, h, pad).map(|(x, y)| (spot, x, y)))
    }

    fn prepare(
        host: &crate::host::Host,
        picture: &Picture,
        output: Output,
        texel: Texel,
        inset: u32,
        round: u32,
    ) -> Option<Prepared> {
        let pitch = (u64::from(picture.width) * texel.bytes() as u64)
            .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: output.format,
                Width: picture.width,
                Height: picture.height,
                Depth: 1,
                RowPitch: pitch as u32,
            },
        };
        // SAFETY: the new mapped buffer holds pitch bytes for each row.
        unsafe { encode_with_white(picture, texel, data, pitch as usize, output.pq_white) };
        Some(Prepared { buffer, footprint, inset, round })
    }

    pub(super) fn prepare_corner(panel: &Panel, output: Output) -> Option<Prepared> {
        let host = crate::host::host()?;
        let format = output.format;
        let look = corner_look(panel, output)?;
        let picture = raster(panel, look);
        prepare(host, &picture, output, texel(format)?, look.px(CORNER_INSET), look.px(paint::CORNER))
    }

    /// Records into `list` the copies of the panels shown into `back` (in
    /// the copy-destination state, `width` x `height` of `format`), drawing
    /// a panel first if it changed. Returns the buffers copied from, which
    /// the caller keeps until the list has run; `None` if nothing was
    /// recorded.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        let texel = texel(format)?;
        let shown = |place: Place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire);
        // The settings menu has the advisor's `Limiter:` row itself: no
        // alert or bar over the game while it shows.
        let menu = shown(Place::Middle);
        let mut room = Room { reserve_alert: !menu && shown(Place::Alert), ..Room::default() };
        let mut buffers = Vec::new();
        // All visible panels share one snapshot, even during a live adjustment.
        let hdr_white = crate::hdr::hdr_active().then(crate::hdr::paper_white);
        // In `PLACES`' order: the advisor's panel after those it avoids.
        for place in PLACES {
            let visible = match place {
                Place::Middle => menu,
                Place::Alert => room.reserve_alert,
                _ => shown(place),
            };
            if !visible {
                continue;
            }
            let output = Output::new(place, width, height, format, hdr_white);
            let Some((buffer, [x, y, w, h])) = record_one(host, list, back, output, texel, place, room) else {
                continue;
            };
            match place {
                Place::Corner => (room.corner_right, room.corner_bottom) = (x + w, y + h),
                Place::Top => room.top_bottom = y + h,
                Place::Middle | Place::Alert => {}
            }
            buffers.push(buffer);
        }
        (!buffers.is_empty()).then_some(buffers)
    }

    /// [`record`] for the panel at `place`.
    fn record_one(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        output: Output,
        texel: Texel,
        place: Place,
        room: Room,
    ) -> Option<(ID3D12Resource, [u32; 4])> {
        let Output { width, height, .. } = output;
        if place == Place::Corner && perf::off_present() {
            let ready = perf::drawn(output)?;
            return record_prepared(list, back, width, height, place, room, &ready);
        }
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let d = fit_panel(&mut drawn, place, output, room, |number| changed_panel(place, number))?;
        let mut slide = 0.0;
        if place == Place::Middle
            && let Some(look) = d.look
        {
            let mut held = GLIDE.lock().unwrap_or_else(|e| e.into_inner());
            let (offset, changed) = glide(&mut held, selected(&d.source, &look), Instant::now());
            slide = offset;
            if changed {
                d.panel = None;
            }
        }
        if d.panel.is_none() {
            // A panel that fits nowhere returns here until it, the output
            // or its room changes. A failed upload is tried again at the
            // next present.
            let look = d.look?;
            let picture = paint::raster(&d.source, look, slide);
            let inset = if place == Place::Middle { 0 } else { look.px(CORNER_INSET) };
            d.panel = Some(prepare(host, &picture, output, texel, inset, look.px(paint::CORNER))?);
        }
        record_prepared(list, back, width, height, place, room, d.panel.as_ref()?)
    }

    /// Cache the generation even when it cannot fit. Changing output or
    /// available space refits the retained source without cloning it again.
    fn fit_panel(
        drawn: &mut Option<Drawn>,
        place: Place,
        output: Output,
        room: Room,
        changed: impl FnOnce(u64) -> Option<(u64, Panel)>,
    ) -> Option<&mut Drawn> {
        let room = if place == Place::Alert { room } else { Room::default() };
        let number = drawn.as_ref().map_or(0, |d| d.number);
        if let Some((number, source)) = changed(number) {
            // Even an unrenderable replacement invalidates the old upload.
            *drawn = Some(Drawn { output, panel: None, number, source, room, look: None });
        } else if drawn.as_ref().is_some_and(|d| d.output == output && d.room == room) {
            return drawn.as_mut();
        }
        let d = drawn.as_mut()?;
        let look = match place {
            Place::Middle => {
                let s = scale(&d.source, output.width, output.height);
                (s > 0).then(|| Look::menu(s))
            }
            Place::Corner | Place::Top => corner_look(&d.source, output),
            Place::Alert => {
                let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
                fit_alert(&d.source, output, room, dpi, client_height)
            }
        };
        // Moving an unchanged picture does not require another upload.
        if d.output != output || d.look != look {
            d.panel = None;
        }
        d.output = output;
        d.room = room;
        d.look = look;
        Some(d)
    }

    /// Records the copy of `panel` at `place`; the buffer copied from, and
    /// where it went: x, y, width and height.
    fn record_prepared(
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        width: u32,
        height: u32,
        place: Place,
        room: Room,
        panel: &Prepared,
    ) -> Option<(ID3D12Resource, [u32; 4])> {
        let Prepared { buffer, footprint, inset, round } = panel;
        let inset = *inset;
        let f = footprint.Footprint;
        if f.Width + inset > width || f.Height + inset > height {
            return None;
        }
        let (x, y) = match place {
            Place::Middle => ((width - f.Width) / 2, (height - f.Height) / 2),
            Place::Corner => (inset, corner_y(width, height, f.Width, f.Height, inset, room.reserve_alert)),
            Place::Top => ((width - f.Width) / 2, inset),
            Place::Alert => alert_at(width, height, room, f.Width, f.Height, inset).map(|(_, x, y)| (x, y))?,
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // In strips that leave out what is past the rounded corners.
        for (y0, y1, side) in paint::strips(f.Height, *round) {
            if 2 * side >= f.Width {
                continue;
            }
            let part = D3D12_BOX { left: side, top: y0, front: 0, right: f.Width - side, bottom: y1, back: 1 };
            // SAFETY: an open list; the back buffer is a copy destination and
            // holds the footprint at (x, y), the box lies in the footprint;
            // the caller keeps the buffer until the list has run.
            unsafe { list.CopyTextureRegion(&to, x + side, y + y0, 0, &from, Some(&part)) };
        }
        Some((buffer.clone(), [x, y, f.Width, f.Height]))
    }

    #[cfg(test)]
    mod hardware_tests {
        use super::*;
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
        use windows::core::Interface;

        /// Copies a panel onto a texture as at present, under the debug
        /// layer, and reads the texture back.
        #[test]
        #[ignore = "requires a D3D12 device with the debug layer"]
        fn a_panel_lands_with_its_corners_left_out() {
            const W: u32 = 320;
            const H: u32 = 200;
            let rows = (0..4).map(|_| super::super::Row { band: Band::Plain, spans: Vec::new() }).collect();
            let picture = raster(&Panel { columns: 14, rows }, Look::corner(1.0));
            // SAFETY: everything lives until the fence has passed; the
            // mapped ranges are inside their buffers.
            unsafe {
                let mut debug: Option<ID3D12Debug> = None;
                D3D12GetDebugInterface(&mut debug).expect("D3D12 debug layer");
                debug.unwrap().EnableDebugLayer();
                let mut device: Option<ID3D12Device> = None;
                D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
                let device = device.unwrap();
                let messages: ID3D12InfoQueue = device.cast().unwrap();
                let make = |heap, wide: u64, high: u32, format: DXGI_FORMAT, state| {
                    let buffer = format == DXGI_FORMAT_UNKNOWN;
                    let desc = D3D12_RESOURCE_DESC {
                        Dimension: if buffer { D3D12_RESOURCE_DIMENSION_BUFFER } else { D3D12_RESOURCE_DIMENSION_TEXTURE2D },
                        Width: wide,
                        Height: high,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        Format: format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: if buffer { D3D12_TEXTURE_LAYOUT_ROW_MAJOR } else { D3D12_TEXTURE_LAYOUT_UNKNOWN },
                        ..Default::default()
                    };
                    let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
                    let mut out: Option<ID3D12Resource> = None;
                    device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out).unwrap();
                    out.unwrap()
                };
                let format = DXGI_FORMAT_R8G8B8A8_UNORM;
                let footprint = |width: u32, height| D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: (4 * width).next_multiple_of(256) },
                };
                let from = footprint(picture.width, picture.height);
                let pitch = from.Footprint.RowPitch;
                let upload = make(D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch * picture.height), 1, DXGI_FORMAT_UNKNOWN, D3D12_RESOURCE_STATE_GENERIC_READ);
                let whole = footprint(W, H);
                let back = make(D3D12_HEAP_TYPE_READBACK, u64::from(whole.Footprint.RowPitch * H), 1, DXGI_FORMAT_UNKNOWN, D3D12_RESOURCE_STATE_COPY_DEST);
                // Cleared memory: what is not copied stays zero.
                let target = make(D3D12_HEAP_TYPE_DEFAULT, u64::from(W), H, format, D3D12_RESOURCE_STATE_COPY_DEST);
                let mut data = std::ptr::null_mut();
                upload.Map(0, None, Some(&mut data)).unwrap();
                encode_with_white(&picture, Texel::Rgba8, data.cast(), pitch as usize, None);
                upload.Unmap(0, None);
                let panel = Prepared { buffer: upload, footprint: from, inset: 16, round: paint::CORNER };

                let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                let (_, at) = record_prepared(&list, &target, W, H, Place::Corner, Room::default(), &panel).unwrap();
                assert_eq!(at, [16, 16, picture.width, picture.height]);
                let transition = D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(&target),
                            Subresource: 0,
                            StateBefore: D3D12_RESOURCE_STATE_COPY_DEST,
                            StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                        }),
                    },
                    ..Default::default()
                };
                list.ResourceBarrier(&[transition]);
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&back),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: whole },
                };
                let source = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&target),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
                list.Close().unwrap();
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                queue.Signal(&fence, 1).unwrap();
                let deadline = Instant::now() + std::time::Duration::from_secs(30);
                while fence.GetCompletedValue() < 1 {
                    device.GetDeviceRemovedReason().unwrap();
                    assert!(Instant::now() < deadline);
                    std::thread::yield_now();
                }
                device.GetDeviceRemovedReason().unwrap();
                for i in 0..messages.GetNumStoredMessages() {
                    let mut size = 0;
                    if messages.GetMessage(i, None, &mut size).is_err() || size == 0 {
                        continue;
                    }
                    let mut storage = vec![0u64; size.div_ceil(8)];
                    let message = storage.as_mut_ptr().cast::<D3D12_MESSAGE>();
                    messages.GetMessage(i, Some(message), &mut size).unwrap();
                    let message = &*message;
                    let body = std::slice::from_raw_parts(message.pDescription, message.DescriptionByteLength);
                    assert!(message.Severity.0 > D3D12_MESSAGE_SEVERITY_WARNING.0, "{}", String::from_utf8_lossy(body));
                }
                let mut data = std::ptr::null_mut();
                back.Map(0, None, Some(&mut data)).unwrap();
                let strips = paint::strips(picture.height, paint::CORNER);
                for y in 0..H {
                    for x in 0..W {
                        let got = data.cast::<u8>().add((y * whole.Footprint.RowPitch + 4 * x) as usize).cast::<[u8; 4]>().read();
                        let inside = (x >= 16 && y >= 16)
                            .then(|| (x - 16, y - 16))
                            .filter(|&(px, py)| px < picture.width && strips.iter().any(|&(a, b, i)| (a..b).contains(&py) && px >= i && px < picture.width - i));
                        let wanted = inside.map_or([0; 4], |(px, py)| {
                            let [r, g, b] = picture.pixels[(py * picture.width + px) as usize];
                            [r, g, b, 255]
                        });
                        assert_eq!(got, wanted, "{x},{y}");
                    }
                }
                back.Unmap(0, None);
            }
        }
    }

    #[cfg(test)]
    mod glide_tests {
        use super::*;
        use std::time::Duration;

        #[test]
        fn the_mark_travels_from_where_it_is_and_arrives() {
            let t = Instant::now();
            let at = |ms: u64| t + Duration::from_millis(ms);
            let mut g = None;
            assert_eq!(glide(&mut g, Some(100.0), at(0)), (0.0, false));
            let (first, changed) = glide(&mut g, Some(126.0), at(10));
            assert!(first == -26.0 && changed);
            let (next, _) = glide(&mut g, Some(126.0), at(50));
            assert!(next > -26.0 && next < 0.0);
            // Turned around on the way: no jump.
            let (back, _) = glide(&mut g, Some(100.0), at(50));
            assert!((100.0 + back - (126.0 + next)).abs() < 0.01);
            assert_eq!(glide(&mut g, Some(100.0), at(400)), (0.0, true));
            assert_eq!(glide(&mut g, Some(100.0), at(410)), (0.0, false));
            // Opened again later: it is simply there.
            assert_eq!(glide(&mut g, Some(400.0), at(2000)).0, 0.0);
            assert_eq!(glide(&mut g, None, at(2001)), (0.0, false));
        }
    }

    #[cfg(test)]
    mod panel_scale_tests {
        use super::super::{Band, Row, Span, Tone, ask_panel_scale, panel_scale};
        use super::*;

        #[test]
        fn panel_scale_preserves_default_rounding_and_accounts_for_desktop_scale() {
            for (percent, expected) in [(75, 0.5625), (100, 0.75), (125, 0.9375), (150, 1.125), (200, 1.5)] {
                assert_eq!(scale_for(96, 1080, 1080, percent), expected);
            }
            assert_eq!(scale_for(120, 1080, 1080, 100), 1.0);
            assert_eq!(scale_for(144, 2160, 2160, 200), 2.25);
            assert_eq!(scale_for(144, 2160, 1080, 200), 1.125);
            assert_eq!(scale_for(96, 2160, 720, 75), 0.5);
            assert_eq!(scale_for(96, 0, 720, 100), 0.75);
        }

        #[test]
        fn only_f9_uploads_are_invalidated_by_a_panel_scale_change() {
            let output = |place| Output::new(place, 1920, 1080, DXGI_FORMAT_R8G8B8A8_UNORM, None);
            let original = PLACES.map(output);
            assert_eq!(panel_scale(), 100);
            for (asked, kept) in [(50, 75), (75, 75), (125, 125), (200, 200), (900, 200), (100, 100)] {
                ask_panel_scale(asked);
                let [menu, corner, banner, alert] = PLACES.map(output);
                assert_eq!(corner.panel_percent, Some(kept));
                assert_eq!(corner == original[1], kept == 100);
                assert_eq!(menu, original[0]);
                assert_eq!(banner, original[2]);
                assert_eq!(alert, original[3]);
            }
        }

        #[test]
        fn sdr_ten_bit_overlay_uses_display_values_without_a_pq_snapshot() {
            let picture = Picture { width: 1, height: 1, pixels: vec![[255, 128, 0]] };
            let mut word = 0u32;
            // SAFETY: one writable R10G10B10A2 texel.
            unsafe { encode_with_white(&picture, Texel::Rgb10a2, std::ptr::from_mut(&mut word).cast(), 4, None) };
            assert_eq!(word, 1023 | (513 << 10) | (3 << 30));
        }

        #[test]
        fn paper_white_rekeys_all_hdr10_panels_only() {
            for place in PLACES {
                let output = |format, white| Output::new(place, 1920, 1080, format, white);
                let hdr = |white| output(DXGI_FORMAT_R10G10B10A2_UNORM, white);
                let old = hdr(Some(150.0));
                let new = hdr(Some(203.0));
                assert_ne!(old, new);
                assert_eq!(old.pq_white, Some(150.0f32.to_bits()));
                assert_eq!(new.pq_white, Some(203.0f32.to_bits()));
                assert_eq!(hdr(None).pq_white, None);
                for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT] {
                    assert_eq!(output(format, Some(203.0)).pq_white, None);
                }
            }
        }

        #[test]
        fn delayed_corner_upload_uses_the_captured_white() {
            let picture = Picture { width: 1, height: 1, pixels: vec![[255; 3]] };
            let snapshot = |white| Output::new(Place::Corner, 1920, 1080, DXGI_FORMAT_R10G10B10A2_UNORM, white);
            let old = snapshot(Some(150.0));
            // The panel-scale test can change the global scale concurrently.
            let new = Output { panel_percent: old.panel_percent, ..snapshot(Some(203.0)) };
            assert!(old.only_white_changed(new));
            assert!(!old.only_white_changed(snapshot(None)));
            assert!(!old.only_white_changed(Output { width: 1280, ..new }));
            assert!(!old.only_white_changed(Output { panel_percent: None, ..new }));
            let pixel = |output: Output| {
                let mut word = 0u32;
                // SAFETY: the single pixel occupies the entire four-byte destination.
                unsafe { encode_with_white(&picture, Texel::Rgb10a2, std::ptr::from_mut(&mut word).cast(), 4, output.pq_white) };
                word
            };
            assert_eq!(pixel(new), crate::hdr::pq_word([255; 3], 203.0));
            assert_eq!(pixel(old), crate::hdr::pq_word([255; 3], 150.0));
            assert_eq!(pixel(snapshot(None)), u32::MAX);
        }

        #[test]
        fn large_panels_fit_both_axes_down_to_the_glyph_floor() {
            let row = Row { spans: vec![Span { column: 0, text: "x".repeat(30), tone: Tone::Text }], band: Band::Plain };
            let panel = Panel { columns: 30, rows: vec![row; 40] };
            let fit = |width, height, dpi, panel_percent| {
                let output = Output { width, height, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent, pq_white: None };
                fit_corner(&panel, output, dpi, height)
            };
            for scale in [0.5, 0.5625, 0.75, 0.9375, 1.125, 1.5] {
                let look = Look::corner(scale);
                let (w, h) = size(&panel, &look);
                let width = look.px(w + 2 * CORNER_INSET);
                let height = look.px(h + 2 * CORNER_INSET);
                assert_eq!(fit(width, 2160, 96, Some(200)), Some(look));
                assert_eq!(fit(3840, height, 96, Some(200)), Some(look));
            }
            // Even 75% at 200% desktop DPI would exceed a 720p output.
            for percent in [75, 100, 200] {
                let look = fit(1280, 720, 192, Some(percent)).unwrap();
                let picture = raster(&panel, look);
                assert_eq!(look.scale, 0.75);
                assert!(picture.width + 2 * look.px(CORNER_INSET) <= 1280);
                assert!(picture.height + 2 * look.px(CORNER_INSET) <= 720);
            }
            assert!(fit(1280, 720, 192, None).is_none());
            assert!(fit(640, 360, 96, Some(200)).is_none());
        }

        /// Where the advisor's panel goes beside the F9 panel (at `f9`'s
        /// size, `None` hidden) and the top's (`top`): its look and its
        /// place, and the rectangles of F9 and of the top.
        struct Laid {
            look: Look,
            spot: Spot,
            rect: [u32; 4],
            f9: Option<[u32; 4]>,
            top: Option<[u32; 4]>,
        }

        fn lay_out_alert(
            alert: &Panel,
            (width, height, dpi): (u32, u32, u32),
            f9: Option<(&Panel, u32)>,
            top: Option<&Panel>,
        ) -> Laid {
            let format = DXGI_FORMAT_R8G8B8A8_UNORM;
            let mut room = Room::default();
            let f9 = f9.map(|(panel, percent)| {
                let output = Output { width, height, format, panel_percent: Some(percent), pq_white: None };
                let look = fit_corner(panel, output, dpi, height).expect("F9 fits");
                let (w, h) = size(panel, &look);
                let inset = look.px(CORNER_INSET);
                let y = corner_y(width, height, look.px(w), look.px(h), inset, true);
                let rect = [inset, y, look.px(w), look.px(h)];
                (room.corner_right, room.corner_bottom) = (rect[0] + rect[2], rect[1] + rect[3]);
                rect
            });
            let top = top.map(|panel| {
                let output = Output { width, height, format, panel_percent: None, pq_white: None };
                let look = fit_corner(panel, output, dpi, height).expect("the top fits");
                let (w, h) = size(panel, &look);
                let rect = [(width - look.px(w)) / 2, look.px(CORNER_INSET), look.px(w), look.px(h)];
                room.top_bottom = rect[1] + rect[3];
                rect
            });
            let output = Output { width, height, format, panel_percent: None, pq_white: None };
            let look = fit_alert(alert, output, room, dpi, height)
                .unwrap_or_else(|| panic!("the alert fits {width}x{height} {dpi} DPI {room:?}"));
            let (w, h) = size(alert, &look);
            let (w, h, pad) = (look.px(w), look.px(h), look.px(CORNER_INSET));
            let (spot, x, y) = alert_at(width, height, room, w, h, pad).expect("the fitted look has a place");
            Laid { look, spot, rect: [x, y, w, h], f9, top }
        }

        #[test]
        fn the_advisor_panel_shrinks_to_fit_and_never_covers_f9_or_the_top() {
            use super::super::advisor::{Cause, alert_panel};
            let alert = alert_panel(Cause::Shaders { left: 999_999 });
            let row = Row { spans: vec![Span { column: 0, text: "x".repeat(30), tone: Tone::Text }], band: Band::Plain };
            let simple = Panel { columns: 30, rows: vec![row.clone(); 4] };
            let medium = Panel { columns: 30, rows: vec![row.clone(); 12] };
            let full = Panel { columns: 30, rows: vec![row; 40] };
            let progress = Panel { columns: 40, rows: vec![Row { band: Band::Plain, spans: Vec::new() }; 3] };
            let apart = |a: [u32; 4], b: [u32; 4]| {
                a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1]
            };
            for (width, height) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
                for dpi in [96, 168, 192] {
                    for f9 in [None, Some(&simple), Some(&medium), Some(&full)] {
                        for percent in 100..=200 {
                            for top in [None, Some(&progress)] {
                                let at = (width, height, dpi);
                                let laid = lay_out_alert(&alert, at, f9.map(|p| (p, percent)), top);
                                let Laid { look, spot, rect, .. } = laid;
                                let case = format!("{width}x{height} {dpi} DPI F9 {percent}% {spot:?} {look:?} {rect:?}");
                                assert!(look.scale >= 0.5, "{case}");
                                assert!(rect[0] + rect[2] <= width && rect[1] + rect[3] <= height, "{case}");
                                // The startup progress bar is never covered.
                                assert!(laid.top.is_none_or(|t| apart(rect, t)), "{case} covers the top");
                                assert!(laid.f9.is_none_or(|f| apart(rect, f)), "{case} covers F9");
                            }
                        }
                    }
                }
            }
            // 1080p at 96 DPI alone: the top's own size, in the middle.
            let laid = lay_out_alert(&alert, (1920, 1080, 96), None, None);
            assert_eq!((laid.look.scale, laid.spot), (0.75, Spot::Beside));
            assert_eq!(laid.rect[0], (1920 - laid.rect[2]) / 2);
            // At 720p the middle would cover F9: the same size, moved right.
            let laid = lay_out_alert(&alert, (1280, 720, 96), Some((&full, 100)), None);
            let f9 = laid.f9.unwrap();
            assert_eq!((laid.look.scale, laid.spot), (0.75, Spot::Beside));
            assert!(laid.rect[0] > (1280 - laid.rect[2]) / 2 && laid.rect[0] >= f9[0] + f9[2]);
            // At 200% desktop DPI and a 200% F9 it gets smaller beside it.
            let laid = lay_out_alert(&alert, (1920, 1080, 192), Some((&full, 200)), None);
            assert!(laid.look.scale < scale_for(192, 1080, 1080, 100), "{:?}", laid.look);
            assert_eq!(laid.spot, Spot::Beside);
        }

        #[test]
        fn failed_geometry_keeps_the_generation_until_it_can_fit() {
            use super::super::advisor::{Cause, alert_panel};
            let tiny = Output { width: 320, height: 200, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent: None, pq_white: None };
            let normal = Output { width: 1280, height: 720, ..tiny };
            let mut drawn = None;
            let mut snapshots = 0;
            let mut fit = |generation, output, room| {
                let d = fit_panel(&mut drawn, Place::Alert, output, room, |seen| {
                    (seen != generation).then(|| {
                        snapshots += 1;
                        (generation, alert_panel(Cause::Shaders { left: 20 }))
                    })
                });
                d.unwrap().look
            };
            for _ in 0..100 {
                assert_eq!(fit(1, tiny, Room::default()), None);
            }
            assert!(fit(1, normal, Room::default()).is_some());
            let blocked = Room { corner_right: 1200, corner_bottom: 720, ..Room::default() };
            assert_eq!(fit(1, normal, blocked), None);
            assert!(fit(1, normal, Room::default()).is_some());
            assert!(fit(2, normal, Room::default()).is_some());
            assert_eq!(snapshots, 2);
        }

        #[test]
        fn the_advisor_panel_goes_under_f9_only_when_it_fits_nowhere_beside() {
            let alert = Panel { columns: 84, rows: vec![Row { band: Band::Plain, spans: Vec::new() }; 3] };
            let room = Room { corner_right: 900, corner_bottom: 300, ..Room::default() };
            let output = Output { width: 1280, height: 720, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent: None, pq_white: None };
            let look = fit_alert(&alert, output, room, 96, 720).unwrap();
            // Under F9 it keeps the top's own size.
            assert_eq!(look.scale, 0.75);
            let (w, h) = size(&alert, &look);
            let (w, h, pad) = (look.px(w), look.px(h), look.px(CORNER_INSET));
            assert_eq!(place_alert(1280, 720, room, Spot::Beside, w, h, pad), None);
            let (spot, _, y) = alert_at(1280, 720, room, w, h, pad).unwrap();
            assert_eq!(spot, Spot::Under);
            assert!(y >= room.corner_bottom);
            // When neither direction fits, never paint over another panel.
            let room = Room { corner_bottom: 700, ..room };
            assert_eq!(fit_alert(&alert, output, room, 96, 720), None);
            // The same F9 upload leaves enough space by moving up 17 px.
            assert_eq!(corner_y(1280, 720, 864, 648, 36, false), 36);
            assert_eq!(corner_y(1280, 720, 864, 648, 36, true), 19);
            // Too small an output fits it nowhere.
            let tiny = Output { width: 320, height: 200, ..output };
            assert_eq!(fit_alert(&alert, tiny, Room::default(), 96, 200), None);
        }
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn small_f9_glyphs_keep_the_last_partial_column() {
        let look = Look::corner(0.5625); // 75% at 96 DPI.
        let mut panel = Panel { columns: 5, rows: vec![Row { band: Band::Plain, spans: vec![] }] };
        let blank = raster(&panel, look);
        panel.rows[0].spans.push(Span { column: 2, text: "H".into(), tone: Tone::Text });
        let image = raster(&panel, look);
        let x = look.px(look.margin + 2 * CELL_W + 1) + 5;
        assert!((0..image.height).any(|y| {
            let i = (y * image.width + x) as usize;
            image.pixels[i] != blank.pixels[i]
        }));
    }

    #[test]
    fn slider_hit_testing_follows_the_rendered_grid() {
        let panel = Panel {
            columns: 76,
            rows: vec![
                Row { band: Band::Title, spans: vec![] },
                Row { band: Band::Rule, spans: vec![] },
                Row {
                    band: Band::Slider { selected: true, start: 34, end: 57, mark: u16::MAX },
                    spans: vec![],
                },
            ],
        };
        for (width, height) in [(1280, 720), (1920, 1080), (3840, 2160), (3440, 1440)] {
            let output = (width, height);
            let s = scale(&panel, width, height);
            let image = raster(&panel, Look::menu(s));
            let x = (MARGIN + 57 * CELL_W) * s;
            let y = (1 + TITLE_H + RULE_H + ROW_H / 2) * s;
            assert_eq!(image.pixels[(y * image.width + x) as usize], palette().fg);
            let u = ((width - image.width) / 2 + x) as f32 / width as f32;
            let v = ((height - image.height) / 2 + y) as f32 / height as f32;
            let column = slider_column(&panel, output, [u, v], false).unwrap();
            assert!((column - 57.0).abs() < 0.001);
            assert_eq!(slider_column(&panel, output, [u, 0.0], false), None);
            assert_eq!(slider_column(&panel, output, [u, 0.0], true), Some(column));
        }
        assert_eq!(slider_column(&panel, (800, 600), [0.5; 2], true), None);
    }

    #[test]
    fn overlay_palette_parses_presets_and_token_overrides() {
        assert_eq!(OverlayPalette::parse("ember"), OverlayPalette::EMBER);
        assert_eq!(OverlayPalette::parse("paper"), OverlayPalette::PAPER);
        assert_eq!(OverlayPalette::parse("ink"), OverlayPalette::INK);
        assert_eq!(OverlayPalette::parse("unknown"), OverlayPalette::FORTUNA);

        let custom = OverlayPalette::parse("obsidian;accent=#ff5500;bg=#101010;ok=#00ff88");
        assert_eq!(custom.bg, [0x10, 0x10, 0x10]);
        assert_eq!(custom.accent, [0xff, 0x55, 0x00]);
        assert_eq!(custom.ok, [0x00, 0xff, 0x88]);
        assert_eq!(custom.fg, OverlayPalette::OBSIDIAN.fg);
    }
}
