# tell を Rust + Slint で作り直し、macOS と Windows に同時に出す

- 作成日: 2026-12-02
- ステータス: ドラフト

## 概要

Electron + React で作った tell を、Rust と Slint で作り直す。画面は macOS と Windows で共通にし、
両方を同じリリースで出す。**今の機能をそのまま移す**ことを目的とし、移植の間は機能を足さない。
既存ユーザーの設定（GitHub アカウント・PAT・監視リポジトリ・表示設定）を引き継ぐ（Electron 版から
アプリ内アップデートで移すブリッジは、移行する利用者がいないので行わない。#209）。Rust 版の自動更新は
Velopack で行う。

あわせて、ボード「Tell」の Backlog に残っている Issue（13 件）を Rust + Slint を前提にした内容に
書き換える。移植（パート A）が終わったら、書き換えた Issue を進める（パート B）。パート A の作りは、
パート B を進めやすい形にしておく。

## 背景・前提（コンテキスト）

- tell は、登録した GitHub リポジトリから Open な PR を集めて一覧表示するデスクトップアプリ。
  Electron 34 + React 18 + MUI 7 + TanStack Router + zustand + electron-store 11 +
  electron-updater 6 で作られている（v0.2.2、ソースは約 8,700 行）。
- 処理は main プロセス（`src/main/`）にあり、renderer は IPC（`window.api.*`）を呼ぶ表示層。
  `src/preload/index.ts` の API の一覧が、そのまま「移す処理の一覧」になる。
- 設定は electron-store の `config.json` に**平文**で保存している（PAT を含む）。場所は
  macOS が `~/Library/Application Support/tell/config.json`、Windows が `%APPDATA%\tell\config.json`。
  - `settings.github.accounts[]`: `id`(UUID) / `login` / `name` / `htmlUrl` / `avatarUrl` /
    `personalAccessToken` / `expiredAt` / `owners[]`（`login` / `htmlUrl` / `avatarUrl` /
    `repositories[]`（`name` / `htmlUrl`））
  - `settings.theme.mode`: `light` | `dark` | `system`
  - `settings.pullRequests`: `sortBy`（`createdAt` | `updatedAt` | `author`）/ `sortOrder` /
    `reloadInterval`（1 | 3 | 5 | 10 | 15 分）
  - `window`: 位置・サイズ・最大化・フルスクリーン・ディスプレイ
- 配布は GitHub Releases。macOS は Developer ID 署名・公証済みの Universal DMG と、electron-updater 用の
  ZIP + `latest-mac.yml`。Windows は NSIS のインストーラー（未署名）と `latest.yml`。リリースは
  `prepare-release.yml` → リリース PR のマージ → `release.yml`（ドラフト作成 → ビルド・検証 →
  アップロード → 公開）の流れ。バージョンの正は `package.json`。成果物の名前は
  `.github/scripts/release-state.mjs` の `releaseAssets` で決め、テストで照合している。
- App ID は `net.noncore.tell`。macOS の署名用の Secrets（`CSC_LINK` / `CSC_KEY_PASSWORD` /
  `APPLE_ID` / `APPLE_APP_SPECIFIC_PASSWORD` / `APPLE_TEAM_ID`）は設定済み。
- 分岐や状態遷移を含むロジックにはテストを付ける（`docs/rules/testing.md`）。CI の編集は
  `docs/rules/ci-workflow.md` に従う。PR で動く CI は今は無い（workflow はリリース用の 2 本だけ）。
- ボード「Tell」の Backlog には 13 件の Open な Issue があり、どれも Electron 版を前提に書かれている。
  - 配布: #180〜#184（Mac App Store と LP）、#76（Windows のコード署名）
  - 見た目・基盤: #189（新アイコン）、#208（Drizzle 時代の型 import とドキュメントの整理）
  - 機能: #179（Draft の PR の表示）、#132（英語 / 日本語の切り替え）、#159（AI の API トークンの保存）、
    #160（取得した PR の保存）、#161（AI による PR の優先度・緊急度の判定）
- `docs/CONTEXT.md`・`docs/PLAN.md` は無いため、README / CONTRIBUTING / コード / 既存のプランから
  文脈を補い、標準の書式で書いている。

## 移植する機能の一覧（現行の仕様）

コードを読んで洗い出した、移植後も同じ動きにする機能。受け入れの確認にも使う。

### PR 一覧（ホーム）

- 登録した全リポジトリの Open な PR を、**アカウントごとに 1 回の GraphQL リクエスト**で取得する
  （リポジトリごとに `repo_{n}` のエイリアスを付ける。PR は 1 リポジトリにつき更新が新しい順で最大
  100 件。assignees・reviewRequests は 10 件、reviews は 100 件、最新コミットの statusCheckRollup の
  contexts は 50 件まで）。
- 認証エラーは全アカウントの結果がそろってから返し、それ以外のエラーはそのアカウントを空にして続ける。
- レビュアーの集約: レビュー依頼（ユーザー / チーム）を `pending` で入れ、実際のレビューで
  `approved` > `changes_requested` > `commented` / `dismissed` の優先度で上書きする。本文のある
  レビューの数をコメント数として数える。PR の作者自身はレビュアーとして表示しない。
- チェックの集約: CheckRun と StatusContext を同じ形にそろえる。rollup の状態の対応
  （SUCCESS / FAILURE / PENDING / EXPECTED / ERROR）も今と同じにする。
- 表示: オーナー / リポジトリごとのグループ → **スタックした PR のツリー**（target ブランチが同じ
  リポジトリの他の PR の source ブランチなら子にする。入力順を保ち、循環を避け、インデントは 5 段まで）。
- PR カード: `#番号 タイトル`（リンク）、URL のコピー、source → target ブランチ、チェックごとの
  アイコンと名前、作成・更新の相対時刻。更新時刻の色は、1 時間以内 = success、1 日以内 = warning、
  3 日以内 = error、それより古い = critical。ほかに作成者、assignees、レビュアーごとの状態アイコンと
  コメント数。アバターと名前は GitHub のページへのリンク。
- ツールバー: 「Only my PRs」（自分が作成者 / assignee / レビュアーの PR だけ。既定は ON で、保存
  しない）、並べ替えのキーと順序（保存する）、更新ボタン（更新中はスピナー）、次の自動更新までの
  残り時間のバー、最終更新の相対時刻。
