#!/bin/bash
# Put the Anthropic API key into Agora's keyring entry, so it needn't be typed or pasted into the app.
# The key isn't shown, logged, or passed on a command line (it goes to `agora --set-key` on stdin).
#   tools/set-key.sh               takes it from .secrets/anthropic_api_key if there (not in git), else asks
#   tools/set-key.sh --clipboard   takes it from the clipboard (copy it first)
# The file holds the key alone (sk-ant-...) or ANTHROPIC_API_KEY=sk-ant-...
#   AGORA=path/to/agora tools/set-key.sh   use another build (default: target/release, else target/debug)
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
AGORA=${AGORA:-$ROOT/target/release/agora}
[[ -x "$AGORA" ]] || AGORA=$ROOT/target/debug/agora
[[ -x "$AGORA" ]] || { echo "Build Agora first: cargo build -p agora-gtk"; exit 1; }

FILE="$ROOT/.secrets/anthropic_api_key"
if [[ "$1" == "--clipboard" ]]; then
    KEY=$(wl-paste -n 2>/dev/null || xclip -o -selection clipboard 2>/dev/null || true)
elif [[ -f "$FILE" ]]; then
    KEY=$(sed -n 's/^\(export \)\{0,1\}\(ANTHROPIC_API_KEY=\)\{0,1\}["'"'"']\{0,1\}\(sk-ant-[A-Za-z0-9_-]*\).*/\3/p' "$FILE" | head -1)
else
    read -rsp "Anthropic API key (sk-ant-..., not shown): " KEY; echo
fi
KEY=${KEY//[[:space:]]/}
[[ "$KEY" == sk-ant-* ]] || { echo "That doesn't look like a key (sk-ant-...)."; exit 1; }
[[ "$KEY" =~ ^[A-Za-z0-9_-]+$ ]] || { echo "Unexpected characters in the key."; exit 1; }

printf '%s' "$KEY" | "$AGORA" --set-key
unset KEY
