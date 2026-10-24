# CLAUDE.md

Notes: a desktop notes app in Rust (pages inside pages, block editor, calendar, health log, link graph, picture and video gallery, import/export). Notes live in a vault (a folder of Markdown files) by default, or on a server for live collaboration. User-facing docs: README.md is a short landing page (screenshots, links); the full guides are docs/README.en.md, docs/README.ko.md and docs/README.ja.md, with images in docs/images/.

## Commands

```bash
cargo test --workspace --no-fail-fast      # all tests (~490); must stay green
cargo clippy --workspace --all-targets     # must stay at 0 warnings
cargo test -p note-app --test <name>screens -- --nocapture    # UI walkthroughs; PNGs under target/tmp/ (the test prints each path; NOTES_SCREENS=dir overrides)
scripts/bundle-macos.sh                    # target/release/bundle/Notes.app + note-server
scripts/wifi.sh                            # run the app hosting its server on the LAN (notes --wifi); refuses in vault mode
NOTES_HOME=$(mktemp -d) target/release/bundle/Notes.app/Contents/MacOS/Notes   # try a build without touching real data
```

Do **not** run `cargo fmt`: the code isn't formatted with default rustfmt settings (long single-line expressions are the house style), and it would rewrite thousands of lines.

## Layout

- `crates/note-core`: no I/O. Page bodies as yrs (Yjs) documents (`doc/`), rich text, Markdown in/out, fractional ordering keys (`position.rs`), access rules (`tree.rs`), export (`export/`), import planning (`import/`: archive, syntax, table, html, ics, data, and the planner in `mod.rs`; `PlanOptions.vault` reads a vault), vault layout, sidecars and block merging (`vault.rs`), calendar/health/graph rules, API types (`api.rs`).
- `crates/note-server`: Axum + SQLite (rusqlite). One module per area (`pages.rs`, `sharing.rs`, `calendar.rs`, `health.rs`, `import_api.rs`, `export_api.rs`, `ws.rs` for live sync, `hub.rs` for open docs and change notices). Access checks are in the handlers (`access.rs`). `vault/` keeps a workspace in a folder (`mod.rs`: setup, the sync task, `local_token`, `sync_now`; `ingest.rs`: files → cache; `write.rs`: cache → files; `files.rs`: walking and atomic writes). Integration tests in `tests/` use `tests/common/mod.rs` (`Api` helper against a real server); `tests/vault.rs` has its own vault harness.
- `crates/note-app`: eframe/egui. `net.rs` (HTTP + WebSocket client, or calls straight into an embedded server for a vault), `app.rs` (State and actions; `open_vault`, `close_vault`, `move_to_vault`), `editor/` (block editor), `ui/` (screens; `ui/welcome.rs` is the start screen, `ui/import.rs` the import dialog). Tests in `tests/` drive the real app headlessly with egui_kittest, against an in-process server.

## Conventions

- Match the surrounding code: comment density, naming, and the long-line style.
- New behaviour gets tests at the right level: core unit tests next to the code, server API tests in `crates/note-server/tests/`, UI flows in `crates/note-app/tests/` (with screenshots for visible UI; look at them).
- The three guides in docs/ have the same structure (a non-technical user part, then a developer part) and the same `<a name>` section anchors, which README.md links to. A change to one goes into all three. Screenshots in docs/images/ come from the `*screens` tests (`NOTES_SCREENS=dir`); the icon from `notes --write-icon dir`. UI labels stay in English in the Korean and Japanese versions, in bold, with a translation in parentheses where helpful.
- User-facing text (README, UI strings) doesn't mention other apps the project was derived from. Notion and Obsidian may be named as import sources or apps that open the same files, not as models.
- Commit or push only when asked. Remote: https://github.com/4kwang17/note (branch `main`).

## Dependencies

- Rust 1.95+ (`rust-version` in Cargo.toml; README.md and the guides say the same). Upgraded together on 2026-10-24: egui/eframe/egui_extras/egui_kittest 0.37, egui_material_icons 0.9, reqwest 0.13 (`rustls` feature; the server tests also need `query`), tokio-tungstenite 0.30, zip 9, scraper 0.29, rodio 0.23, argon2 0.6 (hashes parsed with `password_hash::phc::PasswordHash`), rand 0.10, sha2 0.11, tower-http 0.7, base64 0.23.
- egui 0.37: ids are `Id::unique(...)` (`Id::new` is deprecated), or `ui.scope_id().with(...)` for ones local to a widget; accessibility roles are `egui::Role` (was `WidgetType`). Its `monochrome_emoji_fonts` feature keeps egui's own emoji font as the fallback after the bundled Noto Emoji (`theme.rs`).

## Decisions