- 自動更新: 1 秒ごとに数え、設定の間隔に達したら取得し直す。手動で更新したら数え直す。
- 状態の表示: 初回の読み込み中、「No pull requests」、リポジトリが未登録のときの案内
  （GitHub 設定へのボタン付き）、エラーのトースト、認証エラーのときの**トークン更新ダイアログ**
  （アカウントが複数あれば選ぶ。更新したら取得し直す）。

### 設定 > General

- テーマ: Light / Dark / System（System はシステムの外観の変更に追従する）。説明文も表示する。
- アップデート: 現在のバージョン、状態の文言、ダウンロードの進捗、「Check for updates」、
  「Restart to update」、Release notes へのリンク。

### 設定 > GitHub

- PR の自動更新の間隔（1 / 3 / 5 / 10 / 15 分）。
- PAT でアカウントを登録する（`GET /user` で検証し、GraphQL の応答ヘッダー
  `github-authentication-token-expiration` から有効期限を取る。同じ login は登録できない）。
- アカウントの一覧: アバター、login（リンク）、名前、有効期限、「Update Token」（別アカウントの
  トークンは拒否する）、「Repositories」、削除（確認ダイアログ）。アカウントの下に、登録した
  リポジトリと登録を外す × を並べる。
- リポジトリの選択ダイアログ: オーナー（本人 + `GET /user/orgs`）を選び、リポジトリを名前で絞り込み、
  Add / Remove を切り替える。リポジトリは、本人なら `GET /user/repos?affiliation=owner`、Org なら
  `GET /orgs/{org}/repos` から取る。どちらも `per_page=100` の 1 ページだけ。

### アプリ全体

- サイドバー（Home / Settings、開発ビルドでは Debug）。下にバージョンと、更新の準備ができたら
  「Update」ボタン。
- 更新の準備ができたら「Restart now / Later」のダイアログを出す。Later を選んだ版では出さず、
  終了時に入れる。確認は起動の 10 秒後と 6 時間ごと。開発ビルドとローカルビルドでは更新しない
  （理由を設定画面に出す）。
- ウィンドウの位置・サイズ・最大化・フルスクリーンを覚え、ディスプレイの構成が変わっても画面内に
  戻す。最小サイズは 900×780。
- macOS のメニュー: About / Quit と Edit（Undo / Redo / Cut / Copy / Paste / Select All）。
- リンクは既定のブラウザで開く。
- GitHub API のログ（レート制限の残りが 10% を切ったら warn、403 / エラーは error）をファイルに
  出す（10 MB で切り替え）。レート制限のエラーには解除時刻を入れて表示する。
- 開発ビルドだけの Debug Store ビューア（設定を JSON で表示 / 設定ファイルを開く。Cmd/Ctrl+Shift+D
  でも開く）。

## 要件

- 上の「移植する機能の一覧」をすべて、Rust + Slint のアプリとして macOS と Windows で実現する。
  画面は両 OS で共通にし、文言は今と同じ英語にする。
- macOS と Windows を同じリリースで出す。Electron 版は、このリリースで役目を終える。
- Electron 版の設定（アカウント・PAT・リポジトリ・テーマ・並べ替え・更新間隔）を初回起動時に
  自動で取り込む（macOS / Windows の両方）。
- ~~Electron 版の利用者（v0.2.0 以降。macOS は `/Applications` で使っている人）が、アプリ内
  アップデートで新しい版に移れる。~~ → 移行する利用者がいないので行わない（#209）。
- 以後の自動更新は Velopack で行い、更新の動き（確認のタイミング、裏でのダウンロード、
  Restart now / Later、終了時の適用）と画面は今と同じにする。
- リリースの手順（Prepare Release → リリース PR → Release workflow）は変えない。
- Backlog の Open な Issue をすべて、Rust + Slint を前提に「書き換える / 閉じる」のどちらかに
  振り分け、依存関係を付け直す（パート B）。
- パート A（移植）では機能を足さない。Backlog の機能（#179 / #132 / #159 / #160 / #161）と
  Mac App Store 配布（#180〜#184）は、パート A のあとに行う。
- スコープ外: Linux 版、OS 標準の部品で作る画面、ページングの対応（リポジトリが 100 件を超える
  場合など、今の制約もそのまま移す）。

## 確定した論点

### ユーザー確認で決まった事項

- **macOS と Windows の両方を作り直す。画面は OS 標準でなくてよく、両 OS で共通にする**:
  Electron を外すことが目的で、OS 標準の見た目は求めない。
- **言語は Rust、UI は Slint**: 画面を宣言的な `.slint` で書き、処理を Rust で書くので、両者が
  はっきり分かれる。入力欄・セレクト・チェックボックス・リスト・進捗バーなどの部品が揃っていて、
  ライト / ダークにも対応している。Tauri（今の React の画面を WebView で使う）は採らない。
- **自動更新は Velopack**: Rust のライブラリから、確認 → 進捗付きのダウンロード → 再起動して適用 /
  終了後に適用、をプログラムで操作できる。そのため今の更新の画面と動きをそのまま作れる。
  差分更新もあり、macOS と Windows の両方に対応している。
- **取得した PR の保存（#160）は SQLite を rusqlite で使う**: 履歴を残せ、#161 でも使える。
  SQLite はアプリに組み込む（`bundled`）。
- **言語の切り替え（#132）は Slint の翻訳の仕組み**（`@tr()`、gettext の `.po` をアプリに組み込み、
  `select_bundled_translation` で実行中に切り替える）を使い、設定画面で言語を選べるようにする。

### 調査で確定した事項

- **リポジトリの構成**: 同じリポジトリのルートに Cargo の workspace を置く。移植の間は Electron の
  コード（`src/`・`package.json`）と並べておき、切り替えのリリースで Electron のコードを消す。
  （注記: Electron 版を使っている人がいないため、人の判断で順番を変え、切り替えのリリース（#222）の
  前に #223 で消した。）
  - `crates/tell-core`: UI にも通信にも依存しない純粋なロジック。モデル、GraphQL の応答の変換、
    レビュアー・チェックの集約、PR ツリー、絞り込み・並べ替え・グループ化、更新時刻の色、
    相対時刻の文言、更新の状態遷移（`update-state.ts` の移植）、Electron の設定の解釈。
    `cargo test` で今の `pull-request-tree.test.ts` と `update-state.test.ts` のケースをすべて移す。
  - `crates/tell-app`: 実行ファイル。`ui/`（`.slint`）、GitHub の API クライアント（reqwest）、
    設定と PAT の保存、ログ、Velopack、画面とのつなぎ込み。
