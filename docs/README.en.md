<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**Your notes as Markdown files in a folder you choose, with a calendar and a health log.**

🌐 **English** · [한국어](README.ko.md) · [日本語](README.ja.md)

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-b7410e?logo=rust&logoColor=white)

[← Back to the project page](../README.md)

</div>

A notes app with pages inside pages, a block editor, a calendar, a health log and a graph of linked pages. It keeps your notes as plain Markdown files in a folder of your own, a **vault**, so other apps (Obsidian included) can open them too and nothing needs an account. When you want to write together live, Notes can also connect to a server instead.

It is a desktop app for the Mac, written entirely in Rust.

| 👤 For everyone | 🛠️ For developers |
|---|---|
| [Install](#install) · [First launch](#first-launch) · [Everyday use](#everyday) · [Your files](#files) · [Working together](#together) · [Import](#import) · [Backup](#backup) · [Shortcuts](#shortcuts) | [Build and run](#build) · [Layout](#layout) · [How it works](#how-it-works) · [Vaults](#vault-internals) · [Running a server](#server) · [Tests](#tests) · [Limitations](#limitations) |

---

<a name="users"></a>
## For everyone: using Notes

<a name="features"></a>

### ✨ What you can do

- **Keep notes as files.** Every page is a Markdown file in your vault folder. Open them in Obsidian, VS Code or any text editor; Notes picks up the changes.
- **Write in pages.** Type text, headings, lists, to-do lists, toggles, quotes, callouts, code, tables, equations, quizzes, images and files. Type `/` for a menu of everything you can add. Callouts are coloured boxes, blue unless you pick another colour from the block's ⋮⋮ menu → **Color**. In every block, ⇧Enter starts a new line inside it and Enter starts a new block.
- **Organise pages in a tree.** Put pages inside other pages (they become folders), drag them around in the sidebar, give them an emoji or icon, and mark favourites. Deleted pages go to the Trash first; restore them from there, or delete them for good one by one or all at once with **Empty trash**.
- **Link pages.** Type `[[` to link another page. A page shows which pages link to it, and the **Graph** shows all links as a map.
- **Find anything.** Press ⌘K to search page titles and text, in any language.
- **Keep a calendar.** Add events by month or week, link them to pages, and drag them to another day. Each day can have its own daily note.
- **Log your health.** Record sleep, meals and workouts, and see 7- or 30-day charts. Meals use a food list in Korean and English.
- **See your pictures and videos.** **Gallery** shows the pictures and videos in the vault's hidden `.gallery` folder (each vault has its own; **Open folder** shows it) as tiles, newest first, and picks up files you add or remove. Click a picture to see it large (← and → step through them); a video opens in your computer's video player. To rename a file, right-click its tile and choose **Rename**, or press **Rename** (or F2) on a picture open large; type the new name and press Enter (Esc gives up). The extension stays as it was. The Gallery is there when your notes are a vault.
- **Work together.** Sync your vault folder between computers, or use a Notes server to edit the same page at the same time and see each other's cursors.
- **Ask AI.** Ask Claude or Gemini about the open page, have selected text rewritten, and (if you turn them on) get autocomplete and new paragraphs, with your own API keys.
- **Bring your notes with you.** Import from Notion, Obsidian, Markdown, HTML, CSV and calendar (`.ics`) files, and the study site's lessons and quizzes. Export a page or everything as Markdown.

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

There's no download yet: the app is built once on your computer from this project's code. The first build takes about 10 minutes, mostly waiting.

**On a Mac** (macOS 11 or later)

1. Open **Terminal** (press ⌘Space, type *Terminal*, press Return), paste this line and press Return:
   ```bash
   git clone https://github.com/4kwang17/note.git
   ```
   If your Mac asks to install developer tools, click **Install**, wait until it's done, and paste the line again.
2. Install Rust (the language Notes is written in): paste this line, press Return, and press Return again to accept the defaults. Then quit Terminal (⌘Q) and open it again.
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
3. Paste this line and press Return. It builds Notes and opens it.
   ```bash
   cd note && scripts/bundle-macos.sh && open target/release/bundle/Notes.app
   ```

Next time, open **Notes.app**: drag it from `note/target/release/bundle/` into your Applications folder to find it there. To update, run `cd note && git pull && scripts/bundle-macos.sh` in Terminal: it rebuilds what changed.

**On Windows** (Windows 10 or 11; new, and not tested as much as the Mac version)

1. Install **Build Tools for Visual Studio** from https://visualstudio.microsoft.com/downloads/ and tick **Desktop development with C++** (a few GB). Then install Rust from https://rustup.rs (run `rustup-init.exe` and press Enter).
2. On this project's GitHub page, click **Code → Download ZIP**, and unzip it (or `git clone` it if you use Git).
3. Open the folder, type `cmd` in the address bar and press Enter. In the window that opens, type this and press Enter:
   ```bat
   cargo build --release -p note-app
   ```
4. When it's done, double-click **notes.exe** in `target\release\`.

Next time, double-click **notes.exe** again (right-click it → **Pin to Start** to find it there). To update, download the new ZIP into the same folder (or `git pull`) and run the build line again.

<a name="first-launch"></a>

### 🚀 First launch

The first time, Notes opens the `NOTE` folder next to the Notes app as your vault (a folder of Markdown files; it's made if it isn't there), with the Gallery's pictures and videos in `NOTE/.gallery`. To keep your notes somewhere else, click the vault's name at the top of the sidebar → **Close vault**, then choose:

- **Open a folder as a vault.** Pick a folder of Markdown notes, such as an Obsidian vault, or an empty folder. Its notes appear as pages; nothing in it is rewritten until you edit a page.
- **Create a new vault.** Give it a name (it goes in your Documents folder unless you pick another place). It starts with a short *Getting started* page.
- **Connect to a server.** Choose this if someone invited you to their Notes server. Paste the invite link or the address they gave you (such as `http://192.168.0.10:7878`), then sign up or sign in.
- **Host a server on this computer for others…** (the small link at the bottom). Your notes are kept in a database on this Mac, and people on your network can join with an account. See [Working with other people](#together).

Vaults you opened before are listed at the top, so next time it's one click. Notes reopens the last one by itself.

Used Notes before vaults existed? Open **Settings → Server & account → Move to a vault…** and pick an empty folder: your pages, files, calendar and health logs are copied into a new vault, which then opens.

<a name="everyday"></a>

### ✍️ Everyday use

- **New page:** ⌘N, or **New page** in the sidebar.
- **Add a block:** type `/` and choose, or use shortcuts as you type: `# ` for a heading, `- ` for a list, `[] ` for a to-do, `> ` for a quote.
- **Format text:** select it to see the toolbar, or use ⌘B (bold), ⌘I (italic), ⌘U (underline), ⌘K (link). The toolbar starts with the block's type (such as **Text** or **Heading 1**); click it to turn the block into another type. Below it are text and background colours, bold, italic, underline, strikethrough, code, equation, link and **Clear formatting**.
- **Block menu:** click a block's ⋮⋮ handle. Type to search everything in it (`head`, `red`, `dup`), ↑/↓ to pick and Enter to run; Esc clears the search, then closes the menu. Without a search: **Turn into**, **Color** (all of the block's text or its background), **Copy image** (on an image), **Copy as Markdown**, **Duplicate**, **Move up**, **Move down**, **Delete**, **Ask AI**, and how many words and characters the block has.
- **Select blocks:** drag from the empty space beside the page's column or below the last block; every block the box touches is selected. The space between blocks belongs to their text: a click there puts the cursor in the nearer line, and a drag selects text. A text selection dragged on into other lines stays text across them: ⌘C copies it, typing or ⌫ replaces it and joins what is left of the first and last lines. A click on an image or a divider selects it too. Then ⌫ deletes them, ⌘C copies them, and Tab nests them. ⌘C on one image, or a right click on it and **Copy image**, copies the picture itself, ready to paste into other apps and websites (the first frame of an animated one); pasted back into Notes it's the same block again. ⌫ at the start of a line selects the image, divider or page above it; ⌫ again deletes it. A click on the text of a selected block ends the selection and puts the cursor there; a click on a selected page or file block opens it.
- **Resize an image:** point at the picture and drag the bar on its right edge; it can be made as wide as the page's column, even wider than the picture itself. Double-click the bar to give the picture its own size again.
- **Move blocks:** drag the handle to the left of a block, or press ⇧⌘↑ / ⇧⌘↓. Selected blocks move together when you drag the handle of any of them, or drag the blocks themselves.
- **Copy a page:** pasting or duplicating (⌘D) a sub-page block makes a copy of the page, with its sub-pages and files. Deleting the original later leaves the copy alone.
- **Move pages by dragging:** drag a page from the sidebar into the open page to make it a sub-page right where you let go. Drag a sub-page block out of the page by its ⋮⋮ handle onto the **Private** heading to put it at the top level, or onto a page in the sidebar to move it in there.
- **Add files by dragging:** drag pictures, PDFs and other files from your file manager onto a page; they land below the block under the pointer (up to 10 MB each). Notes, tables, calendars and folders (`.md`, `.txt`, `.html`, `.csv`, `.tsv`, `.ics`, `.zip`) open the import dialog instead.
- **Open PDFs, spreadsheets and slide decks:** click one on a page to open it in [PdfCraft](https://github.com/storytold/pdfcraft), [GridCraft](https://github.com/storytold/gridcraft) or [DeckCraft](https://github.com/storytold/deckcraft) (PDFs from a Notion import too). Saving there puts the file back into the page. The ⤓ button on the block downloads it instead. The first time, Notes offers to download the program into the `programs` folder beside Notes (nothing is installed in Program Files or Applications); **Settings → Files** downloads, updates or chooses them.
- **Undo:** ⌘Z (Ctrl+Z on Windows) undoes only your own changes, even when others are editing. Undoing the deletion of sub-page blocks brings their pages back from the Trash.
- **Daily note:** in the **Calendar**, click a day, then **Create daily note**.
- **Another vault:** click the vault's name at the top of the sidebar to switch to a recent one, open another or **Close vault**.
- **Text size:** ⌘+ and ⌘−, or Settings → Appearance.
- **Study site look:** Settings → Appearance → **Style** → **Sharp** gives Notes the study site's font (Geist), neutral greys, indigo accent and rounder corners. **Mute** brings back the usual look.
- **Read aloud and dictate:** 🔊 in a page's top bar reads it aloud from the cursor (or the top), shading each sentence as it's read; the bar at the bottom pauses, skips or stops. 🎤 records what you say and types it where the cursor was; click it again or **Done** to stop. Notes' own voices (character voices and Whisper, set up once in the `voice` folder next to the Notes app) do the speaking and listening: Notes starts them inside itself in the background as it opens, with no port or network. Arona reads unless you choose another voice; the voices take about 45 seconds to load after Notes opens, and reading started before then waits for them. Change the voice, the speed and the character voices' **Accent** (from American to strong Japanese) with ▾ beside 🔊 or, while reading, the voice and speed buttons on the bar (the next sentence uses them), or in **Settings → Voice**, where the dictation language is too.

All keyboard shortcuts are in [Keyboard shortcuts](#shortcuts) below.

<a name="files"></a>

### 📁 Your notes as files

A vault is an ordinary folder. Notes writes each change to it within about a second:

```
My notes/
├── Trip plan.md          a page
├── Trip plan/            its sub-pages
│   └── Packing list.md
├── Daily notes/          daily notes, one file per day
├── assets/               pictures and files you add in Notes
├── Calendar.md           your calendar, month by month
├── Health/               Sleep.md, Diet.md and Workouts.md, as tables
├── .gallery/             pictures and videos for the Gallery (not pages)
├── .notes/               what Markdown can't hold (keep it with the vault)
└── .trash/               pages in the Trash
```

- **Change files anywhere.** Edit, add, rename or delete notes in Finder, Obsidian or any editor. New files become pages, renamed files keep their place, and deleted files go to the Trash in Notes. Links written as `[[Page]]` or `[text](Page.md)` become page links.
- **Your writing stays as you wrote it.** A file changed in another app is left exactly as it is until you edit that page in Notes; then Notes writes it in its own Markdown style.
- **Nothing gets lost in Markdown.** Colours, underline, toggles, icons and the order of pages can't be written in Markdown, so they're kept in the hidden `.notes/` folder. When a file changes elsewhere, the paragraphs you didn't touch keep their colours and types.
- **On several computers.** Put the vault in iCloud Drive, Dropbox, Syncthing or a git repository, and open the same folder in Notes on each computer. Avoid editing the same page on two computers at the same moment: the last change to reach the file wins.
- **Settings → Vault** shows the folder (**Show in Finder**) and lets you open another vault or close this one.

<a name="together"></a>

### 🤝 Working with other people

- **Share the vault folder.** Anyone who opens the same synced folder sees the same notes. This works for taking turns, not for typing in the same page at once.
- **Write together live, from your Mac (same Wi-Fi or office network).**
  1. On the start screen, choose **Host a server on this computer for others…** and create your account. (If a vault is open, close it first: click its name at the top of the sidebar → **Close vault**.)
  2. In **Settings → Server**, turn on *Let other devices on your network join*, then quit and reopen Notes.
  3. In **Settings → Invites**, create an invite link and send it to them.
  4. They open Notes, choose **Connect to a server**, and paste the link.

  Your Mac has to be on and running Notes for them to reach it.
- **On a server that's always on.** Someone technical sets it up (see [Running a server](#server)), and everyone connects to its address.

On a server, you can also share just one page: open it, click **Share**, and enter the person's email. When they sign in to the same server with that email, the page appears under *Shared with me*. Sharing a page also shares the pages inside it.

<a name="ai"></a>

### 🤖 Asking AI

Notes can ask Claude (Anthropic) or Gemini (Google) about your pages. It uses your own API keys and only sends something when you ask.

1. **Add your keys.** Make a text file named `.env` with one or both lines:
   ```
   ANTHROPIC_API_KEY=your-claude-key
   GEMINI_API_KEY=your-gemini-key
   ```
   Put it in the folder you run Notes from (for a build of your own, the `note` folder) or in Notes' data folder. **Settings → AI** shows which keys it found and where it looks; click **Read keys again** after changing the file. The keys stay on your computer: they aren't shown in the app or synced, and `.env` is never committed to git.
2. **Choose who answers** in **Settings → AI**: Claude (the default) or Gemini. Questions and rewriting use Claude Sonnet 5.5 or Gemini 4 Argon; autocomplete and continuing to write use a very cheap model (Claude Haiku 5.5 or Gemini 2.5 Flash-Lite). You can type other model names there.

What you can do:

- **Ask about the page.** Click ✨ at the top right of a page, or press ⌘J (Ctrl+J on Windows). Ask a question; the page goes with it, so "Summarise this page" or "Make a study plan from this" work. Follow-up questions continue the conversation. **Add to page** puts an answer in after the block you were in; **New chat** starts over.
- **Rewrite selected text.** Select text and type what to do in **Edit with AI…** at the bottom of its toolbar (such as "make it formal"), then Enter; or click ▾ beside it: improve the writing, fix spelling and grammar, make it shorter or longer, simplify it, or translate it into English, Korean or Japanese. The suggestion appears under the text: **Replace selection**, **Insert below**, **Try again** or **Discard** (Esc). **Ask AI about this…** opens the Ask AI panel with the text quoted.
- **Autocomplete** (off until you turn it on in **Settings → AI**). While typing, press ⌃Space (Ctrl+Space), or click the ✨ at the end of the line, to see how the sentence could go on. Tab takes it; Esc or typing on drops it.
- **Continue writing** (off until you turn it on). Type `/continue` in an empty line, or choose **Continue writing** in a block's ⋮⋮ menu: the AI writes the next paragraph or two from the page so far, for you to **Insert** or **Discard**.

**Usage.** The top of the Ask AI panel and **Settings → AI** show how many tokens this month's requests used and what they cost, estimated from list prices (your provider's bill is what counts). **Reset usage** starts the count again.

**Privacy.** Nothing is sent until you click or press one of the commands above. Then the request goes straight from your computer to Anthropic or Google: a question takes the open page, a rewrite the selected text, autocomplete the text near the caret, and continue writing the page up to that line.

<p align="center"><img src="images/ai.png" alt="The Ask AI panel beside a page" width="820"></p>

<a name="import"></a>

### 📦 Moving your notes in

To keep using an Obsidian vault or a folder of Markdown notes, just open it as a vault (see [First launch](#first-launch)). To copy notes in from elsewhere, open **Import…** from the menu at the top of the sidebar or from **Settings → General**, or drop files or a folder onto the window. Notes shows what it found before anything is added.

| From | What to choose |
|---|---|
| Notion | Notion's export `.zip` (Settings → Export in Notion; *Markdown & CSV* or *HTML*) |
| Obsidian, or any folder of notes | the vault or folder |
| Markdown, text or HTML files | the files, or a `.zip` of them |
| A spreadsheet | a `.csv` file (Korean Excel files work too) |
| Google, Apple or Outlook Calendar | an exported `.ics` file |
| Notes | a workspace export `.zip` |
| The study site | **Study site** (finds the `study` folder next to the Notes app), or drop that folder |

To put the imported pages inside an existing page, use **Import into this page…** in that page's ⋯ menu.

- A Notion database becomes a page holding the database as a spreadsheet, `Name.xlsx`, with every row; click it to open it in GridCraft. Its rows are the page's sub-pages.
- The study site comes in its own look: a **Study Hub** page with its units, lectures and sub-topics; each of its boxes (Definition, Pitfall…) as one coloured callout holding its text; its slides and diagrams as pictures; and each quiz question as a **Quiz** block you answer and **Check** right on the page. Notes switches to the **Sharp** style for it. Only the lessons and the slides they show are read, not the site's app or voices.
- Importing the same pages twice makes two copies. Calendar events and health logs that are already there aren't added again.
- Files over 10 MB are left out, and one import can be up to 1 GB in total.

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 Keeping a backup

- **A vault:** copy the folder, or keep it in a git repository or a synced folder. That's everything; include the hidden `.notes/` folder.
- **Export:** Settings → General → **Export workspace** saves every page, file, event and health log in one `.zip`, which you can import again later. A page's ⋯ menu → **Export as Markdown** saves that page as one `.md` file, with any pictures and files in an `assets/` folder beside it; **Export with sub-pages** saves a `.zip`.
- **A server on this Mac:** its database is in `~/Library/Application Support/app.Notes.Notes/server/`. Quit Notes and copy that folder.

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
| ⌘J | Ask AI panel |
| ⌃Space | AI autocomplete, when turned on (Tab takes it, Esc drops it) |
| ⌘B ⌘I ⌘U ⇧⌘S ⌘E ⌘K | Bold, italic, underline, strikethrough, code, link |
| ⌘⌥0 … ⌘⌥8 | Turn the block into text, heading 1–3, to-do, bullet, numbered list, toggle, code |
| `/` | Block menu |
| `[[` | Link a page |
| Tab / ⇧Tab | Indent / outdent, one step per press, as far as you like |
| ⇧⌘↑ / ⇧⌘↓ | Move the block up / down |
| ⌘D | Duplicate the block |
| Esc | Select the block (then ↑/↓, ⇧↑/⇧↓, ⌫, ⌘C, ⌘D, Tab…) |
| ⌘A ⌘A | Select every block |
| ⇧Return | New line inside a block |
| ↑ or ⌫ at the start of the page | Back up to the title (↓ goes down again) |
| Return in the title | A new first line, as after a heading; the text after the cursor moves onto it |
| ⌘+ / ⌘− | Bigger / smaller text |

</details>

<a name="good-to-know"></a>

### 💡 Good to know

- A vault needs no account. Servers use an email and a password; there's no "Sign in with Google" and no email codes.
- If you forget your password on someone's server, the person running it can reset it.
- Emoji are shown in one colour. Equation blocks are typeset (fractions, roots, sums, matrices); equations inside a line of text are shown as readable text (`E = mc²`).
- There's no phone or web version; everyone uses the Mac app.

---

<a name="developers"></a>
## For developers: building, running and changing it

<a name="requirements"></a>

### 🧰 Requirements

- Rust 1.95 or later (edition 2024).
- macOS for `scripts/bundle-macos.sh`. The app is plain [eframe](https://github.com/emilk/egui) and builds on Windows; macOS is what the tests run on, Windows and Linux are untested.

<a name="build"></a>

### ▶️ Build and run

```bash
cargo run --release -p note-app        # the desktop app (binary: notes)
cargo run --release -p note-server     # the standalone server
scripts/bundle-macos.sh                # target/release/bundle/Notes.app and note-server
```

A release build on Windows has no console window (`windows_subsystem`) and carries the app's icon (`build.rs`).

Set `NOTES_HOME=/some/dir` to keep the app's own files somewhere else, for example to try a build without touching your real notes. By default they're in the platform data directory (`~/Library/Application Support/app.Notes.Notes/` on macOS): `prefs.json`, `vaults/<hash>/` (each vault's cache) and `server/` (the hosted server's database and uploads).

<a name="layout"></a>

### 🗂️ Layout

```
crates/
  note-core/    shared model: page bodies as Yjs documents of blocks (doc/), rich text and
                marks, Markdown in and out, fractional ordering keys, access rules (tree.rs),
                export, import (import/), vault layout and sidecars (vault.rs),
                calendar/health/graph rules, API types (api.rs)
  note-server/  Axum + SQLite: accounts, workspaces, pages, sharing, live sync over a
                WebSocket, search (FTS5 trigram), files, export/import, calendar, health,
                and keeping a vault (vault/)
  note-app/     egui desktop app: networking (net.rs), state and actions (app.rs), the block
                editor (editor/), screens (ui/), asking Claude or Gemini (ai.rs), opening
                attached files in other programs (open_with.rs)
scripts/
  bundle-macos.sh   builds Notes.app (the icon is drawn by the app itself) and note-server
```

<a name="how-it-works"></a>

### ⚙️ How it works

- **One app, always one server.** The app always talks to note-server code. For a vault it keeps the server inside the app without a socket: no port is opened, requests go straight to its router and live editing runs over in-memory channels, so a vault works on a computer with no network. When hosting it runs one in-process over HTTP and a WebSocket (on `127.0.0.1`, or on all interfaces with network sharing on); otherwise it connects to a remote one.
- **Page bodies** are Yjs documents ([yrs](https://github.com/y-crdt/y-crdt)). All blocks live in one map keyed by block id; each block stores its type, parent, a fractional sort key, its text (a `Y.Text` whose formatting attributes are the marks) and its properties. Moving a block only rewrites its parent and key, so a concurrent move and edit both survive.
- **Live sync.** One WebSocket per session. Subscribing to a page exchanges state vectors, so each side sends exactly what the other lacks; edits are then relayed as Yjs updates. The server keeps open pages in memory, saves them every second, and derives search text and `[[link]]` rows from them. Change notices ("pages changed", "calendar changed"…) on the same socket keep sidebars and views fresh. Offline edits are kept and sent when the connection returns.
- **Access.** The access rules (who may view, edit or share which page) live in `note_core::tree`. The server applies them on every request and subscription, and re-checks open pages as soon as a share changes.
- **AI** (`note-app/src/ai.rs`) calls the providers from the app itself, never through a note-server: Claude's Messages API over HTTP (Rust has no official SDK; Sonnet requests opt into `fallbacks: "default"`, so a request its safeguards decline is answered by Anthropic's recommended fallback model), and Gemini's `generateContent`. Keys come from the environment or `.env` files (the app's data folder, the working folder, the executable's folder and those above it); `ANTHROPIC_BASE_URL` and `GEMINI_BASE_URL` point the calls elsewhere, as `tests/ai_screens.rs` does with a stand-in server. Usage and settings are kept in the app's preferences; the keys never are.
- **Opening attached files** (`note-app/src/open_with.rs`, **Settings → Files**): a PDF, spreadsheet or slide deck on a page opens in PdfCraft, GridCraft or DeckCraft, either chosen in Settings or downloaded by Notes into `programs/` in the Notes folder (beside the executable, beside `Notes.app` on a Mac, or the project above `target/` for a build; `NOTES_PROGRAMS` overrides). Downloads take the latest release's build for the computer, checked against its `SHA256SUMS.txt`, unpacked beside the old copy and then swapped in (`NOTES_RELEASES_URL` points at a stand-in in `tests/open_files.rs`): on Windows the portable zip; on a Mac the universal `.dmg`, mounted with `hdiutil` (hidden from Finder) and its `PdfCraft.app` copied out with `ditto`, which keeps the signature, then run from `Contents/MacOS/`; on Linux the `.tar.gz` (not the AppImage, which needs FUSE), run from its `bin/`. On other systems the release page opens. A Mac app chosen in Settings runs the program inside it. The app downloads the file to `<NOTES_HOME>/open/<id>/`, starts the program on it, and watches the copy: once a save has settled it sends the file back with `PUT /api/assets/{id}`, which keeps the file's id and name and needs edit rights on its page. In a vault that rewrites the vault's own file.
- **Notion databases** become an `.xlsx` file (`note_core::import::xlsx`: one sheet, header frozen and bold, plain numbers as numbers, links to row pages as their names) from the database's `_all.csv` with every row, plus the row pages as sub-pages.
- **Gallery** (`note-app/src/ui/gallery.rs`): the app reads the vault's `.gallery/` (`State::gallery_dir`; so each vault has its own, and server modes have no Gallery) and the folders in it, off the UI thread, when the view opens and every two seconds while it is open. Pictures are known by their extension, videos by `note_core::api::is_video_name`. Only the tiles in view are drawn, so only their pictures are read; a changed file is read again. Videos open with the system's default app. Renaming (`gallery::rename`) renames the file in its folder, keeping the extension, and refuses names that would hide it (a leading dot), have characters Windows doesn't allow, or take another file's; a folder reading started before a rename is dropped. No server is involved: being a dot-folder, `.gallery/` is skipped by the vault's reader like `.notes/` (and by its watcher), so nothing in it becomes a page, and no page's file can take its name (file names never start with a dot).
- **Import** (`note_core::import`) turns the uploaded files into a plan — pages, assets, events, health rows and warnings — without touching the database. The server (`import_api.rs`) then writes the plan in one transaction, skipping events and health rows that already exist. The study site's `content/` has its own planner (`import/study.rs`); the app reads only `content/` and the slides it uses, and draws the site's inline SVG diagrams as PNGs first (resvg), since the server stores no SVG. Reading aloud and dictation (`voice.rs`, `ui/voice.rs`) use Notes' voice server (`voice/server.py` in the Notes folder, set up by `voice/README.md`, started by Notes on port 8765 with `--exit-with-parent`; the study site's `serve.py` forwards `/voice/*` to it and starts it too): `GET /tts` speech per sentence, fetched two ahead and played with rodio, and `POST /stt` for a recorded WAV (Whisper in `voice/stt.py`); `NOTES_VOICE_URL` points elsewhere, as the tests' stand-in does. Quiz blocks keep one question in the site's own format (`note_core::quiz` parses and grades it), written to Markdown as a ```` ```quiz ```` fence.

<a name="vault-internals"></a>

### 📁 Vaults

A server started with `Config::for_vault(folder, cache)` keeps its one workspace in that folder (`note-server/src/vault/`, layout and sidecar types in `note_core::vault`):

- **The database is a cache.** It lives in the app's `vaults/<hash>/` and can be deleted; the vault is read in again. There is one user and one workspace, made on first use; the app gets a session from `vault::local_token` and never shows a sign-in.
- **Reading** (`ingest.rs`): the vault's Markdown files go through `plan_import` in vault mode (only `.md` files are pages, named by their file; folders are pages; `Name/Name.md` is its folder's note). Pages are matched to their ids by path, or by content after a rename. A file whose hash matches its sidecar is in step with the cache; a changed one is merged with `vault::merge`, which keeps every top-level block whose Markdown didn't change, exactly (colours, toggles, ids). Files that disappeared send their page to the trash. `Calendar.md` and `Health/*.md` are paired row by row with the events and entries they came from, so colours and ids survive.
- **Writing** (`write.rs`): after each change notice and body save, pages are laid out (`vault::layout`: a page keeps its file while its name fits its title), rendered with the export's link rewriting, and written only when the rendering differs from the one recorded at the last read or write. That's what leaves text written in other apps alone. Moves are file renames, the trash is `.trash/`, and writes go through a temporary file and a rename.
- **Sidecars** in `.notes/` hold each page's exact blocks, icon, position and file hash (`pages/<id>.json`), plus the calendar, health logs, foods and workspace settings. A fresh cache is rebuilt from them exactly; sidecars written by another computer are applied.
- **Watching:** a `notify` watcher (FSEvents on macOS) plus a 30-second poll trigger a read; the vault's own writes are recognised by their recorded state.
- **Opening:** a vault the cache already knows answers from the cache at once (the whole tree, every level) and is read in the background (`vault::first_read`, before anything is written); a fresh cache is filled before the server answers, so the app doesn't open empty.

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
cargo test -p note-server --test vault     # a vault: files written, changed elsewhere, rebuilt
cargo test -p note-app --test screens      # headless walkthroughs that also save screenshots
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test vault_screens    # …into a folder you choose
cargo test -p note-app --release --test perf -- --nocapture             # frame time of a 1,500-block page
```

- **note-core:** unit tests next to the code (Markdown round trips, ordering keys, access rules, import parsers, vault layout and merging).
- **note-server** (`tests/`): the HTTP and WebSocket API against a real server on a temporary database or vault.
- **note-app** (`tests/`): drives the real app headlessly with [egui_kittest](https://crates.io/crates/egui_kittest), including two users editing one page, going offline, a server restart in the middle of editing, and a vault created, changed by another app and reopened. The `*_screens` tests save PNGs under `target/tmp/`.

<a name="limitations"></a>

### ⚠️ Known limitations

- A page changed in another app and in Notes at the same moment keeps the other app's version of the blocks that changed.
- Every change to the vault's notes re-reads all its Markdown files, which gets slower in vaults with many thousands of notes.
- In a vault, only `.md` files are pages; other files are attachments. Obsidian's own data (canvases, plugin settings) is left alone and not shown.
- Sessions on a server don't expire. Accounts are email and password only (no OAuth, passkeys or one-time codes).
- Equation blocks are typeset by the app's own LaTeX layout (`crates/note-app/src/editor/math.rs`), not KaTeX, with a system maths font for symbols (Cambria Math, STIX Two Math or DejaVu Sans); inline equations are rendered as Unicode. Emoji use the monochrome [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) font (SIL Open Font License, in `crates/note-app/assets/fonts/`), because egui can't draw colour emoji.
- Profile pictures on a server can be viewed by any signed-in user.
- Moving a page under a page the server doesn't know returns 403 rather than 404.
- Dragging a calendar event changes only its day, not its time.
- Re-importing the same pages creates duplicates.
- Desktop only. Invite and shared-page links open a short web page that explains how to open them in the app.
