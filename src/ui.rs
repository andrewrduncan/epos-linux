//! The window. Everything is custom-painted to match the EPOS Gaming Suite layout:
//! dark teal gradient, EQ curve with draggable points, MODE 2.0/7.1, reverb,
//! sound test, and a bottom tab bar (headphones / mic / settings).
//! Mouse, keyboard (arrows, Enter, Esc, Q/E) and controller all drive it.

use crate::backend::{self, Cmd, Handle, Hid, Status};
use crate::config::{self, BANDS, Preset, Settings};
use crate::dsp;
use crate::gamepad::{Nav, Pad};
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Key, Mesh, Order, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use std::f32::consts::PI;
use std::time::{Duration, Instant};

const ACCENT: Color32 = Color32::from_rgb(0x4f, 0xd1, 0xc1);
const TEXT: Color32 = Color32::from_rgb(0xe9, 0xef, 0xef);
const DIM: Color32 = Color32::from_rgb(0x86, 0x99, 0x9b);
const FAINT: Color32 = Color32::from_rgb(0x3d, 0x53, 0x57);
const LINE: Color32 = Color32::from_rgb(0x2d, 0x41, 0x45);
const PANEL: Color32 = Color32::from_rgb(0x15, 0x23, 0x26);
const CELL: Color32 = Color32::from_rgb(0x12, 0x1c, 0x1e);
const BG_TL: Color32 = Color32::from_rgb(0x23, 0x3b, 0x41);
const BG_TR: Color32 = Color32::from_rgb(0x1a, 0x2d, 0x31);
const BG_BL: Color32 = Color32::from_rgb(0x13, 0x1d, 0x20);
const BG_BR: Color32 = Color32::from_rgb(0x16, 0x24, 0x27);
const POWER_OFF: [u8; 5] = [0, 5, 10, 30, 60];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Audio,
    Mic,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Preset,
    Save,
    Volume,
    Band(usize),
    Mode,
    Reverb,
    Test,
    PreviewPick,
    Sidetone,
    NoiseRed,
    MicVol,
    MicTest,
    PowerOff,
    Agent,
    Engine,
    Access,
    Overlay,
    Profile,
}

#[derive(Clone, PartialEq)]
enum Popup {
    None,
    Presets { hi: usize },
    Save { name: String, fresh: bool },
    Volume,
    About,
}