- **非同期の処理**: Slint のイベントループはメインスレッドで動かし、通信は別スレッドの tokio で行う。
  結果は `slint::invoke_from_event_loop` で画面に返す。画面の状態（PR の一覧、読み込み中、更新中、
  最終更新、エラー）は Rust 側のストアで持ち、Slint の global / model に流す。今の zustand の
  `usePullRequests` と同じ役割にする。
- **通信は reqwest（rustls）**: REST 3 本 + GraphQL 2 本。GraphQL のクエリは今の文字列をそのまま使う。
  エラーの対応（401 → 認証エラー、403 のレート制限 / 権限、404、5xx、GraphQL の `errors` と
  `Bad credentials`）は、今の `handleApiError` を型付きの `enum` に移す。今は `[AUTH_FAILED]` という
  文字列で認証エラーを見分けているが、エラーの型で見分けるようにする。
- **文言は Rust で組み立てず、画面側で作る**: エラーやトーストは「種類 + 値」（例:
  `RateLimited { reset_at }`）で画面に渡し、文言は `.slint` の `@tr()` で作る。#132 で翻訳を足すだけで
  済むようにするため。
- **設定の保存先を 3 つに分ける**:
  - PAT は OS の資格情報の保存場所に置く（`keyring` クレート。macOS は Keychain、Windows は
    資格情報マネージャー）。今は平文のファイルに置いているが、移植を機に改める。service は
    `net.noncore.tell.github`、account はアカウントの UUID。保存の部分は GitHub 専用にせず、
    #159 の AI の API キーにも使える形にする。
  - アカウント・オーナー・リポジトリの階層と、テーマ・並べ替え・更新間隔・ウィンドウの状態は、
    PAT を除いて `settings.json`（serde）に保存する。場所は `directories` クレートの設定フォルダ
    （macOS は `~/Library/Application Support/net.noncore.tell/`、Windows は
    `%APPDATA%\noncore\tell\config\` など。実際のパスはステップ 1 で決める）。Electron 版の
    `tell/` フォルダとは分ける。
  - #160 の SQLite も同じフォルダに置く。
- **Electron 版の設定は一度だけ取り込む**: 初回起動時に Electron 版の `config.json` があり、まだ
  取り込んでいなければ読み込み、PAT を資格情報の保存場所へ、残りを `settings.json` へ移す。取り込んだ
  ことを `settings.json` に記録する。元のファイルは消さない。取り込みに失敗したら、やり直せるように
  して画面で知らせる。
- **ウィンドウの状態は自前で保存する**: Slint の `Window` で位置・サイズ・最大化・フルスクリーンを
  読み書きでき、ディスプレイの一覧は winit（Slint の既定のバックエンド）から取れる。そのため
  `window-state-service.ts` の復元の処理（ディスプレイが変わったときに位置を移す、画面外なら中央に
  置く）を `tell-core` に移植し、テストを付ける。Slint から取れないものがあれば、ステップ 0 で
  わかった範囲で減らす。
- **部品の対応**:

  | 今（React / MUI / Electron）                                         | Slint / Rust                                                                                  |
  | -------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
  | サイドバー（Home / Settings）                                        | 自前の `SideBar` コンポーネント（アイコン + ツールチップ）                                    |
  | TanStack Router の画面の切り替え                                     | 画面の enum を持つ global で切り替える                                                        |
  | `TDialog`                                                            | `PopupWindow` / `Dialog` で作るモーダルのコンポーネント                                       |
  | `TSnackbar`（トースト）                                              | 自前の `Toast` コンポーネント（数秒で消える）                                                 |
  | `TSelect` / `TCheckbox` / `TRadioGroup`                              | `ComboBox` / `CheckBox` / 自前の `RadioGroup`                                                 |
  | `TTextField`（パスワード）                                           | `LineEdit`（`input-type: password`）                                                          |
  | `TLinearProgress` / `TCircularProgress`                              | `ProgressIndicator` / `Spinner`                                                               |
  | `TAvatar`                                                            | reqwest で取得し `image` クレートで読み込む。URL ごとにメモリに保存し、丸く切り抜く           |
  | react-icons / MUI アイコン                                           | SVG のアイコンを同梱する                                                                      |
  | MUI のテーマ（success / warning / error / critical / boxBackground） | 自前の `Theme` global（ライト / ダーク）と `Palette.color-scheme`                             |
  | dayjs の `fromNow` / 日時の書式                                      | dayjs の relativeTime と同じ区切りの関数を `tell-core` に作る（テスト付き）                   |
  | `navigator.clipboard`                                                | `arboard`                                                                                     |
  | `shell.openExternal`                                                 | `open` クレート                                                                               |
  | Electron の `Menu`（macOS）                                          | Slint の `MenuBar`（macOS ではシステムのメニューバーに出る）。出ない項目はステップ 0 で調べる |
  | `globalShortcut`（Cmd/Ctrl+Shift+D）                                 | アプリ内のキー入力の処理（開発ビルドのみ）                                                    |
  | electron-log                                                         | `tracing` + `tracing-appender`（今と同じログフォルダ、10 MB で切り替え）                      |
  | electron-store                                                       | `serde_json` + `keyring`                                                                      |
  | electron-updater                                                     | Velopack                                                                                      |

- **画面のコンポーネントの決まりは今と同じ考え方にする**: 画面（`ui/screens/`）は自前の部品
  （`ui/components/`）だけを使い、Slint の標準の部品（`std-widgets`）を直接使わない。今の CLAUDE.md の
  「routes / features は `components/` だけを使う」と同じ狙い。CLAUDE.md をこの形に書き直す。
- **更新しない条件**: 開発ビルド（`debug_assertions`）と、Velopack でインストールされていないとき
  （`cargo run` やローカルの生成物。`UpdateManager::new` が失敗する）は更新しない。今の
  `not-in-applications`（macOS の Squirrel.Mac の制約）は Velopack では要らないので外し、設定画面の
  文言も合わせる。MAS 版（#180）用に `mas` のフィーチャーを用意し、そのときは Velopack を入れない。
- **macOS の配布物**: Velopack の `vpk pack` で、署名・公証済みの `.pkg`（インストール先を
  `/Applications` か `~/Applications` から選べ、入れたあとにアプリが起動する）と、ポータブル版を作る。
  DMG はやめる。`.pkg` の署名には **Developer ID Installer** の証明書が別に必要になる（今の
  `CSC_LINK` は Developer ID Application だけの想定。#211 で `CSC_INSTALLER_LINK` /
  `CSC_INSTALLER_KEY_PASSWORD` に登録した）。アプリは Universal（arm64 + x86_64 を `lipo` で
  まとめる）。
  - Release には `.pkg` とポータブル版（ZIP）の両方を置き、README・LP の案内は `.pkg` を先にする
    （#211 で決めた）。どちらも署名・公証済みで、ポータブル版の `.app` にも公証のチケットが付く。
  - `.pkg` で入れたアプリは root の持ち物になるため、最初の更新で 1 回だけ管理者のパスワードを
    求められる（それ以降は求められない）。ポータブル版を自分で「アプリケーション」へ移したときは
    求められない。#211 で実機で確かめた。
- **Windows の配布物**: `vpk pack` の `Setup.exe` とポータブル版（x64）。インストール先は
  `%LocalAppData%\tell`（今の Electron 版は `%LocalAppData%\Programs\tell`）。署名は今と同じく
  しない（#76 で対応）。
- **更新の置き場所**: Velopack の更新情報（`releases.{channel}.json`）とパッケージ（`.nupkg`）を
  GitHub Release のアセットにして、アプリは `https://github.com/pkshimizu/tell/releases/latest/download/`
  から取る。差分の更新を作るため、CI で前の版のパッケージを取ってから pack する。
  - 取得元は Velopack の HTTP の取得元（`HttpSource`）で、上の `latest/download/` を見る（#211 で
    決めた）。GitHub の API の回数制限を受けないため。差分を使えるのは 1 つ前の版からの更新だけで、
    2 つ以上前の版からは完全なパッケージになる。Pre-release を配る必要が出たら `GithubSource` に替える。
  - `.pkg` で入れた直後の最初の更新は、手元に元のパッケージが無いため完全なパッケージになる。
    2 回目の更新から差分を使う（#211 で実機で確かめた）。
