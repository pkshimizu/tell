# tell のコンテキスト

開発に関わる人とエージェント（Tasuki の司令塔・各エージェント）が、最初に読む前提。

## プロダクト

tell は、登録した GitHub リポジトリから Open なプルリクエストを集めて一覧表示するデスクトップアプリ
（macOS / Windows）。GitHub の Personal Access Token（PAT）でアカウントを登録し、監視するリポジトリを
選ぶ。一覧は自動で更新され、レビューの状況・CI の結果・スタックした PR のツリーを表示する。配布は
GitHub Releases で、アプリ内アップデートに対応している。

## 今の状況: Rust + Slint への移植（残りは切り替えのリリース）

- アプリは Rust + Slint で作り直した（macOS と Windows を同じリリースで出す。自動更新は Velopack）。
  コードは、リポジトリのルートの Cargo の workspace（`crates/tell-core`、`crates/tell-app`）と
  `ui/`（`.slint`）にある。
- 計画: `docs/plans/done/20261202-port-to-rust-slint.md`。トラッキングの Issue: #224
- Electron 版（`src/` など）と調査用の試作（`spikes/`）は #223 で消した。Electron 版を使っている人が
  いないので、切り替えのリリースを待たずに先に消した（人の判断）。
- 残りは、Rust 版への切り替えのリリース（#222、0.3.0）。人が行う。
- 機能を足す Issue（#132 / #159 / #160 / #161 / #179 など）は、切り替えのリリース（#222）のあとに
  Rust 版で行う。

## 進め方（司令塔への方針）

- **`manual` ラベルの Issue は人が行う**。Ready に上げず、エージェントに着手させない。人が作業して閉じる。
  `manual` の Issue を待っている Issue は、それが閉じるまで始めない。
- Issue の依存関係は、本文の「依存」欄（`blocked by #番号`）に書いてある。依存先がすべて閉じるまで、
  Ready に上げない。
- 依存の無い Issue は並行して進めてよい。
- 調査の Issue（試作）では、試作のコードと手順書を作るところまでがエージェントの範囲。結果の判断は、
  対になる `manual` の Issue で人が行う。
- プランと食い違う判断が要るときは、勝手に決めず質問チャンネルで聞く。
- **リリース PR（`release` ラベル、`release/v*` ブランチ）はマージしない**。マージするとリリースが
  始まるので、人がマージする。リリースの準備（Prepare Release の実行）も人が行う。

## 決まり

- 文章（Issue・PR・コミットメッセージ・ドキュメント）は日本語で書く。
- ブランチ名は `feature/*`（`.claude/rules/pull-request.md` の「Branch Naming」）。
- コミットの前に `npm run fix`（prettier の整形と、リリース用スクリプトのテスト）を実行する
  （`.claude/rules/commit.md`）。Rust のコードを変えたときは `cargo fmt` / `cargo clippy -D warnings` /
  `cargo test` も通す。
- 分岐や状態遷移を含むロジックにはテストを付ける（`docs/rules/testing.md`）。
- `.github/workflows/` を変えるときは `docs/rules/ci-workflow.md` に従う。
- bash のスクリプト（`*.sh`、ワークフローの `run:`）を書くときは `docs/rules/shell-script.md` に従う。
- ファイルやディレクトリを消す・名前を変えるときは `docs/rules/removing-files.md` に従う
  （`git grep` で、コメント・ドキュメント・設定に残る参照まで確かめる）。
- 設定（`settings.json`）を読み書きするときは `docs/rules/rust-settings.md` に従う（資格情報の保存場所の
  キーや PAT など、設定の外にあるものを消したら、結びつく設定の値もそろえる）。
- 利用者の入力を外部に問い合わせて確かめるときは `docs/rules/transient-failures.md` に従う（確かめた
  結果を使わずに保存できる入力は、拒むのを入力そのものが誤りと分かるときだけにし、一時的な失敗のときは
  受け入れて警告で知らせる。保存に応答の値が要る PAT などは、保存せずに入力の誤りと一時的な失敗を分けて
  知らせる）。
- PR などの対象 1 件ごとに外部の API に問い合わせて結果を保存するときは `docs/rules/per-item-failures.md`
  に従う（対象の内容が原因の失敗は、指紋と一緒に覚えて内容が変わるまで問い合わせ直さない。一時的な失敗は
  覚えずに次の取得で問い合わせ直す）。
- 画面（`ui/screens`）は、自前の部品（`ui/components`）だけを使う。詳しくは `CLAUDE.md`。
- PR は CI（`.github/workflows/ci.yml` の `check`）の合格がマージの条件。
