# Testing Rules

- 分岐や状態遷移を含む純粋なロジックを追加・変更するときは、同じ変更内に自動テストを追加・更新する。
- 正常系だけでなく、欠損データ、重複候補、自己参照、循環、順序など、そのロジックが明示的に扱う境界条件をテストする。
- Rust のロジックは、UI にも通信にも依存しないものを `crates/tell-core` に置き、同じファイルの `#[cfg(test)]` にテストを書く。OS の値や外部の状態（フォルダ・資格情報・GitHub）は引数で渡し、テストでは一時フォルダや差し替えの実装を使う。実機の資格情報の保存場所や実際の GitHub を使うテストは `#[ignore]` にする。
- 外部への問い合わせで利用者の入力を確かめるときは、入力の誤り（どの状態かは問い合わせ先の仕様で決める）と一時的な失敗（429・5xx・通信の失敗など）の両方をテストする（`docs/rules/transient-failures.md`）。設定の外にあるもの（資格情報の保存場所のキーや PAT など）を消す処理は、結びつく設定の値が保存されたファイルでもそろうことをテストする（`docs/rules/rust-settings.md` の「依存するものを消したら、結びつく設定の値もそろえる」）。
- リリース用スクリプト（`.github/scripts/*.mjs`）は、同じフォルダの `*.test.mjs`（vitest）にテストを書く。
- コミット前に `cargo fmt --all --check`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test --workspace` を実行し、成功を確認する。`.github/scripts/` や整形の対象のファイルを変えたときは `npm run fix`（整形と `npm test`）も実行する。