- **バージョンの正は Cargo の workspace に移す**: 切り替えのリリースで Electron を消すと（注記: #223 で
  切り替えのリリースの前に消した）、
  `package.json` はリリース用のスクリプト（`.github/scripts/*.mjs` のテスト）のためだけに残る。
  そこで `Cargo.toml` の `[workspace.package] version` を正にし、`prepare-release.yml` と
  `check-version` をそちらに合わせる。番号は Electron 版の続き（次は 0.3.0）にする。
- **Slint のライセンス**: tell は MIT なので、Slint は無償ライセンス（Royalty-free 2.0）で使う。
  表示は 2 条 (b) の「Made with Slint」のバッジを公開の Web ページに出す方法にし、README と LP
  （#182）に置く（#211 で決めた）。アプリに About の画面を作ったら、(a) の `AboutSlint` を足してもよい。

## Electron 版からの移行（ブリッジ）

**行わない（#209 で決めた）。** Electron 版から Rust 版へ移る利用者がいないため。切り替えのリリースには
Electron 版が読む `latest-mac.yml` / `latest.yml` を置かず、ブリッジ用インストーラーも作らない。
Electron 版を使っていた人がいても、Rust 版を手で入れ直してもらう（v0.1.0 以前の利用者と同じ扱い）。
README では「Electron 版をアンインストールして（設定フォルダは残る）、Rust 版を入れる」よう案内する。
Windows ではインストール先が違う（Electron 版は `%LocalAppData%\Programs\tell`、Rust 版は
`%LocalAppData%\tell`）ので、消さないと両方が残る。また、Electron 版は 0.3.0 以降の Release に
`latest.yml` / `latest-mac.yml` が無いため、更新の確認に失敗し続ける。

当初は、Electron 版のアプリ内アップデート（macOS は Squirrel.Mac、Windows は NSIS のインストーラー）で
Rust 版に入れ替える計画だった。Electron 版の設定の取り込み（#215 で作った）は、そのまま残す。

## Backlog の Issue の移行

### 振り分けの一覧

