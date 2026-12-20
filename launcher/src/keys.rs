//! The keyboard: which key does what (`bindings.ini`), chosen by pressing it.
//! The names and which actions take several keys are the layer's own
//! (`larp-hle/src/modules/gameinput/mnk.rs`).
use crate::art::*;
use crate::lang::tr;
use crate::{App, STICKS, key_name, row, section};
use eframe::egui::*;
use std::time::Instant;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// The layer's file as it makes it at its first start.
pub const DEFAULTS: &str = include_str!("../assets/bindings.ini");

/// Windows' number of a key, the layer's name for it, and ours where the
/// layer's says little.
const KEYS: &[(u8, &str, &str, &str)] = &[
    (1, "Mouse1", "Lewy myszy", "Left mouse"),
    (2, "Mouse2", "Prawy myszy", "Right mouse"),
    (4, "Mouse3", "Środkowy myszy", "Middle mouse"),
    (5, "Mouse4", "Boczny 1 myszy", "Mouse side 1"),
    (6, "Mouse5", "Boczny 2 myszy", "Mouse side 2"),
    (0, "WheelUp", "Kółko w górę", "Wheel up"),
    (0, "WheelDown", "Kółko w dół", "Wheel down"),
    (8, "Backspace", "", ""),
    (9, "Tab", "", ""),
    (13, "Enter", "", ""),
    (16, "Shift", "", ""),
    (17, "Ctrl", "", ""),
    (18, "Alt", "", ""),
    (0x14, "CapsLock", "Caps Lock", "Caps Lock"),
    (27, "Esc", "", ""),
    (32, "Space", "Spacja", "Space"),
    (0x21, "PageUp", "Page Up", "Page Up"),
    (0x22, "PageDown", "Page Down", "Page Down"),
    (0x23, "End", "", ""),
    (0x24, "Home", "", ""),
    (37, "Left", "←", "←"),
    (38, "Up", "↑", "↑"),
    (39, "Right", "→", "→"),
    (40, "Down", "↓", "↓"),
    (0x2D, "Insert", "", ""),
    (0x2E, "Delete", "", ""),
    (0x60, "Num0", "Num 0", "Num 0"),
    (0x61, "Num1", "Num 1", "Num 1"),
    (0x62, "Num2", "Num 2", "Num 2"),
    (0x63, "Num3", "Num 3", "Num 3"),
    (0x64, "Num4", "Num 4", "Num 4"),
    (0x65, "Num5", "Num 5", "Num 5"),
    (0x66, "Num6", "Num 6", "Num 6"),
    (0x67, "Num7", "Num 7", "Num 7"),
    (0x68, "Num8", "Num 8", "Num 8"),
    (0x69, "Num9", "Num 9", "Num 9"),
    (0xBA, "Semicolon", ";", ";"),
    (0xBB, "Equals", "=", "="),
    (0xBC, "Comma", ",", ","),
    (0xBD, "Minus", "-", "-"),
    (0xBE, "Period", ".", "."),
    (0xBF, "Slash", "/", "/"),
    (0xC0, "Grave", "`", "`"),
    (0xDB, "LBracket", "[", "["),
    (0xDC, "Backslash", "\\", "\\"),
    (0xDD, "RBracket", "]", "]"),
    (0xDE, "Quote", "'", "'"),
];

