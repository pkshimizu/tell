# Slint の試作（#227）

tell を Rust + Slint で作り直す前に、今の画面と動きを Slint で再現できるかを人が確かめる（#210）ための
試作です。データはすべて架空のもので、個人の情報は含みません。GitHub への通信もしません（アバターの
画像の取得だけ、架空の名前を種にした identicon を取りに行きます）。

- 本番のコード（`crates/`）とは別の、独立した Cargo のプロジェクトです。ルートの workspace には入れません。
- #223 で、このフォルダと `.github/workflows/spike-slint-ui.yml` を消します。
- 元のプラン: `docs/plans/done/20261202-port-to-rust-slint.md`（ステップ 0-2）

## 起動のしかた

ウィンドウの位置やシステムの外観の変化など、ログはターミナルに `[spike] ...` で出ます。確かめるときは
ターミナルも見えるようにしておいてください。

### macOS

1. Xcode の Command Line Tools を入れる（`xcode-select --install`）。
2. Rust を入れる（<https://rustup.rs> の手順。`rustc --version` が 1.95 以上なら OK）。
3. 起動する。

   ```sh
   cd spikes/slint-ui
   cargo run --release
   ```

   描画とスクロールの滑らかさは、必ず `--release` で確かめてください（デバッグビルドは遅いです）。
   初回は依存のビルドで数分かかります。

### Windows

1. Visual Studio Build Tools を入れ、「C++ によるデスクトップ開発」を選ぶ（MSVC のリンカーが要ります）。
2. Rust を入れる（<https://rustup.rs> の `rustup-init.exe`。既定の `x86_64-pc-windows-msvc` でよい）。
3. PowerShell で起動する。

   ```powershell
   cd spikes\slint-ui
   cargo run --release
   ```

CI（`.github/workflows/spike-slint-ui.yml`）では、PR ごとに macOS と Windows でビルドとテストをしています。
Windows でビルドできない場合は、その CI の結果も見てください。

### 起動のオプション（環境変数）

| 変数                    | 意味                                                                                                                          |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `TELL_SPIKE_SCREEN`     | 最初に開く画面。`0` Pull requests / `1` Components / `2` Window / Displays / `3` Settings                                     |
| `TELL_SPIKE_ONLY_MINE`  | `0` で「Only my PRs」を OFF にして起動する（100 件すべてが出る）。既定は今の画面と同じく ON                                   |
| `TELL_SPIKE_MENU_BAR`   | 値があれば、Windows でもメニューバーを出す（Windows ではウィンドウの中に描かれる）                                            |
| `TELL_SPIKE_AVATAR_URL` | アバターの URL の型。`{seed}` が架空の利用者名になる。既定は `https://api.dicebear.com/9.x/identicon/png?seed={seed}&size=64` |
| `SLINT_BACKEND`         | Slint の描画の方式を変える。例: `winit-software`（ソフトウェア描画）。既定は `winit`（OpenGL の femtovg）                     |

例（macOS）: `TELL_SPIKE_ONLY_MINE=0 cargo run --release`
例（PowerShell）: `$env:TELL_SPIKE_ONLY_MINE = "0"; cargo run --release`

## 画面

左のサイドバーで切り替えます。

- **Pull requests**: 架空の PR 100 件の一覧（今のホーム）。ツールバー（Only my PRs、並べ替えのキーと順序、
  更新ボタンとスピナー、次の自動更新までのバー、最終更新の相対時刻）と、リポジトリごとのグループ、
  スタックした PR のツリー、アバター付きの 3 列のカード。自動更新は試作では 60 秒ごと（通信の代わりに
  0.8 秒待つだけ）。ツールバーの右に、アバターの読み込み数と行数を出しています。
- **Components**: モーダルのダイアログ、トースト、ツールチップ、セレクト、チェックボックス、ラジオ、
  日本語の入力欄（1 行・複数行）、パスワードの入力欄。
- **Window / Displays**: ウィンドウの位置・サイズ・倍率・最大化・フルスクリーン（0.5 秒ごとに読み直す）と、
  それを変えるボタン、状態の保存。winit から取ったディスプレイの一覧（2 秒ごとに読み直す）。
- **Settings**: テーマ（Light / Dark / System）。
- メニューバー（macOS）: アプリのメニュー（About tell / Quit）と Edit（Undo / Redo / Cut / Copy / Paste /
  Select All）。サイドバーの下の About ボタンからも About のダイアログを開けます。

## #210 で確かめる項目（チェックリスト）

macOS と Windows のそれぞれで確かめ、結果（できる / できない / 代わりの方法）を #210 に書いてください。
「期待する結果」と違えば、その様子とログを残してください。

### 1. PR カード 100 件の描画とスクロール

