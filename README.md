# epos-linux

**Unofficial** Linux control app for the **EPOS / Sennheiser GSP 670** wireless gaming headset
and its **GSA 70** dongle: a 10-band EQ, virtual 7.1 surround, mic processing and sidetone,
with an interface modelled on the EPOS Gaming Suite and a Steam **Quick Access overlay** so
you can tune sound mid-game.

Built for Bazzite / SteamOS gaming PCs and handhelds, and works on any Linux desktop with
PipeWire.

> Not affiliated with or endorsed by EPOS or Sennheiser. Product names identify compatible
> hardware.

![Audio tab: EQ curve, 2.0 / 7.1, reverb and sound test](docs/screenshots/audio.png)

## Who this is for

EPOS wound down its gaming division in 2023, and the EPOS Gaming Suite never had a Linux
version. This project keeps **existing owners'** headsets fully usable on Linux.

**Supported today:** GSP 670 headset with the **GSA 70** wireless dongle (USB `1395:0300`,
tested on dongle firmware 3.14.2).

**Own a different EPOS / Sennheiser headset?** You're welcome to
[open an issue](https://github.com/andrewrduncan/epos-linux/issues) asking for it. Every
request will be reviewed and considered. Include the model, its dongle (if any), and the
output of `lsusb` and `pactl list cards short`. Most of the app (EQ, virtual 7.1, mic
processing, overlay) works with any PipeWire device, so a new model is often a small profile
plus any model-specific controls.

## Features

| | |
|---|---|
| **10-band EQ** | 32 Hz – 16 kHz, ±12 dB, drag the curve or use presets (Flat, Game, Footsteps, Music, Movie, Bass Boost) and save your own. Gain-corrected, so the sound and the curve pass through exactly the points you set. |
| **Virtual 7.1 surround** | HRTF virtualisation (HeSuVi GSX filter) with adjustable room reverb. Games set to 7.1 output get positional audio on the stereo headset. |
| **Mic processing** | AI noise suppression (RNNoise), voice boost (compressor + limiter, louder without clipping), and low-latency software sidetone. |
| **Sound test** | Noise test (left / right / both, or a 7.1 walk-around) that loops through your EQ, plus your own music / game / voice clips (see below). |
| **Steam integration** | Shows up in Steam's audio menu as `epos_linux.stereo` and `epos_linux.surround`; a controller-friendly full-screen mode for Gaming Mode; a **Decky** overlay in the Quick Access menu. |
| **Resilient** | The audio engine installs system-wide, so Steam's *Reset Audio*, reboots and audio restarts don't remove it; a background agent restores your output, mic, volume and settings within seconds. |
| **Headset control** | Device info (firmware, serial) and auto power-off over the dongle's control channel. |

### Interface

| Microphone | Settings |
|---|---|
| ![Mic tab: sidetone, noise reduction, voice boost, mic test](docs/screenshots/mic.png) | ![Settings tab: device info, power-off, agent, engine](docs/screenshots/settings.png) |

![Preset menu](docs/screenshots/audio-presets.png)

Everything works with mouse, keyboard or controller. With a controller: the D-pad / stick moves
between controls, **A** grabs a slider or EQ point (directions then change it; **A**/**B**
lets go), **LB/RB** switch tabs, **Y** resets an EQ point.

## Install

Requirements: x86_64 Linux with **PipeWire** and **WirePlumber 0.5+** (Bazzite, SteamOS,
Fedora 40+, Arch, Ubuntu 24.04+ and similar). Decky Loader is optional (only for the overlay).

**One line** (in a terminal / Desktop Mode):

```sh
curl -fsSL https://raw.githubusercontent.com/andrewrduncan/epos-linux/main/install.sh | bash
```

It downloads the latest AppImage from [Releases](https://github.com/andrewrduncan/epos-linux/releases)
to `~/Applications`, then sets up:

- the menu entry and the `~/.local/bin/epos-linux` command
- the background agent
- after **one password prompt**: the system-wide audio engine, headset control access, and the
  Steam overlay (if Decky Loader is installed)

Plug the dongle in first so the audio engine can be set up straight away.

**By hand:** download `epos-linux-x86_64.AppImage` from Releases (or use Gear Lever), run it,
and use the **Settings** tab to install the audio engine, enable headset access and install the
overlay. The password prompts need Desktop Mode (Gaming Mode can't show them).

**Gaming Mode:** add `~/.local/bin/epos-linux` to Steam as a non-Steam game to open the app
full-screen from your library.

## Using it

- **Steam audio output:** pick **`epos_linux.surround`** for virtual 7.1 or
  **`epos_linux.stereo`** for stereo; both include your EQ. (Picking the plain *EPOS GSA 70*
  device also gets the EQ, in stereo.) The app's 2.0 / 7.1 MODE follows what you pick.
- **Steam audio input:** **Default** (or *GSP 670 Mic*) uses the processed mic.
- **In games:** for 7.1, set the game's audio output to 7.1 / surround as well.
- **Mid-game:** open the Quick Access menu (**⋯**, or Steam/Guide + A), plug icon →
  **EPOS Linux**: presets, 2.0 / 7.1, reverb, volume, all 10 EQ bands, sidetone, noise
  reduction and voice boost.

### Your own test clips

Drop files named `music`, `game` or `voice` (`.mp3 .wav .flac .ogg .opus`) into
`~/.local/share/epos-linux/previews/`. They appear in the SOUND TEST row and loop through your
EQ. An 8-channel WAV/FLAC plays as true 7.1. Nothing is bundled with the app.

## How it works

Everything runs in PipeWire, so there's no kernel module:

```
games (7.1) -> epos_linux.surround --HRTF + reverb--> \
games (2.0) --------------------------------------------> [EQ smart filter] -> GSA 70 Game channel
headset mic -> RNNoise -> compressor/limiter -> GSP 670 Mic        (raw mic -> sidetone -> headset)
```

- The EQ is a WirePlumber **smart filter** on the headset output (the same mechanism Valve uses
  for the Steam Deck speakers), so anything played to the headset passes through it.
- The engine lives in `/etc/pipewire`, `/etc/wireplumber` and `/var/lib/epos-linux`; your EQ,
  presets and mic settings live in `~/.config/epos-linux`.
- WirePlumber rules keep the headset on its **Game + mic** profile, make the headset output
  clock the audio graph, and give the dongle buffers large enough to run cleanly.

### GSA 70 notes (firmware 3.14.2)

- Linux exposes **Game** (stereo) and **Chat** (mono) outputs. With both open, Game goes silent,
  so the app uses *Game output + Chat mic*.
- The dongle accepts its sidetone / noise-reduction commands but they have no effect, so both
  are done in software.
- The dongle can't drive audio with the default small USB buffers (it underruns continuously);
  the app sets 1024-frame buffers.

## Troubleshooting

| Problem | Fix |
|---|---|
| No sound in the headset | Settings → **REPAIR**, or run `epos-linux --setup`. Check Steam's output is `epos_linux.surround` / `epos_linux.stereo`. |
| Outputs missing from Steam's menu | Close and reopen Steam's Settings; after audio changes Steam's list can be stale. |
| "Gaming Mode can't show a password prompt" | Run the install / admin step once from Desktop Mode. |
| Overlay missing | Decky must be on the **stable** channel; reinstall the overlay from Settings. |
| Check what the app sees | `epos-linux --status` |

## Uninstall

```sh
systemctl --user disable --now epos-linux-agent
rm -f ~/.local/bin/epos-linux ~/Applications/epos-linux.AppImage ~/.local/share/applications/epos-linux.desktop
rm -rf ~/.config/epos-linux ~/.local/share/epos-linux ~/.config/systemd/user/epos-linux-agent.service
sudo rm -rf /etc/pipewire/pipewire.conf.d/60-epos-linux.conf /etc/wireplumber/wireplumber.conf.d/5?-epos-linux-*.conf \
  /var/lib/epos-linux /etc/udev/rules.d/70-epos-linux.rules ~/homebrew/plugins/epos-linux
systemctl --user restart pipewire pipewire-pulse wireplumber
```

## Build from source

```sh
cargo build --release                      # app (on Linux needs libudev headers; use distrobox on immutable distros)
cd decky && pnpm install && pnpm build     # Decky overlay
packaging/build-appimage.sh                # AppImage + overlay zip into out/
```

The UI also builds on macOS with a simulated headset for development. Releases are built by
GitHub Actions: pushing a `v*` tag builds the AppImage on Ubuntu 22.04 and publishes it with the
overlay zip and `install.sh`.

## Credits

- Headset protocol: [gsp670-linux](https://github.com/mrcanofcatfood/gsp670-linux) (MIT)
- Surround filter: [HeSuVi](https://sourceforge.net/projects/hesuvi/) GSX HRIR (downloaded at setup, not bundled)
- PipeWire, WirePlumber, RNNoise (noise-suppression-for-voice), CAPS audio plugins

## License

MIT, see [LICENSE](LICENSE).
