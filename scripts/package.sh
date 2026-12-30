#!/bin/sh
# Packs a built program the way install.sh and install.ps1 expect it. Usage: scripts/package.sh linux-x64
set -eu
d=framecraft-$1
rm -rf "$d"
mkdir "$d"
if [ -f target/release/video.exe ]; then cp target/release/video.exe "$d/"; else cp target/release/video "$d/"; fi
cp LICENSE THIRD_PARTY.md README.md library/styles.LICENSE.txt library/stickers.LICENSE.txt assets/fonts/*.txt assets/fonts/LICENSES.md "$d/"
tar czf "$d.tar.gz" "$d"
rm -r "$d"
(sha256sum "$d.tar.gz" 2>/dev/null || shasum -a 256 "$d.tar.gz") > "$d.tar.gz.sha256"
