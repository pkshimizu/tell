# 翻訳

画面の文言の翻訳（#132）を置くフォルダ。`crates/tell-app/build.rs` が、ここに `.po` があれば実行ファイルに
組み込む。

- 置き場所: `ui/translations/<言語>/LC_MESSAGES/tell-app.po`（例: `en/LC_MESSAGES/tell-app.po`）
- 文言は `.slint` の `@tr()` で書き、`slint-tr-extractor` で `.pot` を作ってから `.po` にする
- 実行時の言語の切り替えは `slint::select_bundled_translation()` で行う
