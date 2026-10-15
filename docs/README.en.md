<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**Pages, a calendar and a health log in one Mac app, kept on your own computer.**

🌐 **English** · [한국어](README.ko.md) · [日本語](README.ja.md)

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-b7410e?logo=rust&logoColor=white)

[← Back to the project page](../README.md)

</div>

A notes app with pages inside pages, a block editor, a calendar, a health log and a graph of linked pages. Several people can edit the same page at the same time. Everything stays on your own computer, or on a server you run yourself; there's no account with any company.

It is a desktop app for the Mac, written entirely in Rust: one app, and optionally one small server.

| 👤 For everyone | 🛠️ For developers |
|---|---|
| [Install](#install) · [First launch](#first-launch) · [Everyday use](#everyday) · [Working together](#together) · [Import](#import) · [Backup](#backup) · [Shortcuts](#shortcuts) | [Build and run](#build) · [Layout](#layout) · [How it works](#how-it-works) · [Running a server](#server) · [Tests](#tests) · [Limitations](#limitations) |

---

<a name="users"></a>
## For everyone: using Notes

<a name="features"></a>

### ✨ What you can do

- **Write in pages.** Type text, headings, lists, to-do lists, toggles, quotes, callouts, code, tables, equations, images and files. Type `/` for a menu of everything you can add.
- **Organise pages in a tree.** Put pages inside other pages, drag them around in the sidebar, give them an emoji or icon, and mark favourites. Deleted pages go to the Trash first.
- **Link pages.** Type `[[` to link another page. A page shows which pages link to it, and the **Graph** shows all links as a map.
- **Find anything.** Press ⌘K to search page titles and text, in any language.
- **Work together.** Invite people to a workspace, or share one page by email as a viewer or editor. You see each other's changes and cursors as you type.
- **Keep a calendar.** Add events by month or week, link them to pages, and drag them to another day. Each day can have its own daily note.
- **Log your health.** Record sleep, meals and workouts, and see 7- or 30-day charts. Meals use a food list in Korean and English.
- **Bring your notes with you.** Import from Notion, Obsidian, Markdown, HTML, CSV and calendar (`.ics`) files. Export a page or a whole workspace as Markdown.


<table>
<tr>
<td width="50%"><img src="images/editor.png" alt=""></td>
<td width="50%"><img src="images/calendar.png" alt=""></td>
</tr>
<tr>
<td width="50%"><img src="images/graph.png" alt=""></td>
<td width="50%"><img src="images/health.png" alt=""></td>
</tr>
</table>

<a name="install"></a>

### 📥 Getting the app

There's no download yet, so you build the app once on your Mac. It takes about 10 minutes, mostly waiting. You need macOS 11 or later.

1. Open **Terminal** (press ⌘Space, type *Terminal*, press Return).
2. Install Apple's developer tools. Paste this line and press Return, then click **Install** in the window that appears:
   ```bash
   xcode-select --install
   ```
   (If it says they're already installed, go on.)
3. Install Rust, the language Notes is written in. Paste this, press Return, and press Return again when it asks:
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
   Then close Terminal and open it again.
4. Download and build Notes:
   ```bash
   git clone https://github.com/4kwang17/note.git
   cd note
   scripts/bundle-macos.sh
   open target/release/bundle
   ```
5. A Finder window opens with **Notes.app** in it. Drag it into your **Applications** folder, and open it from there.

To update later, open Terminal and run `cd note && git pull && scripts/bundle-macos.sh`, then copy the new Notes.app over the old one.

<a name="first-launch"></a>

### 🚀 First launch

Notes asks where to keep your notes:

- **Use on this computer.** Choose this if you're on your own or are the one hosting for others. You create an account (name, email, password) that lives only on your Mac.
- **Connect to a server.** Choose this if someone invited you. Paste the invite link they sent you, or the address they gave you (such as `http://192.168.0.10:7878`), then sign up or sign in.

<a name="everyday"></a>

### ✍️ Everyday use

- **New page:** ⌘N, or **New page** in the sidebar.
- **Add a block:** type `/` and choose, or use shortcuts as you type: `# ` for a heading, `- ` for a list, `[] ` for a to-do, `> ` for a quote.
- **Format text:** select it to see the toolbar, or use ⌘B (bold), ⌘I (italic), ⌘U (underline), ⌘K (link).
- **Move a block:** drag the handle to its left, or press ⇧⌘↑ / ⇧⌘↓.
- **Undo:** ⌘Z undoes only your own changes, even when others are editing.
- **Daily note:** in the **Calendar**, click a day, then **Create daily note**.
- **Text size:** ⌘+ and ⌘−, or Settings → General.

All keyboard shortcuts are in [Keyboard shortcuts](#shortcuts) below.

<a name="together"></a>

### 🤝 Working with other people

There are two ways for people to share notes.

- **From your Mac (same Wi-Fi or office network).**
  1. In **Settings → Server**, turn on *Let other devices on your network join*, then quit and reopen Notes.
  2. In **Settings → Invites**, create an invite link and send it to them.
  3. They open Notes, choose **Connect to a server**, and paste the link.

  Your Mac has to be on and running Notes for them to reach it.

  **Shortcut:** if you built Notes yourself, step 1 is one command. In Terminal, in the `note` folder, run:
  ```bash
  scripts/wifi.sh
  ```
  It starts Notes with sharing turned on and prints the address the others use (such as `http://192.168.0.10:7878`). Turn sharing off again in **Settings → Server**.
- **On a server that's always on.** Someone technical sets it up (see [Running a server](#server)), and everyone connects to its address.

To share just one page, open it, click **Share**, and enter the person's email. When they sign in to the same server with that email, the page appears under *Shared with me*. Sharing a page also shares the pages inside it.

<a name="import"></a>

### 📦 Moving your notes in

Open **Import…** from the workspace menu (top of the sidebar) or from **Settings → General**, or drop files or a folder onto the window. Notes shows what it found before anything is added.

| From | What to choose |
|---|---|
| Notion | Notion's export `.zip` (Settings → Export in Notion; *Markdown & CSV* or *HTML*) |
| Obsidian, or any folder of notes | the vault or folder |
| Markdown, text or HTML files | the files, or a `.zip` of them |
| A spreadsheet | a `.csv` file (Korean Excel files work too) |
| Google, Apple or Outlook Calendar | an exported `.ics` file |
| Notes | a workspace export `.zip` |

To put the imported pages inside an existing page, use **Import into this page…** in that page's ⋯ menu.

- Importing the same pages twice makes two copies. Calendar events and health logs that are already there aren't added again.
- Files over 10 MB are left out, and one import can be up to 100 MB in total.

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 Keeping a backup

- **Export:** Settings → General → **Export workspace** saves every page, file, event and health log in one `.zip`. You can import that file again later, here or on another computer.
- **The data folder:** with *Use on this computer*, everything lives in `~/Library/Application Support/app.Notes.Notes/`. Quit Notes and copy that folder to back it up.

<a name="shortcuts"></a>

### ⌨️ Keyboard shortcuts

<details open>
<summary>Show all shortcuts</summary>

| Keys | What they do |
|---|---|
| ⌘K | Search (with text selected: link it to a page) |
| ⌘N | New page |
| ⌘\\ | Show or hide the sidebar |
| ⌘[ / ⌘] | Back / forward |
| ⌘Z / ⇧⌘Z | Undo / redo your own changes |
| ⌘B ⌘I ⌘U ⇧⌘S ⌘E ⌘K | Bold, italic, underline, strikethrough, code, link |
| ⌘⌥0 … ⌘⌥8 | Turn the block into text, heading 1–3, to-do, bullet, numbered list, toggle, code |
| `/` | Block menu |
| `[[` | Link a page |
| Tab / ⇧Tab | Indent / outdent |
| ⇧⌘↑ / ⇧⌘↓ | Move the block up / down |
| ⌘D | Duplicate the block |
| Esc | Select the block (then ↑/↓, ⇧↑/⇧↓, ⌫, ⌘C, ⌘D, Tab…) |
| ⌘A ⌘A | Select every block |
| ⇧Return | New line inside a block |
| ⌘+ / ⌘− | Bigger / smaller text |

</details>

<a name="good-to-know"></a>

### 💡 Good to know

- Accounts use an email and a password. There's no "Sign in with Google" and no email codes.
- If you forget your password on someone's server, the person running it can reset it.
- Emoji are shown in one colour, and equations as readable text (`E = mc²`) rather than typeset maths.
- There's no phone or web version; everyone uses the Mac app.

---

<a name="developers"></a>
## For developers: building, running and changing it

<a name="requirements"></a>

### 🧰 Requirements

- Rust 1.88 or later (edition 2024).
- macOS for `scripts/bundle-macos.sh`. The app is plain [eframe](https://github.com/emilk/egui), so it may build on Linux and Windows too, but only macOS is tested.

<a name="build"></a>

### ▶️ Build and run

```bash
cargo run --release -p note-app        # the desktop app (binary: notes)
cargo run --release -p note-server     # the standalone server
scripts/bundle-macos.sh                # target/release/bundle/Notes.app and note-server
scripts/wifi.sh                        # the app with sharing on the local network turned on (notes --wifi)
```

Set `NOTES_HOME=/some/dir` to keep the app's preferences and built-in server data somewhere else, for example to try a build without touching your real notes. By default they're in the platform data directory (`~/Library/Application Support/app.Notes.Notes/` on macOS): `prefs.json`, `server/notes.sqlite3` and `server/assets/`.

<a name="layout"></a>

### 🗂️ Layout

```
crates/
  note-core/    shared model: page bodies as Yjs documents of blocks (doc/), rich text and
                marks, Markdown in and out, fractional ordering keys, access rules (tree.rs),
                export, import (import/), calendar/health/graph rules, API types (api.rs)
  note-server/  Axum + SQLite: accounts, workspaces, pages, sharing, live sync over a
                WebSocket, search (FTS5 trigram), files, export/import, calendar, health
  note-app/     egui desktop app: networking (net.rs), state and actions (app.rs), the block
                editor (editor/), screens (ui/)
scripts/
  bundle-macos.sh   builds Notes.app (the icon is drawn by the app itself) and note-server
```

<a name="how-it-works"></a>

### ⚙️ How it works

- **One app, optionally one server.** The app always talks to a note-server over HTTP and a WebSocket. With *Use on this computer* it starts one in-process on `127.0.0.1` (or on all interfaces when network sharing is on); otherwise it connects to a remote one.
- **Page bodies** are Yjs documents ([yrs](https://github.com/y-crdt/y-crdt)). All blocks live in one map keyed by block id; each block stores its type, parent, a fractional sort key, its text (a `Y.Text` whose formatting attributes are the marks) and its properties. Moving a block only rewrites its parent and key, so a concurrent move and edit both survive.
- **Live sync.** One WebSocket per session. Subscribing to a page exchanges state vectors, so each side sends exactly what the other lacks; edits are then relayed as Yjs updates. The server keeps open pages in memory, saves them every second, and derives search text and `[[link]]` rows from them. Change notices ("pages changed", "calendar changed"…) on the same socket keep sidebars and views fresh. Offline edits are kept and sent when the connection returns.
- **Access.** The access rules (who may view, edit or share which page) live in `note_core::tree`. The server applies them on every request and subscription, and re-checks open pages as soon as a share changes.
- **Import** (`note_core::import`) turns the uploaded files into a plan — pages, assets, events, health rows and warnings — without touching the database. The server (`import_api.rs`) then writes the plan in one transaction, skipping events and health rows that already exist. Notion, Obsidian, Markdown, HTML, CSV/TSV, `.ics` (with RRULE expansion and time zones) and our own export are supported.

<a name="server"></a>

### 🖥️ Running a server

```bash
cargo run --release -p note-server -- --bind 0.0.0.0:7878 --data /var/lib/notes
# or the binary from scripts/bundle-macos.sh: target/release/bundle/note-server
```

| Flag | Environment | Default | Meaning |
|---|---|---|---|
| `--bind` | `NOTES_BIND` | `127.0.0.1:7878` | address to listen on |
| `--data` | `NOTES_DATA` | `data` | folder for `notes.sqlite3` and `assets/` |
| `--closed-signup` | `NOTES_CLOSED_SIGNUP=1` | off | only allowlisted emails (and the very first account) may sign up |
| `--name` | `NOTES_NAME` | `Notes` | name shown on the sign-in screen |

For HTTPS, put it behind a reverse proxy such as Caddy; the app accepts `https://` addresses and uses `wss://` for live updates. Logging follows `RUST_LOG` (default `note_server=info`).

Admin commands run against the data folder:

```bash
note-server allow add someone@example.com --data /var/lib/notes   # allowlist (turns it on)
note-server allow list --data /var/lib/notes
note-server reset-password someone@example.com 'new password' --data /var/lib/notes
```

<a name="tests"></a>

### 🧪 Tests

```bash
cargo test --workspace                     # everything: core rules, server API, app flows
cargo clippy --workspace --all-targets     # kept at zero warnings
cargo test -p note-app --test screens      # headless walkthroughs that also save screenshots
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test import_screens   # …into a folder you choose
cargo test -p note-app --release --test perf -- --nocapture             # frame time of a 1,500-block page
```

- **note-core:** unit tests next to the code (Markdown round trips, ordering keys, access rules, import parsers).
- **note-server** (`tests/`): the HTTP and WebSocket API against a real server on a temporary database.
- **note-app** (`tests/`): drives the real app headlessly with [egui_kittest](https://crates.io/crates/egui_kittest), including two users editing one page, going offline, and a server restart in the middle of editing. The `*_screens` tests save PNGs under `target/tmp/`.

<a name="limitations"></a>

### ⚠️ Known limitations

- Sessions don't expire.
- Accounts are email and password only (no OAuth, passkeys or one-time codes).
- Equations are rendered as Unicode, not KaTeX. Emoji use the monochrome [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) font (SIL Open Font License, in `crates/note-app/assets/fonts/`), because egui can't draw colour emoji.
- Profile pictures can be viewed by any signed-in user.
- Moving a page under a page the server doesn't know returns 403 rather than 404.
- Dragging a calendar event changes only its day, not its time.
- Re-importing the same pages creates duplicates.
- Desktop only. Invite and shared-page links open a short web page that explains how to open them in the app.