pub struct App {
    be: Handle,
    st: Status,
    s: Settings,
    tab: Tab,
    focus: Focus,
    show_focus: bool,
    popup: Popup,
    popup_frame: u64,
    frame_no: u64,
    pad: Pad,
    dirty_at: Option<Instant>,
    /// mtime of settings.json as we last wrote/read it; a newer one means the overlay changed it.
    settings_mtime: Option<std::time::SystemTime>,
    settings_check: Instant,
    active_band: Option<usize>,
    last_pointer: Option<Pos2>,
    /// Selected sound-test source (noise test or a preview clip).
    preview_pick: crate::sounds::Clip,
    /// Sound-test sources on offer (rescanned every couple of seconds).
    clips: Vec<crate::sounds::Clip>,
    clips_at: Option<Instant>,
    /// A slider / EQ point / choice is "grabbed": directions change its value.
    editing: bool,
    /// Where each focusable control was drawn (this frame / last frame), for spatial navigation.
    rects: Vec<(Focus, Rect)>,
    prev_rects: Vec<(Focus, Rect)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let mut v = egui::Visuals::dark();
        v.selection.bg_fill = ACCENT.gamma_multiply(0.5);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.extreme_bg_color = CELL;
        v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
        ctx.set_visuals(v);
        let repaint = ctx.clone();
        let be = backend::spawn(move || repaint.request_repaint());
        let s = config::load();
        be.send(Cmd::ApplyAll(s.clone()));
        Self {
            st: be.snapshot(),
            be,
            s,
            tab: Tab::Audio,
            focus: Focus::Band(0),
            show_focus: false,
            popup: Popup::None,
            popup_frame: 0,
            frame_no: 0,
            pad: Pad::new(),
            dirty_at: None,
            settings_mtime: std::fs::metadata(config::path()).and_then(|m| m.modified()).ok(),
            settings_check: Instant::now(),
            active_band: None,
            last_pointer: None,
            preview_pick: crate::sounds::Clip::Noise,
            clips: vec![crate::sounds::Clip::Noise],
            clips_at: None,
            editing: false,
            rects: Vec::new(),
            prev_rects: Vec::new(),
        }
    }

    // ------------------------------------------------------------ state changes

    fn changed(&mut self) {
        self.dirty_at = Some(Instant::now());
    }

    fn flush(&mut self, force: bool) {
        if let Some(t) = self.dirty_at
            && (force || t.elapsed() > Duration::from_millis(700))
        {
            let _ = config::save(&self.s);
            self.settings_mtime = std::fs::metadata(config::path()).and_then(|m| m.modified()).ok();
            self.be.send(Cmd::Persist(self.s.clone()));
            self.dirty_at = None;
        }
    }

    /// Pick up changes the Decky overlay (epos-linux --set) wrote while we're open.
    fn reload_external(&mut self) {
        if self.dirty_at.is_some() || self.settings_check.elapsed() < Duration::from_millis(800) {
            return;
        }
        self.settings_check = Instant::now();
        let m = std::fs::metadata(config::path()).and_then(|m| m.modified()).ok();
        if m.is_some() && m != self.settings_mtime {
            self.settings_mtime = m;
            self.s = config::load();
        }
    }

    fn set_band(&mut self, b: usize, db: f32) {
        let db = (db * 2.0).round() / 2.0;
        let db = db.clamp(-dsp::MAX_DB, dsp::MAX_DB);
        if (self.s.eq[b] - db).abs() > 0.01 {
            self.s.eq[b] = db;
            if self.s.preset != "CUSTOM" && !self.matches_preset() {
                self.s.preset = "CUSTOM".into();
            }
            self.be.send(Cmd::Eq(self.s.eq));
            self.changed();
        }
    }

    fn matches_preset(&self) -> bool {
        self.all_presets().iter().any(|p| p.name == self.s.preset && p.gains == self.s.eq)
    }

    fn all_presets(&self) -> Vec<Preset> {
        let mut v = dsp::builtin_presets();
        v.extend(self.s.custom_presets.iter().cloned());
        v
    }

    fn apply_preset(&mut self, p: &Preset) {
        self.s.eq = p.gains;
        self.s.preset = p.name.clone();
        self.be.send(Cmd::Eq(self.s.eq));
        self.changed();
    }

    fn save_preset(&mut self, name: &str) {
        let name = name.trim().to_uppercase();
        if name.is_empty() || name == "CUSTOM" {
            return;
        }
        if dsp::builtin_presets().iter().any(|p| p.name == name) {
            backend::toast(&self.be.status, format!("\"{name}\" is a built-in preset; pick another name"));
            return;
        }
        let p = Preset { name: name.clone(), gains: self.s.eq };
        match self.s.custom_presets.iter_mut().find(|c| c.name == name) {
            Some(c) => *c = p,
            None => self.s.custom_presets.push(p),
        }
        self.s.preset = name;
        self.changed();
        self.popup = Popup::None;
    }

    /// ▶ / ■: start or stop the selected sound; it loops until stopped.
    fn play_pressed(&mut self) {
        let c = self.preview_pick;
        let playing = self.st.preview == Some(c);
        self.st.preview = if playing { None } else { Some(c) };
        self.be.send(Cmd::Preview(if playing { None } else { Some(c) }, self.s.surround));
    }

    fn pick_preview(&mut self, pick: crate::sounds::Clip) {
        if pick == self.preview_pick {
            return;
        }
        self.preview_pick = pick;
        if self.st.preview.is_some() {
            // Switch sources without stopping, like flipping a selector.
            self.st.preview = Some(pick);
            self.be.send(Cmd::Preview(Some(pick), self.s.surround));
        }
    }

    fn set_surround(&mut self, on: bool) {
        if self.s.surround != on {
            self.s.surround = on;
            self.be.send(Cmd::Surround(on));
            if let Some(c) = self.st.preview {
                self.be.send(Cmd::Preview(Some(c), on));
            }
            self.changed();
        }
    }

    fn set_sidetone(&mut self, v: u8) {
        let v = v.min(10);
        if Some(v) != self.s.sidetone {
            self.s.sidetone = Some(v);
            self.be.send(Cmd::Sidetone(v));
            self.changed();
        }
    }

    fn set_noise(&mut self, on: bool) {
        self.s.noise_reduction = Some(on);
        self.be.send(Cmd::NoiseReduction(on));
        self.changed();
    }

    fn set_reverb(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        if (v - self.s.reverb).abs() > 0.001 {
            self.s.reverb = v;
            self.be.send(Cmd::Reverb(v));
            self.changed();
        }
    }

    fn set_power_off(&mut self, m: u8) {
        self.s.auto_power_off = Some(m);
        self.be.send(Cmd::AutoPowerOff(m));
        self.changed();
    }

    fn set_agent(&mut self, on: bool) {
        self.s.autostart = on;
        self.be.send(Cmd::Autostart(on));
        self.changed();
    }

    fn game_volume(&self) -> f32 {
        self.st.game_volume.unwrap_or(1.0)
    }

    fn set_game_volume(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.s.game_volume = v;
        self.st.game_volume = Some(v);
        self.be.send(Cmd::GameVolume(v));
    }

    fn set_boost(&mut self, db: f32) {
        let db = (db.clamp(0.0, 18.0) * 2.0).round() / 2.0;
        if (db - self.s.voice_boost).abs() > 0.01 {
            self.s.voice_boost = db;
            self.be.send(Cmd::VoiceBoost(db));
            self.changed();
        }
    }

    fn open(&mut self, p: Popup) {
        self.popup = p;
        self.popup_frame = self.frame_no;
    }

    // ------------------------------------------------------------ navigation

    fn focus_order(&self) -> Vec<Focus> {
        match self.tab {
            Tab::Audio => {
                let mut v = vec![Focus::Preset, Focus::Save, Focus::Volume];
                v.extend((0..BANDS).map(Focus::Band));
                v.extend([Focus::Mode, Focus::Reverb, Focus::Test]);
                v
            }
            Tab::Mic => vec![Focus::Volume, Focus::Sidetone, Focus::NoiseRed, Focus::MicVol, Focus::MicTest],
            Tab::Settings => vec![Focus::Volume, Focus::Profile, Focus::Access, Focus::Overlay, Focus::PowerOff, Focus::Agent, Focus::Engine],
        }
    }

    fn switch_tab(&mut self, t: Tab) {
        if (t == Tab::Mic) != (self.tab == Tab::Mic) {
            self.be.send(Cmd::MicLive(t == Tab::Mic));
        }
        self.tab = t;
        self.popup = Popup::None;
        self.editing = false;
        self.focus = match t {
            Tab::Audio => Focus::Band(0),
            Tab::Mic => Focus::Sidetone,
            Tab::Settings => Focus::PowerOff,
        };
    }

    /// Move focus to the nearest control in that direction (TV-menu style).
    fn move_focus(&mut self, dir: Nav) {
        let rects = &self.prev_rects;
        let Some(cur_r) = rects.iter().find(|(f, _)| *f == self.focus).map(|(_, r)| *r) else {
            if let Some(f) = self.focus_order().into_iter().find(|f| rects.iter().any(|(g, _)| g == f)) {
                self.focus = f;
            }
            return;
        };
        let best = nearest(rects, self.focus, cur_r, dir);
        if let Some(f) = best {
            self.focus = f;
        }
    }

    fn adjustable(&self, f: Focus) -> bool {
        match f {
            Focus::Band(_) | Focus::Sidetone | Focus::PowerOff | Focus::PreviewPick => true,
            Focus::MicVol => true,
            Focus::Reverb => self.s.surround,
            _ => false,
        }
    }

    /// Directions while a control is grabbed.
    fn edit(&mut self, n: Nav) {
        let d = match n {
            Nav::Up | Nav::Right => 1,
            Nav::Down | Nav::Left => -1,
            _ => 0,
        };
        match (self.focus, n) {
            (Focus::Band(b), Nav::Left) if b > 0 => self.focus = Focus::Band(b - 1),
            (Focus::Band(b), Nav::Right) if b + 1 < BANDS => self.focus = Focus::Band(b + 1),
            (Focus::Band(_), Nav::Left | Nav::Right) => {}
            _ if d != 0 => {
                self.adjust(d);
            }
            _ => {}
        }
    }

    /// Change the focused control's value by one step.
    fn adjust(&mut self, d: i32) -> bool {
        let df = d as f32;
        match self.focus {
            Focus::Band(b) => self.set_band(b, self.s.eq[b] + 0.5 * df),
            Focus::Reverb if self.s.surround => self.set_reverb(self.s.reverb + 0.05 * df),
            Focus::Mode => self.set_surround(d > 0),
            Focus::Sidetone => self.set_sidetone((self.s.sidetone.unwrap_or(0) as i32 + d).clamp(0, 10) as u8),
            Focus::NoiseRed => self.set_noise(d > 0),
            Focus::MicVol => self.set_boost(self.s.voice_boost + 1.0 * df),
            Focus::Agent => self.set_agent(d > 0),
            Focus::PreviewPick => {
                let opts = self.clips.clone();
                let i = opts.iter().position(|o| *o == self.preview_pick).unwrap_or(0) as i32;
                self.pick_preview(opts[(i + d).clamp(0, opts.len() as i32 - 1) as usize]);
            }
            Focus::Volume => self.set_game_volume(self.game_volume() + 0.05 * df),
            Focus::PowerOff => {
                let i = POWER_OFF.iter().position(|m| Some(*m) == self.s.auto_power_off).unwrap_or(0) as i32;
                let j = (i + d).clamp(0, POWER_OFF.len() as i32 - 1) as usize;
                self.set_power_off(POWER_OFF[j]);
            }
            _ => return false,
        }
        true
    }

    fn accept(&mut self) {
        if self.adjustable(self.focus) {
            self.editing = true;
            return;
        }
        match self.focus {
            Focus::Preset => {
                let hi = self.all_presets().iter().position(|p| p.name == self.s.preset).unwrap_or(0);
                self.open(Popup::Presets { hi });
            }
            Focus::Save => self.open(Popup::Save { name: self.suggest_name(), fresh: true }),
            Focus::Volume => self.open(Popup::Volume),
            Focus::Mode => self.set_surround(!self.s.surround),
            Focus::Test => self.play_pressed(),
            Focus::NoiseRed => self.set_noise(!self.s.noise_reduction.unwrap_or(false)),
            Focus::MicTest => self.be.send(Cmd::MicTest),
            Focus::Agent => self.set_agent(!self.s.autostart),
            Focus::Engine => self.be.send(if self.st.engine_system { Cmd::InstallEngine(self.s.clone()) } else { Cmd::InstallSystemEngine(self.s.clone()) }),
            Focus::Profile => self.be.send(Cmd::FixProfile),
            Focus::Access => self.be.send(Cmd::SystemSetup { udev: true, overlay: false }),
            Focus::Overlay => self.be.send(Cmd::SystemSetup { udev: false, overlay: true }),
            Focus::Band(_) | Focus::PowerOff | Focus::Reverb | Focus::Sidetone | Focus::MicVol | Focus::PreviewPick => {}
        }
    }

    fn suggest_name(&self) -> String {
        (1..)
            .map(|n| format!("MY PRESET {n}"))
            .find(|n| !self.s.custom_presets.iter().any(|p| &p.name == n))
            .unwrap()
    }

    fn handle_nav(&mut self, n: Nav) {
        self.show_focus = true;
        match &mut self.popup {
            Popup::Presets { hi } => {
                let count = self.s.custom_presets.len() + dsp::builtin_presets().len();
                match n {
                    Nav::Up | Nav::Left => *hi = hi.saturating_sub(1),
                    Nav::Down | Nav::Right => *hi = (*hi + 1).min(count - 1),
                    Nav::Accept => {
                        let i = *hi;
                        let p = self.all_presets()[i].clone();
                        self.apply_preset(&p);
                        self.popup = Popup::None;
                    }
                    Nav::Back => self.popup = Popup::None,
                    _ => {}
                }
                return;
            }
            Popup::Volume => {
                match n {
                    Nav::Up | Nav::Right => self.set_game_volume(self.game_volume() + 0.05),
                    Nav::Down | Nav::Left => self.set_game_volume(self.game_volume() - 0.05),
                    Nav::Accept | Nav::Back => self.popup = Popup::None,
                    _ => {}
                }
                return;
            }
            Popup::Save { name, .. } => {
                match n {
                    Nav::Accept => {
                        let name = name.clone();
                        self.save_preset(&name);
                    }
                    Nav::Back => self.popup = Popup::None,
                    _ => {}
                }
                return;
            }
            Popup::About => {
                if matches!(n, Nav::Accept | Nav::Back) {
                    self.popup = Popup::None;
                }
                return;
            }
            Popup::None => {}
        }
        if self.editing {
            match n {
                Nav::Accept | Nav::Back => self.editing = false,
                Nav::Reset => {
                    if let Focus::Band(b) = self.focus {
                        self.set_band(b, 0.0)
                    }
                }
                Nav::PrevTab | Nav::NextTab => {}
                _ => self.edit(n),
            }
            return;
        }
        match n {
            Nav::Left | Nav::Right | Nav::Up | Nav::Down => self.move_focus(n),
            Nav::Accept => self.accept(),
            Nav::Back => {}
            Nav::Reset => {
                if let Focus::Band(b) = self.focus {
                    self.set_band(b, 0.0)
                }
            }
            Nav::PrevTab => self.switch_tab(match self.tab {
                Tab::Audio => Tab::Settings,
                Tab::Mic => Tab::Audio,
                Tab::Settings => Tab::Mic,
            }),
            Nav::NextTab => self.switch_tab(match self.tab {
                Tab::Audio => Tab::Mic,
                Tab::Mic => Tab::Settings,
                Tab::Settings => Tab::Audio,
            }),
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) -> Vec<Nav> {
        let typing = matches!(self.popup, Popup::Save { .. });
        ctx.input(|i| {
            let mut v = Vec::new();
            for (k, n) in [
                (Key::ArrowLeft, Nav::Left),
                (Key::ArrowRight, Nav::Right),
                (Key::ArrowUp, Nav::Up),
                (Key::ArrowDown, Nav::Down),
                (Key::Enter, Nav::Accept),
                (Key::Escape, Nav::Back),
            ] {
                if i.key_pressed(k) && !(typing && matches!(n, Nav::Left | Nav::Right)) {
                    v.push(n);
                }
            }
            if !typing {
                for (k, n) in [
                    (Key::Space, Nav::Accept),
                    (Key::Q, Nav::PrevTab),
                    (Key::E, Nav::NextTab),
                    (Key::Tab, Nav::NextTab),
                    (Key::R, Nav::Reset),
                ] {
                    if i.key_pressed(k) {
                        v.push(n);
                    }
                }
            }
            v
        })
    }

    fn focused(&self, f: Focus) -> bool {
        self.show_focus && self.focus == f && self.popup == Popup::None
    }

    /// Record a focusable control's rect; draw the "grabbed" marker on it when editing.
    fn reg(&mut self, p: &Painter, f: Focus, r: Rect, sc: f32) {
        self.rects.push((f, r));
        if self.editing && self.focused(f) {
            let rr = r.expand(10.0 * sc);
            p.rect_stroke(rr, CornerRadius::same((10.0 * sc) as u8), Stroke::new(3.0 * sc, ACCENT), StrokeKind::Outside);
            let horizontal = !matches!(f, Focus::Band(_));
            let (a, b) = if horizontal { ("◀", "▶") } else { ("▲", "▼") };
            let (pa, pb) = if horizontal {
                (pos2(rr.left() - 16.0 * sc, rr.center().y), pos2(rr.right() + 16.0 * sc, rr.center().y))
            } else {
                (pos2(rr.center().x, rr.top() - 14.0 * sc), pos2(rr.center().x, rr.bottom() + 14.0 * sc))
            };
            text(p, pa, a, 12.0 * sc, ACCENT, Align2::CENTER_CENTER);
            text(p, pb, b, 12.0 * sc, ACCENT, Align2::CENTER_CENTER);
        }
    }
}

