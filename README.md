<div align="center">

<img src="docs/images/icon.png" width="96" alt="Notes icon">

# Notes

A quiet place for your notes, kept on your computer as files you own.<br>
Free, no account, works without the internet.

**[Get Notes](docs/README.en.md#install)** &nbsp;·&nbsp; for Mac, Windows and Linux

Guide in **[English](docs/README.en.md)** &nbsp;·&nbsp; **[한국어](docs/README.ko.md)** &nbsp;·&nbsp; **[日本語](docs/README.ja.md)**

<br>

<img src="docs/images/editor.png" width="860" alt="A page in Notes">

</div>

<br>

### ✍️ Write the way you think

Pages inside pages, with headings, lists, to-dos, tables, pictures and equations. Type <code>/</code> to add anything.

<img src="docs/images/slash-menu.png" width="720" alt="Adding a block with the / menu">

### 📁 Your notes are just files

Every page is a plain text file in a folder on your computer. Back it up, put it in iCloud or Dropbox, or open it in another app. Nothing is locked inside Notes.

<img src="docs/images/vault.png" width="720" alt="The folder that holds your notes">

### 📄 Open your documents too

Read PDFs, Word files, slides and spreadsheets right beside your notes, and edit text files.

<img src="docs/images/files.png" width="720" alt="Reading a document in Notes">

### And also

- **Read aloud:** listen to a page in English, Korean, Japanese or Chinese.
- **Share on your Wi-Fi:** show a page to phones and laptops nearby, in their browser.
- **Bring your notes along:** from Notion, Obsidian, or any folder of notes.
- **Ask AI:** about the page you're on, with your own Claude or Gemini key.
- **Light, dark and paper colours.**

<br>

## Getting started

1. **[Install Notes](docs/README.en.md#install).** There's no download button yet: the guide walks you through it, about 10 minutes, mostly waiting.
2. **[Open it](docs/README.en.md#first-launch).** Your notes folder is ready, or pick one you already have.
3. **[Learn the basics](docs/README.en.md#everyday)** in five minutes, or **[move your notes from Notion](docs/README.en.md#import)**.

<br>

## Questions

<details>
<summary><b>Is it free?</b></summary>
<br>
Yes, completely, and the code is open (MIT licence).
</details>

<details>
<summary><b>Where are my notes kept?</b></summary>
<br>
In a folder on your computer, one file per page. You can see the folder from <b>Settings → Vault → Show in the file manager</b>. If you stop using Notes, your notes are still there. <a href="docs/README.en.md#files">More about your files</a>
</details>

<details>
<summary><b>Do I need an account or the internet?</b></summary>
<br>
No. Notes works offline, with no sign-up. You only need a network to share pages with other people or to ask AI.
</details>

<details>
<summary><b>Can I use it on more than one computer?</b></summary>
<br>
Yes. Put your notes folder in iCloud Drive or Dropbox, and open it in Notes on each computer. <a href="docs/README.en.md#files">How</a>
</details>

<details>
<summary><b>Can I write together with someone?</b></summary>
<br>
Yes, either live on the same page or by showing one page on your Wi-Fi. <a href="docs/README.en.md#together">Working together</a>
</details>

<details>
<summary><b>Does Notes send my notes anywhere?</b></summary>
<br>
No. It only goes online when you ask it to: sharing a page, or sending the page you're on to the AI you chose.
</details>

<br>

<details>
<summary><b>For developers</b></summary>
<br>

```bash
git clone https://github.com/4kwang17/note.git && cd note
cargo run --release -p note-app                  # the desktop app (or pass a file or vault path)
cargo run --release -p note-server               # the standalone sync server
cargo test --workspace                           # the test suite
```

Needs Rust 1.95 or later. Three crates (`note-core`, `note-server`, `note-app`) and an optional Python voice server (`voice/`). See the [developer guide](docs/README.en.md#developers) and the [design notes](docs/design/index.html).

</details>
