//! Saved user settings (~/.config/epos-linux/settings.json on Linux).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const BANDS: usize = 10;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub gains: [f32; BANDS],
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Name of the active preset; "CUSTOM" when the curve was edited and not saved.
    pub preset: String,
    pub eq: [f32; BANDS],
    pub custom_presets: Vec<Preset>,
    /// Virtual 7.1 on (games output 7.1 into the surround sink) or plain stereo.
    pub surround: bool,
    /// Room reverb mix for 7.1 mode, 0.0..=1.0.
    pub reverb: f32,
    // Headset settings are None until the user sets them in the app: the headset
    // can't report its current values, so nothing is sent before that.
    /// Sidetone (hear your own voice), 0..=10. Software: mic mixed into the headset.
    pub sidetone: Option<u8>,
    /// RNNoise noise suppression on the mic (software).
    pub noise_reduction: Option<bool>,
    /// Auto power-off in minutes, 0 = never. Sent to the headset.
    pub auto_power_off: Option<u8>,
    /// Mic compressor make-up gain in dB (0..=18): raises average voice level, limiter stops clipping.
    pub voice_boost: f32,
    /// Headset (Game channel) output volume, 0..=1; restored after audio resets.
    pub game_volume: f32,
    /// Run the background agent at login (re-applies headset settings on reconnect).
    pub autostart: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            preset: "FLAT".into(),
            eq: [0.0; BANDS],
            custom_presets: Vec::new(),
            surround: false,
            reverb: 0.0,
            sidetone: None,
            noise_reduction: None,
            auto_power_off: None,
            voice_boost: 8.0,
            game_volume: 1.0,
            autostart: true,
        }
    }
}

/// The project was first called "GSP Control"; move its folders to the new name once.
pub fn migrate_legacy() {
    for base in [dirs::config_dir(), dirs::data_dir()].into_iter().flatten() {
        let (old, new) = (base.join("gsp-control"), base.join("epos-linux"));
        if old.is_dir() && !new.exists() {
            let _ = std::fs::rename(&old, &new);
        }
    }
}

pub fn dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("epos-linux")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

pub fn load() -> Settings {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(s: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(dir())?;
    let tmp = path().with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(s).unwrap_or_default())?;
    std::fs::rename(tmp, path())
}
