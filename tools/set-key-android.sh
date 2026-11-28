#!/bin/bash
# Development shortcut: puts the Anthropic API key on the connected phone for the debug build of the Android app.
# The key goes from .secrets/anthropic_api_key into the app's private files over USB (never on the command line or
# screen); the app stores it encrypted with the Android Keystore on its next start and deletes the file.
set -e
cd "$(dirname "$0")/.."
key=.secrets/anthropic_api_key
[ -f "$key" ] || { echo "no $key" >&2; exit 1; }
adb shell run-as dev.agora.android sh -c "'cat > files/import-key.txt'" < "$key"
adb shell am force-stop dev.agora.android
echo "key sent; it is imported when the app starts"