- [ ] `TELL_SPIKE_ONLY_MINE=0 cargo run --release` で起動し、ツールバーの右が `Rows: 100` になる。
- [ ] 数秒でアバター（色の付いた模様の丸い画像）が出そろい、`Avatars: 14 / 14` になる。読み込めるまでは
      頭文字が出る。
- [ ] 一覧をマウスのホイールとトラックパッドで上下にすばやくスクロールし、引っかかりやちらつきが無い。
      ウィンドウを最大化しても同じ。
- [ ] 更新ボタンを押すと、スピナーが出て戻る。ログに「キャッシュにある 14 件は取り直さない」と出る
      （アバターは URL ごとにメモリに保存している）。
- [ ] 「Only my PRs」・並べ替えのキー・順序を変えると、一覧が並べ替わる。
- [ ] （任意）`SLINT_BACKEND=winit-software` でも同じように動くか、滑らかさに差があるか。

### 2. PR ツリーと 3 列のカードの見た目

- [ ] カードが 3 列（タイトル・ブランチ・チェック・時刻 / 作成者・assignees / レビュアーと状態・コメント数）
      に並び、今の Electron 版と見比べて違和感が無い。
- [ ] 日本語の長いタイトル（#…「日本語の長いタイトルが折り返されて…」）が折り返される。
- [ ] スタックした PR が、左の線付きでインデントされる。`example-org/web-console` などに 8 段の
      スタックがあり、インデントは 5 段で止まり、6 段目より深い PR は 5 段目と同じ位置に並ぶ。
- [ ] 更新時刻の色が、1 時間以内 = 緑、1 日以内 = 橙、3 日以内 = 赤、それより古い = 紫になる。
- [ ] チェックのアイコン（成功・失敗・実行中は回る・スキップ・待ち）とレビューの状態のアイコンが出る。
      レビューのアイコンにマウスを載せると状態の名前のツールチップが出る。
- [ ] タイトル・人の名前をクリックすると、トーストに `Open: <URL>` が出る（試作ではブラウザは開かない）。
      コピーのボタンで `Copied: <URL>` が出る。

### 3. モーダル・トースト・ツールチップ・入力の部品（Components の画面）

- [ ] 「Open dialog」でモーダルが開き、後ろが暗くなる。後ろの画面はクリックできない。外側をクリックしても
      閉じず、Cancel / Update で閉じる。Update はトークンを入れるまで押せない。
- [ ] モーダルを開いたまま Tab キーを押したとき、フォーカスが後ろの画面の入力欄へ移らないか
      （移るなら記録する）。Esc キーで閉じるか（試作では閉じる処理を入れていない）。
- [ ] 「Show toast」で画面の下にトーストが出て、3 秒で消える。続けて押すと、消えるまでの時間が数え直される。
- [ ] 「Hover me」・「?」のアイコン・「Hover this text」にマウスを載せると、少しあとにツールチップが出る。
- [ ] セレクト・チェックボックス・ラジオを操作すると「Last event」が変わる。
- [ ] パスワードの欄は伏せ字になる。

### 4. 日本語の入力（IME）

- [ ] 1 行と複数行の入力欄に、日本語の IME で入力できる。変換中の文字（下線や変換候補の位置）が
      入力欄の中に正しく出て、確定すると文字が入る。
- [ ] 変換候補のウィンドウが、入力している位置の近くに出る。
- [ ] 確定した文字数が、下の「入力した文字」に正しく出る。
- [ ] Windows では Microsoft IME、macOS では標準の日本語入力（ほかに使っている IME があればそれも）で確かめる。

### 5. macOS の MenuBar（macOS のみ）

- [ ] システムのメニューバーに、アプリのメニュー（About tell / Quit）と Edit が出る。
- [ ] About tell で About のダイアログ（Slint のロゴ付き）が開く。Cmd+Q で終了する。
- [ ] Edit の各項目と、そのショートカット（Cmd+Z / Cmd+Shift+Z / Cmd+X / Cmd+C / Cmd+V / Cmd+A）が、
      最後にフォーカスした入力欄（Components の画面の説明文に出る）に効く。ログに `メニュー: Copy` などが出る。
- [ ] アプリのメニューに、Electron 版には無い Services / Hide / Hide Others / Show All が出る（Slint が
      自動で入れる）。これでよいか。
- [ ] （Windows）既定ではメニューバーを出さない（Electron 版も隠している）。Ctrl+C / Ctrl+V などが入力欄で
      効く。`TELL_SPIKE_MENU_BAR=1` で出したときの見た目も確かめる。

### 6. ウィンドウの位置とディスプレイ

- [ ] Window / Displays の画面に、位置・サイズ・倍率・最大化・フルスクリーンが出て、ウィンドウを動かすと
      変わる。ボタンで移動・サイズの変更・最大化・フルスクリーンができる。
