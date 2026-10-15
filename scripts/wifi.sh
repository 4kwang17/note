#!/usr/bin/env bash
# Starts Notes with sharing on your Wi-Fi turned on, and prints the address that other
# devices on the same network enter under "Connect to a server".
#   scripts/wifi.sh            # build if needed, then run
# Same as Settings → Server → "Let other devices on your network join"; turn it off there.
set -euo pipefail
cd "$(dirname "$0")/.."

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
