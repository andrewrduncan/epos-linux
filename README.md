# epos-linux

**Unofficial** Linux control app for EPOS / Sennheiser gaming headsets, starting with the
**GSP 670 + GSA 70** wireless dongle. A native app modelled on the EPOS Gaming Suite layout,
plus a Steam **Quick Access (Decky) overlay** so you can tune sound mid-game.

Not affiliated with or endorsed by EPOS or Sennheiser; product names identify compatible hardware.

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
cargo build --release            # app; on Linux needs libudev headers (distrobox on immutable distros)
cd decky && pnpm install && pnpm build   # Decky overlay
```

The UI also builds on macOS with a simulated headset for development.

## Credits

- Headset protocol: [gsp670-linux](https://github.com/mrcanofcatfood/gsp670-linux) (MIT)
- Surround filter: HeSuVi GSX HRIR (downloaded at setup, not bundled)
- PipeWire, RNNoise (noise-suppression-for-voice), CAPS plugins
