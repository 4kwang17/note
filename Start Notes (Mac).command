#!/usr/bin/env bash
# Double-click this file in Finder to open Notes.
# The first time, it installs what's missing (with your OK) and builds the app, which takes
# about 10 minutes. After that it opens Notes straight away, rebuilding only when the code
# changed (after `git pull`).
set -uo pipefail
cd "$(dirname "$0")"

say() { printf '\n%s\n' "$*"; }
finish() {
  say "$1"
  read -n 1 -s -r -p "Press any key to close this window."
  echo
  exit "${2:-1}"
}

# Apple's developer tools: the compiler and linker the build needs.
if ! xcode-select -p >/dev/null 2>&1; then
  say "Notes needs Apple's developer tools first. A window will ask to install them: click Install."
  xcode-select --install >/dev/null 2>&1
  finish "When they're installed, double-click this file again."
fi

# Rust, the language Notes is written in.
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
if ! command -v cargo >/dev/null 2>&1; then
  say "Notes is built with Rust, which isn't installed yet."
  read -r -p "Install Rust now? (y/n) " answer
  case "$answer" in
    y | Y | yes | Yes) ;;
    *) finish "Nothing was installed. Double-click this file again when you're ready." ;;
  esac
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y || finish "Rust couldn't be installed. Check your internet connection and try again."
  . "$HOME/.cargo/env"
fi

APP="target/release/bundle/Notes.app"
if [ ! -d "$APP" ]; then
  say "Building Notes for the first time. This takes about 10 minutes; you can leave this window open."
else
  say "Checking for changes…"
fi
cargo build --release -p note-app -p note-server || finish "Building Notes failed. The messages above say why."
# Pack the app again when the build is newer than it.
if [ ! -d "$APP" ] || [ target/release/notes -nt "$APP/Contents/MacOS/Notes" ]; then
  scripts/bundle-macos.sh >/dev/null || finish "Making Notes.app failed. The messages above say why."
fi

open "$APP"
say "Notes is open. You can close this window."
exit 0
