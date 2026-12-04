# epos-linux

**Unofficial** Linux control app for EPOS / Sennheiser gaming headsets, starting with the
**GSP 670 + GSA 70** wireless dongle. A native app modelled on the EPOS Gaming Suite layout,
plus a Steam **Quick Access (Decky) overlay** so you can tune sound mid-game.

Not affiliated with or endorsed by EPOS or Sennheiser; product names identify compatible hardware.

## Who this is for

EPOS wound down its gaming division in 2023, so the GSP 670 and its siblings are no longer
being developed and the EPOS Gaming Suite has never had a Linux version. This project exists
to keep **existing owners'** headsets fully usable on Linux, Steam Deck-style handhelds and
Bazzite / SteamOS gaming PCs.

**Supported today:** GSP 670 headset with the **GSA 70** wireless dongle (USB `1395:0300`,
firmware 3.14.2). Other models are not tested yet.

**Have a different EPOS / Sennheiser headset?** Open an issue with the model, its dongle, and the
output of `lsusb` and `pactl list cards short`. We're happy to look into adding it — most of the
app (EQ, virtual 7.1, mic processing, overlay) works with any PipeWire device, so new models are
usually a small profile plus any model-specific controls.

## Install

```
curl -fsSL https://raw.githubusercontent.com/andrewrduncan/epos-linux/main/install.sh | bash
```

This downloads the latest **AppImage** from Releases to `~/Applications`, then sets up the menu
entry, background agent, audio engine and — after one password prompt — headset access and the
Steam **Decky overlay** (if Decky Loader is installed). To add it to Steam Gaming Mode, add
`~/.local/bin/epos-linux` as a non-Steam game.

Prefer to do it by hand? Download `epos-linux-x86_64.AppImage` from Releases (or use Gear Lever),
run it, and use the **Settings** tab to enable headset access and install the overlay. The admin
steps need Desktop Mode (Gaming Mode can't show a password prompt).

## Features

- **10-band EQ** with presets and your own saved presets. Gain-corrected: the sound and the
  curve pass through the points you set.
- **Virtual 7.1 surround** (HeSuVi GSX HRIR) with room reverb, as a PipeWire output games can pick.
- **Mic processing**: RNNoise noise suppression, voice boost (compressor + limiter, no clipping),
  low-latency software sidetone.
- **Headset control** over the dongle's HID channel: device info, auto power-off.
- **Sound test** that loops through your EQ: noise / 7.1 walk-around, plus your own clips.
- **Controller-friendly** full-screen mode for Steam Gaming Mode, and a **Decky** overlay.
- Background **agent** re-applies headset settings when it reconnects.

## How it works

Everything runs in PipeWire (`filter-chain`), so there is no kernel module:

```
games (7.1) -> "GSP 670 Virtual 7.1" --HRTF + reverb--> "GSP 670 Game (EQ)" --EQ--> GSA 70 Game
headset mic -> RNNoise -> compressor -> "GSP 670 Mic"          (raw mic -> sidetone -> headset)
```

## GSA 70 notes (firmware 3.14.2)

- Linux exposes **Game** (stereo) and **Chat** (mono) outputs. With both open, Game goes silent:
  use the *Game output + Chat mic* profile (the app sets this).
- The dongle's own sidetone / noise-reduction commands are accepted but have no effect, so
  both are done in software here.
- 512-sample buffers are the floor for low-latency paths; 256 causes underruns.

## Your own test clips

Drop `music`, `game` or `voice` files (`.mp3 .wav .flac .ogg .opus`) into
`~/.local/share/epos-linux/previews/`. They appear in the SOUND TEST row; an 8-channel WAV/FLAC
plays as true 7.1. Nothing is bundled.

## Build

```
cargo build --release                      # app; on Linux needs libudev headers (use distrobox on immutable distros)
cd decky && pnpm install && pnpm build     # Decky overlay
packaging/build-appimage.sh                # AppImage + overlay zip into out/
```

Releases are built by GitHub Actions: pushing a `v*` tag builds the AppImage on Ubuntu 22.04
(runs on any newer distro) and publishes it with the overlay zip and `install.sh`.

The UI also builds on macOS with a simulated headset for development.

## Credits

- Headset protocol: [gsp670-linux](https://github.com/mrcanofcatfood/gsp670-linux) (MIT)
- Surround filter: HeSuVi GSX HRIR (downloaded at setup, not bundled)
- PipeWire, RNNoise (noise-suppression-for-voice), CAPS plugins