/// Nearest control from `cur` in direction `dir`. The sideways distance is the gap
/// between the two controls' spans (0 when they overlap), so a narrow switch under a
/// wide slider counts as directly below it.
fn nearest(rects: &[(Focus, Rect)], from: Focus, cur: Rect, dir: Nav) -> Option<Focus> {
    let gap = |a0: f32, a1: f32, b0: f32, b1: f32| (b0 - a1).max(a0 - b1).max(0.0);
    rects
        .iter()
        .filter(|(f, _)| *f != from)
        .filter_map(|(f, r)| {
            let d = r.center() - cur.center();
            let (along, across) = match dir {
                Nav::Right => (d.x, gap(cur.top(), cur.bottom(), r.top(), r.bottom())),
                Nav::Left => (-d.x, gap(cur.top(), cur.bottom(), r.top(), r.bottom())),
                Nav::Down => (d.y, gap(cur.left(), cur.right(), r.left(), r.right())),
                Nav::Up => (-d.y, gap(cur.left(), cur.right(), r.left(), r.right())),
                _ => return None,
            };
            (along > 4.0).then(|| (along + 3.0 * across, *f))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

// ------------------------------------------------------------ drawing helpers

fn uid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(salt)
}

fn text(p: &Painter, pos: Pos2, s: &str, size: f32, c: Color32, a: Align2) -> Rect {
    p.text(pos, a, s, FontId::proportional(size), c)
}

fn text_width(p: &Painter, s: &str, size: f32) -> f32 {
    p.layout_no_wrap(s.to_string(), FontId::proportional(size), TEXT).size().x
}

fn focus_ring(p: &Painter, r: Rect, sc: f32) {
    p.rect_stroke(r.expand(6.0 * sc), CornerRadius::same((8.0 * sc) as u8), Stroke::new(1.5 * sc, ACCENT), StrokeKind::Outside);
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let n = 32;
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        c + vec2(a.cos(), a.sin()) * r
    }).collect()
}

fn gradient(p: &Painter, r: Rect) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), BG_TL);
    m.colored_vertex(r.right_top(), BG_TR);
    m.colored_vertex(r.left_bottom(), BG_BL);
    m.colored_vertex(r.right_bottom(), BG_BR);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 3, 2);
    p.add(Shape::mesh(m));
}

fn icon_headphones(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.09;
    p.add(Shape::line(arc(c + vec2(0.0, 0.08 * s), 0.40 * s, PI * 1.02, PI * 1.98), Stroke::new(w, col)));
    for dx in [-1.0, 1.0] {
        let cup = Rect::from_center_size(c + vec2(dx * 0.37 * s, 0.22 * s), vec2(0.17 * s, 0.36 * s));
        p.rect_filled(cup, CornerRadius::same((0.06 * s) as u8), col);
    }
}

fn icon_mic(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let body = Rect::from_center_size(c + vec2(-0.16 * s, -0.08 * s), vec2(0.20 * s, 0.46 * s));
    p.rect_filled(body, CornerRadius::same((0.10 * s) as u8), col);
    p.add(Shape::line(arc(c + vec2(-0.16 * s, 0.0), 0.2 * s, 0.1 * PI, 0.9 * PI), Stroke::new(0.06 * s, col)));
    p.line_segment([c + vec2(-0.16 * s, 0.2 * s), c + vec2(-0.16 * s, 0.38 * s)], Stroke::new(0.06 * s, col));
    for (i, r) in [0.18, 0.32].iter().enumerate() {
        let st = Stroke::new(0.06 * s, col.gamma_multiply(1.0 - 0.25 * i as f32));
        p.add(Shape::line(arc(c + vec2(0.02 * s, -0.08 * s), r * s, -0.28 * PI, 0.28 * PI), st));
    }
}

fn icon_gear(p: &Painter, c: Pos2, s: f32, col: Color32, hole: Color32) {
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let d = vec2(a.cos(), a.sin());
        p.line_segment([c + d * 0.26 * s, c + d * 0.44 * s], Stroke::new(0.16 * s, col));
    }
    p.circle_filled(c, 0.32 * s, col);
    p.circle_filled(c, 0.13 * s, hole);
}

fn icon_play(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(-0.3 * s, -0.36 * s), c + vec2(0.4 * s, 0.0), c + vec2(-0.3 * s, 0.36 * s)], col, Stroke::NONE));
}

fn icon_chevron(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(-0.5 * s, -0.25 * s), c + vec2(0.5 * s, -0.25 * s), c + vec2(0.0, 0.3 * s)], col, Stroke::NONE));
}

fn icon_plus_box(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(0.1 * s, col);
    p.rect_stroke(Rect::from_center_size(c, Vec2::splat(s)), CornerRadius::same((0.25 * s) as u8), st, StrokeKind::Middle);
    p.line_segment([c - vec2(0.25 * s, 0.0), c + vec2(0.25 * s, 0.0)], st);
    p.line_segment([c - vec2(0.0, 0.25 * s), c + vec2(0.0, 0.25 * s)], st);
}

fn icon_menu(p: &Painter, c: Pos2, s: f32, col: Color32) {
    for (i, (dx, w)) in [(0.1, 0.8), (-0.05, 0.9), (0.1, 0.8), (0.0, 0.7)].iter().enumerate() {
        let y = c.y - 0.42 * s + i as f32 * 0.28 * s;
        let r = Rect::from_center_size(pos2(c.x + dx * s, y), vec2(w * s, 0.16 * s));
        p.rect_filled(r, CornerRadius::same((0.08 * s) as u8), col.gamma_multiply(0.55 + 0.15 * i as f32));
    }
}

