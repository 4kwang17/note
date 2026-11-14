<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**내가 고른 폴더에 Markdown 파일로 쌓이는 노트. 캘린더와 건강 기록도 함께.**

🌐 [English](README.en.md) · **한국어** · [日本語](README.ja.md)

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-b7410e?logo=rust&logoColor=white)

[← 프로젝트 첫 페이지로](../README.md)

</div>

페이지 안에 페이지를 만들고, 블록 단위로 글을 쓰고, 캘린더와 건강 기록, 페이지 연결 그래프를 쓸 수 있는 노트 앱입니다. 노트를 내 폴더(**볼트**, vault)에 평범한 Markdown 파일로 저장하므로, Obsidian 같은 다른 앱으로도 열 수 있고 계정도 필요 없습니다. 여러 사람이 실시간으로 함께 쓰고 싶을 때는 서버에 연결해서 쓸 수도 있습니다.

Rust로만 만든 Mac용 데스크톱 앱입니다.

| 👤 사용자 | 🛠️ 개발자 |
|---|---|
| [설치](#install) · [처음 실행](#first-launch) · [기본 사용법](#everyday) · [노트 파일](#files) · [함께 쓰기](#together) · [가져오기](#import) · [백업](#backup) · [단축키](#shortcuts) | [빌드와 실행](#build) · [구조](#layout) · [동작 방식](#how-it-works) · [볼트](#vault-internals) · [서버 운영](#server) · [테스트](#tests) · [알려진 제약](#limitations) |

> 앱 화면의 메뉴와 버튼은 영어로 표시됩니다. 이 문서에서는 화면에 보이는 영어 이름을 **굵게** 쓰고 필요하면 뜻을 괄호에 적었습니다.

---

<a name="users"></a>
## 사용자를 위한 안내: Notes 사용하기

<a name="features"></a>

### ✨ 할 수 있는 일

- **노트를 파일로 보관.** 모든 페이지는 볼트 폴더 안의 Markdown 파일입니다. Obsidian, VS Code 같은 다른 편집기로 열어 고쳐도 Notes가 바로 반영합니다.
- **페이지에 글쓰기.** 본문, 제목, 목록, 할 일 목록, 토글, 인용, 콜아웃, 코드, 표, 수식, 퀴즈, 이미지, 파일을 넣을 수 있습니다. `/`를 입력하면 추가할 수 있는 모든 블록이 메뉴로 나옵니다. 콜아웃은 색 있는 상자이며, 블록의 ⋮⋮ 메뉴 → **Color**(색)에서 고르지 않으면 파란색입니다. 어느 블록에서든 ⇧Enter는 블록 안에서 줄을 바꾸고 Enter는 새 블록을 시작합니다. 메뉴는 한국어로도 검색됩니다(제목, 할일, 표…).
- **페이지를 트리로 정리.** 페이지 안에 페이지를 넣고(폴더가 됩니다), 사이드바에서 끌어 옮기고, 이모지나 아이콘을 달고, 즐겨찾기에 추가할 수 있습니다. 삭제한 페이지는 먼저 휴지통(**Trash**)으로 갑니다. 거기서 되살리거나, 하나씩 또는 **Empty trash**(휴지통 비우기)로 한꺼번에 완전히 삭제할 수 있습니다.
- **페이지 연결.** `[[`를 입력하면 다른 페이지를 링크할 수 있습니다. 각 페이지에는 그 페이지를 링크한 페이지 목록이 나오고, **Graph**(그래프)에서는 모든 연결을 지도처럼 볼 수 있습니다.
- **검색.** ⌘K를 누르면 페이지 제목과 본문을 검색합니다. 한국어도 일부 글자만으로 찾을 수 있습니다.
- **캘린더.** 월간·주간 보기에서 일정을 추가하고, 페이지와 연결하고, 다른 날로 끌어 옮길 수 있습니다. 날마다 데일리 노트를 쓸 수 있습니다.
- **건강 기록.** 수면, 식사, 운동을 기록하고 7일·30일 그래프로 볼 수 있습니다. 식사는 한국어와 영어로 검색되는 음식 목록에서 고릅니다.
- **사진과 동영상 모아 보기.** **Gallery**(갤러리)는 볼트의 숨김 폴더 `.gallery`(볼트마다 따로 있으며 **Open folder**(폴더 열기)로 열 수 있습니다)에 있는 사진과 동영상을 최신순 타일로 보여 주고, 파일을 넣거나 빼면 바로 반영합니다. 사진을 클릭하면 크게 보이고(← →로 넘김), 동영상은 컴퓨터의 동영상 플레이어로 열립니다. 파일 이름을 바꾸려면 타일을 오른쪽 클릭해 **Rename**(이름 바꾸기)을 고르거나, 크게 본 사진에서 **Rename**(또는 F2)을 누르고 새 이름을 입력한 뒤 Enter를 누르세요(Esc는 취소). 확장자는 그대로 유지됩니다. 갤러리는 노트가 볼트일 때 나타납니다.
- **함께 작업.** 볼트 폴더를 여러 컴퓨터에 동기화하거나, Notes 서버를 써서 같은 페이지를 동시에 편집하고 서로의 커서를 볼 수 있습니다.
- **AI에게 묻기.** 열린 페이지에 대해 Claude나 Gemini에게 묻고, 선택한 글을 다시 쓰게 하고, (켜면) 자동 완성과 이어 쓰기도 받을 수 있습니다. 내 API 키를 씁니다.
- **노트 가져오기와 내보내기.** Notion, Obsidian, Markdown, HTML, CSV, 캘린더(`.ics`) 파일과 스터디 사이트의 강의·퀴즈를 가져올 수 있습니다. 페이지나 전체를 Markdown으로 내보낼 수 있습니다.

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

### 📥 앱 설치하기

아직 내려받을 수 있는 설치 파일이 없어서, 이 프로젝트의 코드로 내 컴퓨터에서 한 번 앱을 빌드합니다. 처음 빌드는 약 10분이 걸리며 대부분은 기다리는 시간입니다.

**Mac에서**(macOS 11 이상)

1. **터미널**을 열고(⌘Space를 누르고 *터미널* 또는 *Terminal*을 입력한 뒤 Return), 아래 줄을 붙여넣고 Return을 누릅니다.
   ```bash
   git clone https://github.com/4kwang17/note.git
   ```
   개발자 도구를 설치하라는 창이 나오면 **설치**를 누르고, 끝난 뒤 같은 줄을 다시 붙여넣습니다.
2. Rust(Notes를 만든 언어)를 설치합니다. 아래 줄을 붙여넣고 Return을 누른 뒤, 기본값으로 진행하도록 Return을 한 번 더 누릅니다. 끝나면 터미널을 종료(⌘Q)하고 다시 엽니다.
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
3. 아래 줄을 붙여넣고 Return을 누르면 Notes를 빌드한 뒤 엽니다.
   ```bash
   cd note && scripts/bundle-macos.sh && open target/release/bundle/Notes.app
   ```

다음부터는 **Notes.app**을 열면 됩니다. `note/target/release/bundle/`의 **Notes.app**을 응용 프로그램 폴더로 끌어 놓으면 찾기 쉽습니다. 업데이트하려면 터미널에서 `cd note && git pull && scripts/bundle-macos.sh`를 실행하세요. 바뀐 부분만 다시 빌드합니다.

**Windows에서**(Windows 10 또는 11. 새로 추가되어 Mac 버전만큼 테스트되지는 않았습니다)

1. https://visualstudio.microsoft.com/downloads/ 에서 **Build Tools for Visual Studio**를 설치하면서 **Desktop development with C++**(C++를 사용한 데스크톱 개발)를 선택합니다(수 GB). 이어서 https://rustup.rs 에서 Rust를 설치합니다(`rustup-init.exe`를 실행하고 Enter).
2. 이 프로젝트의 GitHub 페이지에서 **Code → Download ZIP**을 눌러 내려받고 압축을 풉니다(Git을 쓴다면 `git clone`).
3. 폴더를 열고 주소 표시줄에 `cmd`를 입력한 뒤 Enter를 누릅니다. 열린 창에 아래 줄을 입력하고 Enter를 누릅니다.
   ```bat
   cargo build --release -p note-app
   ```
4. 끝나면 `target\release\`의 **notes.exe**를 더블클릭합니다.

다음부터는 **notes.exe**를 다시 더블클릭하면 됩니다(오른쪽 클릭 → **시작 화면에 고정**하면 찾기 쉽습니다). 업데이트하려면 새 ZIP을 같은 폴더에 풀거나 `git pull`을 한 뒤 빌드 줄을 다시 실행하세요.

<a name="first-launch"></a>

### 🚀 처음 실행할 때

처음에는 Notes 앱 옆의 `NOTE` 폴더를 볼트(Markdown 파일 폴더, 없으면 만들어집니다)로 엽니다. 갤러리의 사진과 동영상은 `NOTE/.gallery`에 둡니다. 노트를 다른 곳에 두려면 사이드바 맨 위의 볼트 이름 → **Close vault**(볼트 닫기)를 누른 뒤 고릅니다.

- **Open a folder as a vault**(폴더를 볼트로 열기): Obsidian 볼트 같은 Markdown 노트 폴더나 빈 폴더를 고릅니다. 안의 노트가 페이지로 나타나며, 페이지를 고치기 전까지는 파일을 다시 쓰지 않습니다.
- **Create a new vault**(새 볼트 만들기): 이름을 정합니다(다른 곳을 고르지 않으면 문서 폴더에 만들어집니다). 짧은 *Getting started* 페이지로 시작합니다.
- **Connect to a server**(서버에 연결): 누군가의 Notes 서버에 초대받았을 때 고릅니다. 받은 초대 링크나 주소(예: `http://192.168.0.10:7878`)를 붙여넣고 가입하거나 로그인합니다.
- **Host a server on this computer for others…**(이 컴퓨터에서 다른 사람을 위한 서버 열기, 맨 아래 작은 링크): 노트가 이 Mac의 데이터베이스에 저장되고, 같은 네트워크의 사람들이 계정을 만들어 참여할 수 있습니다. [다른 사람과 함께 쓰기](#together)를 참고하세요.

전에 열었던 볼트는 맨 위에 목록으로 나와서 다음부터는 한 번만 누르면 됩니다. Notes는 마지막에 쓴 볼트를 알아서 다시 엽니다.

볼트가 생기기 전부터 Notes를 썼다면 **Settings → Server & account → Move to a vault…**(볼트로 옮기기)를 열고 빈 폴더를 고르세요. 페이지, 파일, 캘린더, 건강 기록이 새 볼트로 복사되고 그 볼트가 열립니다.

<a name="everyday"></a>

### ✍️ 기본 사용법

- **새 페이지:** ⌘N, 또는 사이드바의 **New page**.
- **블록 추가:** `/`를 입력해 고르거나, 입력하면서 단축 표기를 씁니다. `# `는 제목, `- `는 목록, `[] `는 할 일, `> `는 인용입니다.
- **글자 서식:** 글자를 선택하면 도구 막대가 나옵니다. ⌘B(굵게), ⌘I(기울임), ⌘U(밑줄), ⌘K(링크)도 쓸 수 있습니다. 도구 막대 맨 앞에는 블록 종류(**Text**(텍스트), **Heading 1**(제목 1) 등)가 나오고, 누르면 다른 종류로 바꿀 수 있습니다. 그 아래에는 글자색과 배경색, 굵게, 기울임, 밑줄, 취소선, 코드, 수식, 링크, **Clear formatting**(서식 지우기)이 있습니다.
- **블록 메뉴:** 블록의 ⋮⋮ 손잡이를 누릅니다. 입력하면 메뉴 전체에서 찾고(`head`, `red`, `dup`), ↑/↓로 고르고 Enter로 실행합니다. Esc는 검색을 지우고, 한 번 더 누르면 메뉴를 닫습니다. 검색하지 않을 때는 **Turn into**(바꾸기), **Color**(블록 글 전체의 글자색이나 배경색), **Copy image**(이미지 복사, 이미지 블록에서), **Copy as Markdown**(Markdown으로 복사), **Duplicate**(복제), **Move up**(위로), **Move down**(아래로), **Delete**(삭제), **Ask AI**(AI에게 묻기)와 블록의 단어 수·글자 수가 나옵니다.
- **블록 선택:** 페이지 본문 칸 옆이나 마지막 블록 아래 빈 곳에서 끌면, 끈 상자에 닿은 블록이 모두 선택됩니다. 블록 사이의 빈 곳은 글자에 속합니다. 클릭하면 가까운 줄에 커서가 놓이고, 끌면 글자가 선택됩니다. 글자를 선택하며 다른 줄까지 끌어도 여러 줄에 걸친 글자 선택으로 남습니다. ⌘C로 복사하고, 입력하거나 ⌫를 누르면 선택한 글자가 바뀌거나 지워지고 첫 줄과 마지막 줄의 남은 글자가 이어집니다. 이미지나 구분선은 클릭해도 선택됩니다. 그다음 ⌫로 지우고, ⌘C로 복사하고, Tab으로 들여씁니다. 이미지 하나에서 ⌘C를 누르거나, 이미지를 오른쪽 클릭해 **Copy image**(이미지 복사)를 고르면 그림 자체가 복사되어 다른 앱이나 웹사이트에 붙여 넣을 수 있고(움직이는 그림은 첫 프레임), Notes에 다시 붙여 넣으면 같은 블록이 됩니다. 줄 맨 앞에서 ⌫를 누르면 위의 이미지, 구분선, 페이지가 선택되고, 한 번 더 누르면 지워집니다. 선택된 블록의 글자를 클릭하면 선택이 풀리고 클릭한 곳에 커서가 놓이고, 선택된 페이지나 파일 블록을 클릭하면 그 페이지나 파일이 열립니다.
- **이미지 크기 바꾸기:** 그림 위에 포인터를 올리고 오른쪽 가장자리의 막대를 끕니다. 페이지 본문 칸 너비까지, 그림 원래 크기보다 크게도 늘릴 수 있습니다. 막대를 두 번 클릭하면 그림 원래 크기로 돌아갑니다.
- **블록 옮기기:** 블록 왼쪽 손잡이를 끌거나 ⇧⌘↑ / ⇧⌘↓를 누릅니다. 선택한 블록은 그중 아무 블록의 손잡이를 끌거나 블록 자체를 끌어 한꺼번에 옮길 수 있습니다.
- **페이지 복사:** 하위 페이지 블록을 붙여넣거나 복제(⌘D)하면 그 페이지가 하위 페이지와 파일까지 함께 복사됩니다. 나중에 원본을 지워도 복사본은 그대로 남습니다.
- **끌어서 페이지 옮기기:** 사이드바의 페이지를 열린 페이지로 끌어 놓으면 놓은 자리에 하위 페이지로 들어갑니다. 페이지 안의 하위 페이지 블록을 ⋮⋮ 손잡이로 끌어 **Private**(개인) 제목에 놓으면 맨 위 단계로, 사이드바의 다른 페이지에 놓으면 그 안으로 옮겨집니다.
- **끌어다 놓아 파일 추가:** 파일 관리자에서 사진, PDF 등의 파일을 페이지로 끌어다 놓으면 포인터 아래 블록 밑에 추가됩니다(파일당 최대 10 MB). 노트, 표, 일정, 폴더(`.md`, `.txt`, `.html`, `.csv`, `.tsv`, `.ics`, `.zip`)는 대신 가져오기 창이 열립니다.
- **PDF, 스프레드시트, 슬라이드 열기:** 페이지에서 클릭하면 [PdfCraft](https://github.com/storytold/pdfcraft), [GridCraft](https://github.com/storytold/gridcraft), [DeckCraft](https://github.com/storytold/deckcraft)에서 열립니다(Notion에서 가져온 PDF도). 거기서 저장하면 파일이 페이지에 다시 들어갑니다. 블록의 ⤓ 버튼은 대신 내려받습니다. 처음에는 Notes가 프로그램을 Notes 옆의 `programs` 폴더에 내려받을지 묻습니다(Program Files나 응용 프로그램 폴더에는 설치하지 않습니다). **Settings → Files**(파일)에서 내려받기, 업데이트, 직접 고르기를 할 수 있습니다.
- **실행 취소:** ⌘Z(Windows에서는 Ctrl+Z)는 다른 사람이 함께 편집하고 있어도 내가 한 변경만 되돌립니다. 하위 페이지 블록 삭제를 되돌리면 그 페이지도 휴지통(**Trash**)에서 돌아옵니다.
- **데일리 노트:** **Calendar**(캘린더)에서 날짜를 누르고 **Create daily note**를 누릅니다.
- **다른 볼트:** 사이드바 맨 위의 볼트 이름을 누르면 최근 볼트로 바꾸거나, 다른 볼트를 열거나, **Close vault**(볼트 닫기)를 할 수 있습니다.
- **글자 크기:** ⌘+ / ⌘−, 또는 Settings(설정) → Appearance.
- **스터디 사이트 모양:** Settings(설정) → Appearance → **Style**(스타일) → **Sharp**를 고르면 스터디 사이트의 글꼴(Geist), 무채색 회색, 남색(인디고) 강조색, 더 둥근 모서리로 바뀝니다. **Mute**를 고르면 원래 모양으로 돌아갑니다.
- **소리 내어 읽기와 받아쓰기:** 페이지 위쪽 막대의 🔊는 커서 위치(없으면 처음)부터 페이지를 읽어 주며, 읽는 문장을 칠해 보여 줍니다. 아래 막대에서 멈춤, 건너뛰기, 정지를 할 수 있습니다. 🎤는 말한 내용을 녹음해 커서가 있던 곳에 글로 넣습니다. 다시 누르거나 **Done**(완료)을 누르면 멈춥니다. 말하기와 듣기는 Notes의 자체 음성(캐릭터 음성과 Whisper, Notes 옆 `voice` 폴더에 한 번 설치)이 맡습니다. Notes가 열릴 때 포트나 네트워크 없이 자기 안에서 백그라운드로 실행합니다. 다른 목소리를 고르지 않으면 Arona가 읽습니다. Notes를 연 뒤 음성을 불러오는 데 약 45초가 걸리며, 그 전에 시작한 읽기는 기다립니다. 목소리, 속도, 캐릭터 음성의 **Accent**(억양: 미국식부터 강한 일본식까지)는 🔊 옆의 ▾나, 읽는 동안 막대의 목소리·속도 버튼(다음 문장부터 적용)에서 바꾸거나 **Settings → Voice**(음성)에서 고르며, 받아쓰기 언어도 그곳에서 고릅니다.

모든 단축키는 아래 [단축키](#shortcuts)에 있습니다.

<a name="files"></a>

### 📁 노트는 파일입니다

볼트는 평범한 폴더입니다. Notes는 바뀐 내용을 1초 안팎으로 파일에 씁니다.

```
내 노트/
├── 여행 계획.md          페이지
├── 여행 계획/            그 하위 페이지
│   └── 짐 목록.md
├── Daily notes/          데일리 노트(하루에 파일 하나)
├── assets/               Notes에서 넣은 사진과 파일
├── Calendar.md           캘린더(월별)
├── Health/               Sleep.md, Diet.md, Workouts.md(표)
├── .gallery/             갤러리의 사진과 동영상(페이지가 아님)
├── .notes/               Markdown에 담을 수 없는 정보(볼트와 함께 두세요)
└── .trash/               휴지통에 있는 페이지
```

- **어디서든 파일을 고치세요.** Finder, Obsidian 등 어떤 편집기로든 노트를 고치고, 추가하고, 이름을 바꾸고, 지울 수 있습니다. 새 파일은 페이지가 되고, 이름을 바꾼 파일은 제자리를 지키며, 지운 파일은 Notes의 휴지통으로 갑니다. `[[페이지]]`나 `[글자](페이지.md)` 형식의 링크는 페이지 링크가 됩니다.
- **쓴 그대로 남습니다.** 다른 앱에서 고친 파일은 Notes에서 그 페이지를 고치기 전까지 그대로 둡니다. 고치면 그때 Notes의 Markdown 형식으로 다시 씁니다.
- **Markdown에서 사라지는 것은 없습니다.** 글자 색, 밑줄, 토글, 아이콘, 페이지 순서는 Markdown으로 쓸 수 없어서 숨김 폴더 `.notes/`에 따로 보관합니다. 다른 곳에서 파일을 고쳐도, 건드리지 않은 문단은 색과 종류를 그대로 유지합니다.
- **여러 컴퓨터에서.** 볼트를 iCloud Drive, Dropbox, Syncthing, git 저장소에 두고 각 컴퓨터의 Notes에서 같은 폴더를 여세요. 같은 페이지를 두 컴퓨터에서 동시에 고치는 것은 피하세요. 파일에 마지막으로 도착한 변경이 남습니다.
- **Settings → Vault**(볼트)에서 폴더를 보고(**Show in Finder**), 다른 볼트를 열거나 이 볼트를 닫을 수 있습니다.

<a name="together"></a>

### 🤝 다른 사람과 함께 쓰기

- **볼트 폴더를 함께 쓰기.** 같은 동기화 폴더를 여는 사람은 모두 같은 노트를 봅니다. 번갈아 쓰기에는 좋지만 한 페이지를 동시에 입력하는 용도는 아닙니다.
- **내 Mac으로 실시간 함께 쓰기(같은 Wi-Fi나 사무실 네트워크).**
  1. 시작 화면에서 **Host a server on this computer for others…**를 고르고 계정을 만듭니다. (볼트가 열려 있다면 먼저 닫으세요. 사이드바 맨 위의 이름 → **Close vault**.)
  2. **Settings → Server**에서 *Let other devices on your network join*(네트워크의 다른 기기 참여 허용)을 켜고, Notes를 종료했다가 다시 엽니다.
  3. **Settings → Invites**에서 초대 링크를 만들어 보냅니다.
  4. 상대방은 Notes를 열고 **Connect to a server**를 고른 뒤 링크를 붙여넣습니다.

  다른 사람이 접속하려면 내 Mac이 켜져 있고 Notes가 실행 중이어야 합니다.
- **항상 켜져 있는 서버로.** 개발 경험이 있는 사람이 서버를 설치하고([서버 운영하기](#server) 참고), 모두 그 주소로 접속합니다.

서버에서는 페이지 하나만 공유할 수도 있습니다. 그 페이지를 열고 **Share**(공유)를 누른 뒤 상대의 이메일을 입력합니다. 상대가 같은 서버에 그 이메일로 로그인하면 *Shared with me*(나와 공유됨)에 페이지가 나타납니다. 페이지를 공유하면 그 안의 하위 페이지도 함께 공유됩니다.

<a name="ai"></a>

### 🤖 AI에게 묻기

Notes는 내 페이지에 대해 Claude(Anthropic)나 Gemini(Google)에게 물어볼 수 있습니다. 내 API 키를 쓰고, 내가 요청할 때만 보냅니다.

1. **키 넣기.** `.env`라는 텍스트 파일을 만들고 아래 줄 중 하나 또는 둘 다 적습니다.
   ```
   ANTHROPIC_API_KEY=내-claude-키
   GEMINI_API_KEY=내-gemini-키
   ```
   Notes를 실행하는 폴더(직접 빌드했다면 `note` 폴더)나 Notes 데이터 폴더에 둡니다. **Settings → AI**(설정 → AI)에서 찾은 키와 찾는 위치를 볼 수 있고, 파일을 바꾼 뒤에는 **Read keys again**(키 다시 읽기)을 누릅니다. 키는 내 컴퓨터에만 있습니다. 앱에 보이지 않고 동기화되지 않으며, `.env`는 git에 커밋되지 않습니다.
2. **답할 AI 고르기.** **Settings → AI**에서 Claude(기본)나 Gemini를 고릅니다. 질문과 다시 쓰기는 Claude Sonnet 5.5나 Gemini 4 Argon을, 자동 완성과 이어 쓰기는 아주 저렴한 모델(Claude Haiku 5.5나 Gemini 2.5 Flash-Lite)을 씁니다. 다른 모델 이름을 적을 수도 있습니다.

할 수 있는 일:

- **페이지에 대해 묻기.** 페이지 오른쪽 위 ✨를 누르거나 ⌘J(Windows는 Ctrl+J)를 누릅니다. 질문하면 페이지가 함께 가므로 "이 페이지 요약해줘", "이걸로 공부 계획 세워줘" 같은 질문이 됩니다. 이어서 물으면 대화가 이어집니다. **Add to page**(페이지에 추가)는 답을 마지막으로 있던 블록 뒤에 넣고, **New chat**(새 대화)은 처음부터 시작합니다.
- **선택한 글 다시 쓰기.** 글을 선택하고 도구 막대 아래쪽 **Edit with AI…**(AI로 고치기)에 할 일을 적고(예: "격식 있게") Enter를 누르거나, 옆의 ▾를 누릅니다. 더 잘 다듬기, 맞춤법·문법 고치기, 짧게·길게, 쉽게 쓰기, 영어·한국어·일본어로 번역하기가 있습니다. 제안은 글 아래에 나오고 **Replace selection**(선택 바꾸기), **Insert below**(아래에 넣기), **Try again**(다시), **Discard**(버리기, Esc) 중에 고릅니다. **Ask AI about this…**(이것에 대해 묻기)는 글을 인용해 AI 패널을 엽니다.
- **자동 완성**(**Settings → AI**에서 켜야 합니다). 쓰다가 ⌃Space(Ctrl+Space)를 누르거나 줄 끝의 ✨를 누르면 문장이 어떻게 이어질지 보여 줍니다. Tab으로 넣고, Esc나 계속 타이핑하면 사라집니다.
- **이어 쓰기**(켜야 합니다). 빈 줄에 `/continue`를 입력하거나 블록 ⋮⋮ 메뉴에서 **Continue writing**(이어 쓰기)을 고르면, 지금까지의 페이지를 보고 다음 한두 문단을 써 줍니다. **Insert**(넣기)나 **Discard**(버리기)를 고릅니다.

**사용량.** AI 패널 위쪽과 **Settings → AI**에 이번 달 요청이 쓴 토큰 수와 비용이 나옵니다. 비용은 공개 가격으로 낸 추정치이고, 실제 청구는 제공자의 청구서를 따릅니다. **Reset usage**(사용량 초기화)로 다시 셉니다.

**개인정보.** 위 명령을 누르기 전에는 아무것도 보내지 않습니다. 누르면 요청이 내 컴퓨터에서 Anthropic이나 Google로 바로 갑니다. 질문은 열린 페이지를, 다시 쓰기는 선택한 글을, 자동 완성은 커서 근처 글을, 이어 쓰기는 그 줄까지의 페이지를 보냅니다.

<p align="center"><img src="images/ai.png" alt="페이지 옆의 AI 패널" width="820"></p>

<a name="import"></a>

### 📦 노트 가져오기

Obsidian 볼트나 Markdown 노트 폴더를 계속 쓰려면 그냥 볼트로 여세요([처음 실행할 때](#first-launch) 참고). 다른 곳의 노트를 복사해 오려면 사이드바 맨 위 메뉴나 **Settings → General**에서 **Import…**(가져오기)를 열거나, 파일이나 폴더를 창에 끌어다 놓습니다. 실제로 추가하기 전에 무엇을 찾았는지 먼저 보여 줍니다.

| 가져올 곳 | 고를 것 |
|---|---|
| Notion | Notion에서 내보낸 `.zip`(Notion의 설정 → 내보내기, *Markdown & CSV* 또는 *HTML*) |
| Obsidian 또는 노트 폴더 | 볼트(vault)나 폴더 |
| Markdown, 텍스트, HTML 파일 | 해당 파일들, 또는 그 파일들을 묶은 `.zip` |
| 스프레드시트 | `.csv` 파일(한국어 Excel에서 저장한 파일도 됩니다) |
| Google, Apple, Outlook 캘린더 | 내보낸 `.ics` 파일 |
| Notes | 워크스페이스를 내보낸 `.zip` |
| 스터디 사이트 | **Study site**(Notes 옆 `study` 폴더를 알아서 찾습니다), 또는 그 폴더를 끌어다 놓기 |

가져온 페이지를 기존 페이지 안에 넣으려면 그 페이지의 ⋯ 메뉴에서 **Import into this page…**를 고릅니다.

- Notion 데이터베이스는 모든 행이 담긴 스프레드시트 `이름.xlsx`를 가진 페이지가 됩니다. 클릭하면 GridCraft에서 열립니다. 각 행은 그 페이지의 하위 페이지가 됩니다.
- 스터디 사이트는 그 사이트의 모양 그대로 들어옵니다. **Study Hub** 페이지 아래에 단원, 강의, 소주제가 생기고, 상자(Definition, Pitfall…)는 하나하나 글을 담은 색 있는 콜아웃 하나, 슬라이드와 도표는 그림, 퀴즈 문제는 페이지에서 바로 답하고 **Check**(확인)하는 **Quiz**(퀴즈) 블록이 됩니다. 가져오면 **Sharp** 스타일로 바뀝니다. 강의와 거기 쓰인 슬라이드만 읽고, 사이트의 앱이나 음성 파일은 읽지 않습니다.
- 같은 페이지를 두 번 가져오면 사본이 두 개 생깁니다. 이미 있는 캘린더 일정과 건강 기록은 다시 추가되지 않습니다.
- 10 MB가 넘는 파일은 제외되며, 한 번에 최대 1 GB까지 가져올 수 있습니다.

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 백업하기

- **볼트:** 폴더를 복사하거나 git 저장소나 동기화 폴더에 두면 됩니다. 그게 전부입니다. 숨김 폴더 `.notes/`도 함께 두세요.
- **내보내기:** Settings → General → **Export workspace**를 누르면 모든 페이지, 파일, 일정, 건강 기록이 `.zip` 하나로 저장되며, 나중에 다시 가져올 수 있습니다. 페이지의 ⋯ 메뉴 → **Export as Markdown**(Markdown으로 내보내기)은 그 페이지를 `.md` 파일 하나로 저장하고, 사진과 파일은 그 옆의 `assets/` 폴더에 저장합니다. **Export with sub-pages**(하위 페이지와 함께 내보내기)는 `.zip`으로 저장합니다.
- **이 Mac에서 연 서버:** 데이터베이스는 `~/Library/Application Support/app.Notes.Notes/server/`에 있습니다. Notes를 종료하고 이 폴더를 복사하세요.

<a name="shortcuts"></a>

### ⌨️ 단축키

<details open>
<summary>단축키 전체 보기</summary>

| 키 | 기능 |
|---|---|
| ⌘K | 검색(글자를 선택한 상태면 페이지 링크 걸기) |
| ⌘N | 새 페이지 |
| ⌘\\ | 사이드바 보이기/숨기기 |
| ⌘[ / ⌘] | 뒤로 / 앞으로 |
| ⌘J | AI 패널 |
| ⌃Space | AI 자동 완성, 켰을 때 (Tab으로 넣기, Esc로 버리기) |
| ⌘Z / ⇧⌘Z | 내 변경 실행 취소 / 다시 실행 |
| ⌘B ⌘I ⌘U ⇧⌘S ⌘E ⌘K | 굵게, 기울임, 밑줄, 취소선, 코드, 링크 |
| ⌘⌥0 … ⌘⌥8 | 블록을 본문, 제목 1–3, 할 일, 글머리 목록, 번호 목록, 토글, 코드로 바꾸기 |
| `/` | 블록 메뉴 |
| `[[` | 페이지 링크 |
| Tab / ⇧Tab | 들여쓰기 / 내어쓰기, 누를 때마다 한 단계씩 원하는 만큼 |
| ⇧⌘↑ / ⇧⌘↓ | 블록을 위 / 아래로 이동 |
| ⌘D | 블록 복제 |
| Esc | 블록 선택(그다음 ↑/↓, ⇧↑/⇧↓, ⌫, ⌘C, ⌘D, Tab…) |
| ⌘A ⌘A | 모든 블록 선택 |
| ⇧Return | 블록 안에서 줄 바꾸기 |
| 페이지 맨 앞에서 ↑ 또는 ⌫ | 제목으로 올라가기 (↓로 다시 내려가기) |
| 제목에서 Return | 제목 블록에서처럼 맨 앞에 새 줄을 만들고, 커서 뒤의 글자를 그 줄로 옮기기 |
| ⌘+ / ⌘− | 글자 크게 / 작게 |

</details>

<a name="good-to-know"></a>

### 💡 알아 두면 좋은 점

- 볼트에는 계정이 필요 없습니다. 서버는 이메일과 비밀번호를 쓰며, Google 로그인이나 이메일 인증 코드는 없습니다.
- 다른 사람의 서버에서 비밀번호를 잊었다면 서버를 운영하는 사람이 재설정해 줄 수 있습니다.
- 이모지는 한 가지 색으로 보입니다. 수식 블록은 조판되어(분수, 근호, 합, 행렬) 보이고, 글 줄 안의 수식은 읽기 쉬운 글자(`E = mc²`)로 보입니다.
- 휴대폰이나 웹 버전은 없으며, 모두 Mac 앱을 씁니다.

---

<a name="developers"></a>
## 개발자를 위한 안내: 빌드, 실행, 수정

<a name="requirements"></a>

### 🧰 요구 사항

- Rust 1.95 이상(edition 2024).
- `scripts/bundle-macos.sh`는 macOS 전용입니다. 앱은 순수한 [eframe](https://github.com/emilk/egui)이고 Windows에서도 빌드되지만, 테스트를 돌리는 환경은 macOS이며 Windows와 Linux는 테스트하지 않았습니다.

<a name="build"></a>

### ▶️ 빌드와 실행

```bash
cargo run --release -p note-app        # 데스크톱 앱(실행 파일 이름: notes)
cargo run --release -p note-server     # 단독 서버
scripts/bundle-macos.sh                # target/release/bundle/Notes.app 과 note-server
```

Windows의 릴리스 빌드는 콘솔 창 없이 실행되며(`windows_subsystem`) 앱 아이콘이 들어갑니다(`build.rs`).

`NOTES_HOME=/some/dir`를 설정하면 앱 자체의 파일을 다른 곳에 둡니다. 실제 노트를 건드리지 않고 빌드를 시험할 때 유용합니다. 기본 위치는 플랫폼 데이터 디렉터리(macOS에서는 `~/Library/Application Support/app.Notes.Notes/`)이며, `prefs.json`, `vaults/<hash>/`(볼트마다의 캐시), `server/`(직접 연 서버의 데이터베이스와 업로드 파일)가 들어 있습니다.

<a name="layout"></a>

### 🗂️ 구조

```
crates/
  note-core/    공유 모델: 블록으로 이루어진 Yjs 문서인 페이지 본문(doc/), 서식 있는 텍스트,
                Markdown 입출력, 분수 정렬 키, 접근 규칙(tree.rs), 내보내기,
                가져오기(import/), 볼트 배치와 사이드카(vault.rs),
                캘린더·건강·그래프 규칙, API 타입(api.rs)
  note-server/  Axum + SQLite: 계정, 워크스페이스, 페이지, 공유, WebSocket 실시간 동기화,
                검색(FTS5 trigram), 파일, 내보내기·가져오기, 캘린더, 건강, 볼트 관리(vault/)
  note-app/     egui 데스크톱 앱: 네트워크(net.rs), 상태와 동작(app.rs), 블록 에디터(editor/),
                화면(ui/), Claude·Gemini에게 묻기(ai.rs), 첨부 파일을 다른 프로그램으로 열기(open_with.rs)
scripts/
  bundle-macos.sh   Notes.app(아이콘은 앱이 직접 그림)과 note-server 빌드
```

<a name="how-it-works"></a>

### ⚙️ 동작 방식

- **앱 하나, 언제나 서버 하나.** 앱은 항상 note-server 코드와 통신합니다. 볼트는 앱 안에 소켓 없이 서버를 둡니다. 포트를 열지 않고 요청을 라우터에 바로 넘기며 실시간 편집은 메모리 안의 채널로 오가므로, 네트워크가 없는 컴퓨터에서도 볼트를 쓸 수 있습니다. 서버를 직접 열 때는 앱 프로세스 안에서 HTTP와 WebSocket 서버를 띄우고(`127.0.0.1`, 네트워크 공유를 켜면 모든 인터페이스), 그 밖에는 원격 서버에 연결합니다.
- **페이지 본문**은 Yjs 문서([yrs](https://github.com/y-crdt/y-crdt))입니다. 모든 블록은 블록 id를 키로 하는 맵 하나에 들어 있고, 각 블록은 종류, 부모, 분수 정렬 키, 텍스트(서식 속성이 곧 마크인 `Y.Text`), 속성을 가집니다. 블록을 옮기면 부모와 키만 바뀌므로 동시에 일어난 이동과 편집이 모두 살아남습니다.
- **실시간 동기화.** 세션마다 WebSocket 하나를 씁니다. 페이지를 구독할 때 상태 벡터를 교환해 서로 없는 부분만 보내고, 이후 편집은 Yjs 업데이트로 전달됩니다. 서버는 열린 페이지를 메모리에 두고 1초마다 저장하며, 검색용 텍스트와 `[[링크]]` 행을 여기서 만듭니다. 같은 소켓으로 오는 변경 알림("pages changed", "calendar changed"…)이 사이드바와 화면을 최신으로 유지합니다. 오프라인에서 한 편집은 연결이 돌아오면 전송됩니다.
- **접근 권한.** 누가 어떤 페이지를 보고, 편집하고, 공유할 수 있는지에 대한 규칙은 `note_core::tree`에 있습니다. 서버는 모든 요청과 구독에 이 규칙을 적용하고, 공유가 바뀌면 열린 페이지를 즉시 다시 검사합니다.
- **AI**(`note-app/src/ai.rs`)는 note-server를 거치지 않고 앱이 직접 제공자를 부릅니다. Claude는 Messages API를 HTTP로 부르고(Rust용 공식 SDK가 없습니다), Sonnet 요청은 `fallbacks: "default"`를 써서 안전 장치가 거절한 요청을 Anthropic이 권하는 대체 모델이 답하게 합니다. Gemini는 `generateContent`를 부릅니다. 키는 환경 변수나 `.env` 파일(앱 데이터 폴더, 작업 폴더, 실행 파일 폴더와 그 위 폴더들)에서 읽습니다. `ANTHROPIC_BASE_URL`과 `GEMINI_BASE_URL`로 호출할 주소를 바꿀 수 있어, `tests/ai_screens.rs`는 대역 서버를 씁니다. 사용량과 설정은 앱 환경설정에 남지만 키는 남지 않습니다.
- **첨부 파일 열기**(`note-app/src/open_with.rs`, **Settings → Files**): 페이지의 PDF, 스프레드시트, 슬라이드는 PdfCraft, GridCraft, DeckCraft에서 열립니다. 프로그램은 Settings에서 고른 것이거나, Notes가 Notes 폴더의 `programs/`(실행 파일 옆, Mac에서는 `Notes.app` 옆, 빌드라면 `target/` 위의 프로젝트; `NOTES_PROGRAMS`로 바꿀 수 있음)에 내려받은 것입니다. 내려받기는 그 컴퓨터용 최신 릴리스 빌드를 `SHA256SUMS.txt`로 확인한 뒤, 기존 사본 옆에 풀고 바꿔 넣습니다(`tests/open_files.rs`는 `NOTES_RELEASES_URL`로 대역 서버를 씁니다). Windows에서는 portable zip, Mac에서는 universal `.dmg`를 `hdiutil`로 (Finder에 보이지 않게) 마운트해 그 안의 `PdfCraft.app`을 서명이 유지되도록 `ditto`로 복사하고, `Contents/MacOS/`에서 실행합니다. Linux에서는 `.tar.gz`를 받아(AppImage는 FUSE가 필요해 쓰지 않습니다) `bin/`에서 실행합니다. 다른 OS에서는 릴리스 페이지가 열립니다. Settings에서 Mac 앱을 고르면 그 안의 프로그램을 실행합니다. 앱은 파일을 `<NOTES_HOME>/open/<id>/`에 내려받아 그 프로그램으로 열고, 사본을 지켜보다가 저장이 끝나면 `PUT /api/assets/{id}`로 돌려보냅니다. 이 요청은 파일의 id와 이름을 유지하며, 그 페이지의 편집 권한이 필요합니다. 볼트에서는 볼트의 파일 자체가 바뀝니다.
- **Notion 데이터베이스**는 데이터베이스의 `_all.csv`(모든 행)에서 만든 `.xlsx` 파일(`note_core::import::xlsx`: 시트 하나, 머리글 행은 굵게 고정, 숫자는 숫자로, 행 페이지 링크는 이름으로)과, 하위 페이지인 행 페이지들이 됩니다.
- **갤러리**(`note-app/src/ui/gallery.rs`): 앱이 볼트의 `.gallery/`(`State::gallery_dir`, 그래서 볼트마다 따로 있고 서버 모드에는 갤러리가 없음)와 그 안의 폴더를, 화면이 열릴 때와 열려 있는 동안 2초마다 UI 스레드 밖에서 읽습니다. 사진은 확장자로, 동영상은 `note_core::api::is_video_name`으로 구분합니다. 화면에 보이는 타일만 그리므로 그 사진만 읽고, 바뀐 파일은 다시 읽습니다. 동영상은 시스템 기본 앱으로 엽니다. 이름 바꾸기(`gallery::rename`)는 확장자를 유지한 채 같은 폴더에서 파일 이름을 바꾸며, 파일을 숨기게 되는 이름(점으로 시작), Windows가 허용하지 않는 문자가 든 이름, 다른 파일과 겹치는 이름은 거부합니다. 이름을 바꾸기 전에 시작된 폴더 읽기 결과는 버립니다. 서버는 거치지 않습니다. `.gallery/`는 점으로 시작하는 폴더라 볼트를 읽을 때 `.notes/`처럼 건너뛰고(지켜볼 때도) 그 안의 것은 페이지가 되지 않으며, 페이지 파일 이름은 점으로 시작하지 않으므로 이름이 겹치지 않습니다.
- **가져오기**(`note_core::import`)는 올라온 파일을 데이터베이스에 손대지 않고 계획(페이지, 첨부 파일, 일정, 건강 기록, 경고)으로 바꿉니다. 그다음 서버(`import_api.rs`)가 이 계획을 트랜잭션 하나로 기록하며, 이미 있는 일정과 건강 기록은 건너뜁니다. 스터디 사이트의 `content/`는 따로 계획을 세웁니다(`import/study.rs`). 앱은 `content/`와 거기 쓰인 슬라이드만 읽고, 서버가 SVG를 저장하지 않으므로 사이트의 인라인 SVG 도표를 먼저 PNG로 그립니다(resvg). 소리 내어 읽기와 받아쓰기(`voice.rs`, `ui/voice.rs`)는 Notes의 음성 서버(Notes 폴더의 `voice/server.py`, 설치는 `voice/README.md`, Notes가 8765 포트에 `--exit-with-parent`로 켬. 스터디 사이트의 `serve.py`도 `/voice/*`를 이 서버로 넘기고 꺼져 있으면 켬)를 씁니다. 문장마다 `GET /tts`로 음성을 받아 두 문장 앞서 가져와 rodio로 재생하고, 녹음한 WAV는 `POST /stt`(`voice/stt.py`의 Whisper)로 보냅니다. `NOTES_VOICE_URL`로 다른 주소를 쓸 수 있으며 테스트의 대역 서버도 이렇게 씁니다. 퀴즈 블록은 문제 하나를 사이트의 형식 그대로 담고(`note_core::quiz`가 읽고 채점), Markdown에는 ```` ```quiz ```` 펜스로 씁니다.

<a name="vault-internals"></a>

### 📁 볼트

`Config::for_vault(폴더, 캐시)`로 시작한 서버는 하나뿐인 워크스페이스를 그 폴더에 둡니다(`note-server/src/vault/`, 배치와 사이드카 타입은 `note_core::vault`).

- **데이터베이스는 캐시입니다.** 앱의 `vaults/<hash>/`에 있으며 지워도 됩니다. 볼트를 다시 읽어 들입니다. 사용자와 워크스페이스는 하나씩이며 처음 쓸 때 만들어집니다. 앱은 `vault::local_token`으로 세션을 받으므로 로그인 화면이 없습니다.
- **읽기**(`ingest.rs`): 볼트의 Markdown 파일을 볼트 모드의 `plan_import`로 읽습니다(`.md` 파일만 페이지이며 파일 이름이 제목, 폴더도 페이지, `이름/이름.md`는 그 폴더의 노트). 페이지는 경로로, 이름이 바뀐 경우 내용으로 id를 찾습니다. 해시가 사이드카와 같은 파일은 캐시와 맞는 상태이고, 바뀐 파일은 `vault::merge`로 합칩니다. Markdown이 바뀌지 않은 최상위 블록은 색, 토글, id까지 그대로 유지됩니다. 사라진 파일의 페이지는 휴지통으로 갑니다. `Calendar.md`와 `Health/*.md`는 원래의 일정·기록과 한 줄씩 짝지어 색과 id를 지킵니다.
- **쓰기**(`write.rs`): 변경 알림과 본문 저장이 있을 때마다 페이지를 배치하고(`vault::layout`: 파일 이름이 제목과 맞는 한 그 파일을 유지), 내보내기의 링크 변환으로 렌더링한 뒤, 마지막으로 읽거나 쓸 때 기록한 렌더링과 다를 때만 씁니다. 그래서 다른 앱에서 쓴 글은 그대로 남습니다. 이동은 파일 이름 바꾸기, 휴지통은 `.trash/`이며, 쓰기는 임시 파일을 거쳐 이름 바꾸기로 이루어집니다.
- **사이드카**(`.notes/`)에는 페이지마다 정확한 블록, 아이콘, 위치, 파일 해시(`pages/<id>.json`)와 캘린더, 건강 기록, 음식, 워크스페이스 설정이 있습니다. 새 캐시는 여기서 정확히 다시 만들어지며, 다른 컴퓨터가 쓴 사이드카도 반영됩니다.
- **감시:** `notify` 감시자(macOS의 FSEvents)와 30초 주기의 확인이 읽기를 시작합니다. 볼트가 직접 쓴 파일은 기록된 상태로 알아봅니다.
- **열기:** 캐시가 이미 아는 볼트는 캐시로 바로 응답하고(트리 전체, 모든 단계) 볼트는 뒤에서 읽습니다(`vault::first_read`, 무엇이든 쓰기 전에). 새 캐시는 서버가 응답하기 전에 채워서 앱이 빈 채로 열리지 않습니다.

<a name="server"></a>

### 🖥️ 서버 운영하기

```bash
cargo run --release -p note-server -- --bind 0.0.0.0:7878 --data /var/lib/notes
# 또는 scripts/bundle-macos.sh가 만든 실행 파일: target/release/bundle/note-server
```

| 옵션 | 환경 변수 | 기본값 | 의미 |
|---|---|---|---|
| `--bind` | `NOTES_BIND` | `127.0.0.1:7878` | 수신할 주소 |
| `--data` | `NOTES_DATA` | `data` | `notes.sqlite3`과 `assets/`를 둘 폴더 |
| `--closed-signup` | `NOTES_CLOSED_SIGNUP=1` | 꺼짐 | 허용 목록에 있는 이메일(과 맨 처음 계정)만 가입 가능 |
| `--name` | `NOTES_NAME` | `Notes` | 로그인 화면에 보이는 이름 |

HTTPS로 서비스하려면 Caddy 같은 리버스 프록시 뒤에 둡니다. 앱은 `https://` 주소를 받으며 실시간 업데이트에는 `wss://`를 씁니다. 로그는 `RUST_LOG`를 따릅니다(기본값 `note_server=info`).

관리 명령은 데이터 폴더를 대상으로 실행합니다.

```bash
note-server allow add someone@example.com --data /var/lib/notes   # 허용 목록 추가(켜짐)
note-server allow list --data /var/lib/notes
note-server reset-password someone@example.com 'new password' --data /var/lib/notes
```

<a name="tests"></a>

### 🧪 테스트

```bash
cargo test --workspace                     # 전부: 코어 규칙, 서버 API, 앱 흐름
cargo clippy --workspace --all-targets     # 경고 0개 유지
cargo test -p note-server --test vault     # 볼트: 파일 쓰기, 다른 곳에서의 변경, 캐시 재구성
cargo test -p note-app --test screens      # 스크린샷도 저장하는 헤드리스 시나리오
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test vault_screens    # …원하는 폴더에 저장
cargo test -p note-app --release --test perf -- --nocapture             # 1,500블록 페이지의 프레임 시간
```

- **note-core:** 코드 옆의 단위 테스트(Markdown 왕복 변환, 정렬 키, 접근 규칙, 가져오기 파서, 볼트 배치와 병합).
- **note-server**(`tests/`): 임시 데이터베이스나 볼트로 띄운 실제 서버를 대상으로 HTTP·WebSocket API를 테스트합니다.
- **note-app**(`tests/`): [egui_kittest](https://crates.io/crates/egui_kittest)로 실제 앱을 화면 없이 구동합니다. 두 사용자가 한 페이지를 편집하는 경우, 오프라인 전환, 편집 도중 서버 재시작, 볼트를 만들고 다른 앱이 고친 뒤 다시 여는 흐름도 포함합니다. `*_screens` 테스트는 `target/tmp/` 아래에 PNG를 저장합니다.

<a name="limitations"></a>

### ⚠️ 알려진 제약

- 다른 앱과 Notes에서 같은 페이지를 동시에 고치면, 바뀐 블록은 다른 앱의 내용이 남습니다.
- 볼트의 노트가 바뀔 때마다 모든 Markdown 파일을 다시 읽으므로, 노트가 수천 개를 넘는 볼트에서는 느려집니다.
- 볼트에서는 `.md` 파일만 페이지이고 나머지 파일은 첨부 파일입니다. Obsidian 자체의 데이터(캔버스, 플러그인 설정)는 그대로 두고 보여 주지 않습니다.
- 서버의 세션은 만료되지 않습니다. 계정은 이메일과 비밀번호뿐입니다(OAuth, 패스키, 일회용 코드 없음).
- 수식 블록은 KaTeX가 아니라 앱 자체의 LaTeX 레이아웃(`crates/note-app/src/editor/math.rs`)으로 조판되며, 기호에는 시스템 수학 글꼴(Cambria Math, STIX Two Math 또는 DejaVu Sans)을 씁니다. 줄 안의 수식은 유니코드로 표시됩니다. egui가 컬러 이모지를 그리지 못해 이모지는 단색 [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) 글꼴(SIL Open Font License, `crates/note-app/assets/fonts/`)을 씁니다.
- 서버의 프로필 사진은 로그인한 모든 사용자가 볼 수 있습니다.
- 서버가 모르는 페이지 아래로 페이지를 옮기면 404가 아니라 403을 돌려줍니다.
- 캘린더 일정을 끌면 날짜만 바뀌고 시각은 바뀌지 않습니다.
- 같은 페이지를 다시 가져오면 중복이 생깁니다.
- 데스크톱 전용입니다. 초대 링크와 공유 페이지 링크는 앱에서 여는 방법을 안내하는 짧은 웹 페이지를 엽니다.
