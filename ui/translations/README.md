# 翻訳

画面の文言の翻訳（#132）を置くフォルダ。`crates/tell-app/build.rs` が、ここの `.po` を実行ファイルに
組み込む。

- 置き場所: `ui/translations/<言語>/LC_MESSAGES/tell-app.po`（今は `ja` だけ。英語は元の文言なので無い）
- 文言は `.slint` の `@tr()` に英語で書き、`slint-tr-extractor` で `.pot` を作ってから `msgmerge` で
  `.po` を更新する（手順は CONTRIBUTING.md の「翻訳（英語 / 日本語）」）
- 訳の抜けは `crates/tell-app/src/translations.rs` のテストで確かめる
- 実行時の言語の切り替えは `crates/tell-app/src/language.rs` が `slint::select_bundled_translation()` で行う
