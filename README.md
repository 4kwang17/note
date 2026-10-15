# Notes

A Notion-like notes app written entirely in Rust: a native desktop app (egui) with a built-in sync server, live collaboration, a calendar, a graph of linked pages and a health log. It is a Rust rebuild of [personal-note](../personal-note) (Next.js + Supabase + Liveblocks), without any hosted services: one app, optionally one small server.

## Features

- **Block editor**: text, three heading levels, bulleted, numbered, to-do and toggle lists, quotes, callouts, code with syntax highlighting, tables, dividers, equations (LaTeX, shown as readable Unicode), images, files, sub-pages and `[[page links]]`.
- **Fast editing**:
  - the `/` menu (with Korean keywords: 제목, 할일, 표…)
  - Markdown shortcuts as you type (`# `, `- `, `1. `, `[] `, `> `, ` ``` `, `---`) and inline Markdown (`**bold**`, `` `code` ``, `~~strike~~`, `$math$`)
  - a formatting toolbar on selection, ⌘B/I/U/E/K, ⇧⌘S, and ⌘⌥0–8 to turn a block into another type
  - drag handles, Tab/⇧Tab nesting, block selection (Esc, drag across blocks, ⌘A twice)
  - copy blocks as Markdown, paste Markdown as blocks, paste screenshots, drop files
  - a table of contents beside pages with headings (hover the dashes at the top left).
- **Real-time collaboration**: every page body is a Yjs CRDT document (via [yrs](https://github.com/y-crdt/y-crdt)). People editing the same page see each other's changes and cursors live. Edits made offline sync when the connection returns, and undo only undoes your own changes.
- **Pages**: nested tree with drag and drop, emoji or Material Symbol icons (3,600 to search), favorites, trash with restore, breadcrumbs, and "Linked from" backlinks.
- **Sharing**: pages are private to their creator. Share a page by email as a viewer or editor; sharing covers its sub-pages. The sidebar groups your pages as Public, Private and Shared with me.
- **Workspaces**: owner, editor and viewer roles; invite links with an optional email lock, valid for 7 days.
- **Search** (⌘K, or ⌘K with text selected to link it): titles and bodies, any substring (Korean included), with highlighted snippets.
- **Export and import**:
  - export a page as `.md`, or a page with sub-pages or a whole workspace as `.zip` (with `assets/`, `Calendar.md` and `Health/*.md`)
  - import from Notion, Obsidian, Markdown, text, HTML, CSV and calendar (`.ics`) files, or an export of Notes or personal-note (see [Importing](#importing)).
- **Calendar**:
  - month and week views, with multi-day events drawn as bars
  - events linked to pages, drag to reschedule, a workout streak badge
  - a day panel with that day's daily note (per person), events and health entries, and buttons to log sleep, a meal or a workout on that day.
- **Graph**: a force-directed graph of `[[links]]` and sub-pages.
  - Pan, zoom and drag nodes; hovering a page lights up its neighbours.
  - Filter by title, show or hide sub-page edges and pages without links.
- **Health**:
  - sleep (with a 1–5 rating), meals and workouts (with pace for runs)
  - meals built from a shared food database, seeded with personal-note's foods (search in Korean or English, add foods as you go)
  - an overview per member with 7- or 30-day charts of sleep, calories and workout minutes.
- **Settings**: the workspace's name, icon and members; invites; your profile, picture and password; theme, accent colour and text size; network sharing.
- Light, dark and system themes, accent colours, and zoom (⌘+ / ⌘−).

## Run it

You need Rust (1.88+). On macOS:

```bash
cargo run --release -p note-app        # start the desktop app
scripts/bundle-macos.sh                # or build target/release/bundle/Notes.app
open target/release/bundle/Notes.app
```

On first launch, choose one of:
- **Use on this computer**: the app runs its own server and keeps everything in `~/Library/Application Support/app.Notes.Notes/` (`prefs.json`, `server/notes.sqlite3`, `server/assets/`). You create an account on it (name, email, password).
- **Connect to a server**: enter a server address (or paste an invite link) and sign in or sign up there.

Set `NOTES_HOME=/some/dir` to keep the app's files elsewhere, e.g. to try it without touching your real notes.

## Working with other people

Either way, everyone uses the desktop app and connects to the same server.

- **From your Mac**: in Settings → Server, turn on *Let other devices on your network join* and restart the app. Then invite people from Settings → Invites. While your Mac shares on the network, only people with an invite link can create an account on it: they paste the link under *Connect to a server*. People who already have an account there can enter the address the app shows instead (e.g. `http://192.168.0.10:7878`).
- **On a server**: run the standalone server:

  ```bash
  cargo run --release -p note-server -- --bind 0.0.0.0:7878 --data /var/lib/notes
  # or the binary from scripts/bundle-macos.sh: target/release/bundle/note-server
  ```

  Options: `--closed-signup` (only allowlisted emails, plus the very first account, may sign up), `--name "Our notes"`, or the matching environment variables `NOTES_BIND`, `NOTES_DATA`, `NOTES_CLOSED_SIGNUP=1` and `NOTES_NAME`. To serve over HTTPS, put it behind a reverse proxy such as Caddy; the app accepts `https://` addresses and uses `wss://` for live updates.

  Admin commands run against the data directory:

  ```bash
  note-server allow add someone@example.com --data /var/lib/notes   # allowlist (enables it)
  note-server allow list --data /var/lib/notes
  note-server reset-password someone@example.com 'new password' --data /var/lib/notes
  ```

Invite people to a workspace from Settings → Invites. They open the link in the app: *Connect to a server* accepts it on first sign-in, or the workspace menu → *Join with an invite link* once signed in. To share a single page instead, use **Share** on the page and enter their email.

## Importing

Open **Import…** from the workspace menu, from Settings → General, or with **Import into this page…** in a page's ⋯ menu. You can also drop files or a folder anywhere in the window. The dialog reads the files first and shows what they hold: pages, files, calendar events and health logs. You then choose whether to add the events and whose health logs are yours, and import.

| From | What to pick | What comes over |
|---|---|---|
| Notes or personal-note | the workspace export `.zip` | pages with their nesting, icons and files; calendar events, still linked to their pages; your health logs; daily notes |
| Notion | its export `.zip`, as Markdown & CSV or as HTML (zips inside the download are opened too) | pages and sub-pages, callouts, to-dos, toggles, equations, images and files; databases become a page with a table whose rows link to the row pages, each row page showing its properties |
| Obsidian or another folder of notes | the vault or folder | folders become pages, `[[links]]` and `![[embeds]]`, front matter as a properties table, `> [!note]` callouts, `==highlights==`; `%%comments%%` are dropped |
| Markdown, text or HTML files | one or more `.md`, `.txt` or `.html` files, or a `.zip` of them | a page per file; links between them become page links |
| CSV | a `.csv` or `.tsv` file (UTF-8, or Korean Excel's CP949) | a page with a table, up to 1,000 rows |
| A calendar | a `.ics` file from Google Calendar, Apple Calendar or Outlook | events in their time zones; repeating events are copied up to a year ahead, at most 500 per series |

- **Where pages go.** They're added next to what's already there: importing the same pages twice makes two copies. Calendar events and health logs are only added once; ones already there are skipped.
- **Health logs.** Each entry belongs to whoever logged it. An export can hold several people's logs, so you pick the one person whose logs become yours (the dialog suggests the member with your name).
- **What's left out.** Files over 10 MB and files no page uses. The dialog lists anything it left out. An import can be up to 100 MB.

## Keyboard shortcuts

| | |
|---|---|
| ⌘K | Search (with text selected: link it) |
| ⌘N | New page |
| ⌘\\ | Show or hide the sidebar |
| ⌘[ / ⌘] | Back / forward |
| ⌘Z / ⇧⌘Z | Undo / redo (your own changes) |
| ⌘B ⌘I ⌘U ⇧⌘S ⌘E ⌘K | Bold, italic, underline, strikethrough, code, link |
| ⌘⌥0 … ⌘⌥8 | Turn into text, heading 1–3, to-do, bullet, numbered, toggle, code |
| `/` | Block menu |
| `[[` | Link a page |
| Tab / ⇧Tab | Nest / un-nest |
| ⇧⌘↑ / ⇧⌘↓ | Move the block |
| ⌘D | Duplicate the block |
| Esc | Select the block (then ↑/↓, ⇧↑/⇧↓, ⌫, ⌘C, ⌘D, Tab…) |
| ⌘A ⌘A | Select every block |
| ⇧Enter | Line break inside a block |

## How it's built

```
crates/
  note-core/    shared model: page bodies as Yjs documents of blocks (doc/), rich text and
                marks, Markdown in and out, fractional ordering keys, access rules (tree.rs),
                export/import, calendar/health/graph rules, API types (api.rs)
  note-server/  Axum + SQLite: accounts, workspaces, pages, sharing, live sync over a
                WebSocket, search (FTS5 trigram), files, export/import, calendar, health
  note-app/     egui desktop app: networking (net.rs), state and actions (app.rs), the block
                editor (editor/), screens (ui/)
```

- **Page bodies**: each page is one Yjs document. All blocks live in one map keyed by block id; each block stores its type, parent, a fractional sort key, its text (a `Y.Text` whose formatting attributes are the marks) and its properties. Moving a block only rewrites its parent and key, so a concurrent move and edit both survive.
- **Live sync**: the app keeps one WebSocket per session. Subscribing to a page exchanges state vectors, so each side sends exactly what the other lacks, and edits are then relayed as Yjs updates. The server keeps open pages in memory, saves them every second, and derives search text and `[[link]]` rows from them. Change notices ("pages changed", "calendar changed"…) on the same socket keep sidebars and views fresh.
- **Access**: the rules personal-note enforced with Postgres row-level security live in `note_core::tree` and are applied by the server on every request and subscription. A share change re-checks open pages immediately.

## Develop

```bash
cargo test                               # everything (core rules, server API, app flows)
cargo test -p note-app --test screens    # headless walkthroughs that also save screenshots;
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test editor_screens   # …into a folder you choose
cargo test -p note-app --release --test perf -- --nocapture             # frame time of a 1,500-block page
```

The app tests drive the real app headlessly with [egui_kittest](https://crates.io/crates/egui_kittest), including two users editing one page and a server restart in the middle of editing.

## Differences from personal-note

- Accounts use an email and password, so a self-hosted server needs no email service. There are no one-time codes, passkeys or Google sign-in.
- Equations show as readable Unicode (`E = mc²`, `∑ᵢ xᵢ`) instead of KaTeX typesetting.
- Emoji are drawn in one colour (with Google's [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) font, bundled under the SIL Open Font License in `crates/note-app/assets/fonts/`), because egui can't draw colour emoji fonts.
- It's a desktop app rather than a website. Invite and shared-page links open a short page that explains how to open them in the app.