/// Horizontal slider. Returns the new value when the user changed it.
#[allow(clippy::too_many_arguments)]
fn slider(ui: &Ui, id: &str, r: Rect, v: f32, lo: f32, hi: f32, enabled: bool, focused: bool, sc: f32) -> Option<f32> {
    let p = ui.painter();
    let y = r.center().y;
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let kx = r.left() + t * r.width();
    p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(2.0 * sc, FAINT));
    if enabled {
        p.line_segment([pos2(r.left(), y), pos2(kx, y)], Stroke::new(2.0 * sc, ACCENT));
    }
    let resp = ui.interact(r.expand2(vec2(10.0 * sc, 14.0 * sc)), uid(id), if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let big = resp.hovered() || resp.dragged() || focused;
    p.circle_filled(pos2(kx, y), if big { 8.0 } else { 6.5 } * sc, if enabled { TEXT } else { FAINT });
    if focused {
        focus_ring(p, r, sc);
    }
    if enabled
        && (resp.dragged() || resp.clicked())
        && let Some(pp) = resp.interact_pointer_pos()
    {
        let nt = ((pp.x - r.left()) / r.width()).clamp(0.0, 1.0);
        return Some(lo + nt * (hi - lo));
    }
    None
}

/// Segmented buttons like MODE [2.0][7.1]. Returns the clicked index.
fn segmented(ui: &Ui, id: &str, r: Rect, labels: &[&str], sel: usize, focused: bool, sc: f32) -> Option<usize> {
    let p = ui.painter();
    let w = r.width() / labels.len() as f32;
    let mut out = None;
    for (i, l) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w, r.height()));
        let resp = ui.interact(cell, uid((id, i)), Sense::click());
        let on = i == sel;
        p.rect_filled(cell, 0.0, CELL);
        let stroke = if on { Stroke::new(1.5 * sc, ACCENT) } else { Stroke::new(1.0 * sc, if resp.hovered() { DIM } else { LINE }) };
        p.rect_stroke(cell.shrink(0.5), 0.0, stroke, StrokeKind::Inside);
        text(p, cell.center(), l, 15.0 * sc, if on { ACCENT } else { TEXT }, Align2::CENTER_CENTER);
        if resp.clicked() {
            out = Some(i);
        }
    }
    if focused {
        focus_ring(p, r, sc);
    }
    out
}

fn toggle(ui: &Ui, id: &str, r: Rect, on: bool, focused: bool, sc: f32) -> bool {
    let p = ui.painter();
    let resp = ui.interact(r, uid(id), Sense::click());
    let rad = (r.height() / 2.0) as u8;
    p.rect_filled(r, CornerRadius::same(rad), if on { ACCENT.gamma_multiply(0.85) } else { FAINT });
    let kx = if on { r.right() - r.height() / 2.0 } else { r.left() + r.height() / 2.0 };
    p.circle_filled(pos2(kx, r.center().y), r.height() / 2.0 - 3.0 * sc, TEXT);
    if focused {
        focus_ring(p, r, sc);
    }
    resp.clicked()
}

enum Btn<'a> {
    Play,
    Stop,
    Text(&'a str),
}

fn button(ui: &Ui, id: &str, r: Rect, content: Btn, focused: bool, sc: f32) -> bool {
    let p = ui.painter();
    let resp = ui.interact(r, uid(id), Sense::click());
    let col = if resp.hovered() || focused { ACCENT } else { TEXT };
    p.rect_stroke(r, CornerRadius::same((r.height() * 0.42) as u8), Stroke::new(1.3 * sc, col), StrokeKind::Inside);
    match content {
        Btn::Play => icon_play(p, r.center(), 18.0 * sc, col),
        Btn::Stop => {
            p.rect_filled(Rect::from_center_size(r.center(), Vec2::splat(14.0 * sc)), CornerRadius::same(2), col);
        }
        Btn::Text(t) => {
            text(p, r.center(), t, 14.0 * sc, col, Align2::CENTER_CENTER);
        }
    }
    resp.clicked()
}

fn label_pair(p: &Painter, pos: Pos2, title: &str, sub: &str, sc: f32) {
    text(p, pos, title, 17.0 * sc, TEXT, Align2::LEFT_BOTTOM);
    text(p, pos + vec2(0.0, 3.0 * sc), sub, 11.0 * sc, DIM, Align2::LEFT_TOP);
}

// ------------------------------------------------------------ the frame

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame_no += 1;
        self.st = self.be.snapshot();

        // Input: keyboard + controller; mouse movement hides the focus ring.
        self.prev_rects = std::mem::take(&mut self.rects);
        let mut navs = self.keyboard(&ctx);
        navs.extend(self.pad.poll());
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        if ptr.is_some() && ptr != self.last_pointer && self.last_pointer.is_some() {
            self.show_focus = false;
            self.editing = false;
        }
        self.last_pointer = ptr;
        for n in navs {
            self.handle_nav(n);
        }

        let r = ui.max_rect();
        let sc = (r.width() / 1280.0).min(r.height() / 760.0).clamp(0.6, 3.0);
        let p = ui.painter().clone();
        gradient(&p, r);

        let top = Rect::from_min_max(r.min, pos2(r.right(), r.top() + 90.0 * sc));
        let nav = Rect::from_min_max(pos2(r.left(), r.bottom() - 92.0 * sc), r.max);
        let body = Rect::from_min_max(pos2(r.left(), top.bottom()), pos2(r.right(), nav.top()));

        // Window drag on the top bar background (added first, so widgets on top win).
        let drag = ui.interact(top, uid("drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
        }

        self.top_bar(ui, &p, top, sc);
        match self.tab {
            Tab::Audio => self.audio_tab(ui, &p, body, sc),
            Tab::Mic => self.mic_tab(ui, &p, body, sc),
            Tab::Settings => self.settings_tab(ui, &p, body, sc),
        }
        self.nav_bar(ui, &p, nav, sc);
        self.toast(&p, nav, sc);
        self.popups(&ctx, top, sc);

        self.dev_screenshot(&ctx);
        self.flush(false);
        self.reload_external();
        let busy = self.st.busy.is_some();
        ctx.request_repaint_after(Duration::from_millis(if self.pad.connected() || busy { 16 } else { 400 }));
    }

    fn on_exit(&mut self) {
        self.be.send(Cmd::MicLive(false));
        self.be.send(Cmd::Preview(None, false));
        self.flush(true);
    }
}

