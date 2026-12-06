# tell のコンテキスト

開発に関わる人とエージェント（Tasuki の司令塔・各エージェント）が、最初に読む前提。

## プロダクト

tell は、登録した GitHub リポジトリから Open なプルリクエストを集めて一覧表示するデスクトップアプリ
（macOS / Windows）。GitHub の Personal Access Token（PAT）でアカウントを登録し、監視するリポジトリを
選ぶ。一覧は自動で更新され、レビューの状況・CI の結果・スタックした PR のツリーを表示する。配布は
GitHub Releases で、アプリ内アップデートに対応している。

## 今の状況: Rust + Slint への移植中

- 今のアプリは Electron + React + TypeScript（`src/`）。これを Rust + Slint で作り直し、macOS と Windows を
  同じリリースで出す移植を進めている。自動更新は Velopack に替える。
- 計画: `docs/plans/done/20261202-port-to-rust-slint.md`。トラッキングの Issue: #224
- 移植の間、Electron 版には不具合の修正だけを入れる。機能を足す Issue（#132 / #159 / #160 / #161 / #179
  など）は、Rust 版への切り替えのリリース（#222）のあとに Rust 版で行う。
- Rust 版のコードは、リポジトリのルートの Cargo の workspace（`crates/tell-core`、`crates/tell-app`）と
  `ui/`（`.slint`）に置く（#212 で作る）。調査用の試作は `spikes/` に置き、本番のコードと混ぜない
  （`spikes/` は #223 で消す）。
- 切り替えのリリースのあと、Electron のコード（`src/` など）は #223 で消す。

## 進め方（司令塔への方針）

- **`manual` ラベルの Issue は人が行う**。Ready に上げず、エージェントに着手させない。人が作業して閉じる。
  `manual` の Issue を待っている Issue は、それが閉じるまで始めない。
- Issue の依存関係は、本文の「依存」欄（`blocked by #番号`）に書いてある。依存先がすべて閉じるまで、
  Ready に上げない。
- 優先して進める Issue: #227（Slint の試作）。#210（人の確認）の結果で、移植を Slint で進めるかが
  決まり、#212 以降の移植はすべてこれを待つため。
- 依存の無い Issue は並行して進めてよい。
- 調査の Issue（`spikes/`）では、試作のコードと手順書を作るところまでがエージェントの範囲。結果の判断は、
  対になる `manual` の Issue で人が行う。
- プランと食い違う判断が要るときは、勝手に決めず質問チャンネルで聞く。
- **リリース PR（`release` ラベル、`release/v*` ブランチ）はマージしない**。マージするとリリースが
  始まるので、人がマージする。リリースの準備（Prepare Release の実行）も人が行う。

## 決まり

- 文章（Issue・PR・コミットメッセージ・ドキュメント）は日本語で書く。
- ブランチ名は `feature/*`（`.claude/rules/pull-request.md` の「Branch Naming」）。
- コミットの前に `npm run fix` を実行する（`.claude/rules/commit.md`）。Rust のコードを変えたときは
  `cargo fmt` / `cargo clippy -D warnings` / `cargo test` も通す。
- 分岐や状態遷移を含むロジックにはテストを付ける（`docs/rules/testing.md`）。
- `.github/workflows/` を変えるときは `docs/rules/ci-workflow.md` に従う。
- bash のスクリプト（`*.sh`、ワークフローの `run:`）を書くときは `docs/rules/shell-script.md` に従う。
- 画面（Electron 版の `src/renderer/routes` / `features`、Rust 版の `ui/screens`）は、自前の部品
  （`components`）だけを使う。詳しくは `CLAUDE.md`。
- PR は CI（`.github/workflows/ci.yml` の `check`）の合格がマージの条件。
