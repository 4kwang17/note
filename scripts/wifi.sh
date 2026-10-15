#!/usr/bin/env bash
# Starts Notes with sharing on your Wi-Fi turned on, and prints the address that other
# devices on the same network enter under "Connect to a server".
#   scripts/wifi.sh            # build if needed, then run
# Same as Settings → Server → "Let other devices on your network join"; turn it off there.
set -euo pipefail
cd "$(dirname "$0")/.."

# A vault is shared by syncing its folder, not over the network.
prefs="${NOTES_HOME:-$HOME/Library/Application Support/app.Notes.Notes}/prefs.json"
if [ -f "$prefs" ] && grep -Eq '"kind": *"vault"' "$prefs"; then
  echo "Notes is set to a vault, a folder of Markdown files: share it by syncing the folder"
  echo "(iCloud Drive, Dropbox, git). To write together live over Wi-Fi instead, close the"
  echo "vault (workspace menu → Close vault), choose \"Host a server on this computer for"
  echo "others…\" on the start screen, then run this again."
  exit 1
fi

ip=""
for dev in en0 en1 en2; do
  ip=$(ipconfig getifaddr "$dev" 2>/dev/null || true)
  [ -n "$ip" ] && break
done

if [ -n "$ip" ]; then
  echo "Other devices on this Wi-Fi connect to:  http://$ip:7878"
  echo "(If that port is busy, Settings → Server shows the address in use.)"
else
  echo "This Mac doesn't seem to be on a network; others can't join until it is."
fi
echo "Only people you invite (Settings → Invites) can create an account."
echo

cargo run --release -q -p note-app -- --wifi
