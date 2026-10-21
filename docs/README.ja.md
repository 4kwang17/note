<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**自分で選んだフォルダに Markdown ファイルとして貯まるノート。カレンダーと健康記録も一緒に。**

🌐 [English](README.en.md) · [한국어](README.ko.md) · **日本語**

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-b7410e?logo=rust&logoColor=white)

[← プロジェクトのトップへ](../README.md)

</div>

ページの中にページを作り、ブロック単位で書き、カレンダー、健康記録、ページのつながりを表すグラフも使えるノートアプリです。ノートを自分のフォルダ(**Vault**)に普通の Markdown ファイルとして保存するので、Obsidian などほかのアプリでも開けて、アカウントも要りません。複数の人でリアルタイムに書きたいときは、サーバーに接続して使うこともできます。

Rust だけで作られた Mac 用デスクトップアプリです。

| 👤 利用者 | 🛠️ 開発者 |
|---|---|
| [インストール](#install) · [初回起動](#first-launch) · [基本的な使い方](#everyday) · [ノートのファイル](#files) · [共同作業](#together) · [取り込み](#import) · [バックアップ](#backup) · [ショートカット](#shortcuts) | [ビルドと実行](#build) · [構成](#layout) · [仕組み](#how-it-works) · [Vault](#vault-internals) · [サーバーの運用](#server) · [テスト](#tests) · [既知の制限](#limitations) |

> アプリの画面のメニューとボタンは英語で表示されます。この文書では画面に表示される英語名を**太字**で書き、必要に応じて意味を括弧内に添えています。

---

<a name="users"></a>
## 利用者向け: Notes の使い方

<a name="features"></a>

### ✨ できること

- **ノートをファイルで保存。** すべてのページは Vault フォルダ内の Markdown ファイルです。Obsidian や VS Code などほかのエディターで開いて直しても、Notes がすぐに取り込みます。
- **ページに書く。** 本文、見出し、リスト、ToDo リスト、トグル、引用、コールアウト、コード、表、数式、画像、ファイルを入れられます。`/` を入力すると、追加できるブロックがすべてメニューに表示されます。
- **ページをツリーで整理する。** ページの中にページを入れ(フォルダになります)、サイドバーでドラッグして並べ替え、絵文字やアイコンを付け、お気に入りに追加できます。削除したページはまずゴミ箱(**Trash**)に入ります。そこから元に戻すことも、1つずつ、または **Empty trash**(ゴミ箱を空にする)でまとめて完全に削除することもできます。
- **ページをつなぐ。** `[[` と入力すると別のページにリンクできます。各ページにはそのページへリンクしているページの一覧が表示され、**Graph**(グラフ)ではすべてのつながりを地図のように見られます。
- **検索。** ⌘K でページのタイトルと本文を検索します。日本語や韓国語も文字の一部だけで見つかります。
- **カレンダー。** 月表示と週表示で予定を追加し、ページと結び付け、別の日にドラッグで移動できます。日ごとにデイリーノートを書けます。
- **健康記録。** 睡眠、食事、運動を記録し、7 日・30 日のグラフで見られます。食事は韓国語と英語で検索できる食品リストから選びます。
- **写真と動画をまとめて見る。** **Gallery**(ギャラリー)は、`GALLERY` フォルダ(Notes アプリの隣にあり、**Open folder**(フォルダを開く)で開けます)にある写真と動画を新しい順にタイルで表示し、ファイルを入れたり消したりするとすぐ反映します。写真をクリックすると大きく表示され(← → で切り替え)、動画はコンピューターの動画プレーヤーで開きます。ファイル名を変えるには、タイルを右クリックして **Rename**(名前の変更)を選ぶか、大きく表示した写真で **Rename**(または F2)を押し、新しい名前を入力して Enter を押します(Esc で取り消し)。拡張子はそのまま残ります。
- **共同作業。** Vault フォルダを複数のコンピューターで同期するか、Notes サーバーを使って同じページを同時に編集し、お互いのカーソルを見られます。
- **AI に聞く。** 開いているページについて Claude や Gemini に質問し、選んだ文を書き直してもらい、(オンにすれば)自動補完や続きの文章も受け取れます。自分の API キーを使います。
- **ノートの取り込みと書き出し。** Notion、Obsidian、Markdown、HTML、CSV、カレンダー(`.ics`)ファイルを取り込めます。ページや全体を Markdown で書き出せます。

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

### 📥 アプリの入手

まだダウンロードできるインストーラーがないため、このプロジェクトのコードから自分のコンピューターで一度アプリをビルドします。初回のビルドは約 10 分かかり、ほとんどは待ち時間です。

**Mac の場合**(macOS 11 以降)

1. **ターミナル**を開き(⌘Space を押して *ターミナル* または *Terminal* と入力し、Return)、次の行を貼り付けて Return を押します。
   ```bash
   git clone https://github.com/4kwang17/note.git
   ```
   開発者ツールのインストールを求められたら**インストール**をクリックし、終わってから同じ行をもう一度貼り付けます。
2. Rust(Notes を作っている言語)をインストールします。次の行を貼り付けて Return を押し、既定の設定で進めるためにもう一度 Return を押します。終わったらターミナルを終了(⌘Q)して開き直します。
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
3. 次の行を貼り付けて Return を押すと、Notes をビルドして開きます。
   ```bash
   cd note && scripts/bundle-macos.sh && open target/release/bundle/Notes.app
   ```

次からは **Notes.app** を開くだけです。`note/target/release/bundle/` の **Notes.app** をアプリケーションフォルダにドラッグしておくと見つけやすくなります。更新するには、ターミナルで `cd note && git pull && scripts/bundle-macos.sh` を実行します。変わった部分だけビルドし直します。

**Windows の場合**(Windows 10 または 11。新しく追加したため、Mac 版ほどはテストされていません)

1. https://visualstudio.microsoft.com/downloads/ から **Build Tools for Visual Studio** をインストールし、**Desktop development with C++**(C++ によるデスクトップ開発)を選びます(数 GB)。続けて https://rustup.rs から Rust をインストールします(`rustup-init.exe` を実行して Enter)。
2. このプロジェクトの GitHub ページで **Code → Download ZIP** をクリックしてダウンロードし、展開します(Git を使う場合は `git clone`)。
3. フォルダを開き、アドレスバーに `cmd` と入力して Enter を押します。開いたウインドウに次の行を入力して Enter を押します。
   ```bat
   cargo build --release -p note-app
   ```
4. 終わったら `target\release\` の **notes.exe** をダブルクリックします。

次からは **notes.exe** をもう一度ダブルクリックするだけです(右クリック → **スタートにピン留めする** で見つけやすくなります)。更新するには、新しい ZIP を同じフォルダに展開するか `git pull` をしてから、ビルドの行をもう一度実行します。

<a name="first-launch"></a>

### 🚀 初回起動

Notes はノートをどこに置くかを尋ねます。

- **Open a folder as a vault**(フォルダを Vault として開く): Obsidian の Vault のような Markdown ノートのフォルダか、空のフォルダを選びます。中のノートがページとして表示され、ページを編集するまでファイルは書き換えません。
- **Create a new vault**(新しい Vault を作る): 名前を付けます(ほかの場所を選ばなければ書類フォルダに作られます)。短い *Getting started* ページから始まります。
- **Connect to a server**(サーバーに接続): 誰かの Notes サーバーに招待された場合に選びます。受け取った招待リンクかアドレス(例: `http://192.168.0.10:7878`)を貼り付けて、登録またはサインインします。
- **Host a server on this computer for others…**(このコンピューターでほかの人のためのサーバーを開く、一番下の小さなリンク): ノートはこの Mac のデータベースに保存され、同じネットワークの人がアカウントを作って参加できます。[ほかの人と使う](#together)を参照してください。

以前開いた Vault は一番上に一覧で表示されるので、次からはワンクリックです。Notes は最後に使った Vault を自動で開き直します。

Vault ができる前から Notes を使っていた場合は、**Settings → Server & account → Move to a vault…**(Vault に移す)を開き、空のフォルダを選んでください。ページ、ファイル、カレンダー、健康記録が新しい Vault にコピーされ、その Vault が開きます。

<a name="everyday"></a>

### ✍️ 基本的な使い方

- **新しいページ:** ⌘N、またはサイドバーの **New page**。
- **ブロックの追加:** `/` を入力して選ぶか、入力しながら記法を使います。`# ` で見出し、`- ` でリスト、`[] ` で ToDo、`> ` で引用です。
- **文字の書式:** 文字を選択するとツールバーが表示されます。⌘B(太字)、⌘I(斜体)、⌘U(下線)、⌘K(リンク)も使えます。ツールバーの先頭にはブロックの種類(**Text**(テキスト)、**Heading 1**(見出し 1)など)が表示され、クリックすると別の種類に変えられます。
- **ブロックの選択:** ブロックの横や下の空いた所からドラッグすると、四角に触れたブロックがすべて選択されます。画像や区切り線はクリックでも選択できます。続けて ⌫ で削除、⌘C でコピー、Tab で字下げできます。行の先頭で ⌫ を押すと上の画像・区切り線・ページが選択され、もう一度押すと削除されます。
- **ブロックの移動:** ブロック左側のハンドルをドラッグするか、⇧⌘↑ / ⇧⌘↓ を押します。選択したブロックは、どれかのハンドルかブロックそのものをドラッグするとまとめて移動できます。
- **ページのコピー:** サブページのブロックを貼り付けるか複製(⌘D)すると、そのページがサブページやファイルごとコピーされます。あとで元のページを削除しても、コピーはそのまま残ります。
- **ドラッグでページを移動:** サイドバーのページを開いているページにドラッグすると、離した位置にサブページとして入ります。ページ内のサブページのブロックを ⋮⋮ ハンドルでドラッグし、**Private**(プライベート)の見出しに離すと最上位へ、サイドバーの別のページに離すとその中へ移動します。
- **PDF、スプレッドシート、スライドを開く:** ページでクリックすると [PdfCraft](https://github.com/storytold/pdfcraft)、[GridCraft](https://github.com/storytold/gridcraft)、[DeckCraft](https://github.com/storytold/deckcraft) で開きます(Notion から取り込んだ PDF も)。そこで保存するとファイルがページに戻ります。ブロックの ⤓ ボタンでは代わりにダウンロードします。初回は、プログラムを Notes の隣の `programs` フォルダにダウンロードするか尋ねます(Program Files にはインストールしません)。**Settings → Files**(ファイル)でダウンロード、更新、手動での選択ができます。
- **取り消し:** ⌘Z(Windows では Ctrl+Z)は、ほかの人が同時に編集していても自分の変更だけを取り消します。サブページのブロックの削除を取り消すと、そのページもゴミ箱(**Trash**)から戻ります。
- **デイリーノート:** **Calendar**(カレンダー)で日付をクリックし、**Create daily note** をクリックします。
- **ほかの Vault:** サイドバー一番上の Vault の名前をクリックすると、最近の Vault に切り替えたり、ほかの Vault を開いたり、**Close vault**(Vault を閉じる)ができます。
- **文字の大きさ:** ⌘+ / ⌘−、または Settings(設定)→ Appearance。

すべてのショートカットは下の[キーボードショートカット](#shortcuts)にあります。

<a name="files"></a>

### 📁 ノートはファイルです

Vault は普通のフォルダです。Notes は変更を 1 秒ほどでファイルに書き込みます。

```
マイノート/
├── 旅行の計画.md         ページ
├── 旅行の計画/           そのサブページ
│   └── 持ち物リスト.md
├── Daily notes/          デイリーノート(1 日 1 ファイル)
├── assets/               Notes で追加した画像とファイル
├── Calendar.md           カレンダー(月ごと)
├── Health/               Sleep.md、Diet.md、Workouts.md(表)
├── .notes/               Markdown に書けない情報(Vault と一緒に置いてください)
└── .trash/               ゴミ箱のページ
```

- **どこでもファイルを編集できます。** Finder、Obsidian などどのエディターでも、ノートを編集、追加、名前変更、削除できます。新しいファイルはページになり、名前を変えたファイルは元の位置を保ち、削除したファイルは Notes のゴミ箱に入ります。`[[ページ]]` や `[文字](ページ.md)` の形のリンクはページへのリンクになります。
- **書いたとおりに残ります。** ほかのアプリで編集したファイルは、Notes でそのページを編集するまでそのままです。編集すると、その時点で Notes の Markdown 形式で書き直します。
- **Markdown で失われるものはありません。** 文字の色、下線、トグル、アイコン、ページの順番は Markdown で書けないため、隠しフォルダ `.notes/` に保存します。ほかの場所でファイルを編集しても、触れていない段落は色や種類を保ちます。
- **複数のコンピューターで。** Vault を iCloud Drive、Dropbox、Syncthing、git リポジトリに置き、各コンピューターの Notes で同じフォルダを開いてください。同じページを 2 台で同時に編集するのは避けてください。ファイルに最後に届いた変更が残ります。
- **Settings → Vault** でフォルダを表示し(**Show in Finder**)、ほかの Vault を開いたり、この Vault を閉じたりできます。

<a name="together"></a>

### 🤝 ほかの人と使う

- **Vault フォルダを共有する。** 同じ同期フォルダを開く人は、全員が同じノートを見られます。交代で書くのには向いていますが、同じページに同時に入力する使い方には向きません。
- **自分の Mac でリアルタイムに共同作業する(同じ Wi-Fi やオフィスのネットワーク)。**
  1. スタート画面で **Host a server on this computer for others…** を選び、アカウントを作ります。(Vault が開いていれば先に閉じます。サイドバー一番上の名前 → **Close vault**。)
  2. **Settings → Server** で *Let other devices on your network join*(ネットワーク上のほかの端末の参加を許可)をオンにし、Notes を終了してから開き直します。
  3. **Settings → Invites** で招待リンクを作って送ります。
  4. 相手は Notes を開いて **Connect to a server** を選び、リンクを貼り付けます。

  相手が接続するには、自分の Mac の電源が入っていて Notes が起動している必要があります。

  **ショートカット:** Notes を自分でビルドした場合、手順 2 はコマンド 1 つで済みます。ターミナルで `note` フォルダに移動して次を実行します。
  ```bash
  scripts/wifi.sh
  ```
  ネットワーク共有をオンにして Notes を起動し、相手が入力するアドレス(例: `http://192.168.0.10:7878`)を表示します。共有は **Settings → Server** でオフに戻せます。
- **常に動いているサーバーで。** 技術に詳しい人がサーバーを用意し([サーバーの運用](#server)を参照)、全員がそのアドレスに接続します。

サーバーでは 1 つのページだけを共有することもできます。そのページを開いて **Share**(共有)をクリックし、相手のメールアドレスを入力します。相手が同じサーバーにそのメールアドレスでサインインすると、*Shared with me*(共有されたページ)にページが表示されます。ページを共有すると、その中のサブページも共有されます。

<a name="ai"></a>

### 🤖 AI に聞く

Notes では、自分のページについて Claude(Anthropic)や Gemini(Google)に質問できます。自分の API キーを使い、頼んだときだけ送信します。

1. **キーを入れる。** `.env` という名前のテキストファイルを作り、次の行のどちらか、または両方を書きます。
   ```
   ANTHROPIC_API_KEY=あなたの-claude-キー
   GEMINI_API_KEY=あなたの-gemini-キー
   ```
   Notes を起動するフォルダ(自分でビルドした場合は `note` フォルダ)か、Notes のデータフォルダに置きます。**Settings → AI**(設定 → AI)で、見つかったキーと探す場所を確認できます。ファイルを変えたら **Read keys again**(キーを読み直す)をクリックします。キーはこのコンピュータにだけ残ります。アプリには表示されず、同期もされず、`.env` は git にコミットされません。
2. **答える AI を選ぶ。** **Settings → AI** で Claude(標準)か Gemini を選びます。質問と書き直しには Claude Sonnet 5.5 か Gemini 4 Argon を、自動補完と続きを書くにはとても安いモデル(Claude Haiku 5.5 か Gemini 2.5 Flash-Lite)を使います。別のモデル名を入力することもできます。

できること:

- **ページについて聞く。** ページ右上の ✨ をクリックするか、⌘J(Windows では Ctrl+J)を押します。ページも一緒に送られるので、「このページを要約して」「これで勉強の計画を立てて」のように聞けます。続けて聞くと会話が続きます。**Add to page**(ページに追加)は最後にいたブロックの後に答えを入れ、**New chat**(新しい会話)は最初からやり直します。
- **選んだ文を書き直す。** 文を選び、ツールバーの **✨ AI** をクリックします。文章を整える、スペルと文法を直す、短く・長くする、やさしくする、英語・韓国語・日本語に訳す、が選べます。提案は文の下に表示され、**Replace selection**(選択を置き換え)、**Insert below**(下に挿入)、**Try again**(やり直す)、**Discard**(破棄、Esc)から選びます。**Ask AI about this…**(これについて聞く)は、文を引用して AI パネルを開きます。
- **自動補完**(**Settings → AI** でオンにしたときだけ)。入力中に ⌃Space(Ctrl+Space)を押すか、行末の ✨ をクリックすると、文の続きを提案します。Tab で入れ、Esc か入力を続けると消えます。
- **続きを書く**(オンにしたときだけ)。空の行で `/continue` と入力するか、ブロックの ⋮⋮ メニューで **Continue writing**(続きを書く)を選ぶと、それまでのページから次の段落を一つか二つ書きます。**Insert**(挿入)か **Discard**(破棄)を選びます。

**使用量。** AI パネルの上と **Settings → AI** に、今月のリクエストが使ったトークン数と費用が表示されます。費用は公開価格からの見積もりで、実際の請求はプロバイダの請求書に従います。**Reset usage**(使用量をリセット)で数え直します。

**プライバシー。** 上のコマンドを押すまで何も送りません。押すと、リクエストはこのコンピュータから Anthropic か Google に直接送られます。質問は開いているページを、書き直しは選んだ文を、自動補完はカーソル付近の文を、続きを書くはその行までのページを送ります。

<p align="center"><img src="images/ai.png" alt="ページの横の AI パネル" width="820"></p>

<a name="import"></a>

### 📦 ノートの取り込み

Obsidian の Vault や Markdown ノートのフォルダを使い続けるなら、そのまま Vault として開いてください([初回起動](#first-launch)を参照)。ほかの場所からノートをコピーして取り込むには、サイドバー一番上のメニューか **Settings → General** から **Import…**(取り込み)を開くか、ファイルやフォルダをウインドウにドロップします。実際に追加する前に、見つかった内容が表示されます。

| 取り込み元 | 選ぶもの |
|---|---|
| Notion | Notion から書き出した `.zip`(Notion の設定 → エクスポート、*Markdown & CSV* または *HTML*) |
| Obsidian やノートのフォルダ | Vault またはフォルダ |
| Markdown、テキスト、HTML ファイル | それらのファイル、またはまとめた `.zip` |
| スプレッドシート | `.csv` ファイル(韓国語版 Excel で保存したファイルも可) |
| Google、Apple、Outlook のカレンダー | 書き出した `.ics` ファイル |
| Notes | ワークスペースを書き出した `.zip` |

取り込んだページを既存のページの中に入れるには、そのページの ⋯ メニューで **Import into this page…** を選びます。

- Notion のデータベースは、すべての行を含むスプレッドシート `名前.xlsx` を持つページになります。クリックすると GridCraft で開きます。各行はそのページのサブページになります。
- 同じページを 2 回取り込むと、コピーが 2 つできます。すでにあるカレンダーの予定と健康記録は、もう一度追加されることはありません。
- 10 MB を超えるファイルは除外され、1 回の取り込みは合計 1 GB までです。

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 バックアップ

- **Vault:** フォルダをコピーするか、git リポジトリや同期フォルダに置くだけです。それで全部です。隠しフォルダ `.notes/` も一緒に置いてください。
- **書き出し:** Settings → General → **Export workspace** で、すべてのページ、ファイル、予定、健康記録が 1 つの `.zip` に保存され、あとで取り込み直せます。
- **この Mac で開いたサーバー:** データベースは `~/Library/Application Support/app.Notes.Notes/server/` にあります。Notes を終了してこのフォルダをコピーしてください。

<a name="shortcuts"></a>

### ⌨️ キーボードショートカット

<details open>
<summary>すべてのショートカットを表示</summary>

| キー | 機能 |
|---|---|
| ⌘K | 検索(文字を選択しているときはページへのリンク) |
| ⌘N | 新しいページ |
| ⌘\\ | サイドバーの表示 / 非表示 |
| ⌘[ / ⌘] | 戻る / 進む |
| ⌘J | AI パネル |
| ⌃Space | AI 自動補完、オンのとき(Tab で入れる、Esc で消す) |
| ⌘Z / ⇧⌘Z | 自分の変更の取り消し / やり直し |
| ⌘B ⌘I ⌘U ⇧⌘S ⌘E ⌘K | 太字、斜体、下線、取り消し線、コード、リンク |
| ⌘⌥0 … ⌘⌥8 | ブロックを本文、見出し 1–3、ToDo、箇条書き、番号付きリスト、トグル、コードに変える |
| `/` | ブロックメニュー |
| `[[` | ページへのリンク |
| Tab / ⇧Tab | インデント / インデント解除 |
| ⇧⌘↑ / ⇧⌘↓ | ブロックを上 / 下へ移動 |
| ⌘D | ブロックを複製 |
| Esc | ブロックを選択(続けて ↑/↓、⇧↑/⇧↓、⌫、⌘C、⌘D、Tab…) |
| ⌘A ⌘A | すべてのブロックを選択 |
| ⇧Return | ブロック内で改行 |
| ページの先頭で ↑ か ⌫ | タイトルに戻る(↓ か Return でまた下へ) |
| ⌘+ / ⌘− | 文字を大きく / 小さく |

</details>

<a name="good-to-know"></a>

### 💡 知っておくとよいこと

- Vault にアカウントは要りません。サーバーはメールアドレスとパスワードを使い、Google でのサインインやメールの確認コードはありません。
- ほかの人のサーバーでパスワードを忘れた場合は、そのサーバーを運用している人がリセットできます。
- 絵文字は単色で表示されます。数式ブロックは組版されて(分数、根号、総和、行列)表示され、文中の数式は読みやすい文字(`E = mc²`)で表示されます。
- スマートフォン版や Web 版はなく、全員が Mac アプリを使います。

---

<a name="developers"></a>
## 開発者向け: ビルド、実行、変更

<a name="requirements"></a>

### 🧰 必要なもの

- Rust 1.88 以降(edition 2024)。
- `scripts/bundle-macos.sh` は macOS 専用です。アプリは素の [eframe](https://github.com/emilk/egui) で Windows でもビルドできますが、テストを実行しているのは macOS で、Windows と Linux は未テストです。

<a name="build"></a>

### ▶️ ビルドと実行

```bash
cargo run --release -p note-app        # デスクトップアプリ(実行ファイル名: notes)
cargo run --release -p note-server     # 単体のサーバー
scripts/bundle-macos.sh                # target/release/bundle/Notes.app と note-server
scripts/wifi.sh                        # アプリが開いたサーバーをローカルネットワークに公開して起動(notes --wifi)
```

Windows のリリースビルドはコンソールウインドウなしで起動し(`windows_subsystem`)、アプリのアイコンが入ります(`build.rs`)。

`NOTES_HOME=/some/dir` を設定すると、アプリ自身のファイルを別の場所に置きます。実際のノートに触れずにビルドを試すときに便利です。既定ではプラットフォームのデータディレクトリ(macOS では `~/Library/Application Support/app.Notes.Notes/`)にあり、`prefs.json`、`vaults/<hash>/`(Vault ごとのキャッシュ)、`server/`(自分で開いたサーバーのデータベースとアップロード)が入っています。

<a name="layout"></a>

### 🗂️ 構成

```
crates/
  note-core/    共有モデル: ブロックからなる Yjs ドキュメントとしてのページ本文(doc/)、
                リッチテキスト、Markdown の入出力、分数による並び順キー、アクセス規則(tree.rs)、
                書き出し、取り込み(import/)、Vault の配置とサイドカー(vault.rs)、
                カレンダー・健康・グラフの規則、API の型(api.rs)
  note-server/  Axum + SQLite: アカウント、ワークスペース、ページ、共有、WebSocket による
                リアルタイム同期、検索(FTS5 trigram)、ファイル、書き出し・取り込み、カレンダー、健康、
                Vault の管理(vault/)
  note-app/     egui デスクトップアプリ: 通信(net.rs)、状態と操作(app.rs)、
                ブロックエディター(editor/)、画面(ui/)、Claude・Gemini への質問(ai.rs)、
                添付ファイルを別のプログラムで開く(open_with.rs)
scripts/
  bundle-macos.sh   Notes.app(アイコンはアプリ自身が描画)と note-server をビルド
  wifi.sh           アプリが開いたサーバーをローカルネットワークに公開して起動
```

<a name="how-it-works"></a>

### ⚙️ 仕組み

- **アプリ 1 つと、常にサーバー 1 つ。** アプリは常に HTTP と WebSocket で note-server と通信します。Vault を使うときや自分でサーバーを開くときはアプリのプロセス内でサーバーを起動し(`127.0.0.1`、ネットワーク共有がオンならすべてのインターフェース)、それ以外ではリモートのサーバーに接続します。
- **ページ本文**は Yjs ドキュメント([yrs](https://github.com/y-crdt/y-crdt))です。すべてのブロックはブロック id をキーとする 1 つのマップに入り、各ブロックは種類、親、分数の並び順キー、テキスト(書式属性がそのままマークになる `Y.Text`)、プロパティを持ちます。ブロックを移動しても親とキーが書き換わるだけなので、同時に起きた移動と編集がどちらも残ります。
- **リアルタイム同期。** セッションごとに WebSocket を 1 本使います。ページを購読するときに状態ベクトルを交換し、互いに足りない部分だけを送ります。その後の編集は Yjs の更新として中継されます。サーバーは開かれているページをメモリに保持して 1 秒ごとに保存し、そこから検索用テキストと `[[リンク]]` の行を作ります。同じソケットで届く変更通知("pages changed"、"calendar changed"…)がサイドバーと画面を最新に保ちます。オフラインでの編集は接続が戻ると送信されます。
- **アクセス権。** 誰がどのページを閲覧・編集・共有できるかの規則は `note_core::tree` にあります。サーバーはすべてのリクエストと購読にこの規則を適用し、共有が変わると開かれているページをすぐに再確認します。
- **AI**(`note-app/src/ai.rs`)は note-server を通さず、アプリから直接プロバイダを呼びます。Claude は Messages API を HTTP で呼び(Rust には公式 SDK がありません)、Sonnet のリクエストは `fallbacks: "default"` を使うので、安全機能が断ったリクエストには Anthropic が勧める代替モデルが答えます。Gemini は `generateContent` を呼びます。キーは環境変数か `.env` ファイル(アプリのデータフォルダ、作業フォルダ、実行ファイルのフォルダとその上のフォルダ)から読みます。`ANTHROPIC_BASE_URL` と `GEMINI_BASE_URL` で呼び先を変えられ、`tests/ai_screens.rs` は代わりのサーバーを使います。使用量と設定はアプリの環境設定に残りますが、キーは残りません。
- **添付ファイルを開く**(`note-app/src/open_with.rs`、**Settings → Files**): ページの PDF、スプレッドシート、スライドは PdfCraft、GridCraft、DeckCraft で開きます。プログラムは Settings で選んだもの、または Notes が Notes フォルダの `programs/`(実行ファイルの隣、ビルドなら `target/` の上のプロジェクト。`NOTES_PROGRAMS` で変更可)にダウンロードしたものです。ダウンロードは最新リリースの Windows portable zip を `SHA256SUMS.txt` で確かめ、古いコピーの隣に展開してから入れ替えます(`tests/open_files.rs` は `NOTES_RELEASES_URL` で代役のサーバーを使います)。ほかの OS ではリリースページが開きます。アプリはファイルを `<NOTES_HOME>/open/<id>/` にダウンロードしてそのプログラムで開き、コピーを見守って、保存が落ち着いたら `PUT /api/assets/{id}` で送り返します。このリクエストはファイルの id と名前を保ち、そのページの編集権限が必要です。Vault では Vault のファイルそのものが書き換わります。
- **Notion のデータベース**は、データベースの `_all.csv`(すべての行)から作る `.xlsx` ファイル(`note_core::import::xlsx`: シート 1 枚、見出し行は太字で固定、数値は数値のまま、行ページへのリンクは名前に)と、サブページになる行ページになります。
- **ギャラリー**(`note-app/src/ui/gallery.rs`): アプリは Notes フォルダの `GALLERY/`(`programs/` と同じ場所、`NOTES_GALLERY` で変更可)とその中のフォルダを、画面を開いたときと開いている間 2 秒ごとに UI スレッドの外で読みます。写真は拡張子で、動画は `note_core::api::is_video_name` で判断します。見えているタイルだけを描くのでその写真だけを読み、変わったファイルは読み直します。動画はシステムの既定のアプリで開きます。名前の変更(`gallery::rename`)は拡張子を残したまま同じフォルダでファイル名を変え、ファイルが隠れる名前(先頭がドット)、Windows が許さない文字を含む名前、ほかのファイルと重なる名前は受け付けません。名前の変更より前に始まったフォルダの読み込み結果は捨てます。サーバーは使いません。
- **取り込み**(`note_core::import`)は、アップロードされたファイルをデータベースに触れずに計画(ページ、添付ファイル、予定、健康記録、警告)に変換します。その後サーバー(`import_api.rs`)が計画を 1 つのトランザクションで書き込み、すでにある予定と健康記録は飛ばします。

<a name="vault-internals"></a>

### 📁 Vault

`Config::for_vault(フォルダ, キャッシュ)` で起動したサーバーは、唯一のワークスペースをそのフォルダに置きます(`note-server/src/vault/`、配置とサイドカーの型は `note_core::vault`)。

- **データベースはキャッシュです。** アプリの `vaults/<hash>/` にあり、削除しても構いません。Vault を読み直します。ユーザーとワークスペースは 1 つずつで、初回に作られます。アプリは `vault::local_token` でセッションを受け取るので、サインイン画面はありません。
- **読み込み**(`ingest.rs`): Vault の Markdown ファイルを Vault モードの `plan_import` で読みます(`.md` ファイルだけがページでファイル名がタイトル、フォルダもページ、`名前/名前.md` はそのフォルダのノート)。ページはパスで、名前が変わった場合は内容で id を探します。ハッシュがサイドカーと同じファイルはキャッシュと一致しており、変わったファイルは `vault::merge` で統合します。Markdown が変わっていない最上位ブロックは、色、トグル、id までそのまま残ります。消えたファイルのページはゴミ箱に入ります。`Calendar.md` と `Health/*.md` は元の予定・記録と 1 行ずつ対応付けて、色と id を保ちます。
- **書き込み**(`write.rs`): 変更通知と本文の保存のたびにページを配置し(`vault::layout`: ファイル名がタイトルに合う限りそのファイルを使い続ける)、書き出しのリンク変換でレンダリングし、最後に読み書きしたときに記録したレンダリングと違うときだけ書きます。そのため、ほかのアプリで書いた文章はそのまま残ります。移動はファイル名の変更、ゴミ箱は `.trash/` で、書き込みは一時ファイルを経由して名前を変えることで行います。
- **サイドカー**(`.notes/`)には、ページごとの正確なブロック、アイコン、位置、ファイルのハッシュ(`pages/<id>.json`)と、カレンダー、健康記録、食品、ワークスペースの設定があります。新しいキャッシュはここから正確に作り直され、ほかのコンピューターが書いたサイドカーも反映されます。
- **監視:** `notify` のウォッチャー(macOS では FSEvents)と 30 秒ごとの確認が読み込みを始めます。Vault 自身が書いたファイルは記録した状態で見分けます。

<a name="server"></a>

### 🖥️ サーバーの運用

```bash
cargo run --release -p note-server -- --bind 0.0.0.0:7878 --data /var/lib/notes
# または scripts/bundle-macos.sh が作る実行ファイル: target/release/bundle/note-server
```

| オプション | 環境変数 | 既定値 | 意味 |
|---|---|---|---|
| `--bind` | `NOTES_BIND` | `127.0.0.1:7878` | 待ち受けるアドレス |
| `--data` | `NOTES_DATA` | `data` | `notes.sqlite3` と `assets/` を置くフォルダ |
| `--closed-signup` | `NOTES_CLOSED_SIGNUP=1` | オフ | 許可リストのメールアドレス(と最初のアカウント)だけが登録可能 |
| `--name` | `NOTES_NAME` | `Notes` | サインイン画面に表示される名前 |

HTTPS で公開するには、Caddy などのリバースプロキシの後ろに置きます。アプリは `https://` のアドレスを受け付け、リアルタイム更新には `wss://` を使います。ログは `RUST_LOG` に従います(既定値 `note_server=info`)。

管理コマンドはデータフォルダに対して実行します。

```bash
note-server allow add someone@example.com --data /var/lib/notes   # 許可リストに追加(有効になる)
note-server allow list --data /var/lib/notes
note-server reset-password someone@example.com 'new password' --data /var/lib/notes
```

<a name="tests"></a>

### 🧪 テスト

```bash
cargo test --workspace                     # すべて: コアの規則、サーバー API、アプリの操作
cargo clippy --workspace --all-targets     # 警告ゼロを維持
cargo test -p note-server --test vault     # Vault: ファイルの書き込み、外部での変更、キャッシュの再構築
cargo test -p note-app --test screens      # スクリーンショットも保存するヘッドレスのシナリオ
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test vault_screens    # …好きなフォルダに保存
cargo test -p note-app --release --test perf -- --nocapture             # 1,500 ブロックのページのフレーム時間
```

- **note-core:** コードと同じ場所にある単体テスト(Markdown の往復変換、並び順キー、アクセス規則、取り込みのパーサー、Vault の配置と統合)。
- **note-server**(`tests/`): 一時データベースや Vault で起動した実際のサーバーに対して HTTP・WebSocket API をテストします。
- **note-app**(`tests/`): [egui_kittest](https://crates.io/crates/egui_kittest) で実際のアプリを画面なしで動かします。2 人が 1 つのページを編集する場合、オフラインへの切り替え、編集中のサーバー再起動、Vault を作ってほかのアプリが編集し、開き直す流れも含みます。`*_screens` テストは `target/tmp/` の下に PNG を保存します。

<a name="limitations"></a>

### ⚠️ 既知の制限

- ほかのアプリと Notes で同じページを同時に編集すると、変わったブロックはほかのアプリの内容が残ります。
- Vault のノートが変わるたびにすべての Markdown ファイルを読み直すため、ノートが数千を超える Vault では遅くなります。
- Vault では `.md` ファイルだけがページで、それ以外のファイルは添付ファイルです。Obsidian 自身のデータ(キャンバス、プラグインの設定)はそのままにし、表示しません。
- サーバーのセッションは期限切れになりません。アカウントはメールアドレスとパスワードのみです(OAuth、パスキー、ワンタイムコードはありません)。
- 数式ブロックは KaTeX ではなくアプリ独自の LaTeX レイアウト(`crates/note-app/src/editor/math.rs`)で組版され、記号にはシステムの数式フォント(Cambria Math、STIX Two Math または DejaVu Sans)を使います。文中の数式は Unicode で表示されます。egui はカラー絵文字を描けないため、絵文字には単色の [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) フォント(SIL Open Font License、`crates/note-app/assets/fonts/`)を使います。
- サーバーのプロフィール画像はサインインしているすべてのユーザーが見られます。
- サーバーが知らないページの下にページを移動すると、404 ではなく 403 が返ります。
- カレンダーの予定をドラッグすると日付だけが変わり、時刻は変わりません。
- 同じページを再度取り込むと重複します。
- デスクトップ専用です。招待リンクと共有ページのリンクは、アプリでの開き方を説明する短い Web ページを開きます。
