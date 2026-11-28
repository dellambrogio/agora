#!/bin/bash
# Adds Agora to the desktop's app launcher (with its icon) for the current user, running the release build in this
# folder. Undo: rm ~/.local/share/applications/dev.agora.Agora.desktop
#              ~/.local/share/icons/hicolor/scalable/apps/dev.agora.Agora.svg
set -e
cd "$(dirname "$0")/.."
bin="$PWD/target/release/agora"
[ -x "$bin" ] || { echo "build it first: cargo build --release -p agora-gtk" >&2; exit 1; }
share=${XDG_DATA_HOME:-$HOME/.local/share}
install -Dm644 data/icons/dev.agora.Agora.svg "$share/icons/hicolor/scalable/apps/dev.agora.Agora.svg"
sed "s|@EXEC@|$bin|" data/dev.agora.Agora.desktop > "$share/applications/dev.agora.Agora.desktop"
gtk-update-icon-cache -q -t "$share/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$share/applications" 2>/dev/null || true
echo "Agora is in the app launcher."