- [ ] ディスプレイの一覧に、つないでいるディスプレイがすべて出る（名前・位置・サイズ・倍率。今のウィンドウが
      あるものに ●）。
- [ ] ウィンドウを閉じる（または Cmd+Q）と、ログに「ウィンドウの状態を保存しました」と出る。もう一度起動すると、
      同じ位置・サイズ（最大化・フルスクリーンも）で開き、「保存した位置とサイズに戻しました」と出る。
- [ ] 最大化したまま閉じて起動し直し、最大化を解いたとき、最大化する前の大きさに戻る。
- [ ] 外部ディスプレイにウィンドウを置いて閉じ、ディスプレイを外してから起動すると、今のディスプレイの中央に
      開き、「どのディスプレイにも無いため、中央に置きました」と出る。
- [ ] 起動中にディスプレイを付け外しすると、2 秒以内に一覧が変わり、ログに「ディスプレイ: …」と出る。
- [ ] 保存先のファイルは、画面の「State file」に出ています（OS の一時フォルダ）。消すと初期状態に戻ります。

### 7. ライト / ダークとシステムへの追従

- [ ] Settings で Light / Dark / System を切り替えると、画面全体（部品の色を含む）とタイトルバーの外観が変わる。
- [ ] System のまま、OS の外観（macOS: システム設定 > 外観、Windows: 設定 > 個人用設定 > 色 > モード）を
      切り替えると、アプリが追従し、ログに「システムの外観が変わりました」と出る。
- [ ] Light / Dark に固定しているときは、OS の外観を変えても変わらない。そのあと System に戻すと、OS の外観に
      合う。
- [ ] Settings の画面の「Effective / System appearance」の表示が、実際と合っている。

## 試作に入れた項目

#227 の「やること」の項目は、すべて試作に入れました。

| 項目                                                                   | 入れた場所                                                                     |
| ---------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| アバター付きの PR カード 100 件ほどの一覧                              | `ui/screens/pull-requests.slint`、`src/fake_data.rs`                           |
| アバターを reqwest で取得、`image` で読み込み、URL ごとにメモリに保存  | `src/avatar.rs`、`src/main.rs`（`Store.avatars`）                              |
| PR ツリーのインデント（5 段まで、左の線）                              | `src/tree.rs`、`ui/components/pull-request-card.slint`（`PullRequestTreeRow`） |
| 3 列のカードのレイアウト                                               | `ui/components/pull-request-card.slint`（`PullRequestCard`）                   |
| モーダル、トースト、ツールチップ                                       | `ui/components/overlay.slint`、`ui/components/controls.slint`                  |
| パスワードの入力欄、セレクト、チェックボックス、ラジオ、日本語の入力欄 | `ui/components/controls.slint`、`ui/screens/components.slint`                  |
| macOS の MenuBar（About / Quit / Edit）                                | `ui/app-window.slint`                                                          |
| ウィンドウの位置・サイズ・最大化・フルスクリーンの読み書き             | `src/main.rs`、`src/window_state.rs`                                           |
| winit からのディスプレイの一覧                                         | `src/main.rs`（`displays`）、`ui/screens/window-info.slint`                    |
| ライト / ダーク（`Palette.color-scheme`）とシステムへの追従            | `ui/theme.slint`、`src/main.rs`（`setup_theme`）、`ui/screens/settings.slint`  |

画面（`ui/screens/`）は、std-widgets を直接使わず、`ui/components/` の部品だけを使う形にしています
（プランの「画面のコンポーネントの決まり」を試すため）。

分岐のあるロジック（ツリー、絞り込み・並べ替え・グループ、相対時刻と色、ウィンドウの状態の読み書きと
画面内の判定、画像の読み込み）には `cargo test` のテストを付けています。

## コードでわかったこと（できなかったこと・代わりの方法）

Slint 1.19.1（edition 1.19）、winit 0.30 で試した結果です。見た目や操作感の判断は #210 で行います。

1. **再帰するコンポーネントは書けない**: ツリーを Slint の部品の入れ子で描けない。Rust 側でツリーを
   「深さ付きの 1 列」にし（`src/tree.rs`）、`ListView` に渡して、各行にインデントの段数ぶんの線を描く。
   `ListView` は見えている行だけを作るので、100 件でも軽い。親子の判定は今の `pull-request-tree.ts` と
   同じ規則（入力の順を保つ、自分自身と循環を避ける）。
2. **PopupWindow の中の要素へは、外から関数を呼べない**（`@children` で入れたものも同じ。コンパイルエラーになる）。
   ダイアログの中の入力欄に Edit メニューの操作を送るため、global（`EditCommand`）に「送り先の名前と
   操作」を入れ、入力欄の側が自分あてのものを実行する形にした。
