<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**페이지, 캘린더, 건강 기록을 하나의 Mac 앱에서. 데이터는 내 컴퓨터에.**

🌐 [English](README.en.md) · **한국어** · [日本語](README.ja.md)

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-b7410e?logo=rust&logoColor=white)

[← 프로젝트 첫 페이지로](../README.md)

</div>

페이지 안에 페이지를 만들 수 있는 노트 앱입니다. 블록 단위로 글을 쓰고, 캘린더와 건강 기록, 페이지 연결 그래프를 쓸 수 있습니다. 여러 사람이 같은 페이지를 동시에 편집할 수 있습니다. 모든 데이터는 내 컴퓨터나 내가 직접 운영하는 서버에만 저장되며, 어떤 회사의 계정도 필요하지 않습니다.

Rust로만 만든 Mac용 데스크톱 앱이며, 앱 하나와 필요하면 작은 서버 하나로 동작합니다.

| 👤 사용자 | 🛠️ 개발자 |
|---|---|
| [설치](#install) · [처음 실행](#first-launch) · [기본 사용법](#everyday) · [함께 쓰기](#together) · [가져오기](#import) · [백업](#backup) · [단축키](#shortcuts) | [빌드와 실행](#build) · [구조](#layout) · [동작 방식](#how-it-works) · [서버 운영](#server) · [테스트](#tests) · [알려진 제약](#limitations) |

> 앱 화면의 메뉴와 버튼은 영어로 표시됩니다. 이 문서에서는 화면에 보이는 영어 이름을 **굵게** 쓰고 필요하면 뜻을 괄호에 적었습니다.

---

<a name="users"></a>
## 사용자를 위한 안내: Notes 사용하기

<a name="features"></a>

### ✨ 할 수 있는 일

- **페이지에 글쓰기.** 본문, 제목, 목록, 할 일 목록, 토글, 인용, 콜아웃, 코드, 표, 수식, 이미지, 파일을 넣을 수 있습니다. `/`를 입력하면 추가할 수 있는 모든 블록이 메뉴로 나옵니다. 메뉴는 한국어로도 검색됩니다(제목, 할일, 표…).
- **페이지를 트리로 정리.** 페이지 안에 페이지를 넣고, 사이드바에서 끌어 옮기고, 이모지나 아이콘을 달고, 즐겨찾기에 추가할 수 있습니다. 삭제한 페이지는 먼저 휴지통(**Trash**)으로 갑니다.
- **페이지 연결.** `[[`를 입력하면 다른 페이지를 링크할 수 있습니다. 각 페이지에는 그 페이지를 링크한 페이지 목록이 나오고, **Graph**(그래프)에서는 모든 연결을 지도처럼 볼 수 있습니다.
- **검색.** ⌘K를 누르면 페이지 제목과 본문을 검색합니다. 한국어도 일부 글자만으로 찾을 수 있습니다.
- **함께 작업.** 워크스페이스에 사람을 초대하거나, 페이지 하나만 이메일로 보기 또는 편집 권한으로 공유할 수 있습니다. 입력하는 동안 서로의 변경 내용과 커서가 바로 보입니다.
- **캘린더.** 월간·주간 보기에서 일정을 추가하고, 페이지와 연결하고, 다른 날로 끌어 옮길 수 있습니다. 날마다 데일리 노트를 쓸 수 있습니다.
- **건강 기록.** 수면, 식사, 운동을 기록하고 7일·30일 그래프로 볼 수 있습니다. 식사는 한국어와 영어로 검색되는 음식 목록에서 고릅니다.
- **노트 가져오기와 내보내기.** Notion, Obsidian, Markdown, HTML, CSV, 캘린더(`.ics`) 파일을 가져올 수 있습니다. 페이지나 워크스페이스 전체를 Markdown으로 내보낼 수 있습니다.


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

아직 내려받을 수 있는 설치 파일이 없어서, Mac에서 한 번 직접 빌드해야 합니다. 약 10분이 걸리며 대부분은 기다리는 시간입니다. macOS 11 이상이 필요합니다.

1. **터미널**을 엽니다(⌘Space를 누르고 *터미널* 또는 *Terminal*을 입력한 뒤 Return).
2. Apple 개발자 도구를 설치합니다. 아래 줄을 붙여넣고 Return을 누른 다음, 나타나는 창에서 **설치**를 누릅니다.
   ```bash
   xcode-select --install
   ```
   (이미 설치되어 있다고 나오면 다음 단계로 넘어갑니다.)
3. Notes를 만든 언어인 Rust를 설치합니다. 아래 줄을 붙여넣고 Return을 누르고, 질문이 나오면 Return을 한 번 더 누릅니다.
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
   설치가 끝나면 터미널을 닫았다가 다시 엽니다.
4. Notes를 내려받아 빌드합니다.
   ```bash
   git clone https://github.com/4kwang17/note.git
   cd note
   scripts/bundle-macos.sh
   open target/release/bundle
   ```
5. Finder 창에 **Notes.app**이 보입니다. 이것을 **응용 프로그램**(Applications) 폴더로 끌어 놓고 그곳에서 엽니다.

나중에 업데이트하려면 터미널에서 `cd note && git pull && scripts/bundle-macos.sh`를 실행한 뒤, 새 Notes.app을 기존 앱 위에 덮어씁니다.

<a name="first-launch"></a>

### 🚀 처음 실행할 때

Notes는 노트를 어디에 둘지 묻습니다.

- **Use on this computer**(이 컴퓨터에서 사용): 혼자 쓰거나, 다른 사람들을 위해 내 Mac을 서버로 쓸 때 고릅니다. 이 Mac에만 저장되는 계정(이름, 이메일, 비밀번호)을 만듭니다.
- **Connect to a server**(서버에 연결): 누군가에게 초대받았을 때 고릅니다. 받은 초대 링크나 주소(예: `http://192.168.0.10:7878`)를 붙여넣고 가입하거나 로그인합니다.

<a name="everyday"></a>

### ✍️ 기본 사용법

- **새 페이지:** ⌘N, 또는 사이드바의 **New page**.
- **블록 추가:** `/`를 입력해 고르거나, 입력하면서 단축 표기를 씁니다. `# `는 제목, `- `는 목록, `[] `는 할 일, `> `는 인용입니다.
- **글자 서식:** 글자를 선택하면 도구 막대가 나옵니다. ⌘B(굵게), ⌘I(기울임), ⌘U(밑줄), ⌘K(링크)도 쓸 수 있습니다.
- **블록 옮기기:** 블록 왼쪽 손잡이를 끌거나 ⇧⌘↑ / ⇧⌘↓를 누릅니다.
- **실행 취소:** ⌘Z는 다른 사람이 함께 편집하고 있어도 내가 한 변경만 되돌립니다.
- **데일리 노트:** **Calendar**(캘린더)에서 날짜를 누르고 **Create daily note**를 누릅니다.
- **글자 크기:** ⌘+ / ⌘−, 또는 Settings(설정) → General.

모든 단축키는 아래 [단축키](#shortcuts)에 있습니다.

<a name="together"></a>

### 🤝 다른 사람과 함께 쓰기

방법은 두 가지입니다.

- **내 Mac으로(같은 Wi-Fi나 사무실 네트워크).**
  1. **Settings → Server**에서 *Let other devices on your network join*(네트워크의 다른 기기 참여 허용)을 켜고, Notes를 종료했다가 다시 엽니다.
  2. **Settings → Invites**에서 초대 링크를 만들어 보냅니다.
  3. 상대방은 Notes를 열고 **Connect to a server**를 고른 뒤 링크를 붙여넣습니다.

  다른 사람이 접속하려면 내 Mac이 켜져 있고 Notes가 실행 중이어야 합니다.

  **바로 실행:** Notes를 직접 빌드했다면 1단계를 명령 하나로 할 수 있습니다. 터미널의 `note` 폴더에서 다음을 실행합니다.
  ```bash
  scripts/wifi.sh
  ```
  네트워크 공유를 켠 채로 Notes를 열고, 다른 사람이 입력할 주소(예: `http://192.168.0.10:7878`)를 보여 줍니다. 공유는 **Settings → Server**에서 다시 끌 수 있습니다.
- **항상 켜져 있는 서버로.** 개발 경험이 있는 사람이 서버를 설치하고([서버 운영하기](#server) 참고), 모두 그 주소로 접속합니다.

페이지 하나만 공유하려면 그 페이지를 열고 **Share**(공유)를 누른 뒤 상대의 이메일을 입력합니다. 상대가 같은 서버에 그 이메일로 로그인하면 *Shared with me*(나와 공유됨)에 페이지가 나타납니다. 페이지를 공유하면 그 안의 하위 페이지도 함께 공유됩니다.

<a name="import"></a>

### 📦 노트 가져오기

워크스페이스 메뉴(사이드바 맨 위)나 **Settings → General**에서 **Import…**(가져오기)를 열거나, 파일이나 폴더를 창에 끌어다 놓습니다. 실제로 추가하기 전에 무엇을 찾았는지 먼저 보여 줍니다.

| 가져올 곳 | 고를 것 |
|---|---|
| Notion | Notion에서 내보낸 `.zip`(Notion의 설정 → 내보내기, *Markdown & CSV* 또는 *HTML*) |
| Obsidian 또는 노트 폴더 | 볼트(vault)나 폴더 |
| Markdown, 텍스트, HTML 파일 | 해당 파일들, 또는 그 파일들을 묶은 `.zip` |
| 스프레드시트 | `.csv` 파일(한국어 Excel에서 저장한 파일도 됩니다) |
| Google, Apple, Outlook 캘린더 | 내보낸 `.ics` 파일 |
| Notes | 워크스페이스를 내보낸 `.zip` |

가져온 페이지를 기존 페이지 안에 넣으려면 그 페이지의 ⋯ 메뉴에서 **Import into this page…**를 고릅니다.

- 같은 페이지를 두 번 가져오면 사본이 두 개 생깁니다. 이미 있는 캘린더 일정과 건강 기록은 다시 추가되지 않습니다.
- 10 MB가 넘는 파일은 제외되며, 한 번에 최대 100 MB까지 가져올 수 있습니다.

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 백업하기

- **내보내기:** Settings → General → **Export workspace**를 누르면 모든 페이지, 파일, 일정, 건강 기록이 `.zip` 하나로 저장됩니다. 이 파일은 나중에 이 Mac이나 다른 컴퓨터에서 다시 가져올 수 있습니다.
- **데이터 폴더:** *Use on this computer*를 쓰면 모든 데이터가 `~/Library/Application Support/app.Notes.Notes/`에 있습니다. Notes를 종료하고 이 폴더를 복사하면 백업이 됩니다.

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
| ⌘Z / ⇧⌘Z | 내 변경 실행 취소 / 다시 실행 |
| ⌘B ⌘I ⌘U ⇧⌘S ⌘E ⌘K | 굵게, 기울임, 밑줄, 취소선, 코드, 링크 |
| ⌘⌥0 … ⌘⌥8 | 블록을 본문, 제목 1–3, 할 일, 글머리 목록, 번호 목록, 토글, 코드로 바꾸기 |
| `/` | 블록 메뉴 |
| `[[` | 페이지 링크 |
| Tab / ⇧Tab | 들여쓰기 / 내어쓰기 |
| ⇧⌘↑ / ⇧⌘↓ | 블록을 위 / 아래로 이동 |
| ⌘D | 블록 복제 |
| Esc | 블록 선택(그다음 ↑/↓, ⇧↑/⇧↓, ⌫, ⌘C, ⌘D, Tab…) |
| ⌘A ⌘A | 모든 블록 선택 |
| ⇧Return | 블록 안에서 줄 바꾸기 |
| ⌘+ / ⌘− | 글자 크게 / 작게 |

</details>

<a name="good-to-know"></a>

### 💡 알아 두면 좋은 점

- 계정은 이메일과 비밀번호로 만듭니다. Google 로그인이나 이메일 인증 코드는 없습니다.
- 다른 사람의 서버에서 비밀번호를 잊었다면 서버를 운영하는 사람이 재설정해 줄 수 있습니다.
- 이모지는 한 가지 색으로 보이고, 수식은 조판된 수식 대신 읽기 쉬운 글자(`E = mc²`)로 보입니다.
- 휴대폰이나 웹 버전은 없으며, 모두 Mac 앱을 씁니다.

---

<a name="developers"></a>
## 개발자를 위한 안내: 빌드, 실행, 수정

<a name="requirements"></a>

### 🧰 요구 사항

- Rust 1.88 이상(edition 2024).
- `scripts/bundle-macos.sh`는 macOS 전용입니다. 앱은 순수한 [eframe](https://github.com/emilk/egui)이라 Linux와 Windows에서도 빌드될 수 있지만, 테스트한 환경은 macOS뿐입니다.

<a name="build"></a>

### ▶️ 빌드와 실행

```bash
cargo run --release -p note-app        # 데스크톱 앱(실행 파일 이름: notes)
cargo run --release -p note-server     # 단독 서버
scripts/bundle-macos.sh                # target/release/bundle/Notes.app 과 note-server
scripts/wifi.sh                        # 로컬 네트워크 공유를 켜고 앱 실행(notes --wifi)
```

`NOTES_HOME=/some/dir`를 설정하면 앱의 환경설정과 내장 서버 데이터를 다른 곳에 둡니다. 실제 노트를 건드리지 않고 빌드를 시험할 때 유용합니다. 기본 위치는 플랫폼 데이터 디렉터리(macOS에서는 `~/Library/Application Support/app.Notes.Notes/`)이며, `prefs.json`, `server/notes.sqlite3`, `server/assets/`가 들어 있습니다.

<a name="layout"></a>

### 🗂️ 구조

```
crates/
  note-core/    공유 모델: 블록으로 이루어진 Yjs 문서인 페이지 본문(doc/), 서식 있는 텍스트,
                Markdown 입출력, 분수 정렬 키, 접근 규칙(tree.rs), 내보내기,
                가져오기(import/), 캘린더·건강·그래프 규칙, API 타입(api.rs)
  note-server/  Axum + SQLite: 계정, 워크스페이스, 페이지, 공유, WebSocket 실시간 동기화,
                검색(FTS5 trigram), 파일, 내보내기·가져오기, 캘린더, 건강
  note-app/     egui 데스크톱 앱: 네트워크(net.rs), 상태와 동작(app.rs), 블록 에디터(editor/),
                화면(ui/)
scripts/
  bundle-macos.sh   Notes.app(아이콘은 앱이 직접 그림)과 note-server 빌드
```

<a name="how-it-works"></a>

### ⚙️ 동작 방식

- **앱 하나, 필요하면 서버 하나.** 앱은 항상 HTTP와 WebSocket으로 note-server와 통신합니다. *Use on this computer*를 고르면 앱 프로세스 안에서 `127.0.0.1`(네트워크 공유를 켜면 모든 인터페이스)에 서버를 띄우고, 아니면 원격 서버에 연결합니다.
- **페이지 본문**은 Yjs 문서([yrs](https://github.com/y-crdt/y-crdt))입니다. 모든 블록은 블록 id를 키로 하는 맵 하나에 들어 있고, 각 블록은 종류, 부모, 분수 정렬 키, 텍스트(서식 속성이 곧 마크인 `Y.Text`), 속성을 가집니다. 블록을 옮기면 부모와 키만 바뀌므로 동시에 일어난 이동과 편집이 모두 살아남습니다.
- **실시간 동기화.** 세션마다 WebSocket 하나를 씁니다. 페이지를 구독할 때 상태 벡터를 교환해 서로 없는 부분만 보내고, 이후 편집은 Yjs 업데이트로 전달됩니다. 서버는 열린 페이지를 메모리에 두고 1초마다 저장하며, 검색용 텍스트와 `[[링크]]` 행을 여기서 만듭니다. 같은 소켓으로 오는 변경 알림("pages changed", "calendar changed"…)이 사이드바와 화면을 최신으로 유지합니다. 오프라인에서 한 편집은 연결이 돌아오면 전송됩니다.
- **접근 권한.** 누가 어떤 페이지를 보고, 편집하고, 공유할 수 있는지에 대한 규칙은 `note_core::tree`에 있습니다. 서버는 모든 요청과 구독에 이 규칙을 적용하고, 공유가 바뀌면 열린 페이지를 즉시 다시 검사합니다.
- **가져오기**(`note_core::import`)는 올라온 파일을 데이터베이스에 손대지 않고 계획(페이지, 첨부 파일, 일정, 건강 기록, 경고)으로 바꿉니다. 그다음 서버(`import_api.rs`)가 이 계획을 트랜잭션 하나로 기록하며, 이미 있는 일정과 건강 기록은 건너뜁니다. Notion, Obsidian, Markdown, HTML, CSV/TSV, `.ics`(RRULE 반복과 시간대 포함), 자체 내보내기 형식을 지원합니다.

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
cargo test -p note-app --test screens      # 스크린샷도 저장하는 헤드리스 시나리오
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test import_screens   # …원하는 폴더에 저장
cargo test -p note-app --release --test perf -- --nocapture             # 1,500블록 페이지의 프레임 시간
```

- **note-core:** 코드 옆의 단위 테스트(Markdown 왕복 변환, 정렬 키, 접근 규칙, 가져오기 파서).
- **note-server**(`tests/`): 임시 데이터베이스로 띄운 실제 서버를 대상으로 HTTP·WebSocket API를 테스트합니다.
- **note-app**(`tests/`): [egui_kittest](https://crates.io/crates/egui_kittest)로 실제 앱을 화면 없이 구동합니다. 두 사용자가 한 페이지를 편집하는 경우, 오프라인 전환, 편집 도중 서버 재시작도 포함합니다. `*_screens` 테스트는 `target/tmp/` 아래에 PNG를 저장합니다.

<a name="limitations"></a>

### ⚠️ 알려진 제약

- 세션이 만료되지 않습니다.
- 계정은 이메일과 비밀번호뿐입니다(OAuth, 패스키, 일회용 코드 없음).
- 수식은 KaTeX가 아니라 유니코드로 표시됩니다. egui가 컬러 이모지를 그리지 못해 이모지는 단색 [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) 글꼴(SIL Open Font License, `crates/note-app/assets/fonts/`)을 씁니다.
- 프로필 사진은 로그인한 모든 사용자가 볼 수 있습니다.
- 서버가 모르는 페이지 아래로 페이지를 옮기면 404가 아니라 403을 돌려줍니다.
- 캘린더 일정을 끌면 날짜만 바뀌고 시각은 바뀌지 않습니다.
- 같은 페이지를 다시 가져오면 중복이 생깁니다.
- 데스크톱 전용입니다. 초대 링크와 공유 페이지 링크는 앱에서 여는 방법을 안내하는 짧은 웹 페이지를 엽니다.
