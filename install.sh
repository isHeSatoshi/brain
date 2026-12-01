#!/usr/bin/env bash
# Installs Brain for the current user on Linux.
#   curl -fsSL https://raw.githubusercontent.com/isHeSatoshi/brain/main/install.sh | bash
#   ... | bash -s -- --uninstall
set -euo pipefail

REPO="isHeSatoshi/brain"
BIN="$HOME/.local/bin/brain"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"

say() { printf '\033[1m%s\033[0m\n' "$*"; }
die() { printf 'Error: %s\n' "$*" >&2; exit 1; }

if [ "${1:-}" = "--uninstall" ]; then
  "$BIN" quit 2>/dev/null || true
  rm -f "$BIN" "$APPS/brain.desktop" "$ICONS"/*/apps/brain.png "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/brain.desktop"
  say "Brain removed. Your settings and memory stay in ~/.config/brain."
  exit 0
fi

[ "$(uname -s)" = Linux ] || die "this script is for Linux. Download Brain for macOS or Windows from https://github.com/$REPO/releases"
[ "$(uname -m)" = x86_64 ] || die "only x86_64 builds exist so far."

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
deb="${BRAIN_DEB:-}"
if [ -z "$deb" ]; then
  json="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest")" || die "could not reach GitHub."
  url="$(printf '%s' "$json" | grep -o '"browser_download_url": *"[^"]*_amd64\.deb"' | sed -n 1p | cut -d'"' -f4)" || true
  [ -n "$url" ] || die "could not find a release to download."
  say "Downloading ${url##*/}"
  curl -fL --progress-bar -o "$tmp/brain.deb" "$url"
  deb="$tmp/brain.deb"
fi

# Brain needs the system WebKitGTK 4.1 and an app-indicator library.
if ! ldconfig -p 2>/dev/null | grep 'libwebkit2gtk-4.1\.so\.0' >/dev/null; then
  say "Installing WebKitGTK (needs your password)"
  if command -v pacman >/dev/null; then sudo pacman -S --needed --noconfirm webkit2gtk-4.1 libayatana-appindicator
  elif command -v apt-get >/dev/null; then sudo apt-get install -y libwebkit2gtk-4.1-0 libayatana-appindicator3-1
  elif command -v dnf >/dev/null; then sudo dnf install -y webkit2gtk4.1 libayatana-appindicator-gtk3
  else die "install WebKitGTK 4.1 with your package manager, then run this again."
  fi
fi

cd "$tmp"
if command -v bsdtar >/dev/null; then bsdtar -xf "$deb"; else ar x "$deb"; fi
tar -xf data.tar.*

install -Dm755 usr/bin/brain "$BIN"
for size in 32x32 128x128; do
  install -Dm644 "usr/share/icons/hicolor/$size/apps/brain.png" "$ICONS/$size/apps/brain.png"
done
mkdir -p "$APPS"
cat > "$APPS/brain.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Brain
GenericName=Voice agent
Comment=Talk to your coding agent from anywhere
Exec="$BIN"
Icon=brain
StartupWMClass=brain
Categories=Development;Utility;
Keywords=voice;agent;dictation;droid;claude;codex;gemini;
Terminal=false
DESKTOP
update-desktop-database "$APPS" 2>/dev/null || true
gtk-update-icon-cache -q -t "$ICONS" 2>/dev/null || true

missing=()
if [ -n "${WAYLAND_DISPLAY:-}" ]; then
  command -v wtype >/dev/null || missing+=(wtype)
  command -v wl-copy >/dev/null || missing+=(wl-clipboard)
  command -v grim >/dev/null || missing+=(grim)
else
  command -v xdotool >/dev/null || missing+=(xdotool)
  command -v xclip >/dev/null || command -v xsel >/dev/null || missing+=(xclip)
  command -v scrot >/dev/null || missing+=(scrot)
fi
command -v secret-tool >/dev/null || missing+=(libsecret)

"$BIN" quit 2>/dev/null || true
sleep 0.5
nohup "$BIN" >/dev/null 2>&1 &

say "Brain is installed and running."
echo "Find it in your app launcher as Brain. Its settings window is open now."
if [ ${#missing[@]} -gt 0 ]; then
  echo "Optional packages for pasting, screenshots, and Factory keyring voice: ${missing[*]}"
fi
