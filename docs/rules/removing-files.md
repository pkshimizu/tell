# ファイルを消すときのルール

ファイルやディレクトリを消す・名前を変えるとき、また設定の項目（`package.json` の `version` など）を
消すときに守ること。レビューで指摘された見落とし（#256）をまとめる。

## 消したものへの参照を `git grep` で確かめる

消したあとに、消したパスとファイル名で `git grep` し、残っている参照を直す。コードだけでなく、
次の場所も調べる。ビルドやテストが通っても、ここに残った参照は見つからない。

- コメント（Rust の `//!`、`.slint` の `//`、SVG・HTML の `<!-- -->` など）
- ドキュメント（`README.md`・`CONTRIBUTING.md`・`CLAUDE.md`・`docs/`・`.claude/rules/`）
- 設定（`.github/workflows/`、`package.json` の scripts、`.gitignore`・`.prettierignore`、`Cargo.toml`）
- 生成されたファイル（`package-lock.json`・`Cargo.lock`）

パスの一部（`build/icon.png` なら `build/` と `icon.png`）でも検索する。書き方が違う参照
（`./build/icon.png`、`build\icon.png`）も拾える。

```bash
# ✅ Good: 消したディレクトリごとに、パスで検索する（計画の記録 docs/plans/ は除く）
git grep -n -e 'src/' -e 'spikes/' -e 'build/' -- ':!docs/plans/'
git grep -n 'icon.png'

# ✅ Good: パスを書かずに消したものを指すコメント（「今の TBox」など）も探す。
# Rust 版の今の状態を指す正しい「今の」もかかるので、1 件ずつ読んで消したものを指すものだけ直す
git grep -n -e '今の' -e '現行の' -- ':!docs/plans/'

# ❌ Bad: コードだけを検索する。コメントやドキュメントの参照が残る
git grep -n 'build/icon.png' -- '*.rs' '*.mjs'
```

PR の本文には、検索した言葉と範囲を書く（レビュアーが同じ検索をやり直せるように）。

## コメントやドキュメントは、消したことが分かる書き方にする

「どこから移したか」を書いたコメントは、消したあとも経緯として残してよい。ただし移植元や消したものを
「今の」「現行の」と書かず、「Electron 版の」のように出どころを明記する。読んだ人が、無いファイルを
探して迷わない。移植した部品が移植元と同じ名前のときは、「今の」だと自分自身と比べているようにも読める。

```svg
<!-- ✅ Good -->
<!-- Electron 版のアイコン（#223 で消した build/icon.png）を写したもの。 -->

<!-- ❌ Bad: build/icon.png が今もあるように読める -->
<!-- 今のアイコン（build/icon.png）を写したもの。 -->
```

```slint
// ✅ Good
// 説明文などを囲む箱（Electron 版の TBox。MUI の boxBackground の色）。

// ❌ Bad: すぐ下で定義する Slint の TBox と比べているように読める
// 説明文などを囲む箱（今の TBox。MUI の boxBackground の色）。
```

今は無いコードの構成や手順を説明している節（`CLAUDE.md` の構成・コマンドなど）は、消すか、
今のコードに合わせて書き直す。計画の記録（`docs/plans/`）は書き換えず、必要なら注記を足す。

## 生成されたファイルは、元の変更に合わせて作り直す

`package.json` や `Cargo.toml` を変えたら、lock も合わせる（`npm install --package-lock-only`、
`cargo update -w` など）。作り直したら、依存の版が変わっていないことを差分で確かめる。

npm は、`package.json` から `version` を消しても、lock の一番上の `version` を消さない。
作り直したあとも、消した項目が lock に残っていないかを確かめ、残っていれば手で消す
（消したあとに `npm install --package-lock-only` を実行して差分が出なければよい）。
