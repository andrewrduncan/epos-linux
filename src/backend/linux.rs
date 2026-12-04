//! Real backend: PipeWire via pactl / pw-cli / pw-play, headset via hidraw.

use super::{Cmd, Hid, Platform, Shared, busy, toast};
use crate::config::{self, Settings};
use crate::hid;
use crate::pwconf::{self, EQ_NODE, LEGACY_EQ_NODE, MIC_NODE, SIDETONE_NODE, SURROUND_NODE};
use crate::sounds;
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GOOD_PROFILE: &str = "output:stereo-game+input:mono-chat";
const HESUVI_URL: &str = "https://sourceforge.net/projects/hesuvi/files/HeSuVi_2.0.0.1.exe/download";
const HESUVI_SHA256: &str = "a31774714d8f7a87ae4fd5bdbaa4bfa294a808296bdcc9e9935da4b427a601ba";
const GSX_SHA256: &str = "7285b3914f3e6e946b33660e782e5edf6a760d45fc89e03c6f72789b109e3ba4";
const AGENT_UNIT: &str = "epos-linux-agent.service";
/// Files and units from when the project was called "GSP Control".
const LEGACY_UNIT: &str = "gsp-control-agent.service";
const LEGACY_FILES: [&str; 3] = [
    ".config/pipewire/pipewire.conf.d/60-gsp-control.conf",
    ".config/wireplumber/wireplumber.conf.d/52-gsp-control-nosuspend.conf",
    ".config/systemd/user/gsp-control-agent.service",
];

// ---------------------------------------------------------------- install / setup

/// Stable command path everything points at (Steam shortcut, agent, Decky overlay).
/// For an AppImage it's a symlink to wherever the AppImage currently lives.
fn link_path() -> PathBuf {
    home().join(".local/bin/epos-linux")
}

/// The real program: the AppImage file when run as one, else this executable.
fn self_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())
}

/// Point ~/.local/bin/epos-linux at this AppImage (re-run each launch, so moving the AppImage heals).
pub fn ensure_link() {
    let (Some(me), link) = (self_path(), link_path()) else { return };
    if std::env::var_os("APPIMAGE").is_none() || std::fs::read_link(&link).ok().as_ref() == Some(&me) {
        return; // dev/plain installs manage ~/.local/bin themselves
    }
    let _ = std::fs::create_dir_all(link.parent().unwrap());
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(&me, &link);
}

const ICON: &[u8] = include_bytes!("../../packaging/epos-linux.png");

/// Desktop menu entry + icon.
pub fn ensure_desktop_entry() {
    let icon = home().join(".local/share/icons/hicolor/256x256/apps/epos-linux.png");
    let _ = std::fs::create_dir_all(icon.parent().unwrap());
    if std::fs::read(&icon).map(|b| b != ICON).unwrap_or(true) {
        let _ = std::fs::write(&icon, ICON);
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=EPOS Linux\nComment=EQ, virtual 7.1 and mic for EPOS / Sennheiser headsets (unofficial)\nExec={}\nIcon=epos-linux\nCategories=AudioVideo;Audio;Settings;\n",
        link_path().display()
    );
    let path = home().join(".local/share/applications/epos-linux.desktop");
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    if std::fs::read_to_string(&path).ok().as_deref() != Some(entry.as_str()) {
        let _ = std::fs::write(&path, entry);
    }
}

const UDEV_RULE_PATH: &str = "/etc/udev/rules.d/70-epos-linux.rules";
const UDEV_RULE: &str = "# epos-linux: let the logged-in user open the EPOS / Sennheiser GSA 70 dongle and\n# GSP 670 headset control channel (hidraw).\nKERNEL==\"hidraw*\", ATTRS{idVendor}==\"1395\", ATTRS{idProduct}==\"0300|008a\", TAG+=\"uaccess\"\n";

fn decky_plugins() -> PathBuf {
    home().join("homebrew/plugins")
}