| Issue | 内容                                                 | 扱い               | Rust + Slint での進め方                                                                                                                                                                                                                                                                                                                                                                                                |
| ----- | ---------------------------------------------------- | ------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| #208  | Drizzle 時代の型 import とドキュメントの整理         | **閉じる**         | Electron のコードは切り替えのリリースで消えるので、型の修正は要らない。ドキュメントは、ステップ 12 で CLAUDE.md・CONTRIBUTING を書き直すときに、Drizzle / SQLite の記述も消す。（注記: Electron のコードと Drizzle / SQLite の記述は、切り替えのリリースの前に #223 で消した。）                                                                                                                                       |
| #189  | 新アイコン（ベル）                                   | **書き換え**       | デザイン（`design/app-icon.pen` と 1024px の書き出し 2 枚）はそのまま。生成するものを、macOS の `.icns`（`.app` と `vpk pack --icon`）、Windows の `.ico`（実行ファイルのリソースと `vpk pack --icon`）、Slint のウィンドウのアイコン（PNG）に変える。`electron-builder.base.yml` の変更はなくす。                                                                                                                     |
| #180  | MAS 向けのビルド設定                                 | **書き換え**       | electron-builder の代わりに、`mas` のフィーチャー（Velopack を外す）でビルドする。App Sandbox の entitlements（`app-sandbox` と `network.client`）、Info.plist の項目（`LSApplicationCategoryType`、`ITSAppUsesNonExemptEncryption`）、Provisioning Profile の埋め込み。`package.json` の `author` / `homepage` の修正は、`Cargo.toml` の `authors` / `homepage` に移す。                                              |
| #181  | Apple Developer / App Store Connect の準備（手作業） | **ほぼそのまま**   | 必要なもの（App Sandbox、Apple Distribution と Mac Installer Distribution の証明書、Provisioning Profile、App レコード、API キー、Secrets）は変わらない。Electron に関する記述だけ直す。                                                                                                                                                                                                                               |
| #182  | LP（tell.noncore.net）                               | **小さく書き換え** | 構成はそのまま。ダウンロードの欄を Mac App Store / macOS の `.pkg` / Windows の `Setup.exe` にする。macOS は `.pkg` を先に案内し、ポータブル版（ZIP）も案内する。Slint のライセンスの表示として「Made with Slint」のバッジを置く（#211）。プライバシーポリシーには、PAT を OS の資格情報の保存場所に置くことを書く（AI の機能を入れたら、送信先も追記する）。                                                          |
| #183  | Release workflow に MAS のジョブを追加               | **書き換え**       | `cargo build`（`--no-default-features --features mas`、Universal。`velopack` のフィーチャーと重ねると `compile_error!`）→ `.app` を組み立てる → sandbox の entitlements で `codesign` → `productbuild` で `.pkg` → 検証（`pkgutil --check-signature`、Universal、`codesign --verify`、sandbox が true、`CFBundleVersion`）→ `xcrun altool` でアップロード。ビルドの準備は、ステップ 10 の macOS のジョブと共通にする。 |
| #184  | ドキュメント・検証リリース・審査提出                 | **書き換え**       | 中身はそのままで、electron-builder を上の手順に置き換える。README の注記に、App Store 版は Sandbox のため Electron 版の設定を取り込めないこと、同じ bundle ID なので Velopack 版と同じ Mac には入れられないことを足す。                                                                                                                                                                                                |
| #76   | Windows のコード署名                                 | **書き換え**       | electron-builder の代わりに、`vpk pack` の署名のオプション（`--signParams` で signtool、または Azure Trusted Signing）で `Setup.exe` とアプリの実行ファイルに署名する。証明書の選び方（EV / OV / Azure Trusted Signing）の検討はそのまま。                                                                                                                                                                             |
| #179  | Draft の PR の表示                                   | **書き換え**       | GraphQL のクエリに `isDraft` を足し、`tell-core` の PR のモデルに持たせ、PR カードとツリーに Draft のバッジを出す。変換のテストを付ける。                                                                                                                                                                                                                                                                              |
| #132  | 英語 / 日本語の切り替え                              | **書き換え**       | react-i18next の代わりに Slint の `@tr()` と gettext の `.po`（`ja`）をアプリに組み込む。設定画面の「Language: System / English / 日本語」で `select_bundled_translation` を呼び、再起動せずに切り替える。System のときは OS の言語に従う。相対時刻の文言（`tell-core`）と日時の書式も、選んだ言語に合わせる。パート A で文言を `@tr()` で書いておくので、ここでは訳を足すのが中心になる。                             |
| #159  | AI の API トークンの保存                             | **書き換え**       | electron-store の代わりに、`keyring` で OS の資格情報の保存場所に置く（パート A の保存の部分を使う）。設定画面に「AI」タブを足し、Claude（Anthropic）と ChatGPT（OpenAI）の API キーと、それぞれの有効 / 無効を置く。                                                                                                                                                                                                  |
| #160  | 取得した PR の保存                                   | **書き換え**       | Drizzle の代わりに rusqlite（`bundled`）を使う。スキーマの変更は `rusqlite_migration` などで管理する。取得のたびにスナップショットを保存し、前回との違い（新しいレビュー、CI の結果の変化）を出せるようにする。古い履歴は件数か期間で消す。                                                                                                                                                                            |
| #161  | AI による PR の優先度・緊急度の判定                  | **書き換え**       | reqwest で各社の API を直接呼ぶ。入力・出力・表示順・バッジとツールチップの仕様は今の本文どおり。使うモデルは、実装するときに最新のものを確かめて決める。#159 と #160 に依存する。                                                                                                                                                                                                                                     |

### Issue の書き換えのやり方

- 書き換える Issue は、本文を置き換える（番号・議論・ボードの位置を残すため、新しい Issue は
  作らない）。元の本文は、置き換える前にコメントとして残す。
- 本文の「参照」に、このプラン（`docs/plans/20261202-port-to-rust-slint.md`）を足す。
- 依存関係（blocked by）を付け直す:
  - #179 / #132 / #159 / #160 → #222（パート A の完了 = ステップ 11）
  - #189 の組み込み → #212（ステップ 1。デザインの作業は今すぐ進められる）
  - #76 → #221（ステップ 10。Windows のパッケージ作り）
  - #180 → #212、#219（ステップ 1、ステップ 9）
  - #183 → #180、#181、#221（ステップ 10）
  - #184 → #182、#183
  - #161 → #159、#160
- 閉じる Issue（#208）は、理由と、移した先（#223 = ステップ 12）をコメントに書いて閉じる。

### パート A の Issue（作成済み）

トラッキング: #224。すべてボード「Tell」の Backlog に置いている。

作業は Tasuki で進める。ステップ 0 は、エージェントが試作・スクリプト・手順書を作る Issue と、人が
実機や証明書で確かめる Issue（`manual` ラベル。Tasuki は着手しない）に分けている。#181 も `manual`。

| ステップ                                                     | Issue | 依存（blocked by） |
| ------------------------------------------------------------ | ----- | ------------------ |
| 0-1 ブリッジの検証の準備（エージェント）                     | #226  | なし               |
| ~~0-1 ブリッジの検証（人、`manual`）~~ 取りやめ              | #209  | #226               |
| 0-2 Slint の試作（エージェント）                             | #227  | なし               |
| 0-2 Slint の検証（人、`manual`）                             | #210  | #227               |
| 0-3 Velopack のスクリプトと試験用の workflow（エージェント） | #228  | なし               |
| 0-3 Velopack と CI の検証（人、`manual`）                    | #211  | #228               |
| 1 土台                                                       | #212  | #210               |
| 2 モデルと応答の変換                                         | #213  | #212               |
| 3 一覧のロジック                                             | #214  | #213               |
| 4 設定・取り込み・更新の状態・ウィンドウの復元               | #215  | #212               |
| 5 通信・保存・ログ                                           | #216  | #213、#215         |
| 6 画面の骨組み                                               | #217  | #215               |
| 7 PR 一覧の画面                                              | #218  | #214、#216、#217   |
| 8 設定の画面                                                 | #220  | #216、#217         |
| 9 自動更新と Debug ビューア                                  | #219  | #211、#215、#217   |
| 10 パッケージ作りとリリースの workflow                       | #221  | #211、#219         |
| 11 突き合わせと切り替えのリリース                            | #222  | #218、#220、#221   |
| 12 後片付けとドキュメント                                    | #223  | #222               |

