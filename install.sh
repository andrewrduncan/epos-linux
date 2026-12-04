#!/usr/bin/env bash
# epos-linux installer: downloads the latest AppImage and runs its setup.
#   curl -fsSL https://raw.githubusercontent.com/andrewrduncan/epos-linux/main/install.sh | bash
# Asks for your password once (headset access rule and, if Decky Loader is installed, the Steam overlay).
set -euo pipefail
REPO=andrewrduncan/epos-linux
DEST="$HOME/Applications"
APP="$DEST/epos-linux.AppImage"

if [ "$(uname -m)" != "x86_64" ]; then echo "epos-linux: only x86_64 builds are published" >&2; exit 1; fi
echo "Downloading the latest epos-linux release…"
URL=$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
  | grep -o '"browser_download_url": *"[^"]*epos-linux-x86_64.AppImage"' | head -1 | cut -d'"' -f4)
[ -n "$URL" ] || { echo "No release found at github.com/$REPO" >&2; exit 1; }
mkdir -p "$DEST"
curl -fL --progress-bar -o "$APP.part" "$URL"
mv "$APP.part" "$APP"
chmod +x "$APP"

# Use sudo (this terminal) for the admin steps rather than a desktop password dialog.
EPOS_USE_SUDO=1 "$APP" --setup
