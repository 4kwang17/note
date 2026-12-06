<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**Your notes as Markdown files in a folder you choose, with a calendar and a health log.**

🌐 **English** · [한국어](README.ko.md) · [日本語](README.ja.md)

![macOS · Windows · Linux](https://img.shields.io/badge/desktop-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-111) ![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-b7410e?logo=rust&logoColor=white)

[← Back to the project page](../README.md)

</div>

A notes app with pages inside pages, a block editor, a calendar, a health log and a graph of linked pages. It keeps your notes as plain Markdown files in a folder of your own, a **vault**, so other apps (Obsidian included) can open them too and nothing needs an account. When you want to write together live, Notes can also connect to a server instead.

It is a desktop app for macOS, Windows and Linux, written entirely in Rust.

| 👤 For everyone | 🛠️ For developers |
|---|---|
| [Install](#install) · [First launch](#first-launch) · [Everyday use](#everyday) · [Your files](#files) · [Reading files](#reading) · [Working together](#together) · [Import](#import) · [Backup](#backup) · [Shortcuts](#shortcuts) | [Build and run](#build) · [Layout](#layout) · [How it works](#how-it-works) · [Vaults](#vault-internals) · [Running a server](#server) · [Tests](#tests) · [Limitations](#limitations) |

---

<a name="users"></a>
## For everyone: using Notes

<a name="features"></a>

### ✨ What you can do

- **Keep notes as files.** Every page is a Markdown file in your vault folder. Open them in Obsidian, VS Code or any text editor; Notes picks up the changes.
- **Write in pages.** Type text, headings, lists, to-do lists, toggles, quotes, callouts, code, tables, equations, quizzes, images and files. Type `/` for a menu of everything you can add. Callouts are coloured boxes, blue unless you pick another colour from the block's ⋮⋮ menu → **Color**. In every block, ⇧Enter starts a new line inside it and Enter starts a new block.
- **Organise pages in a tree.** Put pages inside other pages (they become folders), drag them around in the sidebar, give them an emoji or icon, and mark favourites. Deleted pages go to the Trash first; restore them from there, or delete them for good one by one or all at once with **Empty trash**.
- **Link pages.** Type `[[` to link another page. A page shows which pages link to it, and the **Graph** shows all links as a map.
- **Find anything.** Press ⌘K to search page titles and text, in any language, and the names of the other files in your vault.
- **Keep a calendar.** Add events by month or week, link them to pages, and drag them to another day. Each day can have its own daily note.
- **Log your health.** Record sleep, meals and workouts, and see 7- or 30-day charts. Meals use a food list in Korean and English.
- **See your pictures and videos.** **Gallery** shows the pictures and videos in the vault's hidden `.gallery` folder (each vault has its own; **Open folder** shows it) as tiles, newest first, and picks up files you add or remove. Click a picture to see it large (← and → step through them); a video opens in your computer's video player. To rename a file, right-click its tile and choose **Rename**, or press **Rename** (or F2) on a picture open large; type the new name and press Enter (Esc gives up). The extension stays as it was. The Gallery is there when your notes are a vault.
- **Read documents from your computer.** Open a PDF, a Word or OpenDocument document, an RTF file, a slide deck, a spreadsheet, a CSV, Markdown or text file, or a picture (pick it under **Files** in the sidebar, **Open a file…**, ⌘O, or **Open with → Notes** in your file manager): Notes shows it beside your notes, and text, code and Markdown files can be edited right there. See [Reading files](#reading).
- **Work together.** Sync your vault folder between computers, or use a Notes server to edit the same page at the same time and see each other's cursors.
- **Show a page on the Wi-Fi.** Host one page, with the pages inside it, for the people on the same network: phones and laptops read it live in any browser, and people with Notes join it to read or edit it with you. See [Hosting a page on the Wi-Fi](#host-page).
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

**On Linux**

1. Install Rust from https://rustup.rs and clone the repository:
   ```bash
   git clone https://github.com/4kwang17/note.git && cd note
   cargo build --release -p note-app
   ```
2. Run `target/release/notes` (or `target/release/notes path/to/file`). On start, Notes registers its `.desktop` file so your file manager's **Open with** lists it for documents, Markdown, text and code files.

<a name="first-launch"></a>

### 🚀 First launch

The first time, Notes opens the `NOTE` folder next to the Notes app as your vault (a folder of Markdown files; it's made if it isn't there), with the Gallery's pictures and videos in `NOTE/.gallery`. Every folder in it is a page with its own `.md` file: a folder without a note shows the pictures and files in it. Pages go by name: numbers, A–Z, Hangul, then Japanese. To keep your notes somewhere else, click ⋯ beside **Notes** in the sidebar → **Close vault**, then choose:

- **Open a folder as a vault.** Pick a folder of Markdown notes, such as an Obsidian vault, or an empty folder. Its notes appear as pages; nothing in it is rewritten until you edit a page.
- **Create a new vault.** Give it a name (it goes in your Documents folder unless you pick another place). It starts with a short *Getting started* page.
- **Connect to a server.** Choose this if someone invited you to their Notes server. Paste the invite link or the address they gave you (such as `http://192.168.0.10:7878`), then sign up or sign in.
- **Host a server on this computer for others…** (the small link at the bottom). Your notes are kept in a database on this Mac, and people on your network can join with an account. See [Working with other people](#together).

Vaults you opened before are listed at the top, so next time it's one click. Notes reopens the last one by itself.

Used Notes before vaults existed? Open **Settings → Server & account → Move to a vault…** and pick an empty folder: your pages, files, calendar and health logs are copied into a new vault, which then opens.

<a name="everyday"></a>

### ✍️ Everyday use

- **The sidebar:** **Utility** (click to open it: **Calendar**, **Graph**, **Health**, **Gallery**), **Notes** (your pages, favourites first and the **Trash** last; ⋯ beside it is the vault's menu), **Files** (your computer's folders, see [Reading files](#reading)), and at the bottom **Search** and ⚙ **Settings**. The ◧ button beside Search shrinks it to a strip of icons, where **Notes** and **Files** pop out when clicked; the same button there brings it back. « (**Hide sidebar**, beside it in both) hides the sidebar altogether, and so does dragging its edge on past the strip of icons; ☰ at the top left, ⌘\\ or dragging the window's left edge brings it back as it was. ⌘\\ also hides it; dragging its edge narrow or wide switches between icons and full.
- **New page:** ⌘N, or **New page** in the sidebar.
- **Add a block:** type `/` and choose, or use shortcuts as you type: `# ` for a heading, `- ` for a list, `[] ` for a to-do, `> ` for a quote.
- **Format text:** select it to see the toolbar, or use ⌘B (bold), ⌘I (italic), ⌘U (underline), ⌘K (link). The toolbar starts with the block's type (such as **Text** or **Heading 1**); click it to turn the block into another type. Below it are text and background colours, bold, italic, underline, strikethrough, code, equation, link and **Clear formatting**.
- **Block menu:** click a block's ⋮⋮ handle. Type to search everything in it (`head`, `red`, `dup`), ↑/↓ to pick and Enter to run; Esc clears the search, then closes the menu. Without a search: **Turn into**, **Color** (all of the block's text or its background), **Copy image** (on an image), **Copy as Markdown**, **Duplicate**, **Move up**, **Move down**, **Delete**, **Ask AI**, and how many words and characters the block has.
- **Select blocks:** drag from the empty space beside the page's column or below the last block; every block the box touches is selected. The space between blocks belongs to their text: a click there puts the cursor in the nearer line, and a drag selects text. A text selection dragged on into other lines stays text across them: ⌘C copies it, typing or ⌫ replaces it and joins what is left of the first and last lines. A click on an image or a divider selects it too. Then ⌫ deletes them, ⌘C copies them, and Tab nests them. ⌘C on one image, or a right click on it and **Copy image**, copies the picture itself, ready to paste into other apps and websites (the first frame of an animated one); pasted back into Notes it's the same block again. ⌫ at the start of a line selects the image, divider or page above it; ⌫ again deletes it. A click on the text of a selected block ends the selection and puts the cursor there; a click on a selected page or file block opens it.
- **Resize an image:** point at the picture and drag the bar on its right edge; it can be made as wide as the page's column, even wider than the picture itself. Double-click the bar to give the picture its own size again.
- **Move blocks:** drag the handle to the left of a block, or press ⇧⌘↑ / ⇧⌘↓. Selected blocks move together when you drag the handle of any of them, or drag the blocks themselves.
- **Copy a page:** pasting or duplicating (⌘D) a sub-page block makes a copy of the page, with its sub-pages and files. Deleting the original later leaves the copy alone.
- **Move pages by dragging:** drag a page from the sidebar into the open page to make it a sub-page right where you let go. Drag a sub-page block out of the page by its ⋮⋮ handle onto the **Notes** heading to put it at the top level, or onto a page in the sidebar to move it in there.
- **Add files by dragging:** drag pictures, PDFs and other files from your file manager, or from **Files** in the sidebar, onto a page; they land below the block under the pointer (up to 10 MB each). Notes, tables, calendars and folders (`.md`, `.txt`, `.html`, `.csv`, `.tsv`, `.ics`, `.zip`) open the import dialog instead.
- **Open attached files:** click a file on a page to open it in your computer's app for that kind of file (Preview, Excel, LibreOffice, whatever you use). Saving there puts the file back into the page. The ⤓ button on the block downloads it instead. Programs and scripts (`.exe`, `.sh`, `.py`…) are only downloaded, never opened.
- **Undo:** ⌘Z (Ctrl+Z on Windows) undoes only your own changes, even when others are editing. Undoing the deletion of sub-page blocks brings their pages back from the Trash.
- **Find in a page:** ⌘F (Ctrl+F on Windows and Linux) opens a bar above the page, filled in with the text you selected. Every match is shaded, the current one darker, and the bar counts them (“3 of 16”). **Enter** / **⇧Enter**, **⌘G** / **⇧⌘G** or **F3** / **⇧F3** go to the next or previous match and scroll to it; **Aa** matches case. **Esc** closes the bar and leaves the match selected. Text inside a closed toggle and typeset equations aren't searched.
- **Daily note:** in the **Calendar**, click a day, then **Create daily note**.
- **Another vault:** ⋯ beside **Notes** in the sidebar switches to a recent one, opens another, or **Close vault**.
- **Text size:** ⌘+ and ⌘−, or Settings → Appearance.
- **Paper colours:** Settings → Appearance → **Theme** → **Paper** gives Notes an e-ink reader's colours: soft grey paper instead of white, ink-black text and grey controls (and grey selections, unless you picked an accent colour).
- **Study site look:** Settings → Appearance → **Style** → **Sharp** gives Notes the study site's font (Geist), neutral greys, indigo accent and rounder corners. **Mute** brings back the usual look.
- **Read aloud and dictate.** Click 🔊 to read from the cursor, or from the page’s title when the cursor isn’t in the page. Notes highlights the words as it reads them in the selected character’s voice (Arona by default). On a vocabulary line such as “Stringent 엄격한”, you hear the English word in English and its meaning in Korean. Japanese, Korean and Chinese use Qwen3-TTS. Equations are read in words by the voice of the text around them: in Korean on Korean pages (“x는 S의 원소가 아니다”, “이 a분의 마이너스 b”, “루트 이”), in Japanese on Japanese pages (“x は S に属さない”, “1 小なり x”), in Mandarin on Chinese pages (“x 平方 加 1”), otherwise in English (“x squared”, “the square root of b squared minus 4 a c”). Switching voices takes several seconds, so the voice doesn’t switch mid-sentence for an equation or for names: inside a Korean sentence a single letter (*x*), an acronym (CPU), a model number or unit (HD300, 3kHz) or a few English words are read by the Korean voice too. Maths typed as symbols (ε, X×Y) is read in words, a web address as its site, and emoji are skipped. English is read the way people say it: “Dr. Feynman” as “Doctor Feynman”, “World War II” as “World War Two”, “Henry VIII” as “Henry the Eighth”, “February 15, 1988” with “fifteenth”, and times, ranges, units and fractions (3:30 p.m., 1960–1966, 5 kg, 3/4) in words. Measurements are read as a physics teacher says them: metric units with any prefix (“5 kΩ” as “5 kilo ohms”, “7 MeV” as “7 mega electron volts”), feet, miles, angstroms and the like, areas and accelerations (“5 cm²” as “5 square centimeters”, “9.8 m/s²” as “9.8 meters per second squared”), powers of ten (“2×10−8 cm” as “2 times 10 to the minus 8 centimeters”, also when copied from the web with the superscript flattened) and angles (“105°3′” as “105 degrees 3 minutes”). “Fig. 1–2” stays a figure’s number rather than a range. Initials such as “Richard P. Feynman” don’t end the sentence early. Use the bottom bar to pause, skip or stop. The ▾ beside 🔊 and the bar’s voice and speed buttons let you change voice, speed and English **Accent**. To generate the whole page ahead of time, choose **Prepare audio** from ▾. The bar shows progress and offers **Cancel**. Notes saves what it generates, so you can replay it even after restarting, with the voices offline. To see how much space it uses or remove it, open **Settings → Voice → Saved audio** and choose **Clear**. Click 🎤 to dictate at the cursor, then click it again or choose **Done**.
- **Settings → Voice** lets you set **Reading language** to **Automatic** (the default, detected from each word’s script) or choose **English**, **Korean**, **Japanese** or **Chinese** for the whole page. Choose the dictation language separately. Set up the local voices once in the `voice` folder beside Notes. They start in the background when Notes opens. New speech may wait for the models to load.

All keyboard shortcuts are in [Keyboard shortcuts](#shortcuts) below.

<a name="files"></a>

### 📁 Your notes as files

A vault is an ordinary folder. Notes writes each change to it within about a second:

```
My notes/
├── Trip plan.md          a page
├── Trip plan/            its sub-pages, and pictures and files you add to it
│   ├── Packing list.md
│   └── map.png
├── Daily notes/          daily notes, one file per day
├── Calendar.md           your calendar, month by month
├── Health/               Sleep.md, Diet.md and Workouts.md, as tables
├── .gallery/             pictures and videos for the Gallery (not pages)
├── .notes/               what Markdown can't hold (keep it with the vault)
├── .trash/               pages in the Trash, each with its folder
└── .deleted/             pages deleted from the Trash (Notes never deletes a note; empty it yourself)
```

- **Change files anywhere.** Edit, add, rename or delete notes in Finder, Obsidian or any editor. New files become pages, renamed files keep their place, and deleted files go to the Trash in Notes; put a deleted file back and its page comes back. Links written as `[[Page]]` or `[text](Page.md)` become page links.
- **Your writing stays as you wrote it.** A file changed in another app is left exactly as it is until you edit that page in Notes; then Notes writes it in its own Markdown style.
- **Nothing gets lost in Markdown.** Colours, underline, toggles, icons and the order of pages can't be written in Markdown, so they're kept in the hidden `.notes/` folder. When a file changes elsewhere, the paragraphs you didn't touch keep their colours and types.
- **On several computers.** Put the vault in iCloud Drive, Dropbox, Syncthing or a git repository, and open the same folder in Notes on each computer. Avoid editing the same page on two computers at the same moment: the last change to reach the file wins.
- **Settings → Vault** shows the folder (**Show in Finder**; on Windows and Linux, in the file manager) and lets you open another vault or close this one.

<a name="reading"></a>

### 📄 Reading files from your computer

Notes also reads files that aren't notes: a PDF someone sent you, a Word document, a slide deck, a spreadsheet. **Files** in the sidebar lists your computer's folders, and the file you pick shows in the main view, beside your notes.

- **Open one:** click it under **Files**. Or **Open a file…** (⌘O, or ⋯ beside **Files**), or start Notes on a file: choose **Open with → Notes** in your file manager on Windows or Linux (on Linux, Notes adds itself to that list without becoming the default app for anything), or run `notes path/to/file`. If Notes is already open, the file goes to its window instead of a second one. A folder works too: it unfolds under **Files**. On a Mac, use **Open a file…**: Finder's **Open With** doesn't reach Notes yet. A file dropped on the window while a file is showing opens there.
- **What it shows:**
  - PDFs, page by page: − and + zoom (click the percentage to fit the window again), ‹ › go a page back or on. Password-protected PDFs open in their app instead.
  - Word (`.docx`) and OpenDocument (`.odt`) documents and RTF files: headings, bold and italic text, lists, tables and pictures, in a column that's easy to read (not the original page layout). Older Word 97–2003 (`.doc`) files can't be read.
  - PowerPoint (`.pptx`) and OpenDocument (`.odp`) slide decks: each slide's title, text, tables and pictures, with the speaker's notes (not the slides' design).
  - Excel (`.xlsx`, `.xls`) and OpenDocument (`.ods`) spreadsheets and CSV files: each sheet as a grid of its values (formulas show their result), up to 200,000 rows and 200 columns.
  - Markdown, as a page shows it (with pictures from beside the file; **Edit** shows its text), and text and code files with line numbers, code coloured by its kind (the first 16 MB). Korean text saved in older encodings reads correctly.
  - Pictures: PNG, JPEG, GIF, WebP, BMP and SVG.
  - Video, sound and other files: a button opens them in their app.
- **Files:** it starts at your home folder, folded (click **Home** to open it; the folders inside open as you left them). Started on a file, it's unfolded down to that file. A file from outside your home folder (a USB stick) gets its own entry below. Folders come first, then files by name (`2` before `10`); folders you open stay open next time. ⌃H (or ⋯ → **Show hidden files**) shows hidden files. ↑ and ↓ on the keyboard step through the files. Right-click a file for **Open in its app**, **Show in file manager** and **Copy path**.
- **Your vault's files:** a Markdown file of your vault opens as its page, ready to edit. Search (⌘K) finds the vault's other files (PDFs, slides, sheets…) by name, after its pages.
- **Into your notes:** drag a file from **Files** onto the open page (it goes where you let go), onto a page under **Notes** (at its end) or onto the **Notes** heading (a new page named after it). Or right-click it for **Copy to “page”** (the open page) and **Copy to a new page**, or click **Copy to a new page** at the top right while reading it. The copy goes into your notes; the file on your computer stays as it is. Notes, tables and folders open the import dialog instead (**Import into Notes…**).
- **Back and forward:** ⌘[ and ⌘] go between files and pages alike.
- **Always up to date:** a file changed in another app is read again while you look at it, and folders show files as they come and go.
- **In its app:** ↗ at the top right opens the file in your computer's app for it. Programs and scripts are never opened, from here or from a page.
- **Editing text and code:** text, code and Markdown files (including empty files and dotfiles such as `.env` and `.gitignore`) can be changed where they're shown, as in a code editor: pinned line numbers, active-line highlight, syntax colouring, smart indentation (auto-detected spaces or tabs; **Tab** / **⇧Tab** indents or outdents selected lines without deleting them; **Enter** preserves indentation and splits matching brackets), **⌘/** toggles line comments, **⌥↑** / **⌥↓** moves lines, **⌥Z** toggles word wrap, and **⌘F** / **⌥⌘F** (or **Ctrl+H**) opens inline Find & Replace with match highlights (**⌘G** / **⇧⌘G** steps through matches). Markdown files open as a page until **Edit** (**⌘E** toggles **Edit** / **Preview**, and **Split** shows a live preview beside the source; an empty Markdown file opens straight in the editor). The top bar shows the language, cursor line/column, line endings (`LF`/`CRLF`) and encoding. ⌘S (or **Save**) saves the file as it was written: same encoding, same line breaks. A file in an older encoding that can't hold what you typed (an emoji in EUC-KR) is saved as UTF-8, and Notes says so. Unsaved changes stay while you look at other files, marked ● under **Files**; if the file changes on disk meanwhile, Notes asks whether to **Reload** it or **Keep mine**, and closing Notes asks whether to save them. Read-only files and files over 1 MB are shown, not edited.
- **Other files are read only:** Notes doesn't change PDFs, documents, slides, sheets or pictures. To change one, open it in its app.

<p align="center"><img src="images/files.png" width="760" alt=""></p>

<a name="together"></a>

### 🤝 Working with other people

- **Share the vault folder.** Anyone who opens the same synced folder sees the same notes. This works for taking turns, not for typing in the same page at once.
- **Write together live, from your Mac (same Wi-Fi or office network).**
  1. On the start screen, choose **Host a server on this computer for others…** and create your account. (If a vault is open, close it first: ⋯ beside **Notes** in the sidebar → **Close vault**.)
  2. In **Settings → Server**, turn on *Let other devices on your network join*, then quit and reopen Notes.
  3. In **Settings → Invites**, create an invite link and send it to them.
  4. They open Notes, choose **Connect to a server**, and paste the link.

  Your Mac has to be on and running Notes for them to reach it.
- **On a server that's always on.** Someone technical sets it up (see [Running a server](#server)), and everyone connects to its address.

On a server, you can also share just one page: open it, click **Share**, and enter the person's email. When they sign in to the same server with that email, the page appears under *Shared with me*. Sharing a page also shares the pages inside it.

<a name="host-page"></a>

#### 📶 Hosting a page on the Wi-Fi

Show one page to the people around you (a class, a meeting, a trip) without setting up a server or making accounts. It works from a vault too.

1. Open the page, then ⋯ at the top right → **Host on Wi-Fi…** (or right-click the page in the sidebar).
2. Choose what people who join from Notes may do: **Can edit** or **Can view**. You can change it while the page is hosted.
3. Click **Start hosting**. Notes shows a link and its QR code.
4. People on the same Wi-Fi scan the code with their phone's camera, or open the link in any browser, and read the page as you write it. People with Notes choose **Connect to a server** on the start screen (from a vault: ⋯ beside **Notes** → **Join a hosted page…**), paste the link and enter their name.

<img src="images/host.png" width="720" alt="Hosting a page on the Wi-Fi">

- The link reaches that page and the pages inside it, and nothing else in your notes. Each hosted page has a link of its own, and you can host several at once.
- A browser only reads, and can listen: **Read aloud** at the top reads the page in your Notes voice (this computer makes the speech and sends it to the phone), marking the block being read. The bar at the bottom pauses, skips and stops, and its menu picks another of your voices; the phone remembers the choice. The first time, the voices take about 45 seconds to get ready. The button is there when the voices are set up on this computer.
- People in Notes find the page in their sidebar under *Hosted page*, write in it with you when you allow it, and see each other's cursors. Pages they add stay in your notes (in a vault, as files) after they leave.
- The dialog shows who's there: names from Notes, and how many browsers are reading. The **On Wi-Fi** button on the page's top bar opens it again.
- **Stop hosting**, quitting Notes or moving the page to the Trash closes the link: browsers say so, and people in Notes go back to their own notes. Hosting again makes a new link.
- The link travels unencrypted (plain `http`), like most things on a home network: host pages you'd be fine with others on the same Wi-Fi seeing, on networks you trust. Some public and office networks keep devices from reaching each other; there the link doesn't open.
- If phones wait and then say “The request timed out”, this computer's firewall is turning them away (on Linux, ufw drops everything it isn't told to let in). Hosted pages use ports 47360–47379, so one rule lets them all through: the dialog shows it with a **Copy** button (for example `sudo ufw allow from 192.168.1.0/24 to any port 47360:47379 proto tcp`), to run once in a terminal.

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

To keep using an Obsidian vault or a folder of Markdown notes, just open it as a vault (see [First launch](#first-launch)). To copy notes in from elsewhere, open **Import…** from ⋯ beside **Notes** in the sidebar or from **Settings → General**, or drop files or a folder onto the window. Notes shows what it found before anything is added.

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

- A Notion database becomes a page holding the database as a spreadsheet, `Name.xlsx`, with every row; click it to open it in your spreadsheet app. Its rows are the page's sub-pages.
- The study site comes in its own look: a **Study Hub** page with its units, lectures and sub-topics; each of its boxes (Definition, Pitfall…) as one coloured callout holding its text; its slides and diagrams as pictures; and each quiz question as a **Quiz** block you answer and **Check** right on the page. Notes switches to the **Sharp** style for it. Only the lessons and the slides they show are read, not the site's app or voices.
- Importing the same pages twice makes two copies. Calendar events and health logs that are already there aren't added again.
- Files over 10 MB are left out, and one import can be up to 1 GB in total.

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 Keeping a backup

- **A vault:** copy the folder, or keep it in a git repository or a synced folder. That's everything; include the hidden `.notes/` folder.
- **Export:** Settings → General → **Export workspace** saves every page, file, event and health log in one `.zip`, which you can import again later. A page's ⋯ menu → **Export as Markdown** saves that page as one `.md` file, with any pictures and files in an `assets/` folder beside it; **Export with sub-pages** saves a `.zip`.
- **A server on this computer:** its database is in `home/server/` in the Notes folder (the folder holding Notes). Quit Notes and copy that folder.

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
| ⌘O | Open a file of your computer to read it |
| ↑ / ↓ (reading files) | The file above / below in the tree |
| ⌃H | Show or hide hidden files under **Files** |
| ⌘S | Save the text file shown |
| ⌘F | Find in the page or the text file shown (⌘G / ⇧⌘G or F3 / ⇧F3 next / previous match, Esc closes) |
| ⌥⌘F (or Ctrl+H) | Find & Replace in the text file shown |
| ⌘/ (editing code) | Toggle line comment |
| ⌥↑ / ⌥↓ (editing text/code) | Move line(s) up / down |
| ⌥Z (editing text/code) | Toggle word wrap |
| ⌘E (Markdown file) | Switch between Edit and Preview |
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
- A vault is open in one Notes at a time. A second Notes window says the vault is open elsewhere instead of opening it too.
- Emoji are shown in one colour. Equation blocks are typeset in KaTeX's fonts (fractions, roots, sums, matrices); equations inside a line of text are shown as readable text (`E = mc²`).
- The window can be made as small as 480 × 360 at any text size, so it fits in half of the screen when you tile it to the left or right.
- There's no phone or web version; everyone uses the desktop app.

---

<a name="developers"></a>
## For developers: building, running and changing it

<a name="requirements"></a>

### 🧰 Requirements

- Rust 1.95 or later (edition 2024).
- macOS for `scripts/bundle-macos.sh`. The app is plain [eframe](https://github.com/emilk/egui) and builds on macOS, Windows and Linux (with Wayland file-drop support in `wayland_drop.rs` and Linux `.desktop` registration in `file_types.rs`).

<a name="build"></a>

### ▶️ Build and run

```bash
cargo run --release -p note-app        # the desktop app (binary: notes)
cargo run --release -p note-server     # the standalone server
scripts/bundle-macos.sh                # target/release/bundle/Notes.app and note-server
```

A release build on Windows has no console window (`windows_subsystem`) and carries the app's icon (`build.rs`).

Set `NOTES_HOME=/some/dir` to keep the app's own files somewhere else, for example to try a build without touching your real notes. By default they're in `home/` in the Notes folder, beside `NOTE/` and `voice/` (ignored by git), so every copy of Notes keeps them in the same place: `prefs.json`, `vaults/<hash>/` (each vault's cache), `voice-cache/` (saved audio), `open/` (working copies of attached files) and `server/` (the hosted server's database and uploads). A Notes that kept them in the platform data directory (`~/Library/Application Support/app.Notes.Notes/` on macOS, `~/.local/share/notes/` on Linux) moves them there at its next start, with a rename (`prefs::move_old_home`); a Notes folder that can't be written to keeps them where they were.

<a name="layout"></a>

### 🗂️ Layout

How it fits together, and why, is also told as a small website: open [docs/design/index.html](design/index.html) in a browser.

```
crates/
  note-core/    shared model: page bodies as Yjs documents of blocks (doc/), rich text and
                marks, Markdown in and out, fractional ordering keys, access rules (tree.rs),
                export, import (import/), vault layout and sidecars (vault.rs),
                calendar/health/graph rules, API types (api.rs)
  note-server/  Axum + SQLite: accounts, workspaces, pages, sharing, live sync over a
                WebSocket, search (FTS5 trigram), files, export/import, calendar, health,
                keeping a vault (vault/), and pages hosted on the Wi-Fi (hosted/)
  note-app/     egui desktop app: networking (net.rs), state and actions (app.rs), the block
                editor (editor/), screens (ui/), asking Claude or Gemini (ai.rs), the computer's
                files and the reader (ui/files.rs, reader/), one window for all (instance.rs),
                opening files in the computer's own apps (open_with.rs)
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
- **Opening files in their apps** (`note-app/src/open_with.rs`): a file on a page opens in the computer's default app for it (`open` on a Mac, Explorer on Windows, `xdg-open` elsewhere; `NOTES_OPENER` names another program, as `tests/open_files.rs` does). The app downloads the file to `<NOTES_HOME>/open/<id>/`, opens it, and watches the copy: once a save has settled it sends the file back with `PUT /api/assets/{id}`, which keeps the file's id and name and needs edit rights on its page. In a vault that rewrites the vault's own file. Programs, scripts and shortcuts (`reader::is_runnable`: by extension, and elsewhere than Windows by the runnable mark on files that aren't documents) are never handed on, from a page or from **Files**. On Linux (`note-app/src/file_types.rs`) each start writes Notes' own `.desktop` file and icon into the user's applications, with the documents it reads as its types, so file managers offer **Open with → Notes**. It never becomes a default, and opening a file whose default app is Notes says so instead of starting Notes again. `notes --register-file-types` does this alone.
- **Files and the reader** (`note-app/src/ui/files.rs`, `note-app/src/reader/`): the sidebar's **Files** is a tree under the home folder (`NOTES_FILES_HOME` names another, as the tests do), plus a root for each file opened from outside it; its open folders are kept in the preferences, but Home starts folded each time (`Browser::new`); a file shown unfolds the tree down to it. A file picked shows in the main view as `Route::File(path)`, so back and forward and the window title treat it like a page; a vault's Markdown file opens as its page instead (`GET /api/vault/page?path=…` asks the vault's server which page a file is). `notes PATH` (a file, a folder or a `file://` URL) starts the notes as usual and then shows it (`State::open_path`). Search walks the vault's folder off the UI thread for files whose names hold every word (`ui::search::find_files`; not pages or hidden files, at most 20). A row dragged from Files (`Browser::dragging`, `files::drag_ui`, with the sidebar marking the page row or Notes heading under it) or **Copy to…** copies the file into a page (`State::copy_to_page`, `copy_to_new_page`): what the import reads goes to the Import dialog, the rest is uploaded as blocks (`ui::page::add_files`); a page that isn't open opens first and gets them once loaded. The tree reads a folder when it's opened and again when its modified time changes (checked every two seconds); the file shown is read again when its size or time changes. `reader::load` reads a file off the UI thread with limits (512 MB for whole files, 16 MB of text, 256 MB per zip entry, pictures fitted to the largest texture) and turns a reader's panic into a message. PDFs are drawn by [hayro](https://github.com/LaurenzV/hayro) (pure Rust) on a thread per document, which draws the pages in view at the scale they're shown, the newest request first (`reader/pdf.rs`); fonts a PDF names without including come from hayro's own, and for Korean, Japanese and Chinese from the system's Hangul face. `.docx`, `.odt`, `.pptx` and `.odp` are zips of XML read with roxmltree (`reader/office.rs`: styles and numbering give headings and list markers, relationships give pictures and speaker's notes); RTF has a small reader of its own (`reader/rtf.rs`, code pages included); spreadsheets are read by [calamine](https://github.com/tafia/calamine), and CSV by the csv crate with its delimiter guessed (`reader/sheet.rs`); Markdown by the editor's parser; text is decoded as imports are (UTF-8, UTF-16, EUC-KR). `reader/samples.rs` makes a small file of each kind for the tests. Text, code and Markdown files (including empty ones and dotfiles) are edited where they're shown (`files::TextView`, with pure code-editor operations in `ui/code_edit.rs` recorded into egui's `TextEditState` undoer: indentation detection, multi-line Tab/⇧Tab, Enter auto-indent and bracket splitting, ⌘/ line comments, ⌥↑/⌥↓ moving lines, and Unicode-safe Find & Replace with `highlight::highlight_matches`; Markdown also has a live **Split** preview): `reader::TextFile` remembers the encoding, byte order mark and line breaks they were read with and writes them back the same way (UTF-8 when the encoding can't hold the text), through a file beside it renamed over it, keeping its permissions. Unsaved changes are kept per file while others are shown (`Browser::drafts`); a change on disk meanwhile asks instead of reading over them, and closing the window with any asks (`files::quit_guard`). Code is coloured by [syntect](https://github.com/trishume/syntect) a line at a time (`ui/highlight.rs`, with fallbacks for modern extensions like `.ts`/`.tsx`/`.toml`/`.vue`/`.zsh`): each line keeps the parser's state it starts in, so an edit is highlighted again from its line until a line starts as it did before; the first pass runs on the reader's thread. Files over 1 MB are shown a line at a time and not edited.
- **Find in a page** (`note-app/src/editor/find.rs`, the bar in `ui/page.rs`): `PageFind` looks for the query in the texts the editor drew last frame (blocks and table cells; closed toggles and typeset equations draw none), case-folded as the file editor does (`code_edit::find_matches`), and keeps char ranges in page order. `layout::layout_with` and `layout_code` shade them as text backgrounds through `highlight::highlight_matches`, the one being looked at darker; stepping to one scrolls it into the middle. A new query starts from the caret, and the match looked at stays where it is while the page is edited.
- **Window size** (`app::MIN_WINDOW`): egui multiplies a window's smallest size by the zoom (at 130%, 640 points became 832 pixels, more than half of a 1536-wide screen, so GNOME wouldn't tile it), so the app sets it again for each zoom (`MIN_WINDOW / zoom`), keeping it 480 × 360 on screen. In a window that narrow, the page's side margins shrink and the top bars give the path, file name and calendar title what their buttons leave (`widgets::left_room`).
- **One window** (`note-app/src/instance.rs`): the running Notes listens on a local port named, with a random secret, in `<NOTES_HOME>/instance` (readable only by its user). A Notes started while it runs sends it the secret and its file and ends, and the running one shows the file and comes forward; with nothing listening there, it starts as usual. So **Open with → Notes** on a file while Notes is open goes to that window, never to a second Notes that couldn't open the vault (one Notes per vault, `app::vault_lock`).
- **Hosting a page on the Wi-Fi** (`note-server/src/hosted/`, `note-app/src/ui/host.rs`): `hosted::start` gives one page of the app's in-process server (a vault's embedded one, or the server hosted for others) a listener of its own on every interface at a free port, with a random 128-bit key in its link (`http://IP:PORT/p/KEY`). Browsers get server-rendered HTML (`note_core::doc::html` turns the blocks into HTML; files are served only to a page of the tree that shows them) under a strict Content-Security-Policy with a script nonce; the script asks for the page again every two seconds (`?part=1`, answered `304` while its ETag holds) and keeps open toggles open. Notes joins with `GET /api/hosted?key=` and `POST /api/hosted/join`, which makes a guest account (`guest-…@hosted.invalid`; signing up with that domain is refused) and shares the page with it as an editor or viewer. The listener passes a guest's requests on to the usual router only when the route is on its allow-list and every page id in it is in the hosted tree (`hosted::allowed`), and refuses tokens of anyone but this page's guests, the owner's included; the access rules then apply as for any share. `/api/me` and the tree give the guest the page as their one workspace. Stopping removes the guests and their shares (pages they made stay, the host's) and keeps the listener 3 s so their apps get a 401 and leave; guests left behind by a crash are removed when the server opens again (`hosted::forget_guests`). **Read aloud** in the browser: the app hands each hosted page a `hosted::Speech` (`voice/hosted.rs`, only when the voices are set up), and the page gets `GET /p/KEY/speech/ID` (the pieces' blocks, a tag of their wording, the voices) and `GET /p/KEY/speech/ID/N?v=TAG&voice=V` (one piece as WAV: `409` when the wording changed, `503` while the voices load). The pieces are the ones Notes reads (`page_utterances` over `editor::rows`, closed toggles left out), made by the app's own voice program with its settings and saved in the same cache; the title comes first, and blocks carry `data-b` ids for the highlight (the title an empty one). The page's script plays them in one `<audio>` from blob URLs (CSP `media-src blob:`), unlocked by the tap on **Read aloud** with a short silent clip, since phones let only a tap start sound. The app's frame (`voice::tick`) keeps what the listener sees up to date and starts the voices when a browser asks. The app keeps its hosted pages in `State::hosting` and stops them when a page goes to the Trash, the notes close or Notes quits; a guest's Notes is `ServerChoice::Guest { url, title, host, back }` and goes back to the `back` vault when the page goes. `NOTES_LAN_IP` stands in for the computer's address in the link, as `tests/host_screens.rs` does.
- **Notion databases** become an `.xlsx` file (`note_core::import::xlsx`: one sheet, header frozen and bold, plain numbers as numbers, links to row pages as their names) from the database's `_all.csv` with every row, plus the row pages as sub-pages.
- **Gallery** (`note-app/src/ui/gallery.rs`): the app reads the vault's `.gallery/` (`State::gallery_dir`; so each vault has its own, and server modes have no Gallery) and the folders in it, off the UI thread, when the view opens and every two seconds while it is open. Pictures are known by their extension, videos by `note_core::api::is_video_name`. Only the tiles in view are drawn, so only their pictures are read; a changed file is read again. Videos open with the system's default app. Renaming (`gallery::rename`) renames the file in its folder, keeping the extension, and refuses names that would hide it (a leading dot), have characters Windows doesn't allow, or take another file's; a folder reading started before a rename is dropped. No server is involved: being a dot-folder, `.gallery/` is skipped by the vault's reader like `.notes/` (and by its watcher), so nothing in it becomes a page, and no page's file can take its name (file names never start with a dot).
- **Import** (`note_core::import`) turns the uploaded files into a plan — pages, assets, events, health rows and warnings — without touching the database. The server (`import_api.rs`) then writes the plan in one transaction, skipping events and health rows that already exist. The study site's `content/` has its own planner (`import/study.rs`); the app reads only `content/` and the slides it uses, and draws the site's inline SVG diagrams as PNGs first (resvg), since the server stores no SVG. Quiz blocks keep one question in the site's own format (`note_core::quiz` parses and grades it), written to Markdown as a ```` ```quiz ```` fence.
- **Reading aloud and dictation** (`voice.rs`, `ui/voice.rs`) use `voice/server.py --pipe` (setup in `voice/README.md`). Each JSON-line `tts` request carries the language of one run of words. Han-only words use Japanese when the page contains kana, otherwise Chinese. English uses Kokoro + Seed-VC v2 with the selected accent; before that, `voice/english.rs` writes out what Kokoro's reader gets wrong (Roman numerals, days of the month, times, ranges, units with SI prefixes and powers, powers of ten, angles, fractions, abbreviations) and keeps sentences whole across initials and titles; its `prepare` runs before typed maths is read, so “2×10−8 cm”, “120∘” and “α-irone” aren't read as maths. Qwen3-TTS reads Japanese and Korean with the character’s reference clip and its transcript, and Mandarin with the speaker embedding alone. The server finishes the active request and stops one engine before starting the other. Notes saves WAVs in `voice-cache/` under a versioned SHA-256 key for voice, language, speed, English accent and text. The 1 GiB cache evicts the least recently used files. Mixed-engine readings generate missing runs in engine order, starting with the current run’s engine. **Prepare audio** starts with English. Rodio plays in page order with up to three runs buffered. Dictation sends a WAV to Whisper in `stt.py`.

<a name="vault-internals"></a>

### 📁 Vaults

A server started with `Config::for_vault(folder, cache)` keeps its one workspace in that folder (`note-server/src/vault/`, layout and sidecar types in `note_core::vault`):

- **The database is a cache.** It lives in the app's `vaults/<hash>/` and can be deleted; the vault is read in again. There is one user and one workspace, made on first use; the app gets a session from `vault::local_token` and never shows a sign-in.
- **Reading** (`ingest.rs`): the vault's Markdown files go through `plan_import` in vault mode (only `.md` files are pages, named by their file; folders are pages; `Name/Name.md` is its folder's note). Pages are matched to their ids by path, or by content after a rename. A file whose hash matches its sidecar is in step with the cache; a changed one is merged with `vault::merge`, which keeps every top-level block whose Markdown didn't change, exactly (colours, toggles, ids). Files that disappeared send their page to the trash. `Calendar.md` and `Health/*.md` are paired row by row with the events and entries they came from, so colours and ids survive.
- **Writing** (`write.rs`): after each change notice and body save, pages are laid out (`vault::layout`: a page keeps its file while its name fits its title), rendered with the export's link rewriting, and written only when the rendering differs from the one recorded at the last read or write. That's what leaves text written in other apps alone. A page moved or renamed takes its folder along (sub-pages, pictures, anything else in it); the trash is `.trash/` (the page with its folder), deleting from the Trash moves them on to `.deleted/` (Notes never deletes a note), and uploads go into their page's folder (`assets/` only until a new page has one). Writes go through a temporary file and a rename. Reading, planning and rendering run on every core (rayon); the search index finds a page's row through `page_search_rows`.
- **Sidecars** in `.notes/` hold each page's exact blocks, icon, position and file hash (`pages/<id>.json`), plus the calendar, health logs, foods and workspace settings. A fresh cache is rebuilt from them exactly; sidecars written by another computer are applied.
- **Watching:** a `notify` watcher (FSEvents on macOS) plus a 30-second poll trigger a read; the vault's own writes are recognised by their recorded state.
- **One Notes per vault:** while a vault is open the app holds an OS file lock on `open.lock` in its cache folder (`app::vault_lock`, released when Notes ends however it ends). Another Notes gets `VaultInUse`, says the vault is open in another window, and keeps it as the vault to open next time.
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
cargo test -p note-app --test files_screens                             # Files and the reader, each kind of file
cargo test -p note-app --test edit_files                                # editing text files: saving as written, unsaved changes, quitting
cargo test -p note-app --test vault_sidebar                             # the sidebar: sections, icons only, hidden
cargo test -p note-server --test hosted                                 # pages hosted on the Wi-Fi: what a link reaches, guests, stopping
cargo test -p note-app --test host_screens                              # hosting a page, a browser, a guest joining from Notes and leaving
```

- **note-core:** unit tests next to the code (Markdown round trips, ordering keys, access rules, import parsers, vault layout and merging).
- **note-server** (`tests/`): the HTTP and WebSocket API against a real server on a temporary database or vault.
- **note-app** (`tests/`): drives the real app headlessly with [egui_kittest](https://crates.io/crates/egui_kittest), including two users editing one page, going offline, a server restart in the middle of editing, a vault created, changed by another app and reopened, the sidebar's sections and its three states, Files and the reader with every kind of file, editing text files, copying files from Files into pages, and a second Notes handing its file to the first, and a page hosted on the Wi-Fi with someone joining it from another Notes. The `*_screens` tests save PNGs under `target/tmp/`.

<a name="limitations"></a>

### ⚠️ Known limitations

- A page changed in another app and in Notes at the same moment keeps the other app's version of the blocks that changed.
- Every change to the vault's notes re-reads all its Markdown files, which gets slower in vaults with many thousands of notes.
- In a vault, only `.md` files are pages; other files are attachments. Obsidian's own data (canvases, plugin settings) is left alone and not shown.
- The file reader shows what's in a file, not its layout: Word, PowerPoint and OpenDocument files lose their page and slide design, spreadsheets show values without formatting or charts, and a PDF's text can't be selected. Word and PowerPoint 97–2003 files (`.doc`, `.ppt`) and password-protected PDFs open only in their apps. A folder lists at most 2,000 entries.
- On a Mac, Finder's **Open With** doesn't hand files to Notes; **Open a file…** does.
- Sessions on a server don't expire. Accounts are email and password only (no OAuth, passkeys or one-time codes).
- Equation blocks are typeset by the app's own LaTeX layout (`crates/note-app/src/editor/math.rs`), not KaTeX's code, in KaTeX's fonts (bundled in `crates/note-app/assets/fonts/`, SIL Open Font License), with a system maths font for symbols they lack (Cambria Math, STIX Two Math or DejaVu Sans); inline equations are rendered as Unicode. Reading aloud says equations in words: the same parse becomes MathML, which [MathCAT](https://github.com/daisy/MathCAT) speaks with its ClearSpeak English rules (built in) on a thread of its own (`math_speech.rs`); On Chinese text MathCAT uses its Taiwanese Mandarin rules; it has no Korean or Japanese, so on that text the app reads the parse itself (`math::korean`, `math::japanese`). Emoji use the monochrome [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) font (SIL Open Font License, in `crates/note-app/assets/fonts/`), because egui can't draw colour emoji.
- Profile pictures on a server can be viewed by any signed-in user.
- Moving a page under a page the server doesn't know returns 403 rather than 404.
- Dragging a calendar event changes only its day, not its time.
- Re-importing the same pages creates duplicates.
- Desktop only, apart from a page hosted on the Wi-Fi, which any browser on the same network reads (and can't edit). Invite and shared-page links open a short web page that explains how to open them in the app.
- A page hosted on the Wi-Fi goes over plain `http` on the local network, and its link works until hosting stops. People who join it from Notes have only that page: no search, calendar, graph or health log of its own, and no exporting or importing. A Notes that joins a hosted page closes its own vault meanwhile (and stops hosting its own pages).