/// Where the bundled Decky overlay lives: inside the AppImage, next to an installed
/// binary, or in a source checkout.
fn overlay_source() -> Option<PathBuf> {
    let mut c = Vec::new();
    if let Some(d) = std::env::var_os("APPDIR") {
        c.push(PathBuf::from(d).join("usr/share/epos-linux/decky"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        c.push(bin.join("../share/epos-linux/decky"));
        c.push(bin.join("../../decky"));
    }
    c.into_iter().find(|p| p.join("plugin.json").is_file() && p.join("dist/index.js").is_file())
}

/// Admin part of setup, as one script: udev rule and/or Decky overlay.
/// Uses sudo when there's a terminal (install.sh sets EPOS_USE_SUDO=1), else pkexec.
fn system_setup(udev: bool, overlay: bool, engine: Option<&std::path::Path>) -> Result<String, String> {
    let mut script = String::from("set -e\n");
    let mut done = Vec::new();
    if let Some(e) = engine {
        script += &format!(
            "install -d -m 755 {SYS_DATA} /etc/pipewire/pipewire.conf.d {SYS_WP_DIR}\n\
             install -m 644 '{e}/hrir_gsx.wav' '{e}/room_l.wav' '{e}/room_r.wav' {SYS_DATA}/\n\
             install -m 644 '{e}/60-epos-linux.conf' {SYS_PW_CONF}\n\
             install -m 644 '{e}/51-epos-linux-profile.conf' '{e}/52-epos-linux-nosuspend.conf' {SYS_WP_DIR}/\n",
            e = e.display()
        );
        done.push("system-wide audio engine");
    }
    if udev {
        let tmp = runtime_dir().join("epos-linux-udev.rules");
        std::fs::write(&tmp, UDEV_RULE).map_err(|e| e.to_string())?;
        script += &format!(
            "install -m 644 '{}' {UDEV_RULE_PATH}\nrm -f /etc/udev/rules.d/70-gsp-control.rules\nudevadm control --reload\nudevadm trigger --subsystem-match=hidraw --action=change\n",
            tmp.display()
        );
        done.push("headset access");
    }
    if overlay {
        if !decky_plugins().is_dir() {
            return Err("Decky Loader isn't installed (no ~/homebrew/plugins)".into());
        }
        let bundled = overlay_source().ok_or("the Decky overlay files aren't bundled with this build")?;
        // Root can't read inside a running AppImage (its FUSE mount is user-only), so stage
        // the files somewhere root can read first.
        let src = runtime_dir().join("epos-linux-overlay");
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(src.join("dist")).map_err(|e| e.to_string())?;
        for f in ["plugin.json", "main.py", "package.json", "dist/index.js"] {
            if bundled.join(f).is_file() {
                std::fs::copy(bundled.join(f), src.join(f)).map_err(|e| format!("staging {f}: {e}"))?;
            }
        }
        let dst = decky_plugins().join("epos-linux");
        // Reinstalling restarts Decky, and Decky restarts Steam's UI: skip it when nothing changed.
        let same = ["plugin.json", "main.py", "package.json", "dist/index.js"]
            .iter()
            .all(|f| std::fs::read(src.join(f)).ok() == std::fs::read(dst.join(f)).ok());
        if same {
            let _ = std::fs::remove_dir_all(&src);
        } else {
        script += &format!(
            "test -r '{s}/plugin.json' -a -r '{s}/dist/index.js'\nrm -rf '{d}' '{old}'\nmkdir -p '{d}/dist'\ninstall -m 644 '{s}/plugin.json' '{s}/main.py' '{d}/'\n[ -f '{s}/package.json' ] && install -m 644 '{s}/package.json' '{d}/'\ninstall -m 644 '{s}/dist/index.js' '{d}/dist/'\nsystemctl restart plugin_loader || true\n",
            d = dst.display(),
            old = decky_plugins().join("gsp-control").display(),
            s = src.display()
        );
        done.push("Steam overlay");
        }
    }
    if done.is_empty() {
        return Ok(String::new());
    }
    let use_sudo = std::env::var_os("EPOS_USE_SUDO").is_some();
    let status = if use_sudo {
        Command::new("sudo").args(["sh", "-c", &script]).status()
    } else {
        Command::new("pkexec").args(["sh", "-c", &script]).status()
    }
    .map_err(|e| format!("couldn't ask for the admin password: {e}"))?;
    if status.success() {
        Ok(format!("Installed {}", done.join(" and ")))
    } else if !use_sudo && std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some() {
        Err("Gaming Mode can't show a password prompt — run this once from Desktop Mode".into())
    } else {
        Err("admin step cancelled or failed".into())
    }
}

pub fn setup_cli() {
    println!("epos-linux setup");
    ensure_link();
    ensure_desktop_entry();
    println!("  [ok] command link: {}", link_path().display());
    println!("  [ok] desktop entry + icon");
    let st: Shared = std::sync::Arc::default();
    let mut p = Linux::new();
    p.refresh(&st);
    p.set_autostart(true, &st);
    println!("  [ok] background agent");
    let mut s = config::load();
    s.autostart = true;
    let _ = config::save(&s);
    let udev = !std::path::Path::new(UDEV_RULE_PATH).exists();
    let overlay = decky_plugins().is_dir();
    if !overlay {
        println!("  [--] Steam overlay: Decky Loader not installed (optional)");
    }
    if st.lock().unwrap().game_sink {
        println!("  [..] admin step (one password prompt): system-wide audio engine{}{}", if udev { ", headset access" } else { "" }, if overlay { ", Steam overlay" } else { "" });
        match p.install_engine_system(&s, &st, udev, overlay) {
            Ok(m) => println!("  [ok] {m}"),
            Err(e) => println!("  [!!] {e}"),
        }
    } else {
        println!("  [--] audio engine: plug in the headset dongle, then press SET UP in the app");
        if udev || overlay {
            match system_setup(udev, overlay, None) {
                Ok(m) => println!("  [ok] {m}"),
                Err(e) => println!("  [!!] {e}"),
            }
        }
    }
    println!("Done. Open \"EPOS Linux\" from your app menu, or add {} to Steam as a non-Steam game.", link_path().display());
}

fn remove_legacy() {
    if home().join(LEGACY_FILES[2]).exists() {
        let _ = run("systemctl", &["--user", "disable", "--now", LEGACY_UNIT]);
    }
    for f in LEGACY_FILES {
        let _ = std::fs::remove_file(home().join(f));
    }
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"))
}
fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| home().join(".local/share")).join("epos-linux")
}
fn runtime_dir() -> PathBuf {
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir)
}
fn pw_conf_path() -> PathBuf {
    home().join(".config/pipewire/pipewire.conf.d/60-epos-linux.conf")
}
fn wp_conf_path() -> PathBuf {
    home().join(".config/wireplumber/wireplumber.conf.d/52-epos-linux-nosuspend.conf")
}
fn wp_profile_path() -> PathBuf {
    home().join(".config/wireplumber/wireplumber.conf.d/51-epos-linux-profile.conf")
}
/// Written after a successful engine install; the agent restores the engine if its config
/// disappears while this exists (Steam's "Reset Audio" deletes ~/.config/pipewire and
/// ~/.config/wireplumber).
fn engine_marker() -> PathBuf {
    data_dir().join("engine-installed")
}

