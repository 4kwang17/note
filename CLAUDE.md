# CLAUDE.md

Notes: a desktop notes app in Rust (pages inside pages, block editor, live collaboration, calendar, health log, link graph, import/export). User-facing docs: README.md is a short landing page (screenshots, links); the full guides are docs/README.en.md, docs/README.ko.md and docs/README.ja.md, with images in docs/images/.

## Commands

```bash
cargo test --workspace --no-fail-fast      # all tests (~470); must stay green
cargo clippy --workspace --all-targets     # must stay at 0 warnings
cargo test -p note-app --test <name>screens -- --nocapture    # UI walkthroughs; PNGs under target/tmp/ (the test prints each path; NOTES_SCREENS=dir overrides)
scripts/bundle-macos.sh                    # target/release/bundle/Notes.app + note-server
scripts/wifi.sh                            # run the app with LAN sharing on (notes --wifi), printing the Wi-Fi address
NOTES_HOME=$(mktemp -d) target/release/bundle/Notes.app/Contents/MacOS/Notes   # try a build without touching real data
```

Do **not** run `cargo fmt`: the code isn't formatted with default rustfmt settings (long single-line expressions are the house style), and it would rewrite thousands of lines.

## Layout

- `crates/note-core`: no I/O. Page bodies as yrs (Yjs) documents (`doc/`), rich text, Markdown in/out, fractional ordering keys (`position.rs`), access rules (`tree.rs`), export (`export/`), import planning (`import/`: archive, syntax, table, html, ics, data, and the planner in `mod.rs`), calendar/health/graph rules, API types (`api.rs`).
- `crates/note-server`: Axum + SQLite (rusqlite). One module per area (`pages.rs`, `sharing.rs`, `calendar.rs`, `health.rs`, `import_api.rs`, `export_api.rs`, `ws.rs` for live sync, `hub.rs` for open docs and change notices). Access checks are in the handlers (`access.rs`). Integration tests in `tests/` use `tests/common/mod.rs` (`Api` helper against a real server).
- `crates/note-app`: eframe/egui. `net.rs` (HTTP + WebSocket client), `app.rs` (State and actions), `editor/` (block editor), `ui/` (screens; `ui/import.rs` is the import dialog). Tests in `tests/` drive the real app headlessly with egui_kittest, against an in-process server.

## Conventions

- Match the surrounding code: comment density, naming, and the long-line style.
- New behaviour gets tests at the right level: core unit tests next to the code, server API tests in `crates/note-server/tests/`, UI flows in `crates/note-app/tests/` (with screenshots for visible UI; look at them).
- The three guides in docs/ have the same structure (a non-technical user part, then a developer part) and the same `<a name>` section anchors, which README.md links to. A change to one goes into all three. Screenshots in docs/images/ come from the `*screens` tests (`NOTES_SCREENS=dir`); the icon from `notes --write-icon dir`. UI labels stay in English in the Korean and Japanese versions, in bold, with a translation in parentheses where helpful.
- User-facing text (README, UI strings) doesn't mention other apps the project was derived from. Comparing with Notion only as an import source is fine.
- Commit or push only when asked. Remote: https://github.com/4kwang17/note (branch `main`).

## Decisions

- Desktop app only (no web or mobile client). Invite and share links open a short server-rendered page explaining how to open them in the app.
- The app always talks to a note-server. "Use on this computer" runs one in-process; network sharing binds it to all interfaces after a restart.
- Accounts are email + password only.
- Equations render as Unicode; emoji use the bundled monochrome Noto Emoji font (egui can't draw colour emoji).
- Import plans first (`note_core::import::plan_import`, pure), then the server writes the plan in one transaction. Events and health rows are deduplicated; pages are not. Health logs can only be imported as the importing user's own.

## Known limitations

- Sessions never expire.
- Moving a page under an unknown page returns 403, not 404.
- Avatars are viewable by any signed-in user.
- Dragging a calendar event changes only its day.
- Import limits: 100 MB per import, 10 MB per file, 1,000 CSV rows, recurring events up to 1 year ahead and 500 per series. Notion icons are lost in Markdown exports; HTML import drops image widths and images in table cells.