/// Keys the layer uses itself while the game runs.
const TAKEN: &[&str] = &["F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];

const MOVE: &[&str] = &["MoveUp", "MoveDown", "MoveLeft", "MoveRight", "Sprint", "A", "LS", "X"];
const FIGHT: &[&str] = &["RT", "LT", "B", "LB", "RB", "QuickThrow", "SwitchShoulder", "Focus"];
const REST: &[&str] = &["Y", "RS", "DpadUp", "DpadDown", "DpadLeft", "DpadRight", "Menu", "View", "Dive"];
const GAMES: &[&str] = &["LookUp", "LookDown", "LookLeft", "LookRight"];
const CAR: &[&str] = &["Handbrake", "Horn", "Headlights", "VehicleAim"];
const PLANE: &[&str] = &["AircraftPitchForward", "AircraftPitchBack", "AircraftYawLeft", "AircraftYawRight", "AircraftGear"];
const MOUSE: &[&str] = &["RightStickMouse"];
const ALL: &[&[&str]] = &[MOVE, FIGHT, REST, GAMES, CAR, PLANE, MOUSE];

/// The layer takes one key for these and drops the rest.
const SINGLE: &[&str] = &["Headlights", "QuickThrow", "SwitchShoulder", "Dive", "VehicleAim", "Horn", "Handbrake", "AircraftYawLeft", "AircraftYawRight", "AircraftGear", "RightStickMouse"];

/// A ready layout: its name and every key it sets. Each sets the same ones.
type Layouts = [(&'static str, &'static str, [(&'static str, &'static str); 10]); 3];
const LAYOUTS: Layouts = [
    (
        "WSAD",
        "WASD",
        [
            ("MoveUp", "W"),
            ("MoveDown", "S"),
            ("MoveLeft", "A"),
            ("MoveRight", "D"),
            ("DpadUp", "Up"),
            ("DpadDown", "Down"),
            ("DpadLeft", "Left"),
            ("DpadRight", "E, Right"),
            ("RB", "Q, Mouse5"),
            ("AircraftYawLeft", "Q"),
        ],
    ),
    (
        "Strzałki",
        "Arrows",
        [
            ("MoveUp", "Up"),
            ("MoveDown", "Down"),
            ("MoveLeft", "Left"),
            ("MoveRight", "Right"),
            ("DpadUp", "Num8"),
            ("DpadDown", "Num2"),
            ("DpadLeft", "Num4"),
            ("DpadRight", "E, Num6"),
            ("RB", "Q, Mouse5"),
            ("AircraftYawLeft", "Q"),
        ],
    ),
    (
        "AZERTY",
        "AZERTY",
        [
            ("MoveUp", "Z"),
            ("MoveDown", "S"),
            ("MoveLeft", "Q"),
            ("MoveRight", "D"),
            ("DpadUp", "Up"),
            ("DpadDown", "Down"),
            ("DpadLeft", "Left"),
            ("DpadRight", "E, Right"),
            ("RB", "A, Mouse5"),
            ("AircraftYawLeft", "A"),
        ],
    ),
];

/// A key being chosen.
pub struct Catch {
    action: String,
    /// Which of the action's keys it replaces; past the last adds one.
    at: usize,
    /// All keys were up since it began, so the next one down is meant.
    armed: bool,
    since: Instant,
}

/// The keys of a value as the file has it.
fn list(value: &str) -> Vec<String> {
    let none = ["", "none", "unbound", "off", "0"].contains(&value.trim().to_ascii_lowercase().as_str());
    if none { Vec::new() } else { value.split(',').map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()).collect() }
}

fn join(keys: &[String]) -> String {
    if keys.is_empty() { "none".into() } else { keys.join(", ") }
}

/// What a key is called on its cap.
fn cap(name: &str) -> String {
    match KEYS.iter().find(|k| k.1.eq_ignore_ascii_case(name)) {
        Some(k) if !k.2.is_empty() => tr(k.2, k.3).into(),
        Some(k) => k.1.into(),
        None => name.to_uppercase(),
    }
}

/// The key `name` put at `at` of `value`'s.
fn with(action: &str, value: &str, at: usize, name: &str) -> String {
    let mut keys = list(value);
    if SINGLE.contains(&action) {
        return name.into();
    }
    if at < keys.len() {
        keys[at] = name.into();
    } else {
        keys.push(name.into());
    }
    let mut seen: Vec<String> = Vec::new();
    for k in keys {
        if !seen.iter().any(|s| s.eq_ignore_ascii_case(&k)) {
            seen.push(k);
        }
    }
    join(&seen)
}

/// The keys of the layer that are down now.
fn down() -> Option<String> {
    // SAFETY: takes a key's number and gives its state.
    let held = |vk: u8| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
    if let Some(k) = KEYS.iter().find(|k| k.0 != 0 && held(k.0)) {
        return Some(k.1.into());
    }
    if let Some(c) = (b'0'..=b'9').chain(b'A'..=b'Z').find(|&c| held(c)) {
        return Some((c as char).to_string());
    }
    (1..=12u8).find(|n| held(0x6F + n)).map(|n| format!("F{n}"))
}