注記（順番の変更）: Electron 版を使っている人がいないため、人の判断で 11 と 12 の順番を入れ替えた。
#223 を先に行い（依存なし）、#222 は #223 を待つ（#222 ← #218、#220、#221、#223）。

## 実装方針

1. Electron 版は動かしたままにし、同じリポジトリに Rust 版を並べて作る。移植の間、Electron 版には
   不具合の修正だけを入れる。
2. 先に、UI に依存しないロジック（`tell-core`）を作ってテストを通し、その上に画面を載せる。
   GraphQL の応答は、今の実装で取った実際の JSON（個人の情報を消したもの）をテストのデータにする。
   そして変換の結果が今と同じになることを確かめる。
3. 最初に、結果によって計画が変わる 3 点（ブリッジ、Slint で足りるか、Velopack の署名と CI）を
   検証する（ステップ 0）。ブリッジは、移行する利用者がいないので取りやめた（#209）。
4. 画面がそろったら、リリースの workflow を Rust のビルドに差し替える。
   macOS と Windows を同じリリースで出し、Electron 版のコードを消す。
5. Backlog の Issue は、パート A に着手する前に書き換えておく（ステップ B-1）。古い本文のまま
   Electron 版で着手されないようにするため。
6. パート B を進めやすいよう、パート A で次の作りにしておく（機能は足さない）:
   - 画面の文言はすべて `@tr()` で書き、Rust からは文言ではなく「種類 + 値」を渡す（#132）。
   - 資格情報の保存は GitHub の PAT 専用にしない（#159）。
   - Velopack を使うコードは 1 か所にまとめ、`mas` のフィーチャーで外せるようにする（#180）。
   - PR のモデルと GraphQL のクエリは 1 か所にまとめ、項目を足しやすくする（#179）。

## 実装ステップ（パート A: 移植）

各ステップは 1 つの Issue / PR にできる大きさにしている。ステップ B-1 は、ステップ 0 と並行して
最初に行う。

### 0. 下調べ（スパイク）

結果をそれぞれ Issue に残し、必要ならこのプランを直す。

1. ~~**ブリッジ**: テスト用のリポジトリ（または fork）の Release に、Velopack で作った「Hello World」の
   Rust アプリと、それを指す `latest-mac.yml` / `latest.yml` を置く。`publish` をそのリポジトリに
   向けた Electron 版から、macOS と Windows のそれぞれで、入れ替わって起動し、そのあと Velopack の
   更新も受け取れることを確かめる。Windows はブリッジ用インストーラーが要るかも決める。~~
   → 移行する利用者がいないので取りやめた（#209）。準備した試作（#226）は #223 で消す。
2. **Slint で足りるか**: 100 件ほどの PR カード（アバター付き）を並べたときの描画とスクロール、
   ツリーのインデント、モーダルとトースト、macOS の `MenuBar`、ウィンドウの位置とディスプレイの取得
   （winit）、日本語の入力（IME）、ライト / ダークの切り替えとシステムへの追従を試す。足りない
   ところは、作り方か、仕様をどう減らすかを決める。
3. **Velopack と CI**: GitHub Actions で、macOS（Universal、`.pkg` の署名・公証）と Windows
   （`Setup.exe`）を `vpk pack` で作れるか試す。前の版を取ってきた差分の更新、GitHub Releases からの
   更新の取得、Developer ID Installer の証明書の用意も確かめる。Slint のライセンスで求められる表示も
   ここで確かめる。

### 1. プロジェクトの土台

- Cargo の workspace（`crates/tell-core`、`crates/tell-app`）、`rust-toolchain.toml`、Slint の
  `build.rs`（`slint-build`、翻訳を組み込む設定は #132 のために用意だけしておく）。
- `ui/` の構成（`components/`、`screens/`、`theme.slint`）、アイコン（今のものを SVG / PNG にする。
  #189 ができたら差し替える）。
- macOS の `.app` の組み立て（Info.plist、bundle ID `net.noncore.tell`、アイコン）と、Windows の
  実行ファイルのリソース（アイコン、バージョン）。
- `cargo fmt` / `cargo clippy -D warnings` / `cargo test` の設定と、PR で動く CI
  （`.github/workflows/ci.yml`、macOS と Windows）。`docs/rules/ci-workflow.md` に従う。
- 設定フォルダとログフォルダの場所を決める。

### 2. tell-core: モデルと GitHub の応答の変換

- モデル: アカウント / オーナー / リポジトリ / PR / レビュアー（5 つの状態）/ チェックの集約 /
  チェック。今の `src/main/models/github.ts` と同じ項目にする。
- GraphQL のクエリの組み立て（今の文字列のまま）と、応答の変換。レビュアーの集約とチェックの集約も
  ここで行う。
- エラーの型（認証エラー / レート制限（解除時刻つき）/ 権限なし / 見つからない / サーバー /
  その他）と、HTTP の状態・GraphQL の `errors` からの判定。
- テスト: レビューの状態の優先度、チームのレビュー依頼、本文の有無とコメント数、StatusContext の
  変換、rollup の対応、欠けた値、認証エラーの判定。

### 3. tell-core: 一覧のロジック

- PR ツリー（`pull-request-tree.test.ts` のケースをすべて移す）。
- 「Only my PRs」の絞り込み、並べ替え（作成日 / 更新日 / 作成者 × 昇順 / 降順）、オーナー /
  リポジトリでのグループ化、更新時刻の色の区分。
- 相対時刻（dayjs の relativeTime と同じ区切り）と日時の書式（`YYYY/MM/DD HH:mm:ss`）。
- 複数アカウントの結果のまとめ（認証エラーは集めてから返し、それ以外は空にする）。
- それぞれにテストを付ける。

### 4. tell-core: 設定・取り込み・更新の状態

- 設定のモデル（`settings.json` の形）と操作。アカウントの追加（同じ login は拒否）、トークンの
  更新（別アカウントは拒否）、削除、オーナーの upsert、リポジトリの追加 / 削除、全リポジトリの列挙。
  今の `StoreSettingsGithubRepository` / `SettingsService` と同じにする。
