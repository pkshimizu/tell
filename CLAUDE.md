# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

tell は、登録した GitHub リポジトリから Open なプルリクエストを集めて一覧表示するデスクトップアプリ
（macOS / Windows）。Rust + [Slint](https://slint.dev) で作り、Velopack で配布・自動更新する。
Electron 版（`src/`）は #223 で消した。移植の経緯は `docs/plans/done/20261202-port-to-rust-slint.md`（#224）。

前提と進め方は `docs/CONTEXT.md`、開発の手順の詳細は CONTRIBUTING.md の「開発」にある。

## Development Commands

```bash
# 動かす（開発のビルド。Debug の画面が出る）
cargo run

# コミットの前に通す（CI の rust ジョブと同じ）
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Mac App Store 版（mas のフィーチャー）の組み合わせ
cargo clippy -p tell-app --all-targets --no-default-features --features mas -- -D warnings
cargo test -p tell-app --no-default-features --features mas

# リポジトリ全体の整形（prettier）とリリース用スクリプトのテスト（vitest）。コミットの前に通す
npm ci                         # 初回のみ
npm run fix                    # = npm run format && npm test
npm run format:check           # CI の check ジョブと同じ整形の確認

# macOS の .app を組み立てる（target/macos/tell.app。署名なし）
packaging/macos/build-app.sh
```

## Architecture

### 構成

```
Cargo.toml              # workspace。版は [workspace.package] の version（リリースの版の正）
crates/
├── tell-core/          # UI にも通信にも依存しないロジック（テストはここに厚く書く）
└── tell-app/           # 実行ファイル。build.rs で ui/ をコンパイルする。通信・設定と PAT の保存・
                        # ログ・Velopack・画面とのつなぎ込み
ui/
├── app-window.slint    # ウィンドウ・サイドバー・macOS のメニュー（build.rs の入口）
├── app-state.slint     # Rust とつなぐ global
├── theme.slint         # 色と文字の大きさ（ライト / ダーク）
├── components/         # 自前の部品
├── icons/              # アイコンの SVG
└── screens/            # 画面
packaging/              # .app の組み立てと Velopack / Mac App Store のパッケージ作り
.github/scripts/        # リリースの workflow が使うスクリプト（*.mjs）とテスト（vitest）
package.json            # リリース用スクリプトのテストと整形（prettier）だけに使う
```

### 画面の部品の決まり

1. **画面**（`ui/screens/`）:
   - 自前の部品（`ui/components/`）、テーマ（`ui/theme.slint`）、ほかの画面だけを import する
   - `std-widgets.slint` などの部品集を直接使わない。色は直接書かず `Theme` の値を使う
   - import の決まりは `crates/tell-app/src/ui_rules.rs` のテストで確かめている
2. **部品**（`ui/components/`）:
   - `std-widgets.slint` や Slint の要素（`Rectangle`、`Text` など）を使ってよい
   - 画面から使いやすい、そろった API にする

#### そろえ方の決まり

見た目のそろえ方は部品の側で守り、画面の側で個別に位置を足し引きしない（仕様は
`docs/specs/ui-layout-fixes.md`）。1〜4 と 8 は部品で守れるようにしてある。

1. **横並びは縦の中央でそろえる。** 1 行に並べるときは `TRow`（`ui/components/layout.slint`）を使う。
   `HorizontalLayout` と同じ書き方（`spacing`・`alignment`・`padding` など）で、背の低い子（アイコン・
   アバター・アイコンボタン・バッジ・スピナー・文字）を行の縦の中央に置く。子に
   `y: (parent.height - self.height) / 2` を書かない（部品の側は `ui_rules.rs` のテストで確かめている）。
   - `TRow` の子は行の高さに引きのばされない。上からそろえたい子（複数行の列など）には
     `cross-axis-self-alignment: start` を付ける。複数行の列を並べるカードなどは、`TRow` でなく
     `HorizontalLayout`（上からそろう）を使う。
   - `TButton`・`TSelect` は、どの並びに置いても部品の中で縦の中央に寄る。
2. **ボタンは入力欄の「枠」にそろえる。** 入力欄の横に置くボタンと処理中のスピナーは、`TTextField` の子に
   書く。子は入力の枠の右に並び、縦の中央が入力の枠の縦の中央にそろう。ラベルや、入力の下の説明・エラーの
   文が出ても動かない。

   ```slint
   TTextField {
       label: @tr("Personal Access Token");
       helper-text: ...;
       TButton { text: @tr("Register"); variant: ButtonVariant.primary; }
       if busy: TSpinner { size: 20px; }
   }
   ```

3. **入力の部品の高さはそろえる。** `TSelect` と枠のある `TButton`（`normal`・`primary`）の高さは、1 行の
   入力欄（`TTextField`）と同じ。値は `InputHeight`（`ui/components/input-height.slint`）が Slint の
   既定のスタイルの入力欄から測る 1 つの値で、px で決め打ちしない。並べた行が高くても引きのばさない。
   画面の側で入力の部品の高さを px で書かない。
4. **アイコンだけのボタンは、丸の中にアイコンを中央に置く。** `TIconButton` は、アイコン（`size`）の
   四方に同じ余白（`inset`、既定 8px）を足した丸で、どちらも整数の px に丸める（`size` 24px なら 40px の
   丸）。画面の側でアイコンの位置を足し引きしない。
5. **固定の幅に文字を入れない。** 文言（翻訳を含む）の長さで幅が変わる要素（ボタン・見出し・ラベル）は、
   中身に合わせた幅にする。入りきらない文字が、はみ出したり切れたりしないようにする。
6. **最小の大きさ（900×780）で、名前と見出しを省略しない。** 見出し・アカウントのログイン名・ボタンの
   文言は「…」で省略しない。省略してよいのは、利用者が入れた長い値（PR のタイトル・ブランチ名・
   リポジトリ名など）だけで、それには全体を出すツールチップを常に付ける。
7. **ライト / ダークのどちらでも、囲みが見える。** 箱（`TBox`）やカードは、どちらのテーマでも下地と
   見分けられる色にする。
8. **ダイアログのボタンは `TDialogActions` で並べる。** `TDialog` の下のボタンの行は、
   `TDialogActions`（`ui/components/feedback.slint`）を最後の子に置く。右寄せで「スピナー → 取り消し →
   実行」の順に並び、取り消し（キャンセル・あとで・閉じる）は枠の無い文字のボタン、実行は強調のボタンになる。
   閉じるだけのダイアログは `confirm-text` を空にする。処理中は `busy` でスピナーを取り消しの左に出す
   （行の縦の中央にそろう）。ボタンの行を `TButton` で組まない（`ui_rules.rs` のテストで確かめている）。

   ```slint
   TDialogActions {
       cancel-text: @tr("Cancel");
       confirm-text: @tr("Update");
       enabled: !processing;
       busy: processing;
       cancelled => { ... }
       confirmed => { ... }
   }
   ```

### ロジックと設定

ロジックは、UI にも通信にも依存しないものを `crates/tell-core` に置き、テストを付ける。OS から取る値
（フォルダの場所など）は `crates/tell-app` で取り、引数で `tell-core` に渡す。

設定（`settings.json`）の読み書きは `SharedSettings`（`update` / `try_update` / `subscribe`）だけを
通す。画面や機能ごとに設定の写しを持って保存しない。詳しくは `docs/rules/rust-settings.md`。

PAT は OS の資格情報の保存場所（macOS は Keychain、Windows は資格情報マネージャー）に置き、
`settings.json` には入れない。

利用者の入力を外部に問い合わせて確かめるとき、確かめた結果を使わずに保存できる入力（AI の API キー
など）は、拒むのを入力そのものが誤りと分かるときだけにする。一時的な失敗（429・5xx・通信の失敗など）
では受け入れて、確かめられなかったと警告で知らせる。保存に応答の値が要る入力（PAT から `login` を取る
など）は、確かめられなければ保存せず、入力の誤りと一時的な失敗を分けて知らせる。どの状態を入力の誤り
とするかは、問い合わせ先の仕様で決める（GitHub はレート制限を 403 でも返す）。詳しくは
`docs/rules/transient-failures.md`。対象（PR など）ごとの問い合わせの失敗をどう覚えて、いつ問い合わせ
直すかは `docs/rules/per-item-failures.md` にある。

### Application Distribution

- The Release workflow builds the Rust + Slint version, packages it with Velopack (`vpk pack`) and
  uploads it to GitHub Releases; the packaging scripts are in `packaging/` and the flow and
  artifacts are described in CONTRIBUTING.md ("Release Process", "Release Artifacts")
- The release version is `[workspace.package] version` in `Cargo.toml` (not `package.json`).
  Prepare Release bumps it with `.github/scripts/cargo-version.mjs`
- App ID / bundle ID: `net.noncore.tell`; Velopack `packId`: `tell`, channels `osx` / `win`
- Release asset names are defined once in `.github/scripts/release-state.mjs` (`releaseAssets`);
  the Release workflow checks them against the files `vpk` actually built before uploading
- The `vpk` version in `release.yml` (`VPK_VERSION`) must match the `velopack` crate in
  `Cargo.lock` (tests check that they match)