// System-wide engine (installed with the admin password, like a driver): survives Steam's
// "Reset Audio", which only clears the user's PipeWire/WirePlumber config.
const SYS_PW_CONF: &str = "/etc/pipewire/pipewire.conf.d/60-epos-linux.conf";
const SYS_WP_DIR: &str = "/etc/wireplumber/wireplumber.conf.d";
const SYS_DATA: &str = "/var/lib/epos-linux";

fn system_engine() -> bool {
    std::path::Path::new(SYS_PW_CONF).exists()
}

/// Lives in the user's WirePlumber config dir; Steam's Reset Audio deletes that dir, so the
/// marker vanishing tells the agent to restore the profile / defaults / live values.
fn reset_marker() -> PathBuf {
    home().join(".config/wireplumber/epos-linux.marker")
}

fn touch_reset_marker() {
    let m = reset_marker();
    let _ = std::fs::create_dir_all(m.parent().unwrap());
    let _ = std::fs::write(m, "Removed by an audio reset; epos-linux recreates it.\n");
}

/// True when the (per-user) engine was installed but its PipeWire/WirePlumber files are gone.
fn engine_config_missing() -> bool {
    !system_engine() && engine_marker().exists() && [pw_conf_path(), wp_conf_path(), wp_profile_path()].iter().any(|p| !p.exists())
}
fn unit_path() -> PathBuf {
    home().join(".config/systemd/user").join(AGENT_UNIT)
}
fn hrir_path() -> PathBuf {
    data_dir().join("hrir_gsx.wav")
}

fn run(prog: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{prog}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("{prog} failed: {}", err.lines().last().unwrap_or("").trim()))
    }
}

fn pactl_list(what: &str) -> Vec<Value> {
    run("pactl", &["-f", "json", "list", what])
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
        .unwrap_or_default()
}

fn name(v: &Value) -> &str {
    v["name"].as_str().unwrap_or("")
}

fn volume(v: &Value) -> Option<f32> {
    let vol = v["volume"].as_object()?;
    let first = vol.values().next()?;
    Some(first["value"].as_f64()? as f32 / 65536.0)
}

fn sha256(path: &std::path::Path) -> Option<String> {
    run("sha256sum", &[path.to_str()?]).ok()?.split_whitespace().next().map(String::from)
}

#[derive(Default)]
pub struct Linux {
    dev: Option<hid::Device>,
    game_sink: Option<String>,
    mic: Option<String>,
    card: Option<String>,
    eq_id: Option<u32>,
    surround_id: Option<u32>,
    mic_id: Option<u32>,
    mic_ctl_id: Option<u32>,
    sidetone_id: Option<u32>,
    mic_live: Option<std::process::Child>,
    preview: Option<(sounds::Clip, std::sync::Arc<std::sync::atomic::AtomicBool>, std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>)>,
}

