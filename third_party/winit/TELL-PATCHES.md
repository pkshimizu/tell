# tell が winit に入れた変更

このディレクトリは、crates.io の [winit](https://github.com/rust-windowing/winit) **0.30.13** の写しに、
tell が手を入れたもの。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、Slint（`i-slint-backend-winit`）が
使う winit をこの写しに差し替えている（#304）。

- 元: crates.io の `winit-0.30.13.crate`（sha256 `a6755fa58a9f8350bd1e472d4c3fcc25f824ec358933bba33306d0b63df5978d`）を
  展開したもの。手を入れる前の状態は、このディレクトリを足した最初のコミットにある
- ライセンス: Apache License 2.0（`LICENSE`。元のまま残す）。変えたファイルには、変えたことと理由を
  コメントで書いてある（Apache-2.0 の 4(b)）

## 手を入れた理由

Mac App Store の審査（#273、0.4.0）が、非公開 API の参照で止まった（ガイドライン 2.5.1。
`_CGSSetWindowBackgroundBlurRadius`）。winit の macOS の実装は、ウィンドウの背景をぼかす `set_blur` を
非公開 API の `CGSMainConnectionID` と `CGSSetWindowBackgroundBlurRadius` で作っている。ウィンドウを作る
処理から呼ばれうるので、tell がぼかしを使っていなくても、リンカーが参照を消さない。winit の 0.30 系は
0.30.13 が最新で、版を上げて直す方法が無い。

## 変えたところ

- `src/platform_impl/macos/ffi.rs`: `CGSMainConnectionID` と `CGSSetWindowBackgroundBlurRadius` の宣言と、
  それだけが使っていた import（`NSInteger`・`AnyObject`）を消した
- `src/platform_impl/macos/window_delegate.rs`: `set_blur` を何もしない関数にした（macOS ではぼかしが
  効かなくなる。tell は使っていない）。呼び出し元は変えていない

ほかのファイルは元のまま。整形もし直していない（`Cargo.toml` の `[workspace] exclude` で `cargo fmt` /
`cargo clippy` の対象から外し、`.prettierignore` で prettier の対象から外している）。

## 見張り

- `.github/scripts/version-sync.test.mjs`: `Cargo.lock` の winit がこの写しを指していること（registry の
  `source` が無いこと）と、版がこの写しの `Cargo.toml` と同じことを確かめる。Slint が要る winit の版を
  上げると、`[patch]` は警告だけを出して使われなくなるため
- `packaging/macos/mas/check-private-api.sh`: MAS 版の実行ファイルの未定義のシンボル（`nm -u`、すべての
  アーキテクチャ）に `_CGS*`・`_SLS*` があれば失敗する。CI（`ci.yml` の rust の macOS）と Release workflow
  （`build-pkg.sh` の中）で動く

## winit を上げるとき

Slint が新しい winit を要るようになったら（上のテストが落ちる）:

1. 新しい版の `.crate` を crates.io から取り、このディレクトリを丸ごと置き換える（`TELL-PATCHES.md` は残す）。
   元のままの状態で一度コミットすると、手を入れた差分を見やすい
2. 新しい版でも非公開 API を使っているか確かめる（`grep -rn 'CGS\|SLS' src/platform_impl/macos`）。
   使っていれば、上の「変えたところ」と同じ直しを入れ、変えたことと理由のコメントを付ける。もう使って
   いなければ、`[patch.crates-io]` とこのディレクトリを消してよい（そのときは見張りのテストも直す）
3. このファイルの版・sha256・変えたところを書き直す
4. `cargo update -p winit` などで `Cargo.lock` を写しに向け、MAS 版をビルドして
   `packaging/macos/mas/check-private-api.sh` が通ることを確かめる