- Desktop app only (no web or mobile client). Invite and share links open a short server-rendered page explaining how to open them in the app.
- The app always talks to note-server code. Three modes (`prefs::ServerChoice`): `Vault { path }` (the default: a first run, nothing chosen and no vault used before, opens `NOTE/` in the Notes folder, `open_with::vault_dir`, `NOTES_VAULT` overrides, by `State::open_default_vault` called from `main.rs`; otherwise the first choice on the start screen; the server embedded without a socket, `note_server::embedded` with `Config::for_vault`: no port is opened, requests go straight to the router and the live channel runs over in-memory channels, so it works offline; one implicit user, no sign-in, sharing/members/invites hidden), `Local` ("Host a server on this computer for others…": in-process server with accounts; network sharing binds it to all interfaces after a restart), `Remote { url }`.
- Vaults: files are the source of truth, the SQLite database in `<NOTES_HOME>/vaults/<hash>/` is a cache. A vault the cache knows opens straight from the cache (every level of the tree) and is read in the background (`vault::first_read`, before any write); a fresh cache is filled before the server answers. A page's file is rewritten only when its rendered Markdown differs from the `rendered_hash` recorded at the last read/write, so text written in other apps keeps its form until edited in Notes. Layout: `Title.md` with sub-pages in `Title/` beside it (`Title/Title.md` inside is kept when found); uploads in `assets/`; `Calendar.md` and `Health/*.md` in the export's format; `.notes/` sidecars hold exact blocks, icons, positions, ids, events, health logs, foods, favorites; `.trash/` for trashed pages. Pages made in Notes always get a file; folders that came without a note stay file-less until their page gets text.
- Accounts (server modes) are email + password only.
- Tab goes one step in per press: inside the block above (Markdown nesting) when that one is as far in or less, otherwise by `BlockProps.indent` (up to `MAX_INDENT`; drawn as depth, children move with it), which only the `.notes/` sidecars keep, not Markdown. ⇧Tab, and ⌫ at the start of a block, take the indent off first, then un-nest; Enter's new block gets the same indent.
- Equation blocks are typeset by `editor/math.rs` (TeX-style boxes, a system maths font loaded after the emoji font in `theme.rs`, since egui treats glyphs of the font holding `◻` as missing); inline equations render as Unicode (`note_core::math`; in the editor drawn over their LaTeX a glyph per character, `math::latex_by_char` and `layout::layout_with`, so carets line up, and as LaTeX while their block is being edited). Emoji use the bundled monochrome Noto Emoji font (egui can't draw colour emoji).
- AI (`note-app/src/ai.rs`, `ui/ask.rs`, Settings → AI): Claude or Gemini with the user's own keys from the environment or `.env` (never stored in prefs or shown); calls go from the app straight to the provider over raw HTTP (no Rust SDK), only on an explicit user action. Main model (Sonnet 5.5 / Gemini 4 Argon) for Ask AI and rewriting; a cheap one (Haiku 5.5 / Gemini 2.5 Flash-Lite) for autocomplete and continue writing, which are off by default. A per-month usage meter (tokens, estimated cost) lives in prefs. Tests use a stand-in server via `ANTHROPIC_BASE_URL` / `GEMINI_BASE_URL`.
- Attached PDFs, spreadsheets and slide decks open in PdfCraft, GridCraft and DeckCraft (github.com/storytold) as separate programs (`note-app/src/open_with.rs`, Settings → Files), downloaded by Notes into `programs/` in the Notes folder (the project root for a build; gitignored), never Program Files or the PATH, not embedded: their egui apps take over the whole context (fonts, visuals, viewport commands) and pdfcraft needs C code and patched winit/egui-wgpu. The app works on a copy in `<NOTES_HOME>/open/<id>/` and sends each settled save back with `PUT /api/assets/{id}` (same id and name; edit rights on the page, or the workspace for a vault file not tied to a page).
- The Gallery (`ui/gallery.rs`) shows the pictures and videos in `GALLERY/` in the Notes folder (beside `programs/`; like `NOTE/`, kept in git as an empty folder with a `.gitkeep`, its contents ignored), read from disk by the app, not files attached to pages.
- The study site, `study/` in the Notes folder (`open_with::study_dir`, `NOTES_STUDY_SITE` overrides: its lessons in `content/`, slide pictures in `slides/`, authoring tools in `tools/`; its own project; gitignored), comes into Notes only by import (Import → **Study site**, `note_core::import::study::plan`): a **Study Hub** page tree in the vault. There is no Study view any more (removed 2026-10-25).
- Reading aloud and dictation (`voice.rs`, `ui/voice.rs`, Settings → Voice) use Notes' own voice server in `voice/` (Python: `server.py`, character voices via Kokoro + Seed-VC, Whisper in `stt.py`; its `.venv/`, `models/`, `refs/` are gitignored; setup in `voice/README.md`; `open_with::voice_dir`). Notes runs it as a child process with `--pipe` (JSON lines over stdin/stdout, `voice::Engine`; no port), started in the background as Notes opens (`Voice::warm_up`, called from `main.rs`, so not in tests; when it's set up) or else when first needed, and ended with Notes; tests hand in a stand-in with `Voice::attach`. It's the only voice (no system speech; Arona by default, `voice::DEFAULT_VOICE`). Its `voices` reply comes at once but says `ready: false` until its warm-up has loaded the English voices (~45 s): Notes stays `Server::Starting` and reading waits until then. The HTTP mode on port 8765 stays for running it alone. The character models are fan-made: private local use only.
- Import plans first (`note_core::import::plan_import`, pure), then the server writes the plan in one transaction. A Notion database becomes a page with a generated `Name.xlsx` (`import/xlsx.rs`, every row, an inline file of the plan) and its rows as sub-pages, not a table block. Events and health rows are deduplicated; pages are not. Health logs can only be imported as the importing user's own.

## Known limitations

- Vaults: a page changed in another app and in Notes at the same moment keeps the other app's version of the changed blocks; every change re-reads all Markdown files (slow for many thousands of notes); only `.md` files are pages.
- Sessions never expire.
- Moving a page under an unknown page returns 403, not 404.
- Avatars are viewable by any signed-in user.
- Dragging a calendar event changes only its day.
- Import limits: 1 GB per import (2 GB unpacked), 10 MB per file, 1,000 CSV rows, recurring events up to 1 year ahead and 500 per series. Notion icons are lost in Markdown exports; HTML import drops image widths and images in table cells.