impl Drop for Linux {
    fn drop(&mut self) {
        self.stop_preview();
        if let Some(mut c) = self.mic_live.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Linux {
    pub fn new() -> Self {
        Self::default()
    }

    fn hid_set(&mut self, op: u8, v: u8, what: &str, st: &Shared) {
        let Some(d) = self.dev.as_mut() else {
            toast(st, format!("{what}: headset dongle not connected"));
            return;
        };
        if let Err(e) = d.secom(op, Some(v)) {
            toast(st, format!("{what}: {e}"));
            if e.starts_with("device lost") {
                self.dev = None;
            }
        }
    }

    fn set_params(&self, id: Option<u32>, params: &[(String, f32)], st: &Shared) {
        let Some(id) = id else { return };
        if let Err(e) = run("pw-cli", &["set-param", &id.to_string(), "Props", &pwconf::props_json(params)]) {
            toast(st, e);
        }
    }

    /// Send everything playing on the headset (directly or through our chain) to `target`.
    fn route_to(&self, target: &str, st: &Shared) {
        if let Err(e) = run("pactl", &["set-default-sink", target]) {
            toast(st, e);
            return;
        }
        let sinks = pactl_list("sinks");
        let ours: Vec<u64> = sinks
            .iter()
            .filter(|s| {
                let n = name(s);
                n == EQ_NODE || n == SURROUND_NODE || Some(n) == self.game_sink.as_deref()
            })
            .filter_map(|s| s["index"].as_u64())
            .collect();
        for input in pactl_list("sink-inputs") {
            let props = &input["properties"];
            let node = props["node.name"].as_str().unwrap_or("");
            if node.starts_with("epos_linux.") || props["node.passive"].as_str() == Some("true") {
                continue; // our own filter outputs
            }
            if let (Some(idx), Some(sink)) = (input["index"].as_u64(), input["sink"].as_u64())
                && ours.contains(&sink)
            {
                let _ = run("pactl", &["move-sink-input", &idx.to_string(), target]);
            }
        }
    }

    /// Writes the engine config; returns true if its content changed.
    fn write_conf(&self, s: &Settings) -> Result<bool, String> {
        let game = self.game_sink.as_deref().ok_or("the headset's Game output isn't present — is the dongle plugged in?")?;
        let (h, l, r) = (hrir_path(), data_dir().join("room_l.wav"), data_dir().join("room_r.wav"));
        let text = pwconf::generate(
            game,
            self.mic.as_deref(),
            s,
            &pwconf::Paths { hrir: h.to_str().unwrap_or(""), room_l: l.to_str().unwrap_or(""), room_r: r.to_str().unwrap_or("") },
        );
        let p = pw_conf_path();
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        if std::fs::read_to_string(&p).ok().as_deref() == Some(text.as_str()) {
            return Ok(false);
        }
        std::fs::write(&p, text).map_err(|e| format!("writing {}: {e}", p.display()))?;
        Ok(true)
    }

    fn ensure_hrir(&self, st: &Shared) -> Result<(), String> {
        let dest = hrir_path();
        if sha256(&dest).as_deref() == Some(GSX_SHA256) {
            return Ok(());
        }
        busy(st, Some("Downloading the GSX surround filter (HeSuVi, 27 MB)…"));
        let tmp = runtime_dir().join("epos-linux-hesuvi");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let exe = tmp.join("hesuvi.exe");
        run("curl", &["-sSL", "--fail", "-o", exe.to_str().unwrap(), HESUVI_URL])?;
        if sha256(&exe).as_deref() != Some(HESUVI_SHA256) {
            return Err("HeSuVi download checksum mismatch".into());
        }
        let out = tmp.join("x");
        run("7z", &["e", "-y", &format!("-o{}", out.display()), exe.to_str().unwrap(), "HeSuVi/hrir/gsx.wav"])?;
        let wav = out.join("gsx.wav");
        if sha256(&wav).as_deref() != Some(GSX_SHA256) {
            return Err("gsx.wav checksum mismatch".into());
        }
        std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        std::fs::copy(&wav, &dest).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&tmp);
        Ok(())
    }

    /// After the engine's devices exist: headset profile, default output (by MODE),
    /// default mic, and the user's live values.
    fn after_engine_up(&mut self, s: &Settings, st: &Shared) {
        if let Some(c) = self.card.clone() {
            let _ = run("pactl", &["set-card-profile", &c, GOOD_PROFILE]);
        }
        self.refresh(st);
        let target = if s.surround && self.surround_id.is_some() { SURROUND_NODE.to_string() } else { self.game_sink.clone().unwrap_or_default() };
        if !target.is_empty() {
            self.route_to(&target, st);
        }
        if self.mic_id.is_some() {
            let _ = run("pactl", &["set-default-source", MIC_NODE]);
        }
        // Audio resets put device volumes back to WirePlumber's default (40%).
        if let Some(g) = &self.game_sink {
            let _ = run("pactl", &["set-sink-volume", g, &format!("{:.0}%", s.game_volume.clamp(0.0, 1.0) * 100.0)]);
        }
        for n in [EQ_NODE, SURROUND_NODE] {
            let _ = run("pactl", &["set-sink-volume", n, "100%"]);
        }
        self.exec_inner(Cmd::ApplyAll(s.clone()), st);
        touch_reset_marker();
    }

    fn wait_for_engine(&mut self, st: &Shared) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            std::thread::sleep(Duration::from_millis(500));
            self.refresh(st);
            if self.eq_id.is_some() && self.surround_id.is_some() {
                return Ok(());
            }
            if Instant::now() > end {
                return Err("PipeWire restarted but the engine's devices didn't appear — check `journalctl --user -u pipewire`".into());
            }
        }
    }

    /// Stage the system-wide engine files (config pointing at /var/lib/epos-linux).
    fn stage_system_engine(&mut self, s: &Settings, st: &Shared) -> Result<PathBuf, String> {
        let game = self.game_sink.clone().ok_or("Plug in the GSA 70 dongle first")?;
        self.ensure_hrir(st)?;
        let dir = runtime_dir().join("epos-linux-engine");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::copy(hrir_path(), dir.join("hrir_gsx.wav")).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("room_l.wav"), sounds::room_ir(0xA5A5_1234)).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("room_r.wav"), sounds::room_ir(0x5A5A_4321)).map_err(|e| e.to_string())?;
        let paths = pwconf::Paths {
            hrir: &format!("{SYS_DATA}/hrir_gsx.wav"),
            room_l: &format!("{SYS_DATA}/room_l.wav"),
            room_r: &format!("{SYS_DATA}/room_r.wav"),
        };
        let text = pwconf::generate(&game, self.mic.as_deref(), s, &paths);
        std::fs::write(dir.join("60-epos-linux.conf"), text).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("51-epos-linux-profile.conf"), pwconf::WIREPLUMBER_PROFILE).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("52-epos-linux-nosuspend.conf"), pwconf::WIREPLUMBER_NOSUSPEND).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    /// Install (or update) the engine system-wide, together with any other admin steps,
    /// behind one password prompt. Removes the per-user copy so devices aren't duplicated.
    pub fn install_engine_system(&mut self, s: &Settings, st: &Shared, udev: bool, overlay: bool) -> Result<String, String> {
        self.refresh(st);
        remove_legacy();
        busy(st, Some("Preparing the system-wide audio engine…"));
        let stage = self.stage_system_engine(s, st)?;
        let unchanged = std::fs::read_to_string(SYS_PW_CONF).ok() == std::fs::read_to_string(stage.join("60-epos-linux.conf")).ok();
        busy(st, Some("Waiting for the admin password…"));
        let msg = system_setup(udev, overlay, Some(&stage))?;
        let _ = std::fs::remove_dir_all(&stage);
        let had_user_copy = pw_conf_path().exists();
        for p in [pw_conf_path(), wp_conf_path(), wp_profile_path()] {
            let _ = std::fs::remove_file(p);
        }
        let _ = std::fs::write(engine_marker(), "system");
        // EPOS_NO_RESTART=1: install now, take effect at the next audio start (reboot, Steam
        // Reset Audio) — e.g. while a game is running.
        let defer = std::env::var_os("EPOS_NO_RESTART").is_some();
        if defer && (!unchanged || had_user_copy) {
            return Ok(format!("{msg} (takes effect after the next reboot or audio restart)"));
        }
        if !unchanged || had_user_copy || self.eq_id.is_none() {
            busy(st, Some("Restarting PipeWire (audio drops for a second)…"));
            run("systemctl", &["--user", "restart", "pipewire.service", "pipewire-pulse.service", "wireplumber.service"])?;
            self.wait_for_engine(st)?;
        }
        self.after_engine_up(s, st);
        Ok(msg)
    }

    pub fn install_engine(&mut self, s: &Settings, st: &Shared) -> Result<(), String> {
        self.refresh(st);
        if self.game_sink.is_none() {
            return Err("Plug in the GSA 70 dongle first".into());
        }
        remove_legacy();
        if system_engine() {
            // The engine is installed system-wide: nothing to write, just bring the user's setup back.
            if self.eq_id.is_none() {
                return Err("the system-wide engine isn't running — restart PipeWire or use REPAIR".into());
            }
            self.after_engine_up(s, st);
            return Ok(());
        }
        self.ensure_hrir(st)?;
        busy(st, Some("Writing the audio engine config…"));
        std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        std::fs::write(data_dir().join("room_l.wav"), sounds::room_ir(0xA5A5_1234)).map_err(|e| e.to_string())?;
        std::fs::write(data_dir().join("room_r.wav"), sounds::room_ir(0x5A5A_4321)).map_err(|e| e.to_string())?;
        // Live values (EQ gains, reverb, mic) are set without a restart; only a different
        // graph (filters, targets, node names) needs PipeWire restarted.
        let strip = |t: &str| t.lines().filter(|l| !l.contains("\"Gain") && !l.contains("gain (dB)")).map(str::to_owned).collect::<Vec<_>>();
        let before = std::fs::read_to_string(pw_conf_path()).ok();
        self.write_conf(s)?;
        let after = std::fs::read_to_string(pw_conf_path()).ok();
        let shape_changed = before.as_deref().map(strip) != after.as_deref().map(strip);
        let mut wp_changed = false;
        for (path, text) in [(wp_conf_path(), pwconf::WIREPLUMBER_NOSUSPEND), (wp_profile_path(), pwconf::WIREPLUMBER_PROFILE)] {
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
                wp_changed = true;
                std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                std::fs::write(&path, text).map_err(|e| e.to_string())?;
            }
        }
        // The hand-made profile rule from early versions is superseded by 51-epos-linux-profile.
        let _ = std::fs::remove_file(home().join(".config/wireplumber/wireplumber.conf.d/51-epos-gsa70.conf"));
        let _ = std::fs::write(engine_marker(), "");
        if !shape_changed && !wp_changed && self.eq_id.is_some() && self.surround_id.is_some() {
            self.exec_inner(Cmd::ApplyAll(s.clone()), st);
            return Ok(());
        }
        busy(st, Some("Restarting PipeWire (audio drops for a second)…"));
        run("systemctl", &["--user", "restart", "pipewire.service", "pipewire-pulse.service", "wireplumber.service"])?;
        self.wait_for_engine(st)?;
        self.after_engine_up(s, st);
        Ok(())
    }

    fn stop_preview(&mut self) {
        if let Some((_, stop, child)) = self.preview.take() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(mut c) = child.lock().unwrap().take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }

    /// Loop a clip through our chain so EQ / 7.1 changes are heard live.
    fn start_preview(&mut self, clip: sounds::Clip, surround: bool, st: &Shared) {
        let target = if surround && self.surround_id.is_some() {
            SURROUND_NODE.to_string()
        } else if let Some(g) = &self.game_sink {
            g.clone()
        } else {
            toast(st, "Headset not found");
            return;
        };
        let (file, map) = match clip.source(surround) {
            None => {
                toast(st, format!("No {} file in ~/.local/share/epos-linux/previews", clip.label().to_lowercase()));
                return;
            }
            Some(sounds::Source::File(path, map)) => (path, map),
            Some(sounds::Source::Bytes(name, bytes, map)) => {
                let file = runtime_dir().join(name);
                if let Err(e) = std::fs::write(&file, &bytes) {
                    toast(st, e.to_string());
                    return;
                }
                (file, map)
            }
        };
        use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
        let stop = Arc::new(AtomicBool::new(false));
        let child: Arc<Mutex<Option<std::process::Child>>> = Arc::default();
        let (stop2, child2) = (stop.clone(), child.clone());
        std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                let mut c = Command::new("pw-play");
                c.args(["--target", &target]);
                if let Some(m) = map {
                    c.args(["--channels", "8", "--channel-map", m]);
                }
                let Ok(ch) = c.arg(&file).stdin(Stdio::null()).stderr(Stdio::null()).spawn() else { return };
                *child2.lock().unwrap() = Some(ch);
                // Wait for this pass to finish (or be killed by stop_preview).
                loop {
                    std::thread::sleep(Duration::from_millis(100));
                    let mut g = child2.lock().unwrap();
                    match g.as_mut().map(|c| c.try_wait()) {
                        Some(Ok(None)) => continue,
                        _ => {
                            g.take();
                            break;
                        }
                    }
                }
            }
        });
        self.preview = Some((clip, stop, child));
    }

    fn mic_test(&self, st: &Shared) {
        let Some(mut mic) = self.mic.clone() else {
            toast(st, "Headset mic not found");
            return;
        };
        if self.mic_id.is_some() {
            mic = MIC_NODE.to_string(); // hear the processed voice (boost + noise reduction)
        }
        let out = self.game_sink.clone().unwrap_or_default();
        let st = st.clone();
        std::thread::spawn(move || {
            let file = runtime_dir().join("epos-linux-mic.wav");
            busy(&st, Some("Recording… speak now"));
            let rec = Command::new("pw-record").args(["--target", &mic]).arg(&file).stdin(Stdio::null()).spawn();
            if let Ok(mut child) = rec {
                std::thread::sleep(Duration::from_secs(4));
                let _ = child.kill();
                let _ = child.wait();
                busy(&st, Some("Playing back…"));
                let _ = Command::new("pw-play").args(["--target", &out]).arg(&file).status();
            } else {
                toast(&st, "pw-record failed");
            }
            busy(&st, None);
        });
    }

    pub fn set_autostart(&self, on: bool, st: &Shared) {
        remove_legacy();
        if on {
            let exe = if link_path().exists() || std::env::var_os("APPIMAGE").is_some() {
                link_path().display().to_string()
            } else {
                std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "epos-linux".into())
            };
            let unit = format!(
                "[Unit]\nDescription=EPOS Linux agent (re-applies GSP 670 headset settings on reconnect)\nAfter=pipewire.service\n\n[Service]\nExecStart={exe} --agent\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n"
            );
            let p = unit_path();
            if let Err(e) = std::fs::create_dir_all(p.parent().unwrap()).and_then(|_| std::fs::write(&p, unit)) {
                toast(st, e.to_string());
                return;
            }
            let _ = run("systemctl", &["--user", "daemon-reload"]);
            if let Err(e) = run("systemctl", &["--user", "enable", "--now", AGENT_UNIT]) {
                toast(st, e);
            }
        } else if let Err(e) = run("systemctl", &["--user", "disable", "--now", AGENT_UNIT]) {
            toast(st, e);
        }
    }
}

