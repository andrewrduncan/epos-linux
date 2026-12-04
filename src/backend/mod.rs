//! Talks to the system on a worker thread so the UI never blocks.
//! Linux: PipeWire (pactl / pw-cli / pw-play) + the dongle's hidraw channel.
//! Elsewhere (macOS dev builds) or with GSP_MOCK=1: a simulated headset.

use crate::config::{BANDS, Settings};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;
mod mock;

#[derive(Debug, Clone)]
pub enum Cmd {
    /// Sync everything to the saved settings (on start).
    ApplyAll(Settings),
    Eq([f32; BANDS]),
    Surround(bool),
    Reverb(f32),
    Sidetone(u8),
    NoiseReduction(bool),
    AutoPowerOff(u8),
    GameVolume(f32),
    /// Mic compressor make-up gain, dB.
    VoiceBoost(f32),
    /// Loop a preview clip through the current chain (None = stop).
    Preview(Option<crate::sounds::Clip>, bool),
    MicTest,
    /// Admin steps (password prompt): udev rule for headset access, Decky overlay.
    SystemSetup { udev: bool, overlay: bool },
    /// Hold the headset mic open (sidetone is only audible while something records).
    MicLive(bool),
    /// Rewrite the PipeWire config with the current values (no restart).
    Persist(Settings),
    InstallEngine(Settings),
    /// Install / update the engine system-wide (admin password), like a driver.
    InstallSystemEngine(Settings),
    FixProfile,
    Autostart(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Hid {
    #[default]
    NotFound,
    NoPermission,
    Ready,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub mock: bool,
    pub hid: Hid,
    pub device_name: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    /// The GSA 70 "Game" output exists in PipeWire.
    pub game_sink: bool,
    pub profile: Option<String>,
    pub profile_ok: bool,
    pub engine_installed: bool,
    pub engine_running: bool,
    /// Engine installed system-wide (/etc), so it survives Steam's Reset Audio.
    pub engine_system: bool,
    pub surround_running: bool,
    pub default_sink: Option<String>,
    pub game_volume: Option<f32>,
    pub mic_volume: Option<f32>,
    pub agent_enabled: bool,
    pub mic_live: bool,
    /// udev rule present (headset control without root).
    pub udev_ok: bool,
    /// Decky Loader installed / our overlay installed in it.
    pub decky_present: bool,
    pub overlay_installed: bool,
    pub preview: Option<crate::sounds::Clip>,
    /// A long job in progress ("Recording… speak now").
    pub busy: Option<String>,
    pub toast: Option<(String, Instant)>,
}

impl Status {
    pub fn connected(&self) -> bool {
        self.game_sink || self.hid == Hid::Ready
    }
}

pub type Shared = Arc<Mutex<Status>>;

pub fn toast(st: &Shared, msg: impl Into<String>) {
    st.lock().unwrap().toast = Some((msg.into(), Instant::now()));
}

pub fn busy(st: &Shared, msg: Option<&str>) {
    st.lock().unwrap().busy = msg.map(String::from);
}

pub trait Platform: Send {
    fn refresh(&mut self, st: &Shared);
    fn exec(&mut self, cmd: Cmd, st: &Shared);
}

pub struct Handle {
    tx: Sender<Cmd>,
    pub status: Shared,
}

impl Handle {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn snapshot(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

fn platform() -> Box<dyn Platform> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("GSP_MOCK").is_none() {
        return Box::new(linux::Linux::new());
    }
    Box::new(mock::Mock::default())
}

pub fn spawn(repaint: impl Fn() + Send + 'static) -> Handle {
    let (tx, rx) = mpsc::channel();
    let status: Shared = Arc::default();
    let st = status.clone();
    std::thread::Builder::new()
        .name("backend".into())
        .spawn(move || worker(rx, st, repaint))
        .expect("spawn backend thread");
    Handle { tx, status }
}

fn worker(rx: Receiver<Cmd>, st: Shared, repaint: impl Fn()) {
    let mut p = platform();
    p.refresh(&st);
    repaint();
    let mut last_refresh = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(first) => {
                // Coalesce bursts (dragging an EQ point sends dozens of updates).
                let mut cmds = vec![first];
                cmds.extend(rx.try_iter());
                let mut latest_eq = None;
                let mut latest_vol = None;
                let mut latest_mic = None;
                let mut latest_reverb = None;
                for c in cmds {
                    match c {
                        Cmd::Eq(g) => latest_eq = Some(g),
                        Cmd::GameVolume(v) => latest_vol = Some(v),
                        Cmd::VoiceBoost(v) => latest_mic = Some(v),
                        Cmd::Reverb(v) => latest_reverb = Some(v),
                        other => p.exec(other, &st),
                    }
                }
                for c in [
                    latest_eq.map(Cmd::Eq),
                    latest_vol.map(Cmd::GameVolume),
                    latest_mic.map(Cmd::VoiceBoost),
                    latest_reverb.map(Cmd::Reverb),
                ]
                .into_iter()
                .flatten()
                {
                    p.exec(c, &st);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if last_refresh.elapsed() > Duration::from_millis(1400) {
            p.refresh(&st);
            last_refresh = Instant::now();
        }
        repaint();
    }
}

/// `epos-linux --agent`: background service. Re-applies the headset settings
/// whenever the dongle appears or the headset reconnects to it.
pub fn run_agent() {
    #[cfg(target_os = "linux")]
    linux::agent();
    #[cfg(not(target_os = "linux"))]
    eprintln!("the agent only runs on Linux");
}

/// `epos-linux --setup`: everything a fresh install needs (used by install.sh).
pub fn setup_cli() {
    #[cfg(target_os = "linux")]
    linux::setup_cli();
    #[cfg(not(target_os = "linux"))]
    eprintln!("setup only runs on Linux");
}

/// Every launch of an AppImage: keep ~/.local/bin/epos-linux and the menu entry pointing at it.
#[cfg(target_os = "linux")]
pub fn self_heal() {
    if std::env::var_os("APPIMAGE").is_some() {
        linux::ensure_link();
        linux::ensure_desktop_entry();
    }
}

pub fn print_status() {
    let st: Shared = Arc::default();
    platform().refresh(&st);
    println!("{:#?}", st.lock().unwrap());
}

pub fn install_engine_cli() {
    let st: Shared = Arc::default();
    let mut p = platform();
    p.exec(Cmd::InstallEngine(crate::config::load()), &st);
    let s = st.lock().unwrap();
    if let Some((t, _)) = &s.toast {
        println!("{t}");
    }
    println!("engine running: {}, surround: {}, default sink: {:?}", s.engine_running, s.surround_running, s.default_sink);
}

fn state_json(s: &crate::config::Settings, st: &Status) -> serde_json::Value {
    let mut presets: Vec<String> = crate::dsp::builtin_presets().into_iter().map(|p| p.name).collect();
    presets.extend(s.custom_presets.iter().map(|p| p.name.clone()));
    serde_json::json!({
        "settings": s,
        "presets": presets,
        "bands": crate::dsp::LABELS,
        "status": {
            "connected": st.connected(),
            "control": format!("{:?}", st.hid),
            "device": st.device_name,
            "engine_running": st.engine_running,
            "surround_running": st.surround_running,
            "default_sink": st.default_sink,
            "game_volume": st.game_volume,
            "profile_ok": st.profile_ok,
        }
    })
}

/// `epos-linux --state`: settings + status as JSON (used by the Decky overlay).
pub fn cli_state() {
    let st: Shared = Arc::default();
    platform().refresh(&st);
    let s = crate::config::load();
    println!("{}", state_json(&s, &st.lock().unwrap()));
}

/// `epos-linux --set '{"preset":"GAME"}'`: change settings, apply live, save, print state.
/// Keys: preset, band [i, dB], eq [10], surround, reverb, sidetone, noise_reduction,
/// voice_boost, game_volume.
pub fn cli_set(patch: &str) -> Result<(), String> {
    use crate::config::BANDS;
    let v: serde_json::Value = serde_json::from_str(patch).map_err(|e| format!("bad JSON: {e}"))?;
    let obj = v.as_object().ok_or("expected a JSON object")?;
    let st: Shared = Arc::default();
    let mut p = platform();
    p.refresh(&st);
    let mut s = crate::config::load();
    let mut cmds = Vec::new();
    let num = |k: &str| obj.get(k).and_then(|x| x.as_f64()).map(|x| x as f32);
    if let Some(name) = obj.get("preset").and_then(|x| x.as_str()) {
        let mut all = crate::dsp::builtin_presets();
        all.extend(s.custom_presets.iter().cloned());
        let pr = all.into_iter().find(|p| p.name == name).ok_or(format!("no preset {name}"))?;
        s.eq = pr.gains;
        s.preset = pr.name;
        cmds.push(Cmd::Eq(s.eq));
    }
    let mut eq_changed = false;
    if let Some(arr) = obj.get("eq").and_then(|x| x.as_array()) {
        for (i, x) in arr.iter().take(BANDS).enumerate() {
            if let Some(db) = x.as_f64() {
                s.eq[i] = (db as f32).clamp(-crate::dsp::MAX_DB, crate::dsp::MAX_DB);
            }
        }
        eq_changed = true;
    }
    if let Some(b) = obj.get("band").and_then(|x| x.as_array())
        && let (Some(i), Some(db)) = (b.first().and_then(|x| x.as_u64()), b.get(1).and_then(|x| x.as_f64()))
        && (i as usize) < BANDS
    {
        s.eq[i as usize] = ((db as f32 * 2.0).round() / 2.0).clamp(-crate::dsp::MAX_DB, crate::dsp::MAX_DB);
        eq_changed = true;
    }
    if eq_changed {
        let mut all = crate::dsp::builtin_presets();
        all.extend(s.custom_presets.iter().cloned());
        if !all.iter().any(|p| p.name == s.preset && p.gains == s.eq) {
            s.preset = "CUSTOM".into();
        }
        cmds.push(Cmd::Eq(s.eq));
    }
    if let Some(on) = obj.get("surround").and_then(|x| x.as_bool())
        && on != s.surround
    {
        s.surround = on;
        cmds.push(Cmd::Surround(on));
    }
    if let Some(r) = num("reverb") {
        s.reverb = r.clamp(0.0, 1.0);
        cmds.push(Cmd::Reverb(s.reverb));
    }
    if let Some(v) = num("sidetone") {
        let v = (v.round() as i32).clamp(0, 10) as u8;
        s.sidetone = Some(v);
        cmds.push(Cmd::Sidetone(v));
    }
    if let Some(on) = obj.get("noise_reduction").and_then(|x| x.as_bool()) {
        s.noise_reduction = Some(on);
        cmds.push(Cmd::NoiseReduction(on));
    }
    if let Some(db) = num("voice_boost") {
        s.voice_boost = db.clamp(0.0, 18.0);
        cmds.push(Cmd::VoiceBoost(s.voice_boost));
    }
    if let Some(v) = num("game_volume") {
        s.game_volume = v.clamp(0.0, 1.0);
        cmds.push(Cmd::GameVolume(s.game_volume));
    }
    for c in cmds {
        p.exec(c, &st);
    }
    crate::config::save(&s).map_err(|e| e.to_string())?;
    p.exec(Cmd::Persist(s.clone()), &st);
    p.refresh(&st);
    println!("{}", state_json(&s, &st.lock().unwrap()));
    Ok(())
}

/// `epos-linux --apply`: push the saved settings once and exit.
pub fn apply_once() {
    let st: Shared = Arc::default();
    let mut p = platform();
    p.refresh(&st);
    p.exec(Cmd::ApplyAll(crate::config::load()), &st);
    if let Some((t, _)) = &st.lock().unwrap().toast {
        println!("{t}");
    }
}