impl App {
    /// Dev aid: GSP_SCREENSHOT=out.png [GSP_TAB=mic|settings] [GSP_POPUP=presets|volume|save|about]
    /// [GSP_FOCUS=1] saves the window to a PNG and quits.
    fn dev_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = std::env::var_os("GSP_SCREENSHOT") else { return };
        if self.frame_no == 1 {
            match std::env::var("GSP_TAB").as_deref() {
                Ok("mic") => self.switch_tab(Tab::Mic),
                Ok("settings") => self.switch_tab(Tab::Settings),
                _ => {}
            }
            if std::env::var_os("GSP_FOCUS").is_some() {
                self.show_focus = true;
                self.editing = std::env::var_os("GSP_EDIT").is_some();
                if self.tab == Tab::Audio {
                    self.focus = Focus::Band(6);
                    self.s.eq = [2.0, 1.5, 0.0, -1.0, -1.0, 0.0, 1.5, 3.0, 2.5, 1.0];
                    self.s.preset = "GAME".into();
                }
            }
            self.popup = match std::env::var("GSP_POPUP").as_deref() {
                Ok("presets") => Popup::Presets { hi: 1 },
                Ok("volume") => Popup::Volume,
                Ok("save") => Popup::Save { name: "MY PRESET 1".into(), fresh: false },
                Ok("about") => Popup::About,
                _ => Popup::None,
            };
            self.popup_frame = u64::MAX / 2;
        }
        if self.frame_no == 15 {
            let out = path.clone();
            let c2 = ctx.clone();
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                let _ = std::fs::write(&out, crate::png::encode_rgba(img.resolution()[0] as u32, img.resolution()[1] as u32, &rgba));
                c2.send_viewport_cmd(ViewportCommand::Close);
            })));
        }
        ctx.request_repaint();
    }

    fn top_bar(&mut self, ui: &Ui, p: &Painter, top: Rect, sc: f32) {
        let y = top.center().y;
        // Wordmark + device.
        let wm = text(p, pos2(top.left() + 38.0 * sc, y - 4.0 * sc), "epos-linux", 28.0 * sc, TEXT, Align2::LEFT_CENTER);
        text(p, pos2(top.left() + 40.0 * sc, y + 18.0 * sc), "UNOFFICIAL", 10.0 * sc, DIM, Align2::LEFT_CENTER);
        let dev_x = wm.right() + 60.0 * sc;
        text(p, pos2(dev_x, y - 8.0 * sc), "EPOS GSP 670", 15.0 * sc, TEXT, Align2::LEFT_CENTER);
        let (dot, status) = match (self.st.hid, self.st.game_sink) {
            (_, _) if self.st.mock && std::env::var_os("GSP_DEMO").is_none() => (ACCENT, "SIMULATED HEADSET (DEV BUILD)".to_string()),
            (Hid::Ready, true) => (ACCENT, format!("CONNECTED · {}", self.st.device_name.as_deref().unwrap_or("GSA 70"))),
            (Hid::NoPermission, true) => (Color32::from_rgb(0xe0, 0xb0, 0x50), "AUDIO OK · NO CONTROL ACCESS (UDEV RULE)".into()),
            (_, true) => (ACCENT, "AUDIO CONNECTED".into()),
            (_, false) => (DIM, "DONGLE NOT FOUND".into()),
        };
        p.circle_filled(pos2(dev_x + 4.0 * sc, y + 13.0 * sc), 3.5 * sc, dot);
        text(p, pos2(dev_x + 14.0 * sc, y + 13.0 * sc), &status, 11.0 * sc, DIM, Align2::LEFT_CENTER);

        // Right side: [PRESET ▾] [+] [VOLUME ▾]  —  ×
        let mut x = top.right() - 40.0 * sc;
        let close = Rect::from_center_size(pos2(x, y), Vec2::splat(30.0 * sc));
        let rc = ui.interact(close, uid("close"), Sense::click());
        let cc = if rc.hovered() { ACCENT } else { TEXT };
        let st = Stroke::new(1.6 * sc, cc);
        p.line_segment([close.center() + vec2(-9.0, -9.0) * sc, close.center() + vec2(9.0, 9.0) * sc], st);
        p.line_segment([close.center() + vec2(-9.0, 9.0) * sc, close.center() + vec2(9.0, -9.0) * sc], st);
        if rc.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        x -= 44.0 * sc;
        let min = Rect::from_center_size(pos2(x, y), Vec2::splat(30.0 * sc));
        let rm = ui.interact(min, uid("min"), Sense::click());
        p.line_segment([min.center() + vec2(-9.0, 0.0) * sc, min.center() + vec2(9.0, 0.0) * sc], Stroke::new(1.6 * sc, if rm.hovered() { ACCENT } else { TEXT }));
        if rm.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        x -= 70.0 * sc;

        let vol_w = text_width(p, "VOLUME", 15.0 * sc) + 24.0 * sc;
        let vol = Rect::from_min_size(pos2(x - vol_w, y - 15.0 * sc), vec2(vol_w, 30.0 * sc));
        self.reg(p, Focus::Volume, vol, sc);
        if self.dropdown(ui, p, "vol", vol, "VOLUME", Focus::Volume, sc).clicked() {
            self.focus = Focus::Volume;
            self.open(Popup::Volume);
        }
        x = vol.left() - 70.0 * sc;

        if self.tab == Tab::Audio {
            let plus = Rect::from_center_size(pos2(x, y), Vec2::splat(30.0 * sc));
            self.reg(p, Focus::Save, plus, sc);
            let rp = ui.interact(plus, uid("save"), Sense::click());
            icon_plus_box(p, plus.center(), 15.0 * sc, if rp.hovered() || self.focused(Focus::Save) { ACCENT } else { ACCENT.gamma_multiply(0.8) });
            if self.focused(Focus::Save) {
                focus_ring(p, plus, sc);
            }
            if rp.clicked() {
                self.open(Popup::Save { name: self.suggest_name(), fresh: true });
            }
            x = plus.left() - 40.0 * sc;
            let label = self.s.preset.clone();
            let pw = text_width(p, &label, 15.0 * sc) + 24.0 * sc;
            let pr = Rect::from_min_size(pos2(x - pw, y - 15.0 * sc), vec2(pw, 30.0 * sc));
            self.reg(p, Focus::Preset, pr, sc);
            if self.dropdown(ui, p, "preset", pr, &label, Focus::Preset, sc).clicked() {
                let hi = self.all_presets().iter().position(|q| q.name == self.s.preset).unwrap_or(0);
                self.open(Popup::Presets { hi });
            }
        }
    }

    fn dropdown(&self, ui: &Ui, p: &Painter, id: &str, r: Rect, label: &str, f: Focus, sc: f32) -> Response {
        let resp = ui.interact(r, uid(id), Sense::click());
        let col = if resp.hovered() { ACCENT } else { TEXT };
        text(p, pos2(r.left(), r.center().y), label, 15.0 * sc, col, Align2::LEFT_CENTER);
        icon_chevron(p, pos2(r.right() - 6.0 * sc, r.center().y), 10.0 * sc, col);
        if self.focused(f) {
            focus_ring(p, r, sc);
        }
        resp
    }

    fn audio_tab(&mut self, ui: &Ui, p: &Painter, body: Rect, sc: f32) {
        let plot = Rect::from_min_max(
            pos2(body.left() + 150.0 * sc, body.top() + 60.0 * sc),
            pos2(body.right() - 150.0 * sc, body.top() + body.height() * 0.62),
        );
        let x_of = |f: f32| plot.left() + (f / dsp::FREQS[0]).log2() / (dsp::FREQS[BANDS - 1] / dsp::FREQS[0]).log2() * plot.width();
        let y_of = |db: f32| plot.center().y - db / dsp::MAX_DB * plot.height() / 2.0;

        for db in [12.0f32, 6.0, 0.0, -6.0, -12.0] {
            let lbl = if db < 0.0 { format!("-{:02}", -db as i32) } else { format!("{:02}", db as i32) };
            text(p, pos2(body.left() + 62.0 * sc, y_of(db)), &lbl, 14.0 * sc, TEXT, Align2::LEFT_CENTER);
        }
        for (b, f) in dsp::FREQS.iter().enumerate() {
            let x = x_of(*f);
            let mut yy = plot.top();
            while yy <= plot.bottom() {
                p.circle_filled(pos2(x, yy), 1.1 * sc, FAINT);
                yy += 14.0 * sc;
            }
            text(p, pos2(x, plot.bottom() + 42.0 * sc), dsp::LABELS[b], 14.0 * sc, TEXT, Align2::CENTER_CENTER);
        }

        // Response curve (computed from the real filters).
        let (lo, hi) = (body.left() + 115.0 * sc, body.right() - 115.0 * sc);
        let filters = dsp::solve(&self.s.eq);
        let pts: Vec<Pos2> = (0..=240)
            .map(|i| {
                let f = 18.0 * (22000.0f32 / 18.0).powf(i as f32 / 240.0);
                let db = dsp::response_db(&filters, f).clamp(-dsp::MAX_DB - 1.5, dsp::MAX_DB + 1.5);
                pos2(x_of(f), y_of(db))
            })
            .filter(|q| q.x >= lo && q.x <= hi)
            .collect();
        p.add(Shape::line(pts, Stroke::new(2.0 * sc, ACCENT)));

        // Points.
        let col_w = plot.width() / (BANDS - 1) as f32;
        let mut hovered_band = None;
        for b in 0..BANDS {
            let x = x_of(dsp::FREQS[b]);
            let hit = Rect::from_center_size(pos2(x, plot.center().y), vec2(col_w * 0.9, plot.height() + 40.0 * sc));
            let resp = ui.interact(hit, uid(("band", b)), Sense::click_and_drag());
            if resp.drag_started() || resp.clicked() {
                self.active_band = Some(b);
                self.focus = Focus::Band(b);
            }
            if (resp.dragged() || resp.clicked())
                && let Some(pp) = resp.interact_pointer_pos()
            {
                self.set_band(b, (plot.center().y - pp.y) / (plot.height() / 2.0) * dsp::MAX_DB);
            }
            if resp.double_clicked() {
                self.set_band(b, 0.0);
            }
            if resp.drag_stopped() {
                self.active_band = None;
            }
            if resp.hovered() {
                hovered_band = Some(b);
            }
            let c = pos2(x, y_of(self.s.eq[b]));
            self.reg(p, Focus::Band(b), Rect::from_center_size(c, Vec2::splat(22.0 * sc)), sc);
            let hot = resp.dragged() || resp.hovered() || self.focused(Focus::Band(b));
            if hot {
                p.circle_stroke(c, 10.0 * sc, Stroke::new(1.5 * sc, ACCENT));
            }
            p.circle_filled(c, if hot { 6.5 } else { 5.0 } * sc, TEXT);
            if resp.dragged() || self.focused(Focus::Band(b)) || hovered_band == Some(b) {
                let g = self.s.eq[b];
                let s = if g > 0.0 { format!("+{g:.1} dB") } else { format!("{g:.1} dB") };
                let lift = if self.editing && self.focused(Focus::Band(b)) { 40.0 } else { 22.0 };
                text(p, c - vec2(0.0, lift * sc), &s, 13.0 * sc, ACCENT, Align2::CENTER_BOTTOM);
            }
        }

        // Bottom controls.
        let base = body.bottom() - 40.0 * sc;
        let left = body.left() + 130.0 * sc;
        label_pair(p, pos2(left, base - 88.0 * sc), "SURROUND", "VIRTUAL 7.1 · GSX", sc);
        text(p, pos2(left, base - 22.0 * sc), "MODE", 15.0 * sc, TEXT, Align2::LEFT_CENTER);
        let seg = Rect::from_min_size(pos2(left + 80.0 * sc, base - 48.0 * sc), vec2(184.0 * sc, 52.0 * sc));
        self.reg(p, Focus::Mode, seg, sc);
        if let Some(i) = segmented(ui, "mode", seg, &["2.0", "7.1"], self.s.surround as usize, self.focused(Focus::Mode), sc) {
            self.focus = Focus::Mode;
            self.set_surround(i == 1);
        }
        let rv_x = seg.right() + 50.0 * sc;
        text(p, pos2(rv_x, base - 22.0 * sc), "REVERB", 14.0 * sc, if self.s.surround { TEXT } else { FAINT }, Align2::LEFT_CENTER);
        let rv = Rect::from_min_size(pos2(rv_x + 80.0 * sc, base - 32.0 * sc), vec2(170.0 * sc, 20.0 * sc));
        self.reg(p, Focus::Reverb, rv, sc);
        if let Some(v) = slider(ui, "reverb", rv, self.s.reverb, 0.0, 1.0, self.s.surround, self.focused(Focus::Reverb), sc) {
            self.focus = Focus::Reverb;
            self.set_reverb(v);
        }

        let right = body.right() - 510.0 * sc;
        let sub: String = match self.preview_pick {
            crate::sounds::Clip::Noise if self.s.surround => "NOISE · 7.1 WALK-AROUND · LOOPS UNTIL STOPPED".into(),
            crate::sounds::Clip::Noise => "NOISE · LEFT · RIGHT · BOTH · LOOPS UNTIL STOPPED".into(),
            c => match c.user_file().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_uppercase())) {
                Some(n) => format!("YOUR FILE · {n} · LOOPS UNTIL STOPPED"),
                None => "LOOPS THROUGH YOUR EQ · CHANGES ARE LIVE".into(),
            },
        };
        label_pair(p, pos2(right, base - 88.0 * sc), "SOUND TEST", &sub, sc);
        if self.clips_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.clips = crate::sounds::Clip::available();
            self.clips_at = Some(Instant::now());
            if !self.clips.contains(&self.preview_pick) {
                self.preview_pick = crate::sounds::Clip::Noise;
            }
        }
        let n = self.clips.len() as f32;
        let pick = Rect::from_min_size(pos2(right + (4.0 - n) * 75.0 * sc, base - 48.0 * sc), vec2(75.0 * n * sc, 52.0 * sc));
        self.reg(p, Focus::PreviewPick, pick, sc);
        let opts = self.clips.clone();
        let sel = opts.iter().position(|o| *o == self.preview_pick).unwrap_or(0);
        let labels: Vec<&str> = opts.iter().map(|c| c.label()).collect();
        if let Some(i) = segmented(ui, "preview", pick, &labels, sel, self.focused(Focus::PreviewPick), sc) {
            self.focus = Focus::PreviewPick;
            self.pick_preview(opts[i]);
        }
        let play = Rect::from_min_size(pos2(pick.right() + 24.0 * sc, base - 48.0 * sc), vec2(110.0 * sc, 52.0 * sc));
        self.reg(p, Focus::Test, play, sc);
        let playing = self.st.preview == Some(self.preview_pick);
        if button(ui, "test", play, if playing { Btn::Stop } else { Btn::Play }, self.focused(Focus::Test), sc) {
            self.focus = Focus::Test;
            self.play_pressed();
        }

        if !self.st.engine_running && !self.st.mock {
            self.engine_banner(ui, p, plot, sc);
        }
    }

    fn engine_banner(&mut self, ui: &Ui, p: &Painter, plot: Rect, sc: f32) {
        let r = Rect::from_center_size(plot.center(), vec2(620.0 * sc, 170.0 * sc));
        p.rect_filled(r, CornerRadius::same((10.0 * sc) as u8), PANEL.gamma_multiply(0.97));
        p.rect_stroke(r, CornerRadius::same((10.0 * sc) as u8), Stroke::new(1.0, LINE), StrokeKind::Inside);
        text(p, r.center_top() + vec2(0.0, 32.0 * sc), "AUDIO ENGINE NOT SET UP", 18.0 * sc, TEXT, Align2::CENTER_CENTER);
        text(p, r.center_top() + vec2(0.0, 62.0 * sc), "EQ and virtual 7.1 run in PipeWire. One-time setup: downloads the GSX", 13.0 * sc, DIM, Align2::CENTER_CENTER);
        text(p, r.center_top() + vec2(0.0, 82.0 * sc), "surround filter and restarts audio for a second.", 13.0 * sc, DIM, Align2::CENTER_CENTER);
        let b = Rect::from_center_size(r.center_bottom() - vec2(0.0, 36.0 * sc), vec2(160.0 * sc, 42.0 * sc));
        let label = if self.st.busy.is_some() { "WORKING…" } else { "SET UP" };
        if button(ui, "engine-banner", b, Btn::Text(label), false, sc) && self.st.busy.is_none() {
            self.be.send(Cmd::InstallEngine(self.s.clone()));
        }
    }

    fn mic_tab(&mut self, ui: &Ui, p: &Painter, body: Rect, sc: f32) {
        let col = Rect::from_center_size(body.center(), vec2(820.0 * sc, body.height() - 60.0 * sc));
        label_pair(p, pos2(col.left(), col.top() + 40.0 * sc), "MICROPHONE", "HEADSET MIC SETTINGS", sc);
        if self.st.mic_live {
            let c = pos2(col.right() - 150.0 * sc, col.top() + 32.0 * sc);
            p.circle_filled(c, 5.0 * sc, Color32::from_rgb(0xe0, 0x50, 0x50));
            text(p, c + vec2(14.0 * sc, 0.0), "MIC LIVE", 13.0 * sc, TEXT, Align2::LEFT_CENTER);
            text(p, c + vec2(14.0 * sc, 18.0 * sc), "sidetone audible", 11.0 * sc, DIM, Align2::LEFT_CENTER);
        }
        let row = |i: usize| col.top() + 120.0 * sc + i as f32 * 92.0 * sc;
        let ctl_x = col.left() + 420.0 * sc;

        label_pair(p, pos2(col.left(), row(0)), "SIDETONE", "HEAR YOUR OWN VOICE", sc);
        let sr = Rect::from_min_size(pos2(ctl_x, row(0) - 16.0 * sc), vec2(300.0 * sc, 20.0 * sc));
        self.reg(p, Focus::Sidetone, sr, sc);
        if let Some(v) = slider(ui, "sidetone", sr, self.s.sidetone.unwrap_or(0) as f32, 0.0, 10.0, true, self.focused(Focus::Sidetone), sc) {
            self.focus = Focus::Sidetone;
            self.set_sidetone(v.round() as u8);
        }
        text(p, pos2(sr.right() + 28.0 * sc, sr.center().y), &self.s.sidetone.map(|v| v.to_string()).unwrap_or("—".into()), 15.0 * sc, TEXT, Align2::LEFT_CENTER);

        label_pair(p, pos2(col.left(), row(1)), "NOISE REDUCTION", "AI NOISE SUPPRESSION (RNNOISE)", sc);
        let tr = Rect::from_min_size(pos2(ctl_x, row(1) - 22.0 * sc), vec2(56.0 * sc, 30.0 * sc));
        self.reg(p, Focus::NoiseRed, tr, sc);
        if toggle(ui, "noise", tr, self.s.noise_reduction.unwrap_or(false), self.focused(Focus::NoiseRed), sc) {
            self.focus = Focus::NoiseRed;
            self.set_noise(!self.s.noise_reduction.unwrap_or(false));
        }

        label_pair(p, pos2(col.left(), row(2)), "VOICE BOOST", "LOUDER VOICE, NO CLIPPING", sc);
        let mv = self.s.voice_boost;
        let mr = Rect::from_min_size(pos2(ctl_x, row(2) - 16.0 * sc), vec2(300.0 * sc, 20.0 * sc));
        self.reg(p, Focus::MicVol, mr, sc);
        if let Some(v) = slider(ui, "micvol", mr, mv, 0.0, 18.0, true, self.focused(Focus::MicVol), sc) {
            self.focus = Focus::MicVol;
            self.set_boost(v);
        }
        text(p, pos2(mr.right() + 28.0 * sc, mr.center().y), &format!("+{mv:.0} dB"), 15.0 * sc, TEXT, Align2::LEFT_CENTER);

        label_pair(p, pos2(col.left(), row(3)), "MIC TEST", "RECORD 4 SECONDS, THEN PLAY IT BACK", sc);
        let br = Rect::from_min_size(pos2(ctl_x, row(3) - 34.0 * sc), vec2(118.0 * sc, 52.0 * sc));
        self.reg(p, Focus::MicTest, br, sc);
        if button(ui, "mictest", br, Btn::Play, self.focused(Focus::MicTest), sc) && self.st.busy.is_none() {
            self.focus = Focus::MicTest;
            self.be.send(Cmd::MicTest);
        }
    }

    fn settings_tab(&mut self, ui: &Ui, p: &Painter, body: Rect, sc: f32) {
        let l = body.left() + 130.0 * sc;
        let r = body.center().x + 40.0 * sc;
        let top = body.top() + 70.0 * sc;
        label_pair(p, pos2(l, top), "DEVICE", "GSA 70 DONGLE · GSP 670 HEADSET", sc);
        let none = "—".to_string();
        let status = match (self.st.hid, self.st.game_sink) {
            (Hid::Ready, _) => "CONNECTED",
            (Hid::NoPermission, _) => "NO CONTROL ACCESS (UDEV RULE MISSING)",
            (Hid::NotFound, true) => "AUDIO ONLY",
            (Hid::NotFound, false) => "NOT FOUND",
        };
        let rows = [
            ("STATUS", status.to_string()),
            ("NAME", self.st.device_name.clone().unwrap_or(none.clone())),
            ("FIRMWARE", self.st.firmware.clone().unwrap_or(none.clone())),
            ("SERIAL", self.st.serial.clone().unwrap_or(none.clone())),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = top + 60.0 * sc + i as f32 * 40.0 * sc;
            text(p, pos2(l, y), k, 13.0 * sc, DIM, Align2::LEFT_CENTER);
            text(p, pos2(l + 140.0 * sc, y), v, 15.0 * sc, TEXT, Align2::LEFT_CENTER);
        }
        let y = top + 60.0 * sc + 4.0 * 40.0 * sc;
        text(p, pos2(l, y), "HEADSET MODE", 13.0 * sc, DIM, Align2::LEFT_CENTER);
        let (mode, ok) = match self.st.profile.as_deref() {
            Some("output:stereo-game+input:mono-chat") => ("GAME + MIC", true),
            Some("output:stereo-game") => ("GAME ONLY (NO MIC)", true),
            Some(_) => ("GAME + CHAT (GAME MAY BE SILENT)", false),
            None => ("—", true),
        };
        text(p, pos2(l + 140.0 * sc, y), mode, 15.0 * sc, if ok { TEXT } else { Color32::from_rgb(0xe0, 0xb0, 0x50) }, Align2::LEFT_CENTER);
        let fix = Rect::from_min_size(pos2(l + 140.0 * sc, y + 22.0 * sc), vec2(190.0 * sc, 38.0 * sc));
        if !ok {
            self.reg(p, Focus::Profile, fix, sc);
        }
        if !ok && button(ui, "fix", fix, Btn::Text("SET GAME + MIC"), self.focused(Focus::Profile), sc) {
            self.focus = Focus::Profile;
            self.be.send(Cmd::FixProfile);
        }

        // Install steps that need the admin password once (not shown in the simulated build).
        let busy = self.st.busy.is_some();
        let rows: [(&str, Focus, bool, &str, &str, bool); 2] = [
            ("HEADSET ACCESS", Focus::Access, self.st.udev_ok, "ENABLED", "ENABLE", true),
            (
                "STEAM OVERLAY",
                Focus::Overlay,
                self.st.overlay_installed,
                "INSTALLED (DECKY)",
                if self.st.decky_present { "INSTALL" } else { "NEEDS DECKY LOADER" },
                self.st.decky_present,
            ),
        ];
        for (i, (label, f, ok, ok_text, btn_text, can)) in rows.into_iter().enumerate() {
            let y = top + 330.0 * sc + i as f32 * 64.0 * sc;
            text(p, pos2(l, y), label, 13.0 * sc, DIM, Align2::LEFT_CENTER);
            if ok || !can {
                text(p, pos2(l + 140.0 * sc, y), if ok { ok_text } else { btn_text }, 15.0 * sc, if ok { TEXT } else { DIM }, Align2::LEFT_CENTER);
            } else {
                let r = Rect::from_min_size(pos2(l + 140.0 * sc, y - 19.0 * sc), vec2(150.0 * sc, 38.0 * sc));
                self.reg(p, f, r, sc);
                if button(ui, label, r, Btn::Text(if busy { "WORKING…" } else { btn_text }), self.focused(f), sc) && !busy {
                    self.focus = f;
                    let (udev, overlay) = (f == Focus::Access, f == Focus::Overlay);
                    self.be.send(Cmd::SystemSetup { udev, overlay });
                }
            }
        }

        label_pair(p, pos2(r, top), "SYSTEM", "HEADSET + AUDIO ENGINE", sc);
        text(p, pos2(r, top + 60.0 * sc), "AUTO POWER-OFF (MIN)", 13.0 * sc, DIM, Align2::LEFT_CENTER);
        let labels: Vec<String> = POWER_OFF.iter().map(|m| if *m == 0 { "NEVER".into() } else { m.to_string() }).collect();
        let lr: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let sel = POWER_OFF.iter().position(|m| Some(*m) == self.s.auto_power_off).unwrap_or(usize::MAX);
        let seg = Rect::from_min_size(pos2(r, top + 80.0 * sc), vec2(380.0 * sc, 44.0 * sc));
        self.reg(p, Focus::PowerOff, seg, sc);
        if let Some(i) = segmented(ui, "poweroff", seg, &lr, sel, self.focused(Focus::PowerOff), sc) {
            self.focus = Focus::PowerOff;
            self.set_power_off(POWER_OFF[i]);
        }

        text(p, pos2(r, top + 160.0 * sc), "BACKGROUND AGENT", 13.0 * sc, DIM, Align2::LEFT_CENTER);
        text(p, pos2(r, top + 180.0 * sc), "restores audio after resets and re-applies headset settings on reconnect", 11.0 * sc, FAINT, Align2::LEFT_CENTER);
        let tr = Rect::from_min_size(pos2(r + 320.0 * sc, top + 146.0 * sc), vec2(56.0 * sc, 30.0 * sc));
        self.reg(p, Focus::Agent, tr, sc);
        if toggle(ui, "agent", tr, self.st.agent_enabled, self.focused(Focus::Agent), sc) {
            self.focus = Focus::Agent;
            self.set_agent(!self.st.agent_enabled);
        }

        text(p, pos2(r, top + 230.0 * sc), "AUDIO ENGINE", 13.0 * sc, DIM, Align2::LEFT_CENTER);
        let eng = if self.st.engine_running && self.st.engine_system {
            "SYSTEM-WIDE · EQ + VIRTUAL 7.1 + MIC"
        } else if self.st.engine_running && self.st.surround_running {
            "PER-USER · EQ + VIRTUAL 7.1"
        } else if self.st.engine_installed {
            "INSTALLED · NOT RUNNING"
        } else {
            "NOT SET UP"
        };
        text(p, pos2(r, top + 254.0 * sc), eng, 15.0 * sc, TEXT, Align2::LEFT_CENTER);
        let b = Rect::from_min_size(pos2(r, top + 280.0 * sc), vec2(150.0 * sc, 38.0 * sc));
        let label = if self.st.busy.is_some() {
            "WORKING…"
        } else if self.st.engine_system {
            "REPAIR"
        } else {
            "INSTALL SYSTEM-WIDE"
        };
        let b = Rect::from_min_size(b.min, vec2(230.0 * sc, b.height()));
        self.reg(p, Focus::Engine, b, sc);
        if button(ui, "engine", b, Btn::Text(label), self.focused(Focus::Engine), sc) && self.st.busy.is_none() {
            self.focus = Focus::Engine;
            self.be.send(if self.st.engine_system { Cmd::InstallEngine(self.s.clone()) } else { Cmd::InstallSystemEngine(self.s.clone()) });
        }
        if let Some(d) = &self.st.default_sink {
            let routed = if d.contains("GSA_70") || d.contains("GSP_670") {
                "SYSTEM OUTPUT: HEADSET (EQ ON)".to_string()
            } else if d == crate::pwconf::SURROUND_NODE {
                "SYSTEM OUTPUT: GSP 670 VIRTUAL 7.1".to_string()
            } else {
                "SYSTEM OUTPUT: OTHER DEVICE (EQ NOT IN PATH)".to_string()
            };
            text(p, pos2(r, top + 340.0 * sc), &routed, 11.0 * sc, DIM, Align2::LEFT_CENTER);
        }
    }

    fn nav_bar(&mut self, ui: &Ui, p: &Painter, nav: Rect, sc: f32) {
        p.line_segment([nav.left_top(), nav.right_top()], Stroke::new(1.0, LINE));
        let menu = Rect::from_center_size(pos2(nav.left() + 54.0 * sc, nav.center().y), Vec2::splat(54.0 * sc));
        let rm = ui.interact(menu, uid("menu"), Sense::click());
        icon_menu(p, menu.center(), 50.0 * sc, if rm.hovered() { ACCENT } else { Color32::from_rgb(0x3e, 0x6b, 0x77) });
        if rm.clicked() {
            self.open(Popup::About);
        }
        let hole = Color32::from_rgb(0x14, 0x20, 0x22);
        for (i, t) in [Tab::Audio, Tab::Mic, Tab::Settings].into_iter().enumerate() {
            let c = pos2(nav.center().x + (i as f32 - 1.0) * 140.0 * sc, nav.center().y);
            let hit = Rect::from_center_size(c, vec2(90.0 * sc, 70.0 * sc));
            let resp = ui.interact(hit, uid(("tab", i)), Sense::click());
            let col = if self.tab == t { ACCENT } else if resp.hovered() { TEXT } else { TEXT.gamma_multiply(0.85) };
            let s = 40.0 * sc;
            match t {
                Tab::Audio => icon_headphones(p, c, s, col),
                Tab::Mic => icon_mic(p, c, s, col),
                Tab::Settings => icon_gear(p, c, s, col, hole),
            }
            if resp.clicked() {
                self.switch_tab(t);
            }
        }
        if self.pad.connected() {
            text(p, pos2(nav.right() - 36.0 * sc, nav.center().y), "LB / RB  TABS    A  SELECT / GRAB    B  RELEASE    Y  RESET", 11.0 * sc, FAINT, Align2::RIGHT_CENTER);
        }
    }

    fn toast(&self, p: &Painter, nav: Rect, sc: f32) {
        let msg = match (&self.st.busy, &self.st.toast) {
            (Some(b), _) => Some(b.clone()),
            (None, Some((t, at))) if at.elapsed() < Duration::from_millis(4000) => Some(t.clone()),
            _ => None,
        };
        if let Some(m) = msg {
            let w = text_width(p, &m, 14.0 * sc) + 48.0 * sc;
            let r = Rect::from_center_size(pos2(nav.center().x, nav.top() - 36.0 * sc), vec2(w, 40.0 * sc));
            p.rect_filled(r, CornerRadius::same((20.0 * sc) as u8), PANEL);
            p.rect_stroke(r, CornerRadius::same((20.0 * sc) as u8), Stroke::new(1.0, LINE), StrokeKind::Inside);
            text(p, r.center(), &m, 14.0 * sc, TEXT, Align2::CENTER_CENTER);
        }
    }

    fn popups(&mut self, ctx: &egui::Context, top: Rect, sc: f32) {
        if self.popup == Popup::None {
            return;
        }
        let pos = pos2(top.right() - 520.0 * sc, top.bottom() - 10.0 * sc);
        let frame = egui::Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(CornerRadius::same((8.0 * sc) as u8))
            .inner_margin(egui::Margin::same((14.0 * sc) as i8));
        let mut close = false;
        let mut apply: Option<Preset> = None;
        let mut delete: Option<String> = None;
        let mut save: Option<String> = None;
        let presets = self.all_presets();
        let builtin_n = dsp::builtin_presets().len();
        let current = self.s.preset.clone();
        let vol = self.game_volume();
        let mut new_vol = None;
        let show_focus = self.show_focus;
        let area = egui::Area::new(uid("popup")).order(Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_min_width(300.0 * sc);
                let p = ui.painter().clone();
                match &mut self.popup {
                    Popup::Presets { hi } => {
                        for (i, pr) in presets.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(vec2(300.0 * sc, 40.0 * sc), Sense::click());
                            let sel = pr.name == current;
                            if resp.hovered() || (show_focus && *hi == i) {
                                p.rect_filled(r, CornerRadius::same(4), CELL);
                            }
                            text(&p, pos2(r.left() + 12.0 * sc, r.center().y), &pr.name, 15.0 * sc, if sel { ACCENT } else { TEXT }, Align2::LEFT_CENTER);
                            if i >= builtin_n {
                                let x = Rect::from_center_size(pos2(r.right() - 18.0 * sc, r.center().y), Vec2::splat(24.0 * sc));
                                let rx = ui.interact(x, uid(("del", i)), Sense::click());
                                text(&p, x.center(), "×", 18.0 * sc, if rx.hovered() { ACCENT } else { DIM }, Align2::CENTER_CENTER);
                                if rx.clicked() {
                                    delete = Some(pr.name.clone());
                                    continue;
                                }
                            }
                            if resp.clicked() {
                                apply = Some(pr.clone());
                            }
                            if i + 1 == builtin_n && presets.len() > builtin_n {
                                ui.separator();
                            }
                        }
                    }
                    Popup::Save { name, fresh } => {
                        ui.label(egui::RichText::new("SAVE CURRENT EQ AS").size(13.0 * sc).color(DIM));
                        ui.add_space(6.0 * sc);
                        let te = ui.add(egui::TextEdit::singleline(name).font(FontId::proportional(17.0 * sc)).desired_width(280.0 * sc));
                        if *fresh {
                            te.request_focus();
                            *fresh = false;
                        }
                        ui.add_space(8.0 * sc);
                        let (r, _) = ui.allocate_exact_size(vec2(120.0 * sc, 38.0 * sc), Sense::hover());
                        if button(ui, "save-ok", r, Btn::Text("SAVE"), false, sc) || (te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                            save = Some(name.clone());
                        }
                    }
                    Popup::Volume => {
                        ui.label(egui::RichText::new("GAME VOLUME").size(13.0 * sc).color(DIM));
                        ui.add_space(10.0 * sc);
                        let (r, _) = ui.allocate_exact_size(vec2(280.0 * sc, 30.0 * sc), Sense::hover());
                        let sr = Rect::from_min_size(r.min + vec2(8.0 * sc, 5.0 * sc), vec2(220.0 * sc, 20.0 * sc));
                        if let Some(v) = slider(ui, "gamevol", sr, vol, 0.0, 1.0, true, false, sc) {
                            new_vol = Some(v);
                        }
                        text(&p, pos2(sr.right() + 20.0 * sc, sr.center().y), &format!("{:.0}%", vol * 100.0), 14.0 * sc, TEXT, Align2::LEFT_CENTER);
                        ui.add_space(6.0 * sc);
                        ui.label(egui::RichText::new("The headset's wheel sets its own volume on top of this.").size(11.0 * sc).color(FAINT));
                    }
                    Popup::About => {
                        ui.label(egui::RichText::new("EPOS-LINUX").size(20.0 * sc).color(TEXT));
                        ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(12.0 * sc).color(DIM));
                        ui.add_space(8.0 * sc);
                        for l in [
                            "Unofficial Linux control app for EPOS / Sennheiser headsets",
                            "(GSP 670 + GSA 70). Not affiliated with or endorsed by EPOS",
                            "or Sennheiser; product names identify compatible hardware.",
                            "",
                            "Headset protocol: gsp670-linux (MIT)",
                            "Surround filter: HeSuVi GSX HRIR",
                            "Audio engine: PipeWire filter-chain",
                        ] {
                            ui.label(egui::RichText::new(l).size(12.0 * sc).color(if l.is_empty() { DIM } else { TEXT }));
                        }
                    }
                    Popup::None => {}
                }
            });
        });
        // Click outside closes (not on the frame the popup opened).
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|q| !area.response.rect.contains(q)));
        if outside && self.frame_no > self.popup_frame + 1 {
            close = true;
        }
        if let Some(v) = new_vol {
            self.set_game_volume(v);
        }
        if let Some(pr) = apply {
            self.apply_preset(&pr);
            close = true;
        }
        if let Some(n) = delete {
            self.s.custom_presets.retain(|c| c.name != n);
            if self.s.preset == n {
                self.s.preset = "CUSTOM".into();
            }
            self.changed();
        }
        if let Some(n) = save {
            self.save_preset(&n);
        }
        if close {
            self.popup = Popup::None;
        }
    }
}

