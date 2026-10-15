<div align="center">

<img src="docs/images/icon.png" width="112" alt="Notes icon">

# Notes

**Pages, a calendar and a health log in one Mac app, kept on your own computer.**

페이지, 캘린더, 건강 기록을 하나의 Mac 앱에서 · ページ、カレンダー、健康記録をひとつの Mac アプリで

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-b7410e?logo=rust&logoColor=white) ![Live collaboration](https://img.shields.io/badge/live-collaboration-2f7d32) ![No cloud account](https://img.shields.io/badge/cloud%20account-not%20needed-555)

### 📖 Guide · 가이드 · ガイド

**[English](docs/README.en.md)** &nbsp;·&nbsp; **[한국어](docs/README.ko.md)** &nbsp;·&nbsp; **[日本語](docs/README.ja.md)**

<br>

<img src="docs/images/editor.png" width="880" alt="A page in Notes">

</div>

<br>

## ✨ What's inside

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/images/slash-menu.png" alt="The block menu">
<h3>✍️ Write in blocks</h3>
Headings, lists, to-dos, toggles, callouts, code, tables, equations, images and files. Type <code>/</code> for everything, or Markdown as you go.
</td>
<td width="50%" valign="top">
<img src="docs/images/calendar.png" alt="The calendar">
<h3>📅 Calendar and daily notes</h3>
Month and week views, events linked to pages, drag to reschedule, and a daily note for every day.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/graph.png" alt="The graph">
<h3>🕸️ Linked pages</h3>
Link pages with <code>[[</code>, see what links back, and explore everything as a graph.
</td>
<td width="50%" valign="top">
<img src="docs/images/health.png" alt="The health log">
<h3>❤️ Health log</h3>
Sleep, meals and workouts with 7- and 30-day charts, for everyone in the workspace.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/import.png" alt="The import dialog">
<h3>📦 Bring your notes</h3>
Import from Notion, Obsidian, Markdown, HTML, CSV and calendar (<code>.ics</code>) files, and export everything as Markdown.
</td>
<td width="50%" valign="top">
<img src="docs/images/calendar-dark.png" alt="Dark mode">
<h3>🤝 Together, in real time</h3>
Invite people to a workspace or share a single page. See each other's edits and cursors live. Light and dark themes.
</td>
</tr>
</table>

## 🚀 Where to start

| I want to… | English | 한국어 | 日本語 |
|---|---|---|---|
| Install Notes on my Mac | [Install](docs/README.en.md#install) | [설치](docs/README.ko.md#install) | [インストール](docs/README.ja.md#install) |
| Learn the basics | [Everyday use](docs/README.en.md#everyday) | [기본 사용법](docs/README.ko.md#everyday) | [基本的な使い方](docs/README.ja.md#everyday) |
| Share notes with other people | [Working together](docs/README.en.md#together) | [함께 쓰기](docs/README.ko.md#together) | [共同作業](docs/README.ja.md#together) |
| Share my Mac's notes on our Wi-Fi in one command | [`scripts/wifi.sh`](docs/README.en.md#together) | [`scripts/wifi.sh`](docs/README.ko.md#together) | [`scripts/wifi.sh`](docs/README.ja.md#together) |
| Move my notes from Notion or Obsidian | [Import](docs/README.en.md#import) | [가져오기](docs/README.ko.md#import) | [取り込み](docs/README.ja.md#import) |
| Build it, run a server, or change the code | [For developers](docs/README.en.md#developers) | [개발자](docs/README.ko.md#developers) | [開発者](docs/README.ja.md#developers) |

## ⚡ Quick start for developers

```bash
git clone https://github.com/4kwang17/note.git && cd note
cargo run --release -p note-app      # run the app
scripts/bundle-macos.sh              # or build Notes.app into target/release/bundle/
scripts/wifi.sh                      # run it with sharing on your Wi-Fi turned on
```

Needs Rust 1.88 or later. See the [developer guide](docs/README.en.md#developers) for the server, tests and how it all fits together.

## 🔒 Your data stays yours

Everything lives on your Mac, or on a server you run yourself. There's no account with any company, and the app doesn't send your notes anywhere else.