- Electron 版の `config.json` の解釈。テスト: 項目が欠けている、壊れた JSON、PAT が空。
- 更新の状態遷移（`update-state.ts` の `reduceUpdate` / `shouldCheck` / `shouldPromptRestart` /
  監視時間）と、更新しない理由の判定。`update-state.test.ts` のケースを移す。
- ウィンドウの位置の復元（ディスプレイの照合、画面内かの判定、中央に置く）とテスト。

### 5. tell-app: 通信・保存・ログ

- GitHub の API クライアント（reqwest）: `getAccount` / `getTokenExpiration` / `getOwners` /
  `getUserRepositories` / `getRepositories` / `getPullRequests`。アカウントごとに並行して取る。
- API のログ（レート制限の残りの割合で debug / warn / error を分ける。PAT は出さない）。
- 資格情報の保存（`keyring`。テスト用にメモリの実装も用意する）、`settings.json` の読み書き
  （書き込みは一時ファイルを経由して置き換える）。
- 起動時の Electron の設定の取り込み。取り込み済みの記録と、失敗したときのやり直し。

### 6. 画面の骨組み

- メインウィンドウ（最小 900×780、位置の保存と復元）、サイドバー、画面の切り替え、バージョンの表示。
- テーマ（Light / Dark / System。System はシステムの変更に追従する）と、色の定義
  （今のパレットのライト / ダーク）。
- 共通の部品: ボタン、アイコンボタン、テキスト、リンク、アバター、入力欄、セレクト、チェックボックス、
  ラジオ、モーダル、トースト、進捗バー、スピナー、カード、ツールチップ。
- macOS のメニュー（About / Quit / Edit）、外部リンク、クリップボード。
- tokio と Slint のつなぎ込み、画面の状態のストア。

### 7. PR 一覧の画面

- ツールバー（Only my PRs、並べ替えのキーと順序、更新ボタン、残り時間のバー、最終更新）。
- オーナー / リポジトリの見出しと、PR ツリー（5 段までのインデントと左の線）。
- PR カード（3 列: タイトル・ブランチ・チェック・時刻 / 作成者・assignees / レビュアー）。
- 自動更新のタイマー（1 秒ごと、設定の間隔で取得、手動の更新で数え直し、間隔の変更を反映）。
- 読み込み中、PR が無い、リポジトリが未登録のときの案内、エラーのトースト、認証エラーのときの
  トークン更新ダイアログ。

### 8. 設定の画面

- General: テーマ（ラジオと説明文）、アップデートのカード（現在のバージョン、状態の文言、進捗、
  Check for updates、Restart to update、Release notes のリンク）。
- GitHub: 更新間隔、PAT の登録、アカウントの一覧（Update Token / Repositories / 削除、登録した
  リポジトリと ×）、トークン更新のダイアログ、削除の確認、リポジトリの選択のダイアログ（オーナーの
  選択、名前での絞り込み、Add / Remove）。

### 9. 自動更新（Velopack）と Debug ビューア

- `main` の最初で `VelopackApp::build().run()` を呼ぶ。
- 更新の確認（起動の 10 秒後と 6 時間ごと、手動）、進捗付きのダウンロード、Restart now（適用して
  再起動）/ Later（終了後に適用）、監視時間での失敗扱い。状態は ステップ 4 の状態遷移で決め、
  サイドバーの Update ボタン、設定のカード、再起動のダイアログに流す。
- Velopack を使うコードは `Updater` にまとめ、`mas` のフィーチャーのときは何もしない実装にする。
- 開発ビルドだけの Debug Store ビューア（`settings.json` を表示。PAT は伏せる。設定フォルダを開く。
  Cmd/Ctrl+Shift+D）。

### 10. パッケージ作りとリリースの workflow

- macOS のジョブ: 2 つのアーキテクチャで `cargo build --release` → `lipo` で Universal にする →
  `.app` を組み立てる → 証明書（Developer ID Application / Installer）を一時キーチェーンに取り込む →
  `vpk pack`（署名・公証）→ `.pkg` とポータブル版。
  - #211 で試作の workflow を動かしてわかったこと: 証明書を取り込むときの `security import -T` に
    `/usr/bin/productbuild` を入れる（`vpk` は `.pkg` を `productbuild --sign` で署名し、入れないと
    許可のダイアログを待って止まる）。`--signEntitlements` のファイルは拡張子を `.entitlements` に
    する。止まったときに備えて `timeout-minutes` を付ける。公証は `.app` と `.pkg` でそれぞれ 30 秒ほど。
- Windows のジョブ: `cargo build --release` → `vpk pack` → `Setup.exe` とポータブル版。
- 差分の更新のため、pack の前に前の版のパッケージを取ってくる。
- 検証: `codesign --verify --deep --strict`、`spctl`、`stapler validate`、`pkgutil --check-signature`、
  Universal であること、バージョンが `Cargo.toml` と同じこと、更新情報が指すファイルがそろっていること。
- `release-state.mjs` の `releaseAssets` を新しい成果物に合わせ、テストを直す。
- `prepare-release.yml` と `check-version` を、`Cargo.toml` のバージョンに合わせる。
- `docs/rules/ci-workflow.md` に従う。

### 11. 機能の突き合わせと、切り替えのリリース

> 注記（順番の変更）: 人の判断で、ステップ 12（#223）を先に行い、このステップ（#222）は #223 を待つ
> ことにした。#222 では、下の事前の検証（機能の一覧の突き合わせ、設定の取り込み、テスト用の Release
> での更新）は行わず、公開した 0.3.0 で人が確かめる。README の案内（Electron 版を消してから Rust 版を
> 入れる、`.pkg` を先に案内する）と「Made with Slint」のバッジは #223 で書いた。

- 「移植する機能の一覧」を上から順に、Electron 版と並べて確かめる（macOS と Windows、ライト /
  ダーク、アカウント 2 つ、認証エラー、レート制限、PR が無い、リポジトリが未登録、スタックした PR）。
- Electron 版の設定がある状態で Rust 版を入れ、設定の取り込みを両方の OS で確かめる。Electron 版を
  アンインストールしたあとでも、設定フォルダ（Windows では `%APPDATA%\tell`）が残り、取り込めることも
  確かめる。続けて、
  テスト用の Release で、Rust 版から次の Rust 版への Velopack の更新を確かめる。