impl Platform for Linux {
    fn refresh(&mut self, st: &Shared) {
        // Headset control channel.
        let found = hid::find();
        let mut info = None;
        let hid_state = match (&self.dev, found) {
            (Some(d), Some(p)) if d.path == p => Hid::Ready,
            (_, Some(p)) => match hid::Device::open(p) {
                Ok(mut d) => {
                    info = Some((d.name(), d.firmware(), d.serial()));
                    self.dev = Some(d);
                    Hid::Ready
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    self.dev = None;
                    Hid::NoPermission
                }
                Err(_) => {
                    self.dev = None;
                    Hid::NotFound
                }
            },
            (_, None) => {
                self.dev = None;
                Hid::NotFound
            }
        };

        // PipeWire.
        let sinks = pactl_list("sinks");
        let game = sinks.iter().find(|s| name(s).contains("GSA_70") && name(s).ends_with("stereo-game"));
        self.game_sink = game.map(|s| name(s).to_string());
        let idx = |n: &str| sinks.iter().find(|s| name(s) == n).and_then(|s| s["index"].as_u64()).map(|i| i as u32);
        self.eq_id = idx(EQ_NODE);
        self.surround_id = idx(SURROUND_NODE);
        let sources = pactl_list("sources");
        self.mic_id = sources.iter().find(|s| name(s) == MIC_NODE).and_then(|s| s["index"].as_u64()).map(|i| i as u32);
        // Filter-chain controls live on the chain's capture-side node.
        let outputs = pactl_list("source-outputs");
        let out_id = |n: &str| {
            outputs.iter().find(|o| o["properties"]["node.name"].as_str() == Some(n)).and_then(|o| o["index"].as_u64()).map(|i| i as u32)
        };
        self.sidetone_id = out_id(SIDETONE_NODE);
        self.mic_ctl_id = out_id(&format!("{MIC_NODE}.in"));
        let mic = sources.iter().find(|s| {
            let n = name(s);
            n.contains("GSA_70") && n.contains("mono-chat") && !n.ends_with(".monitor")
        });
        self.mic = mic.map(|s| name(s).to_string());
        let card = pactl_list("cards").into_iter().find(|c| name(c).contains("GSA_70"));
        self.card = card.as_ref().map(|c| name(c).to_string());
        let profile = card.as_ref().and_then(|c| c["active_profile"].as_str().map(String::from));
        let agent = run("systemctl", &["--user", "is-enabled", AGENT_UNIT]).map(|s| s == "enabled").unwrap_or(false);

        let mut s = st.lock().unwrap();
        s.hid = hid_state;
        if hid_state != Hid::Ready {
            s.device_name = None;
            s.firmware = None;
            s.serial = None;
        } else if let Some((n, f, se)) = info {
            s.device_name = n;
            s.firmware = f;
            s.serial = se;
        }
        s.game_sink = game.is_some();
        s.game_volume = game.and_then(volume);
        s.mic_volume = mic.and_then(volume);
        s.profile_ok = matches!(profile.as_deref(), Some(GOOD_PROFILE) | Some("output:stereo-game"));
        s.profile = profile;
        s.engine_installed = system_engine() || (pw_conf_path().exists() && hrir_path().exists());
        s.engine_system = system_engine();
        s.engine_running = self.eq_id.is_some();
        s.surround_running = self.surround_id.is_some();
        s.default_sink = run("pactl", &["get-default-sink"]).ok();
        s.agent_enabled = agent;
        s.udev_ok = std::path::Path::new(UDEV_RULE_PATH).exists();
        s.decky_present = decky_plugins().is_dir();
        s.overlay_installed = decky_plugins().join("epos-linux/plugin.json").is_file();
    }

