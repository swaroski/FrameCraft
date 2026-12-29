#!/bin/sh
# Installs FrameCraft on macOS and Linux:
#   curl -fsSL https://raw.githubusercontent.com/swaroski/FrameCraft/main/install.sh | sh
# FRAMECRAFT_BIN changes the folder, FRAMECRAFT_NO_CONNECT=1 leaves your agents alone.
set -eu
main() {
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) name=linux-x64 ;;
    Linux-aarch64 | Linux-arm64) name=linux-arm64 ;;
    Darwin-arm64) name=macos-arm64 ;;
    Darwin-x86_64) name=macos-x64 ;;
    *) echo "There is no ready-made FrameCraft for $(uname -s) $(uname -m). Build it from source: https://github.com/swaroski/FrameCraft#install" >&2; exit 1 ;;
  esac
  from=${FRAMECRAFT_URL:-https://github.com/swaroski/FrameCraft/releases/latest/download}
  bin=${FRAMECRAFT_BIN:-$HOME/.local/bin}
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  file=framecraft-$name.tar.gz
  echo "Downloading FrameCraft for $name"
  for f in "$file" "$file.sha256"; do
    curl -fsSL "$from/$f" -o "$tmp/$f" || { echo "Could not download $from/$f" >&2; exit 1; }
  done
  want=$(cut -d' ' -f1 "$tmp/$file.sha256")
  got=$( (sha256sum "$tmp/$file" 2>/dev/null || shasum -a 256 "$tmp/$file") | cut -d' ' -f1)
  [ -n "$want" ] && [ "$want" = "$got" ] || { echo "The download is damaged: its checksum does not match. Nothing was installed." >&2; exit 1; }
  tar xzf "$tmp/$file" -C "$tmp"
  mkdir -p "$bin"
  # Replacing the file, instead of writing into it, also works while an old copy is running.
  cp "$tmp/framecraft-$name/video" "$bin/.video.new"
  chmod 755 "$bin/.video.new"
  mv -f "$bin/.video.new" "$bin/video"
  "$bin/video" install ffmpeg </dev/null || echo "FFmpeg was not installed. Try again later with: video install ffmpeg" >&2
  if [ "${FRAMECRAFT_NO_CONNECT:-}" != 1 ]; then
    for a in claude codex gemini opencode; do
      if command -v "$a" >/dev/null 2>&1; then "$bin/video" connect "$a" </dev/null || echo "Could not connect $a. Try again later with: video connect $a" >&2; fi
    done
  fi
  echo "Installed $bin/video"
  case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Add it to your path: export PATH=\"$bin:\$PATH\"" ;;
  esac
  echo "Check your computer with: video doctor"
}
main
