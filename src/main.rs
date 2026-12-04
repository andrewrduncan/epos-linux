#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! EPOS Linux: EQ, virtual 7.1, sidetone and noise reduction for the
//! EPOS / Sennheiser GSP 670 + GSA 70 on Linux (UI also builds on macOS with a
//! simulated headset).
//!
//!   epos-linux               open the app
//!   epos-linux --fullscreen  open fullscreen (automatic under Steam Gaming Mode)
//!   epos-linux --agent       background agent (re-applies headset settings on reconnect)
//!   epos-linux --apply       push the saved settings once and exit
//!   epos-linux --setup       install everything (link, menu entry, agent, engine, admin steps)
//!   epos-linux --status      print what the backend sees
//!   epos-linux --state       settings + status as JSON (for the Decky overlay)
//!   epos-linux --set JSON    change settings live, e.g. '{"preset":"GAME"}' or '{"band":[7,3.5]}'
//!   epos-linux --install-engine  set up the PipeWire EQ / 7.1 engine (restarts PipeWire)

mod backend;
mod config;
mod dsp;
mod gamepad;
#[cfg(target_os = "linux")]
mod hid;
mod png;
mod pwconf;
mod sounds;
mod ui;

fn main() -> eframe::Result {
    config::migrate_legacy();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("--agent") {
        backend::run_agent();
        return Ok(());
    }
    if has("--apply") {
        backend::apply_once();
        return Ok(());
    }
    if has("--setup") {
        backend::setup_cli();
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    backend::self_heal();
    if has("--state") {
        backend::cli_state();
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--set") {
        if let Err(e) = backend::cli_set(args.get(i + 1).map(String::as_str).unwrap_or("{}")) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if has("--status") {
        backend::print_status();
        return Ok(());
    }
    if has("--install-engine") {
        backend::install_engine_cli();
        return Ok(());
    }
    // Gaming Mode runs apps under gamescope; go fullscreen there.
    let fullscreen = has("--fullscreen") || std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some() || std::env::var_os("SteamGamepadUI").is_some();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("EPOS Linux")
            .with_app_id("epos-linux")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([900.0, 560.0])
            .with_decorations(false)
            .with_fullscreen(fullscreen),
        ..Default::default()
    };
    eframe::run_native("EPOS Linux", opts, Box::new(|cc| Ok(Box::new(ui::App::new(cc)))))
}