    fn exec(&mut self, cmd: Cmd, st: &Shared) {
        // Live tweaks don't change anything the status shows; skip the refresh.
        let quick = matches!(cmd, Cmd::Eq(_) | Cmd::Reverb(_) | Cmd::GameVolume(_) | Cmd::VoiceBoost(_) | Cmd::Persist(_));
        self.exec_inner(cmd, st);
        if !quick {
            self.refresh(st);
        }
    }
}

impl Linux {
    fn exec_inner(&mut self, cmd: Cmd, st: &Shared) {
        match cmd {
            Cmd::ApplyAll(s) => {
                self.set_params(self.eq_id, &pwconf::eq_params(&s.eq), st);
                self.set_params(self.surround_id, &pwconf::reverb_params(s.reverb), st);
                self.set_params(self.mic_ctl_id, &pwconf::noise_params(s.noise_reduction.unwrap_or(false)), st);
                self.set_params(self.mic_ctl_id, &pwconf::boost_params(s.voice_boost), st);
                if let Some(v) = s.sidetone {
                    self.set_params(self.sidetone_id, &pwconf::sidetone_params(v), st);
                }
                if self.dev.is_some() {
                    for (op, v, what) in headset_values(&s) {
                        self.hid_set(op, v, what, st);
                    }
                }
            }
            Cmd::Eq(g) => self.set_params(self.eq_id, &pwconf::eq_params(&g), st),
            Cmd::Reverb(r) => self.set_params(self.surround_id, &pwconf::reverb_params(r), st),
            Cmd::Surround(on) => {
                let target = if on { self.surround_id.map(|_| SURROUND_NODE.to_string()) } else { self.game_sink.clone() };
                if let Some(node) = target {
                    self.route_to(&node, st);
                    toast(st, if on { "Virtual 7.1 on — set games to 7.1 output and relaunch them" } else { "Stereo (2.0)" });
                } else {
                    toast(st, "Set up the audio engine first (Settings tab)");
                }
            }
            Cmd::Sidetone(v) => self.set_params(self.sidetone_id, &pwconf::sidetone_params(v), st),
            Cmd::NoiseReduction(on) => self.set_params(self.mic_ctl_id, &pwconf::noise_params(on), st),
            Cmd::AutoPowerOff(m) => self.hid_set(hid::SET_AUTO_POWER_OFF, m, "Auto power-off", st),
            Cmd::GameVolume(v) => {
                let mut s = config::load();
                s.game_volume = v.clamp(0.0, 1.0);
                let _ = config::save(&s);
                if let Some(g) = &self.game_sink {
                    let _ = run("pactl", &["set-sink-volume", g, &format!("{:.0}%", v * 100.0)]);
                }
            }
            Cmd::VoiceBoost(db) => self.set_params(self.mic_ctl_id, &pwconf::boost_params(db), st),
            Cmd::Preview(clip, surround) => {
                self.stop_preview();
                if let Some(c) = clip {
                    self.start_preview(c, surround, st);
                }
                st.lock().unwrap().preview = self.preview.as_ref().map(|p| p.0);
            }
            Cmd::MicTest => self.mic_test(st),
            Cmd::Persist(s) => {
                if pw_conf_path().exists()
                    && let Err(e) = self.write_conf(&s)
                {
                    toast(st, e);
                }
            }
            Cmd::InstallEngine(s) => {
                match self.install_engine(&s, st) {
                    Ok(()) => toast(st, "Audio engine ready — set Steam's output to Default (Auto)"),
                    Err(e) => toast(st, e),
                }
                busy(st, None);
            }
            Cmd::FixProfile => match &self.card {
                Some(c) => {
                    if let Err(e) = run("pactl", &["set-card-profile", c, GOOD_PROFILE]) {
                        toast(st, e);
                    }
                }
                None => toast(st, "Headset not found"),
            },
            Cmd::Autostart(on) => self.set_autostart(on, st),
            Cmd::InstallSystemEngine(s) => {
                match self.install_engine_system(&s, st, false, false) {
                    Ok(m) => toast(st, format!("{m} — survives Steam's Reset Audio")),
                    Err(e) => toast(st, e),
                }
                busy(st, None);
            }
            Cmd::SystemSetup { udev, overlay } => {
                busy(st, Some("Waiting for the admin password…"));
                match system_setup(udev, overlay, None) {
                    Ok(m) if !m.is_empty() => toast(st, m),
                    Ok(_) => {}
                    Err(e) => toast(st, e),
                }
                busy(st, None);
            }
            Cmd::MicLive(on) => {
                if let Some(mut c) = self.mic_live.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                let target = if self.mic_id.is_some() { Some(MIC_NODE.to_string()) } else { self.mic.clone() };
                if on && let Some(mic) = &target {
                    match Command::new("pw-record")
                        .args(["--target", mic, "--media-role", "Communication", "/dev/null"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        Ok(c) => self.mic_live = Some(c),
                        Err(e) => toast(st, format!("couldn't open the mic: {e}")),
                    }
                }
                st.lock().unwrap().mic_live = self.mic_live.is_some();
            }
        }
    }
}

// ---------------------------------------------------------------- agent

/// The headset settings the user has chosen (unset ones are never sent).
fn headset_values(s: &Settings) -> Vec<(u8, u8, &'static str)> {
    [
        s.auto_power_off.map(|v| (hid::SET_AUTO_POWER_OFF, v, "Auto power-off")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn apply_headset(dev: &mut hid::Device, s: &Settings) {
    for (op, v, what) in headset_values(s) {
        match dev.secom(op, Some(v)) {
            Ok(_) => eprintln!("set {what} = {v}"),
            Err(e) => eprintln!("set {what} failed: {e}"),
        }
    }
}

/// Watches for the engine's config vanishing (Steam "Reset Audio") and rebuilds it.
/// Keep the app's 2.0 / 7.1 MODE in step with what was picked in Steam's audio menu.
fn set_mode(surround: bool) {
    let mut s = config::load();
    if s.surround != surround {
        s.surround = surround;
        let _ = config::save(&s);
        eprintln!("MODE -> {}", if surround { "7.1" } else { "2.0" });
    }
}

/// The output an app (e.g. Steam's audio menu) last asked to be the default.
fn configured_default_sink() -> Option<String> {
    let out = run("pw-metadata", &["-n", "default", "0", "default.configured.audio.sink"]).ok()?;
    let i = out.find("\"name\"")?;
    let rest = &out[i + 6..];
    let start = rest.find('"')? + 1;
    let end = start + rest[start..].find('"')?;
    Some(rest[start..end].to_string())
}

fn engine_watchdog() {
    let mut last_ids: Option<(u32, u32)> = None;
    let st: Shared = std::sync::Arc::default();
    let mut p = Linux::new();
    let mut tick = 0u32;
    loop {
        std::thread::sleep(Duration::from_millis(1500));
        tick += 1;
        // Picking the EQ filter in Steam's menu: a smart filter can't be the default output,
        // so WirePlumber would ignore it. Translate it to the headset (the EQ sits in front).
        // Steam's audio menu is the switch: "GSP 670 Stereo" = 2.0, "GSP 670 Virtual 7.1" = 7.1.
        let configured = configured_default_sink();
        if configured.as_deref() == Some(EQ_NODE) || configured.as_deref() == Some(LEGACY_EQ_NODE) {
            // A smart filter can't be the default output; use the headset (the EQ sits in front).
            p.refresh(&st);
            if let Some(g) = p.game_sink.clone() {
                p.route_to(&g, &st);
                eprintln!("'GSP 670 Stereo' picked -> headset output (EQ applies)");
            }
            set_mode(false);
        } else if configured.as_deref() == Some(SURROUND_NODE) {
            set_mode(true);
        } else if configured.as_deref().is_some_and(|c| c.contains("GSA_70") && c.ends_with("stereo-game")) {
            set_mode(false);
        }
        if tick % 3 != 0 {
            continue;
        }
        if system_engine() {
            if !reset_marker().exists() {
                // Steam "Reset Audio" (or similar) wiped the user's audio state.
                eprintln!("audio reset detected — restoring headset profile, defaults and settings");
                std::thread::sleep(Duration::from_secs(4));
                p.refresh(&st);
                if p.eq_id.is_some() {
                    p.after_engine_up(&config::load(), &st);
                    eprintln!("restored after audio reset");
                }
                continue;
            }
            p.refresh(&st);
            let ids = p.eq_id.zip(p.surround_id);
            if ids.is_some() && ids != last_ids {
                // Engine devices (re)appeared: boot, PipeWire restart. Apply the saved values.
                p.exec_inner(Cmd::ApplyAll(config::load()), &st);
                eprintln!("applied saved settings to the audio engine");
            }
            last_ids = ids;
            continue;
        }
        if !engine_config_missing() {
            continue;
        }
        eprintln!("audio config missing (Steam Reset Audio?) — restoring in a few seconds");
        std::thread::sleep(Duration::from_secs(4)); // let the reset finish restarting audio
        if !engine_config_missing() {
            continue;
        }
        let st: Shared = std::sync::Arc::default();
        let mut p = Linux::new();
        p.refresh(&st);
        match p.install_engine(&config::load(), &st) {
            Ok(()) => eprintln!("audio engine restored"),
            Err(e) => eprintln!("restoring the audio engine failed: {e}"),
        }
    }
}

pub fn agent() {
    eprintln!("epos-linux agent started");
    std::thread::spawn(engine_watchdog);
    loop {
        let Some(path) = hid::find() else {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        };
        let mut dev = match hid::Device::open(path.clone()) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("can't open {}: {e}", path.display());
                std::thread::sleep(Duration::from_secs(10));
                continue;
            }
        };
        eprintln!("dongle at {}", path.display());
        let mut apply_at = Some(Instant::now() + Duration::from_millis(1500));
        let mut last_apply = Instant::now() - Duration::from_secs(3600);
        loop {
            if let Some(t) = apply_at
                && Instant::now() >= t
            {
                apply_headset(&mut dev, &config::load());
                apply_at = None;
                last_apply = Instant::now();
            }
            match dev.read(500) {
                Err(e) => {
                    eprintln!("dongle gone: {e}");
                    break;
                }
                Ok(Some(r)) if r.marker == [0x00, 0x01] && r.payload.len() >= 4 => {
                    // Connection-class events (headset powered on / re-linked).
                    let w0 = u16::from_le_bytes([r.payload[0], r.payload[1]]);
                    let w1 = u16::from_le_bytes([r.payload[2], r.payload[3]]);
                    if (w0 == 0x0006 || w0 == 0x0001) && w1 == 0x00F0 && last_apply.elapsed() > Duration::from_secs(20) && apply_at.is_none() {
                        eprintln!("link event {:02x?}, re-applying shortly", &r.payload[..r.payload.len().min(8)]);
                        apply_at = Some(Instant::now() + Duration::from_secs(2));
                    }
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