- 切り替えのリリースまでに、README に Slint の「Made with Slint」のバッジを置き（Slint のライセンスの
  表示。#211 で決めた）、macOS のダウンロードの案内を `.pkg` を先に、ポータブル版（ZIP）も並べる形に
  直す。Rust 版を配る最初のリリースなので、ステップ 12 の書き直しを待たない。
- 本番の切り替えのリリース（0.3.0）。

### 12. 後片付けとドキュメント

> 注記（順番の変更）: 切り替えのリリース（ステップ 11、#222）の前に行った（#223）。README の
> Electron 版からの移り方の案内と「Made with Slint」のバッジも、ここで書いた。

- Electron のコードと設定を消す（`src/`、`electron.vite.config.ts`、`electron-builder*.yml`、
  `build/entitlements.mac.plist`、`dev-app-update.yml`、`tsconfig*.json`、React / Electron の依存）。
  `package.json` は、リリース用スクリプトのテストに要るものだけにする。
- README（インストール・更新・ソースからのビルド・謝辞）、CONTRIBUTING（開発環境、ビルド、
  リリースの成果物）、CLAUDE.md（Rust / Slint の構成とコーディングの決まり、`ui/screens` は
  `ui/components` だけを使う決まり）、`docs/rules/testing.md`（`cargo test`）を書き直す。
  #208 の Drizzle / SQLite の記述もここで消す。
- ステップ 0 の試作を消す（`spikes/`、`.github/workflows/spike-*.yml`）。

## 実装ステップ（パート B: Backlog の Issue の移行と実装）

### B-1. Issue を書き換える（パート A に着手する前）

- 「Backlog の Issue の移行」の一覧どおりに、Issue を書き換える / 閉じる。元の本文はコメントに残す。
- 依存関係を付け直す。パート A に依存する Issue は、ボードの Backlog に置いたままにする。

### B-2. 移植と並行して進められるもの

- #181（Apple 側の準備。手作業）。ステップ 10 で要る Developer ID Installer の証明書は、#211 で
  用意して登録した（`CSC_INSTALLER_LINK` / `CSC_INSTALLER_KEY_PASSWORD`）。
- #182（LP）: 構成は Rust 版に依存しない。ダウンロードのリンクとスクリーンショットは、切り替えの
  リリースのあとに差し替える。
- #189（新アイコン）のデザインの作業。組み込みはステップ 1 のあと。

### B-3. パート A のあとに進める機能（おすすめの順）

1. #179 Draft の表示（小さく、移植した一覧の作りを確かめるのにもよい）
2. #132 言語の切り替え（文言が増える前に済ませる）
3. #159 AI の API トークン → #160 PR の保存 → #161 AI による判定

### B-4. 配布の改善

- #76（Windows のコード署名）: 切り替えのリリースのあと、いつでも進められる。
- Mac App Store: #180 → #183 → #184 の順に進める。Rust 版を GitHub Releases で 1 回以上出して、
  動きを確かめてから進める。

## 影響範囲・リスク

- 影響を受けるもの: リポジトリのほぼすべて（Electron のコードは消え、Rust の workspace と `ui/` が
  入る）、`.github/workflows/`（`release.yml`、`prepare-release.yml`、新しい `ci.yml`）、
  `.github/scripts/release-state.mjs`（とテスト）、README、CONTRIBUTING、CLAUDE.md、`docs/rules/`、
  利用者の設定の保存先とインストール先、GitHub の Issue 13 件（本文・依存関係・ボードの位置）。
- リスクと対策:
  - **Slint で今の画面を再現しきれない**（モーダル、ツリー、アバターの多いリスト、macOS の
    メニュー、日本語の入力など）: ステップ 0 で試し、必要なら見た目を少し変える。合格の基準は
    「機能と情報が同じ」とし、レイアウト（3 列のカード、ツリー、色の区分）はそろえる。
  - **設定の取り込みに失敗し、PAT を入れ直すことになる**: 元のファイルは消さず、何度でもやり直せる
    ようにする。失敗したら画面で知らせ、手で登録し直せるようにする。
  - **資格情報の保存場所の確認ダイアログ**: macOS では、署名が変わると Keychain の許可を求められる。
    リリース版は同じ証明書で署名するので出ない。ローカルの開発ビルドでは出ることがあるので、
    CONTRIBUTING に書く。
  - **インストール先と形式が変わる**: macOS は DMG から `.pkg` に、Windows はインストール先が変わる。
    README と LP で案内する（Electron 版を消してから Rust 版を入れる。「Electron 版からの移行」の節）。
  - **Velopack の署名に要る証明書が増える**: Developer ID Installer の証明書は、#211 で用意して
    登録した（`CSC_INSTALLER_LINK` / `CSC_INSTALLER_KEY_PASSWORD`）。
  - **2 つのコードを持つ期間の負担**: 移植の間、Electron 版には不具合の修正だけを入れる。
    （注記: Electron のコードは #223 で切り替えのリリースの前に消した。）
  - **書き換える前の Issue に Electron 版で着手される**: B-1 をパート A の前に済ませる。書き換える
    までは、`/za:fix-issue` や `server:loop` に拾われないよう ToDo に移さない。
  - **Slint のライセンスの条件**: 無償ライセンスの表示の条件を守る。条件が合わなければ、
    ステップ 0 の時点で見直す。
  - **#160 で保存するデータが増え続ける**: 保存する件数か期間に上限を設け、スキーマのバージョン管理を
    最初から入れる。

## 未確定事項（ステップ 0 で決める）

- ~~Windows でブリッジ用インストーラーが要るかどうか~~ → ブリッジ自体を行わない（#209）。
- ~~Velopack の更新の取得元~~ → HTTP の取得元で `latest/download` を見る（#211）。
- Slint の `MenuBar` で macOS の Edit メニュー（Undo / Redo など）をどこまで出せるか。
- ウィンドウの位置の復元に、winit からどこまでディスプレイの情報を取れるか。
- ~~Slint の無償ライセンスで求められる表示のしかた~~ → README と LP にバッジを出す（#211）。
- 設定フォルダとログフォルダの、OS ごとの正確なパス。
