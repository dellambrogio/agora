#!/bin/bash
# tools/update-doc.sh [desktop|android]   (both when no argument)
# Takes the README screenshots of both apps from made-up demo data (examples/demo_data.rs), never from your own
# chats, into docs/screenshots/.
#   desktop: needs sway and grim; runs a separate Agora instance on a temporary data folder.
#   phone:   starts an Android emulator (the first virtual device, or AGORA_AVD) without a window, installs a demo
#            build (dev.agora.android.demo) with the demo data, takes the screenshots in Android's demo mode (clean
#            status bar) and shuts the emulator down. A real phone on USB is not touched.
# Either part is skipped, with a note, when its tools or device are missing.
set -e
cd "$(dirname "$0")/.."
out=docs/screenshots
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo run -q --release -p agora-core --example demo_data -- "$tmp/agora.db" >/dev/null

desktop() {
    if ! command -v swaymsg >/dev/null || ! command -v grim >/dev/null || [ -z "$SWAYSOCK" ]; then
        echo "desktop: skipped (needs sway and grim)"
        return
    fi
    cargo build -q --release -p agora-gtk
    local data="$tmp/xdg"
    mkdir -p "$data/agora/models"
    for view in home chat gallery; do
        cp "$tmp/agora.db" "$data/agora/agora.db"
        rm -f "$data/agora/agora.db-wal" "$data/agora/agora.db-shm"
        XDG_DATA_HOME="$data" ./target/release/agora --show "$view" >/dev/null 2>&1 &
        local pid=$!
        sleep 2
        # A floating window of a fixed size, so the screenshots don't depend on the screen layout.
        swaymsg -q "[pid=$pid] floating enable, resize set 1280 800, move position center"
        sleep 1.5
        local rect
        rect=$(swaymsg -t get_tree | python3 -c "
import json, sys
def walk(n):
    if n.get('pid') == $pid:
        r = n['rect']; print(f\"{r['x']},{r['y']} {r['width']}x{r['height']}\"); sys.exit()
    for c in n.get('nodes', []) + n.get('floating_nodes', []): walk(c)
walk(json.load(sys.stdin))")
        grim -g "$rect" "$out/desktop-$view.png"
        kill "$pid"
        wait "$pid" 2>/dev/null || true
    done
    echo "desktop: $out/desktop-{home,chat,gallery}.png"
}

phone() {
    local emulator=${ANDROID_HOME:-$HOME/Android/Sdk}/emulator/emulator
    local avd=${AGORA_AVD:-$("$emulator" -list-avds 2>/dev/null | head -1)}
    if ! command -v adb >/dev/null || [ -z "$avd" ]; then
        echo "phone: skipped (needs adb and an Android virtual device; AGORA_AVD picks one)"
        return
    fi
    tools/android-build.sh --demo >/dev/null
    # Our own emulator on its own port, without a window; any real phone on USB is left alone.
    export ANDROID_SERIAL=emulator-5584
    "$emulator" -avd "$avd" -port 5584 -no-window -no-audio -no-boot-anim -no-snapshot-load -no-snapshot-save \
        >/dev/null 2>&1 &
    local emu=$!
    adb wait-for-device
    until [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do sleep 2; done
    adb shell wm dismiss-keyguard
    adb shell settings put system screen_off_timeout 1800000
    adb shell cmd uimode night yes >/dev/null   # dark, like the desktop screenshots
    local app=dev.agora.android.demo
    adb install -r -g android/app/build/outputs/apk/debug/app-debug.apk >/dev/null
    adb shell run-as $app sh -c "'mkdir -p files && cat > files/agora.db'" < "$tmp/agora.db"
    # Demo mode: a fixed clock, full battery and signal, no notification icons.
    adb shell settings put global sysui_demo_allowed 1
    local demo="adb shell am broadcast -a com.android.systemui.demo -e command"
    $demo enter >/dev/null
    $demo clock -e hhmm 1017 >/dev/null
    $demo battery -e level 100 -e plugged false >/dev/null
    $demo network -e wifi show -e level 4 -e mobile show -e level 4 >/dev/null
    $demo notifications -e visible false >/dev/null
    for view in home chat gallery; do
        adb shell am force-stop $app
        adb shell am start -n $app/dev.agora.android.MainActivity --es show "$view" >/dev/null
        sleep 4
        adb exec-out screencap -p > "$out/phone-$view.png"
    done
    adb emu kill >/dev/null 2>&1 || kill $emu
    wait $emu 2>/dev/null || true
    # A blank screen gives identical images.
    if [ "$(stat -c %s "$out"/phone-*.png | sort -u | wc -l)" -lt 3 ]; then
        echo "phone: the screenshots look blank; run again" >&2
        return 1
    fi
    echo "phone: $out/phone-{home,chat,gallery}.png (emulator $avd)"
}

case "${1:-all}" in
    desktop) desktop ;;
    android) phone ;;
    all) desktop; phone ;;
    *) echo "usage: $0 [desktop|android]" >&2; exit 2 ;;
esac