impl Catch {
    pub fn of(action: String, at: usize) -> Catch {
        Catch { action, at, armed: false, since: Instant::now() }
    }
}

impl App {
    fn bound(&self, action: &str) -> String {
        self.keys.get(action).unwrap_or_default().to_owned()
    }

    fn save_keys(&mut self, rows: &[(&str, &str)]) -> bool {
        let rows: Vec<_> = rows.iter().map(|&(k, v)| (k, v, None)).collect();
        let done = self.keys.save_over(DEFAULTS, &rows);
        if let Err(e) = &done {
            self.tell(format!("{}: {e}", tr("Nie zapisano klawiszy", "Keys were not saved")), CORAL);
        }
        done.is_ok()
    }

    /// Other actions on the same key, for a word of warning: some share one
    /// on purpose, on foot and in a car.
    fn shared(&self, action: &str, name: &str) -> Vec<String> {
        ALL.iter().copied().flatten().filter(|a| **a != action && list(&self.bound(a)).iter().any(|k| k.eq_ignore_ascii_case(name))).map(|a| key_name(a)).collect()
    }

    /// A value of the file with a few choices.
    fn choice(&mut self, ui: &mut Ui, key: &str, about: &str, first: &str, choices: &[(&str, &str)]) {
        let now = self.keys.get(key).unwrap_or(first).to_ascii_lowercase();
        let names: Vec<String> = choices.iter().map(|c| c.1.to_owned()).collect();
        let at = choices.iter().position(|c| c.0 == now);
        if let Some(i) = row(ui, key, &key_name(key), about, now != first, at, at.map_or(&now, |i| &names[i]), &names) {
            self.save_keys(&[(key, choices[i].0)]);
        }
    }

    fn on_off(&mut self, ui: &mut Ui, key: &str, about: &str, first: &str) {
        self.choice(ui, key, about, first, &[("0", tr("Wył.", "Off")), ("1", tr("Wł.", "On"))]);
    }

