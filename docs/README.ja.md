<div align="center">

<img src="images/icon.png" width="96" alt="Notes icon">

# Notes

**ページ、カレンダー、健康記録をひとつの Mac アプリで。データは自分のコンピューターに。**

🌐 [English](README.en.md) · [한국어](README.ko.md) · **日本語**

![macOS 11+](https://img.shields.io/badge/macOS-11%2B-111?logo=apple&logoColor=white) ![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-b7410e?logo=rust&logoColor=white)

[← プロジェクトのトップへ](../README.md)

</div>

ページの中にページを作れるノートアプリです。ブロック単位で書き、カレンダー、健康記録、ページのつながりを表すグラフも使えます。複数の人が同じページを同時に編集できます。データはすべて自分のコンピューターか、自分で運用するサーバーにだけ保存され、どの企業のアカウントも必要ありません。

Rust だけで作られた Mac 用デスクトップアプリで、アプリ 1 つと、必要なら小さなサーバー 1 つで動きます。

| 👤 利用者 | 🛠️ 開発者 |
|---|---|
| [インストール](#install) · [初回起動](#first-launch) · [基本的な使い方](#everyday) · [共同作業](#together) · [取り込み](#import) · [バックアップ](#backup) · [ショートカット](#shortcuts) | [ビルドと実行](#build) · [構成](#layout) · [仕組み](#how-it-works) · [サーバーの運用](#server) · [テスト](#tests) · [既知の制限](#limitations) |

> アプリの画面のメニューとボタンは英語で表示されます。この文書では画面に表示される英語名を**太字**で書き、必要に応じて意味を括弧内に添えています。

---

<a name="users"></a>
## 利用者向け: Notes の使い方

<a name="features"></a>

### ✨ できること

- **ページに書く。** 本文、見出し、リスト、ToDo リスト、トグル、引用、コールアウト、コード、表、数式、画像、ファイルを入れられます。`/` を入力すると、追加できるブロックがすべてメニューに表示されます。
- **ページをツリーで整理する。** ページの中にページを入れ、サイドバーでドラッグして並べ替え、絵文字やアイコンを付け、お気に入りに追加できます。削除したページはまずゴミ箱(**Trash**)に入ります。
- **ページをつなぐ。** `[[` と入力すると別のページにリンクできます。各ページにはそのページへリンクしているページの一覧が表示され、**Graph**(グラフ)ではすべてのつながりを地図のように見られます。
- **検索。** ⌘K でページのタイトルと本文を検索します。日本語や韓国語も文字の一部だけで見つかります。
- **共同作業。** ワークスペースに人を招待したり、1 つのページだけをメールアドレスで閲覧者または編集者として共有したりできます。入力中のお互いの変更とカーソルがすぐに見えます。
- **カレンダー。** 月表示と週表示で予定を追加し、ページと結び付け、別の日にドラッグで移動できます。日ごとにデイリーノートを書けます。
- **健康記録。** 睡眠、食事、運動を記録し、7 日・30 日のグラフで見られます。食事は韓国語と英語で検索できる食品リストから選びます。
- **ノートの取り込みと書き出し。** Notion、Obsidian、Markdown、HTML、CSV、カレンダー(`.ics`)ファイルを取り込めます。ページやワークスペース全体を Markdown で書き出せます。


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

まだダウンロードできるインストーラーがないため、Mac で一度ビルドする必要があります。約 10 分かかり、ほとんどは待ち時間です。macOS 11 以降が必要です。

1. **ターミナル**を開きます(⌘Space を押して *ターミナル* または *Terminal* と入力し、Return)。
2. Apple の開発者ツールをインストールします。次の行を貼り付けて Return を押し、表示されたウインドウで**インストール**をクリックします。
   ```bash
   xcode-select --install
   ```
   (すでにインストール済みと表示されたら次へ進みます。)
3. Notes を作っている言語、Rust をインストールします。次の行を貼り付けて Return を押し、質問が出たらもう一度 Return を押します。
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
   終わったらターミナルを閉じて、もう一度開きます。
4. Notes をダウンロードしてビルドします。
   ```bash
   git clone https://github.com/4kwang17/note.git
   cd note
   scripts/bundle-macos.sh
   open target/release/bundle
   ```
5. Finder のウインドウに **Notes.app** が表示されます。これを**アプリケーション**フォルダにドラッグし、そこから開きます。

あとで更新するには、ターミナルで `cd note && git pull && scripts/bundle-macos.sh` を実行し、新しい Notes.app で古いものを上書きします。

<a name="first-launch"></a>

### 🚀 初回起動

Notes はノートをどこに置くかを尋ねます。

- **Use on this computer**(このコンピューターで使う): 1 人で使う場合や、自分の Mac をほかの人のためのサーバーにする場合に選びます。この Mac にだけ保存されるアカウント(名前、メールアドレス、パスワード)を作ります。
- **Connect to a server**(サーバーに接続): 誰かに招待された場合に選びます。受け取った招待リンクかアドレス(例: `http://192.168.0.10:7878`)を貼り付けて、登録またはサインインします。

<a name="everyday"></a>

### ✍️ 基本的な使い方

- **新しいページ:** ⌘N、またはサイドバーの **New page**。
- **ブロックの追加:** `/` を入力して選ぶか、入力しながら記法を使います。`# ` で見出し、`- ` でリスト、`[] ` で ToDo、`> ` で引用です。
- **文字の書式:** 文字を選択するとツールバーが表示されます。⌘B(太字)、⌘I(斜体)、⌘U(下線)、⌘K(リンク)も使えます。
- **ブロックの移動:** ブロック左側のハンドルをドラッグするか、⇧⌘↑ / ⇧⌘↓ を押します。
- **取り消し:** ⌘Z は、ほかの人が同時に編集していても自分の変更だけを取り消します。
- **デイリーノート:** **Calendar**(カレンダー)で日付をクリックし、**Create daily note** をクリックします。
- **文字の大きさ:** ⌘+ / ⌘−、または Settings(設定)→ General。

すべてのショートカットは下の[キーボードショートカット](#shortcuts)にあります。

<a name="together"></a>

### 🤝 ほかの人と使う

方法は 2 つあります。

- **自分の Mac で(同じ Wi-Fi やオフィスのネットワーク)。**
  1. **Settings → Server** で *Let other devices on your network join*(ネットワーク上のほかの端末の参加を許可)をオンにし、Notes を終了してから開き直します。
  2. **Settings → Invites** で招待リンクを作って送ります。
  3. 相手は Notes を開いて **Connect to a server** を選び、リンクを貼り付けます。

  相手が接続するには、自分の Mac の電源が入っていて Notes が起動している必要があります。

  **ショートカット:** Notes を自分でビルドした場合、手順 1 はコマンド 1 つで済みます。ターミナルで `note` フォルダに移動して次を実行します。
  ```bash
  scripts/wifi.sh
  ```
  ネットワーク共有をオンにして Notes を起動し、相手が入力するアドレス(例: `http://192.168.0.10:7878`)を表示します。共有は **Settings → Server** でオフに戻せます。
- **常に動いているサーバーで。** 技術に詳しい人がサーバーを用意し([サーバーの運用](#server)を参照)、全員がそのアドレスに接続します。

1 つのページだけを共有するには、そのページを開いて **Share**(共有)をクリックし、相手のメールアドレスを入力します。相手が同じサーバーにそのメールアドレスでサインインすると、*Shared with me*(共有されたページ)にページが表示されます。ページを共有すると、その中のサブページも共有されます。

<a name="import"></a>

### 📦 ノートの取り込み

ワークスペースメニュー(サイドバーの一番上)か **Settings → General** から **Import…**(取り込み)を開くか、ファイルやフォルダをウインドウにドロップします。実際に追加する前に、見つかった内容が表示されます。

| 取り込み元 | 選ぶもの |
|---|---|
| Notion | Notion から書き出した `.zip`(Notion の設定 → エクスポート、*Markdown & CSV* または *HTML*) |
| Obsidian やノートのフォルダ | Vault またはフォルダ |
| Markdown、テキスト、HTML ファイル | それらのファイル、またはまとめた `.zip` |
| スプレッドシート | `.csv` ファイル(韓国語版 Excel で保存したファイルも可) |
| Google、Apple、Outlook のカレンダー | 書き出した `.ics` ファイル |
| Notes | ワークスペースを書き出した `.zip` |

取り込んだページを既存のページの中に入れるには、そのページの ⋯ メニューで **Import into this page…** を選びます。

- 同じページを 2 回取り込むと、コピーが 2 つできます。すでにあるカレンダーの予定と健康記録は、もう一度追加されることはありません。
- 10 MB を超えるファイルは除外され、1 回の取り込みは合計 100 MB までです。

<p align="center"><img src="images/import.png" width="640" alt=""></p>

<a name="backup"></a>

### 💾 バックアップ

- **書き出し:** Settings → General → **Export workspace** で、すべてのページ、ファイル、予定、健康記録が 1 つの `.zip` に保存されます。このファイルは、あとでこの Mac やほかのコンピューターで取り込み直せます。
- **データフォルダ:** *Use on this computer* を使っている場合、データはすべて `~/Library/Application Support/app.Notes.Notes/` にあります。Notes を終了してこのフォルダをコピーすればバックアップになります。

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
| ⌘+ / ⌘− | 文字を大きく / 小さく |

</details>

<a name="good-to-know"></a>

### 💡 知っておくとよいこと

- アカウントはメールアドレスとパスワードで作ります。Google でのサインインやメールの確認コードはありません。
- ほかの人のサーバーでパスワードを忘れた場合は、そのサーバーを運用している人がリセットできます。
- 絵文字は単色で表示され、数式は組版された数式ではなく読みやすい文字(`E = mc²`)で表示されます。
- スマートフォン版や Web 版はなく、全員が Mac アプリを使います。

---

<a name="developers"></a>
## 開発者向け: ビルド、実行、変更

<a name="requirements"></a>

### 🧰 必要なもの

- Rust 1.88 以降(edition 2024)。
- `scripts/bundle-macos.sh` は macOS 専用です。アプリは素の [eframe](https://github.com/emilk/egui) なので Linux や Windows でもビルドできる可能性がありますが、テストしているのは macOS だけです。

<a name="build"></a>

### ▶️ ビルドと実行

```bash
cargo run --release -p note-app        # デスクトップアプリ(実行ファイル名: notes)
cargo run --release -p note-server     # 単体のサーバー
scripts/bundle-macos.sh                # target/release/bundle/Notes.app と note-server
scripts/wifi.sh                        # ローカルネットワーク共有をオンにしてアプリを起動(notes --wifi)
```

`NOTES_HOME=/some/dir` を設定すると、アプリの設定と内蔵サーバーのデータを別の場所に置きます。実際のノートに触れずにビルドを試すときに便利です。既定ではプラットフォームのデータディレクトリ(macOS では `~/Library/Application Support/app.Notes.Notes/`)にあり、`prefs.json`、`server/notes.sqlite3`、`server/assets/` が入っています。

<a name="layout"></a>

### 🗂️ 構成

```
crates/
  note-core/    共有モデル: ブロックからなる Yjs ドキュメントとしてのページ本文(doc/)、
                リッチテキスト、Markdown の入出力、分数による並び順キー、アクセス規則(tree.rs)、
                書き出し、取り込み(import/)、カレンダー・健康・グラフの規則、API の型(api.rs)
  note-server/  Axum + SQLite: アカウント、ワークスペース、ページ、共有、WebSocket による
                リアルタイム同期、検索(FTS5 trigram)、ファイル、書き出し・取り込み、カレンダー、健康
  note-app/     egui デスクトップアプリ: 通信(net.rs)、状態と操作(app.rs)、
                ブロックエディター(editor/)、画面(ui/)
scripts/
  bundle-macos.sh   Notes.app(アイコンはアプリ自身が描画)と note-server をビルド
```

<a name="how-it-works"></a>

### ⚙️ 仕組み

- **アプリ 1 つと、必要ならサーバー 1 つ。** アプリは常に HTTP と WebSocket で note-server と通信します。*Use on this computer* ではアプリのプロセス内で `127.0.0.1`(ネットワーク共有がオンならすべてのインターフェース)にサーバーを起動し、それ以外ではリモートのサーバーに接続します。
- **ページ本文**は Yjs ドキュメント([yrs](https://github.com/y-crdt/y-crdt))です。すべてのブロックはブロック id をキーとする 1 つのマップに入り、各ブロックは種類、親、分数の並び順キー、テキスト(書式属性がそのままマークになる `Y.Text`)、プロパティを持ちます。ブロックを移動しても親とキーが書き換わるだけなので、同時に起きた移動と編集がどちらも残ります。
- **リアルタイム同期。** セッションごとに WebSocket を 1 本使います。ページを購読するときに状態ベクトルを交換し、互いに足りない部分だけを送ります。その後の編集は Yjs の更新として中継されます。サーバーは開かれているページをメモリに保持して 1 秒ごとに保存し、そこから検索用テキストと `[[リンク]]` の行を作ります。同じソケットで届く変更通知("pages changed"、"calendar changed"…)がサイドバーと画面を最新に保ちます。オフラインでの編集は接続が戻ると送信されます。
- **アクセス権。** 誰がどのページを閲覧・編集・共有できるかの規則は `note_core::tree` にあります。サーバーはすべてのリクエストと購読にこの規則を適用し、共有が変わると開かれているページをすぐに再確認します。
- **取り込み**(`note_core::import`)は、アップロードされたファイルをデータベースに触れずに計画(ページ、添付ファイル、予定、健康記録、警告)に変換します。その後サーバー(`import_api.rs`)が計画を 1 つのトランザクションで書き込み、すでにある予定と健康記録は飛ばします。Notion、Obsidian、Markdown、HTML、CSV/TSV、`.ics`(RRULE の繰り返しとタイムゾーンを含む)、自前の書き出し形式に対応しています。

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
cargo test -p note-app --test screens      # スクリーンショットも保存するヘッドレスのシナリオ
NOTES_SCREENS=/tmp/shots cargo test -p note-app --test import_screens   # …好きなフォルダに保存
cargo test -p note-app --release --test perf -- --nocapture             # 1,500 ブロックのページのフレーム時間
```

- **note-core:** コードと同じ場所にある単体テスト(Markdown の往復変換、並び順キー、アクセス規則、取り込みのパーサー)。
- **note-server**(`tests/`): 一時データベースで起動した実際のサーバーに対して HTTP・WebSocket API をテストします。
- **note-app**(`tests/`): [egui_kittest](https://crates.io/crates/egui_kittest) で実際のアプリを画面なしで動かします。2 人が 1 つのページを編集する場合、オフラインへの切り替え、編集中のサーバー再起動も含みます。`*_screens` テストは `target/tmp/` の下に PNG を保存します。

<a name="limitations"></a>

### ⚠️ 既知の制限

- セッションは期限切れになりません。
- アカウントはメールアドレスとパスワードのみです(OAuth、パスキー、ワンタイムコードはありません)。
- 数式は KaTeX ではなく Unicode で表示されます。egui はカラー絵文字を描けないため、絵文字には単色の [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) フォント(SIL Open Font License、`crates/note-app/assets/fonts/`)を使います。
- プロフィール画像はサインインしているすべてのユーザーが見られます。
- サーバーが知らないページの下にページを移動すると、404 ではなく 403 が返ります。
- カレンダーの予定をドラッグすると日付だけが変わり、時刻は変わりません。
- 同じページを再度取り込むと重複します。
- デスクトップ専用です。招待リンクと共有ページのリンクは、アプリでの開き方を説明する短い Web ページを開きます。