3. **macOS の MenuBar にショートカットを付けると、キーは入力欄より先にメニューへ行く**。そのため Edit の
   項目は、入力欄の `undo()` / `redo()` / `cut()` / `copy()` / `paste()` / `select-all()` を呼び直す必要が
   ある（`LineEdit` と `TextEdit` は、この関数を持っている）。今は「最後にフォーカスした入力欄」に送る。
   本番では、すべての入力欄を `components/` の部品にして、同じ仕組みを入れる。
4. **MenuBar の About / Quit**: `MenuItem` の `role`（`about` / `quit`）で、macOS のアプリのメニューに入る。
   Slint がアプリのメニューを作るので、Services / Hide / Hide Others / Show All も自動で入る（外せない）。
   Windows の MenuBar はウィンドウの中に描かれるため、試作では Windows では出さない（Electron 版も
   `autoHideMenuBar`）。Windows の Ctrl+C などは `LineEdit` 自身が処理する。
5. **`Palette.color-scheme` は、macOS と Windows ではタイトルバーに伝わらない**（Slint が winit に外観を
   伝えるのは Linux だけ）。テーマを変えたときに、winit の `set_theme` を自分で呼ぶ。System のときは
   `ColorScheme.unknown` を入れると、Slint の部品はシステムの外観に戻る。
6. **自前の色（`Theme` global）からは、システムの外観を読めない**（Slint の内部の値は公開されていない）。
   winit の `theme()` と `ThemeChanged` を Rust で読み、`Theme.system-dark` に入れる。
7. **winit のウィンドウは、表示の直後にはまだ無い**（`Timer` の 0 ms では `with_winit_window` が失敗する）。
   `window().winit_window().await` で、できるのを待ってから、ディスプレイや外観を読む。
8. **最大化の前の大きさは返らない**: `slint::Window` は位置・サイズ・最大化・フルスクリーンを読み書きできるが、
   最大化中は最大化した大きさを返す。最大化していない間の値を覚えておき、それを保存する。
9. **ディスプレイの付け外しのイベントは無い**（winit 0.30）。2 秒ごとに `available_monitors()` を読み直す。
   macOS ではディスプレイの名前が `Monitor #41038` のような番号になる。保存した位置がどのディスプレイにも
   無ければ中央に置く処理（`window_state.rs` の `is_reachable_on`）は、本番では `tell-core` に移す。
10. **`Text` に下線が無い**: リンクはマウスを載せたときに色を変える。下線が要るなら `StyledText` を使う。
11. **`Tooltip` の `text` は styled-text**（文字列は `@markdown(...)` で渡す）。`*` や `_` を含む文言は
    書式になるので、本番ではエスケープするか、子要素で中身を作る。
12. **std-widgets の `Spinner` は小さくすると崩れる**: チェックの「実行中」は、`Path` の円弧を
    `transform-rotation` で回す自前のアイコンにした。
13. **edition 1.19 の注意**: 部品の中のプロパティは `root.` / `self.` を付けないとエラーになる。`row` は
    レイアウトの予約のプロパティ名なので使えない。
14. **入れていないもの（この試作の範囲外）**: リンクを既定のブラウザで開くこと（プランでは `open` クレート）と、
    クリップボードへのコピー（プランでは `arboard`）は、トーストに出すだけにした。GitHub への通信、
    設定の保存（`settings.json`・keyring）も入れていない。
15. **reqwest 0.13 の rustls は aws-lc-rs を使う**ため、C のコンパイラが要る（macOS は Command Line Tools、
    Windows は MSVC）。CI で両方のビルドを確かめている。

## ファイルの構成

```text
spikes/slint-ui/
├── Cargo.toml / Cargo.lock / build.rs   # 独立した Cargo のプロジェクト（edition 1.19 で .slint をコンパイル）
├── src/
│   ├── main.rs          # 起動、ストア、画面とのつなぎ込み、ウィンドウ・ディスプレイ・テーマ
│   ├── avatar.rs        # アバターの取得（reqwest）と読み込み（image）
│   ├── fake_data.rs     # 架空の PR のデータ
│   ├── list.rs          # 絞り込み・グループ・並べ替え
│   ├── tree.rs          # スタックした PR のツリー（深さ付きの 1 列）
│   ├── time_text.rs     # 相対時刻の文言と更新時刻の色
│   └── window_state.rs  # ウィンドウの状態の保存・読み込みと、画面内の判定
└── ui/
    ├── app-window.slint # ウィンドウ、サイドバー、MenuBar、About
    ├── app-state.slint  # Rust とつなぐ global
    ├── theme.slint      # 色（今の MUI のテーマ）とライト / ダーク
    ├── types.slint      # Rust とやりとりする型
    ├── components/      # 部品（std-widgets はここで包む）
    └── screens/         # 画面（components の部品だけを使う）
```
