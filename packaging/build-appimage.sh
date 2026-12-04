#!/usr/bin/env bash
# Build out/epos-linux-x86_64.AppImage (app + bundled Decky overlay) and out/epos-linux-decky.zip.
# Expects: target/release/epos-linux and decky/dist/index.js already built.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=out; APPDIR=$OUT/AppDir
rm -rf "$OUT"; mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/epos-linux/decky/dist"

install -m 755 target/release/epos-linux "$APPDIR/usr/bin/epos-linux"
install -m 644 packaging/epos-linux.png "$APPDIR/epos-linux.png"
install -m 644 packaging/epos-linux.desktop "$APPDIR/epos-linux.desktop"
ln -s usr/bin/epos-linux "$APPDIR/AppRun"
for f in plugin.json main.py package.json; do install -m 644 "decky/$f" "$APPDIR/usr/share/epos-linux/decky/"; done
install -m 644 decky/dist/index.js "$APPDIR/usr/share/epos-linux/decky/dist/"

# Decky overlay as a standalone zip too (folder layout Decky expects).
(cd "$APPDIR/usr/share/epos-linux" && cp -r decky epos-linux && zip -qr "$OLDPWD/$OUT/epos-linux-decky.zip" epos-linux && rm -rf epos-linux)

TOOL=$OUT/appimagetool
curl -fsSL -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
chmod +x "$TOOL"
ARCH=x86_64 "$TOOL" --appimage-extract-and-run "$APPDIR" "$OUT/epos-linux-x86_64.AppImage"
ls -la "$OUT"