    /// How fast the mouse turns the camera, as a share of the first value.
    fn speed(&mut self, ui: &mut Ui, key: &str, about: &str, first: f32) {
        let now = self.keys.get(key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(first);
        // While it is dragged the file still has the old one.
        let id = Id::unique(("speed", key));
        let mut percent = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or((now / first * 100.0).round());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 330.0);
                ui.label(RichText::new(key_name(key)).font(text(15.5)).color(IVORY));
                ui.label(RichText::new(about).font(text(13.0)).color(HAZE));
            });
            ui.spacing_mut().slider_width = 220.0;
            ui.visuals_mut().widgets.inactive.bg_fill = mix(LINE, HAZE, 0.35);
            ui.visuals_mut().selection.bg_fill = PALM;
            ui.visuals_mut().slider_trailing_fill = true;
            let s = ui.add(Slider::new(&mut percent, 10.0..=400.0).logarithmic(true).integer().suffix("%"));
            if s.drag_stopped() || (s.changed() && !s.dragged()) {
                ui.data_mut(|d| d.remove_temp::<f32>(id));
                self.save_keys(&[(key, &format!("{:.6}", first * percent / 100.0))]);
            } else if s.dragged() {
                ui.data_mut(|d| d.insert_temp(id, percent));
            }
        });
        ui.add_space(8.0);
        ui.separator();
    }

    pub(crate) fn controls_page(&mut self, ui: &mut Ui) {
        match self.part() {
            0 => {
                self.choice(ui, "Enabled", tr("Wyłącz, jeśli grasz tylko na padzie. Działa od następnego uruchomienia gry.", "Turn off if you only play with a controller. Takes effect at the next start of the game."), "1", &[("0", tr("Sam pad", "Controller only")), ("1", tr("Klawiatura i mysz", "Keyboard and mouse"))]);
                let names: Vec<String> = LAYOUTS.iter().map(|l| tr(l.0, l.1).to_owned()).collect();
                let at = LAYOUTS.iter().position(|l| l.2.iter().all(|(k, v)| list(&self.bound(k)) == list(v)));
                if let Some(i) = row(ui, "layout", tr("Układ chodzenia", "Movement layout"), tr("Ustawia ruch i to, co by się z nim gryzło.", "Sets movement and whatever would clash with it."), at != Some(0), at, "", &names) {
                    self.save_keys(&LAYOUTS[i].2);
                }
                self.choice(ui, "SprintMode", tr("Jak klawisz sprintu przekłada się na pada.", "How the sprint key is passed to the game."), "tap", &[("tap", tr("Stukanie A", "Tap A")), ("holda", tr("Trzymanie A", "Hold A")), ("click", tr("Klik gałki", "Stick click")), ("hold", tr("Gałka wciśnięta", "Stick held"))]);
                ui.add_space(16.0);
                ui.label(RichText::new(tr("Kliknij klawisz i wciśnij nowy. Prawy przycisk myszy na klawiszu go usuwa. Działa od razu, także w trakcie gry.", "Click a key, then press the new one. Right-click a key to remove it. Works at once, also while you play.")).font(text(13.5)).color(HAZE));
                ui.add_space(12.0);
                self.binds(ui, tr("Ruch", "Movement"), MOVE);
                self.binds(ui, tr("Walka", "Fighting"), FIGHT);
                self.binds(ui, tr("Świat i menu", "World and menus"), REST);
                self.binds(ui, tr("Minigry: prawa gałka", "Minigames: right stick"), GAMES);
                if button(ui, "\u{E7A7}", tr("Przywróć domyślne klawisze", "Back to the default keys"), IVORY).clicked() {
                    let d = crate::ini::Ini::of(DEFAULTS);
                    let rows: Vec<(&str, String)> = ALL.iter().copied().flatten().map(|a| (*a, d.get(a).unwrap_or("none").to_owned())).collect();
                    let rows: Vec<(&str, &str)> = rows.iter().map(|(k, v)| (*k, v.as_str())).collect();
                    if self.save_keys(&rows) {
                        self.tell(tr("Klawisze są znów domyślne", "The keys are back to their defaults"), PALM);
                    }
                }
                ui.add_space(24.0);
            }
            1 => {
                self.speed(ui, "Sensitivity", tr("Rozglądanie się i menu.", "Looking around and menus."), 0.135);
                self.speed(ui, "AimSensitivity", tr("Kamera przy celowaniu myszą 1:1.", "The camera with 1:1 mouse aiming."), 0.0015);
                self.on_off(ui, "NativeAim", tr("Mysz rusza kamerą wprost, bez udawania gałki. Od następnego uruchomienia.", "The mouse moves the camera directly instead of acting as a stick. From the next start."), "1");
                self.on_off(ui, "InvertY", tr("Mysz w górę patrzy w dół.", "Mouse up looks down."), "0");
                self.on_off(ui, "MenuMouse", tr("Klikanie w menu gry. Od następnego uruchomienia.", "Clicking in the game's menus. From the next start."), "1");
                self.on_off(ui, "WheelWeaponSwitch", tr("Kółko zmienia broń.", "The wheel changes the weapon."), "1");
                ui.add_space(16.0);
                self.binds(ui, tr("Przytrzymaj, a mysz działa jak gałka", "Hold to use the mouse as a stick"), MOUSE);
            }
            2 => {
                self.on_off(ui, "KeyboardDriving", tr("Gaz, hamulec i skręt na klawiszach ruchu.", "Throttle, brake and steering on the movement keys."), "1");
                self.choice(ui, "VehicleAutoCenter", tr("Czy kamera sama ustawia się za samochodem.", "Whether the camera returns behind the car."), "auto", &[("off", tr("Nigdy", "Never")), ("auto", tr("Po chwili", "After a while")), ("on", tr("Zawsze", "Always"))]);
                ui.add_space(16.0);
                self.binds(ui, tr("Samochód i łódź", "Car and boat"), CAR);
                self.binds(ui, tr("Samolot i śmigłowiec", "Aircraft"), PLANE);
            }
            3 => {
                self.own(ui, "prompts", tr("Podpowiedzi przycisków", "Button prompts"), tr("Jakie ikony pokazuje gra.", "Which icons the game shows."), &[("auto", "Auto"), ("xbox", "Xbox"), ("ps", "PlayStation"), ("keys", tr("Klawisze", "Keys"))], |c| &mut c.prompts);
                self.options(ui, STICKS);
            }
            _ => self.options(ui, crate::CAMERA),
        }
    }

    /// The actions of a group, two beside each other, with their keys as caps.
    fn binds(&mut self, ui: &mut Ui, title: &str, actions: &[&str]) {
        section(ui, title);
        ui.add_space(2.0);
        let (full, gap) = (ui.available_width(), 28.0);
        let w = (full - gap) / 2.0;
        let mut act: Option<(String, usize, bool)> = None;
        for pair in actions.chunks(2) {
            let (r, _) = ui.allocate_exact_size(vec2(full, 42.0), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            for (i, action) in pair.iter().enumerate() {
                let r = Rect::from_min_size(pos2(r.left() + i as f32 * (w + gap), r.top()), vec2(w, 42.0));
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, LINE.gamma_multiply(0.6)));
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, key_name(action), text(14.5), IVORY);
                let keys = list(&self.bound(action));
                let mut x = r.right();
                // From the right: room to add one, then the keys.
                let more = !keys.is_empty() && keys.len() < 3 && !SINGLE.contains(action);
                let mut caps: Vec<(usize, String)> = keys.iter().map(|k| cap(k)).enumerate().collect();
                if keys.is_empty() {
                    caps.push((0, tr("brak", "none").into()));
                }
                if more {
                    caps.push((keys.len(), "+".into()));
                }
                for (n, name) in caps.into_iter().rev() {
                    let real = n < keys.len();
                    let g = ui.painter().layout_no_wrap(name, if real { bold(13.0) } else { text(13.5) }, if real { IVORY } else { HAZE });
                    let b = Rect::from_min_max(pos2(x - (g.size().x + 20.0).max(30.0), r.center().y - 14.0), pos2(x, r.center().y + 13.0));
                    x = b.left() - 6.0;
                    let resp = ui.interact(b, Id::unique(("cap", *action, n)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let lit = resp.hovered() || resp.has_focus();
                    if real {
                        // A cap stands on its darker side.
                        ui.painter().rect_filled(b.translate(vec2(0.0, 2.0)), 6.0, LINE);
                        ui.painter().rect(b, 6.0, if lit { mix(LIFT, HAZE, 0.25) } else { LIFT }, Stroke::new(1.0, if lit { PALM } else { mix(LINE, HAZE, 0.35) }), StrokeKind::Inside);
                    } else if lit {
                        ui.painter().rect_filled(b, 6.0, LIFT);
                    }
                    ui.painter().galley(b.center() - g.size() / 2.0, g, IVORY);
                    if resp.clicked() {
                        act = Some(((*action).into(), n, false));
                    } else if resp.secondary_clicked() && real {
                        act = Some(((*action).into(), n, true));
                    }
                }
            }
        }
        ui.add_space(20.0);
        match act {
            Some((action, n, true)) => {
                let mut keys = list(&self.bound(&action));
                keys.remove(n);
                self.save_keys(&[(&action, &join(&keys))]);
            }
            Some((action, at, false)) => self.catch = Some(Catch::of(action, at)),
            None => {}
        }
    }

    /// While a key is being chosen: takes the next one pressed.
    pub(crate) fn catch_key(&mut self, ui: &mut Ui, full: Rect) {
        let Some(c) = &mut self.catch else { return };
        let ctx = ui.ctx().clone();
        ctx.request_repaint();
        let held = down();
        let wheel = ctx.input(|i| i.events.iter().find_map(|e| match e {
            Event::MouseWheel { delta, .. } if delta.y != 0.0 => Some(if delta.y > 0.0 { "WheelUp" } else { "WheelDown" }.to_owned()),
            _ => None,
        }));
        let got = if c.armed { held.or(wheel) } else { None };
        c.armed |= got.is_none() && down().is_none();
        let (action, at, age) = (c.action.clone(), c.at, c.since.elapsed().as_secs_f32());

        // Over everything, so that the press lands on nothing else.
        Area::new(Id::unique("catch")).order(Order::Foreground).fixed_pos(full.min).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(full.size(), Sense::click_and_drag());
            let come = (age / 0.14).min(1.0);
            ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha((190.0 * come) as u8));
            let b = Rect::from_center_size(r.center() - vec2(0.0, 8.0 * (1.0 - come)), vec2(460.0, 190.0));
            let p = ui.painter();
            p.rect(b, 16.0, DEEP, Stroke::new(1.0, LINE), StrokeKind::Inside);
            p.text(pos2(b.center().x, b.top() + 34.0), Align2::CENTER_CENTER, key_name(&action), bold(16.0), SUN);
            let beat = 0.5 + 0.5 * (age * 4.0).sin();
            p.text(pos2(b.center().x, b.center().y + 2.0), Align2::CENTER_CENTER, tr("WCIŚNIJ KLAWISZ", "PRESS A KEY"), poster(34.0), mix(HAZE, IVORY, beat));
            p.text(pos2(b.center().x, b.bottom() - 32.0), Align2::CENTER_CENTER, tr("Klawiatura albo mysz. Esc anuluje.", "Keyboard or mouse. Esc cancels."), text(13.5), HAZE);
        });

        if !ctx.input(|i| i.focused) && age > 0.3 {
            self.catch = None;
            return;
        }
        let Some(name) = got else { return };
        self.catch = None;
        // (Esc stands for the menu by itself and never for anything else.)
        if name == "Esc" && action != "Menu" {
            return;
        }
        if TAKEN.contains(&name.as_str()) {
            self.tell(format!("{name}: {}", tr("ten klawisz ma już swoją funkcję w grze", "this key already has a use in the game")), SUN);
            return;
        }
        let value = with(&action, &self.bound(&action), at, &name);
        let shared = self.shared(&action, &name);
        if self.save_keys(&[(&action, &value)]) {
            if shared.is_empty() {
                self.tell(format!("{}: {}", key_name(&action), cap(&name)), PALM);
            } else {
                self.tell(format!("{}: {}. {} {}", key_name(&action), cap(&name), tr("Ten klawisz robi też:", "This key also does:"), shared.join(", ")), SUN);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::Ini;

    #[test]
    fn every_key_of_the_layers_file_is_shown_once() {
        let d = Ini::of(DEFAULTS);
        let values = ["Sensitivity", "NativeAim", "AimSensitivity", "InvertY", "MenuMouse", "Prompts", "AutoPadLayout", "KeyboardDriving", "VehicleAutoCenter", "NativeActions", "WheelWeaponSwitch", "SprintMode"];
        let shown: Vec<&str> = ALL.iter().copied().flatten().copied().collect();
        for (k, v) in d.entries() {
            let n = shown.iter().filter(|s| **s == k).count();
            assert_eq!(n, usize::from(!values.contains(&k.as_str())), "{k}");
            if n == 1 {
                for key in list(&v) {
                    assert!(key.len() == 1 || KEYS.iter().any(|x| x.1 == key), "{k} = {key}");
                }
                assert_ne!(key_name(&k), k.clone() + "?");
            }
        }
        assert!(shown.iter().all(|s| d.get(s).is_some()));
    }

    #[test]
    fn a_key_takes_the_place_it_was_chosen_for() {
        assert_eq!(with("A", "Shift, Enter", 0, "Space"), "Space, Enter");
        assert_eq!(with("A", "Shift, Enter", 2, "F"), "Shift, Enter, F");
        assert_eq!(with("A", "Shift, Enter", 1, "Shift"), "Shift");
        assert_eq!(with("Sprint", "none", 0, "B"), "B");
        assert_eq!(with("Horn", "N", 1, "B"), "B");
        assert_eq!(join(&list("none")), "none");
    }

    #[test]
    fn the_first_layout_is_the_layers_own_and_none_leaves_a_clash() {
        let d = Ini::of(DEFAULTS);
        for (k, v) in LAYOUTS[0].2 {
            assert_eq!(d.get(k), Some(v));
        }
        for l in &LAYOUTS {
            let moves: Vec<_> = l.2[..4].iter().map(|x| x.1).collect();
            for a in ALL.iter().copied().flatten().filter(|a| !a.starts_with("Move")) {
                let v = l.2.iter().find(|x| x.0 == *a).map_or_else(|| d.get(a).unwrap(), |x| x.1);
                assert!(list(v).iter().all(|k| !moves.contains(&k.as_str())), "{} {a}", l.0);
            }
        }
    }
}