#[cfg(test)]
mod nav_tests {
    use super::*;

    fn pick(rects: &[(Focus, Rect)], from: Focus, dir: Nav) -> Focus {
        let cur = rects.iter().find(|(f, _)| *f == from).unwrap().1;
        nearest(rects, from, cur, dir).unwrap_or(from)
    }

    #[test]
    fn mic_tab_visits_every_row() {
        let x = 420.0;
        let rects = vec![
            (Focus::Volume, Rect::from_min_size(pos2(1100.0, 30.0), vec2(90.0, 30.0))),
            (Focus::Sidetone, Rect::from_min_size(pos2(x, 104.0), vec2(300.0, 20.0))),
            (Focus::NoiseRed, Rect::from_min_size(pos2(x, 190.0), vec2(56.0, 30.0))),
            (Focus::MicVol, Rect::from_min_size(pos2(x, 288.0), vec2(300.0, 20.0))),
            (Focus::MicTest, Rect::from_min_size(pos2(x, 362.0), vec2(118.0, 52.0))),
        ];
        let mut f = Focus::Sidetone;
        let mut down = vec![];
        for _ in 0..3 {
            f = pick(&rects, f, Nav::Down);
            down.push(f);
        }
        assert_eq!(down, vec![Focus::NoiseRed, Focus::MicVol, Focus::MicTest]);
        let mut up = vec![];
        for _ in 0..3 {
            f = pick(&rects, f, Nav::Up);
            up.push(f);
        }
        assert_eq!(up, vec![Focus::MicVol, Focus::NoiseRed, Focus::Sidetone]);
    }
}
