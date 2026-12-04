//! Simulated headset for building the UI on a Mac (or Linux with GSP_MOCK=1).

use super::{Cmd, Hid, Platform, Shared, busy, toast};

pub struct Mock {
    game_volume: f32,
    mic_volume: f32,
    engine: bool,
    agent: bool,
}

impl Default for Mock {
    fn default() -> Self {
        Self { game_volume: 0.8, mic_volume: 1.0, engine: true, agent: true }
    }
}

impl Platform for Mock {
    fn refresh(&mut self, st: &Shared) {
        let mut s = st.lock().unwrap();
        s.mock = true;
        s.hid = Hid::Ready;
        s.device_name = Some("EPOS GSA 70".into());
        s.firmware = Some("3.14.2".into());
        s.serial = Some("A0000000000000000".into());
        s.game_sink = true;
        s.profile = Some("output:stereo-game+input:mono-chat".into());
        s.profile_ok = true;
        s.engine_installed = self.engine;
        s.engine_running = self.engine;
        s.surround_running = self.engine;
        s.game_volume = Some(self.game_volume);
        s.mic_volume = Some(self.mic_volume);
        s.agent_enabled = self.agent;
        s.udev_ok = true;
        s.engine_system = true;
        s.decky_present = true;
        s.overlay_installed = true;
    }

    fn exec(&mut self, cmd: Cmd, st: &Shared) {
        match cmd {
            Cmd::GameVolume(v) => self.game_volume = v,
            Cmd::VoiceBoost(_) => {}
            Cmd::Sidetone(v) => toast(st, format!("Sidetone {v}")),
            Cmd::NoiseReduction(on) => toast(st, format!("Noise reduction {}", if on { "on" } else { "off" })),
            Cmd::AutoPowerOff(m) => toast(st, if m == 0 { "Auto power-off: never".into() } else { format!("Auto power-off: {m} min") }),
            Cmd::Surround(on) => toast(st, if on { "Virtual 7.1 on" } else { "Stereo (2.0)" }),
            Cmd::MicTest => {
                busy(st, Some("Recording… speak now"));
                std::thread::sleep(std::time::Duration::from_secs(3));
                busy(st, Some("Playing back…"));
                std::thread::sleep(std::time::Duration::from_secs(2));
                busy(st, None);
            }
            Cmd::InstallEngine(_) => {
                busy(st, Some("Setting up the audio engine…"));
                std::thread::sleep(std::time::Duration::from_secs(2));
                busy(st, None);
                self.engine = true;
                toast(st, "Audio engine ready");
            }
            Cmd::InstallSystemEngine(_) => {
                self.engine = true;
                toast(st, "(simulated) system-wide engine installed");
            }
            Cmd::FixProfile => toast(st, "Headset set to Game + mic"),
            Cmd::Autostart(on) => self.agent = on,
            Cmd::MicLive(on) => st.lock().unwrap().mic_live = on,
            Cmd::SystemSetup { .. } => toast(st, "(simulated) system setup done"),
            Cmd::Preview(c, _) => st.lock().unwrap().preview = c,
            Cmd::Eq(_) | Cmd::Reverb(_) | Cmd::Persist(_) | Cmd::ApplyAll(_) => {}
        }
        self.refresh(st);
    }
}
