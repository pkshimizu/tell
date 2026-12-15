# Contributing to tell

This document provides information for developers who want to contribute to tell.

## 開発

tell は Rust + [Slint](https://slint.dev) のデスクトップアプリ（macOS / Windows）。コードはリポジトリの
ルートの Cargo の workspace にある。Electron 版（`src/`）は #223 で消した。移植の経緯とプランは
`docs/plans/done/20261202-port-to-rust-slint.md`（#224）。

### 必要なもの

- Git
- [rustup](https://rustup.rs/)。Rust の版は `rust-toolchain.toml` で決めてあり、`cargo` を初めて動かした
  ときに rustup が入れる（自動で入らないときは `rustup toolchain install`）
- macOS: Xcode の Command Line Tools
- Windows: Visual Studio の Build Tools（C++ のワークロードと Windows SDK。リソースの埋め込みに `rc.exe`
  を使う）
- Node.js 22 と npm（リリース用スクリプト `.github/scripts/*.mjs` のテストと、リポジトリ全体の整形に
  使う。アプリのビルドには要らない）

```bash
$ git clone https://github.com/pkshimizu/tell.git
$ cd tell
$ npm ci
```

エディタは、[rust-analyzer](https://rust-analyzer.github.io/) と Slint の拡張（VS Code の
[Slint](https://marketplace.visualstudio.com/items?itemName=Slint.slint) など）を入れると、`.slint` の
補完とプレビューが使える。

### 構成

```
Cargo.toml              # workspace。版は [workspace.package] の version（リリースの版の正）
rust-toolchain.toml     # Rust の版
crates/
├── tell-core/          # UI にも通信にも依存しないロジック（テストはここに厚く書く）
└── tell-app/           # 実行ファイル（tell / tell.exe）。build.rs で ui/ をコンパイルする
ui/
├── app-window.slint    # ウィンドウ・サイドバー・macOS のメニュー（build.rs の入口）
├── app-state.slint     # Rust とつなぐ global（画面の状態、トーストの種類 + 値と文言）
├── theme.slint         # 色と文字の大きさ（ライト / ダーク）
├── components/         # 自前の部品（ボタン・入力欄・モーダル・トーストなど）
├── icons/              # アイコンの SVG
├── screens/            # 画面（components/ の部品と theme.slint だけを使う）
└── translations/       # 翻訳の .po（#132。build.rs が組み込む。「翻訳（英語 / 日本語）」）
assets/                 # アイコン（icns / ico / PNG。scripts/generate-icons.sh で作る）
design/                 # アイコンのデザイン（app-icon.pen）と書き出した PNG（exports/）
scripts/                # アイコンの生成（generate-icons.sh）
packaging/macos/        # .app の組み立て（build-app.sh）と Velopack のパッケージ作り（pack.sh）
├── mas/                # Mac App Store 版の .pkg 作り（build-pkg.sh）
packaging/windows/      # Velopack のパッケージ作り（pack.ps1）
.github/scripts/        # リリースの workflow が使うスクリプト（*.mjs）とテスト（vitest）
site/                   # LP（tell.noncore.net）
docs/                   # プラン（plans/）と決まり（rules/）
package.json            # リリース用スクリプトのテスト（vitest）と整形（prettier）だけに使う
```

設定とログのフォルダ（`crates/tell-core/src/app_dirs.rs`）:

| OS      | 設定フォルダ                                      | ログフォルダ                        |
| ------- | ------------------------------------------------- | ----------------------------------- |
| macOS   | `~/Library/Application Support/net.noncore.tell/` | `~/Library/Logs/net.noncore.tell/`  |
| Windows | `%APPDATA%\noncore\tell\config\`                  | `%LOCALAPPDATA%\noncore\tell\logs\` |

Electron 版の設定フォルダ（`tell/`。Electron 版を消しても残る）とは分けている。

保存するもの（#216）:

| もの                   | 場所                                                                                                                 |
| ---------------------- | -------------------------------------------------------------------------------------------------------------------- |
| PAT                    | OS の資格情報の保存場所（service `net.noncore.tell.github`、account はアカウントの ID）                              |
| AI の API キー（#159） | OS の資格情報の保存場所（service `net.noncore.tell.ai.anthropic` / `net.noncore.tell.ai.openai`、account `api-key`） |
| アカウント・表示の設定 | 設定フォルダの `settings.json`（PAT・API キーは入れない。AI の有効 / 無効は `ai`）                                   |
| ログ                   | ログフォルダの `tell.log`（10 MB で `tell.old.log` に切り替える）                                                    |
| 取得した PR の履歴     | 設定フォルダの `pull_requests.sqlite3`（30 日・1 PR あたり 100 件を超えた分は消す）                                  |
| AI の判定（#161）      | 同じ `pull_requests.sqlite3` の `pull_request_assessments`（PR ごとに最新の 1 つ。履歴と一緒に消す）                 |

- `settings.json` を読めなかったときは、元のファイルを `settings.json.broken-{日時}` に写して残し、
  読める項目だけで動かす（`crates/tell-core/src/settings_recovery.rs`）
- `pull_requests.sqlite3` が SQLite のファイルでない・壊れているときは、元のファイルを
  `pull_requests.sqlite3.broken-{日時}` に移して作り直す（移したことをログに 1 回出す）。新しい版の
  アプリが書いたもの（スキーマの版が先に進んでいる）は移さず、そのアプリでは履歴を保存しない
  （`crates/tell-core/src/snapshot_file.rs`）
- PR の内容が原因で AI が判定できなかった PR（断られた・応答が切れたなど）は、同じファイルの
  `pull_request_assessment_failures` に AI に渡した内容の指紋と一緒に保存し、PR が変わるまで頼み直さない
  （履歴と一緒に消す）
- 初めての起動で、Electron 版の `config.json`（設定フォルダの `tell/`）を取り込む。取り込んだことは
  `settings.json` の `electron_import` に記録する。消すと、次の起動でもう一度取り込む
  （`crates/tell-app/src/migration.rs`）。Mac App Store 版（`mas` のフィーチャー）は App Sandbox の外を
  読めないので取り込まない。Sandbox の中では、設定フォルダとログフォルダは
  `~/Library/Containers/net.noncore.tell/Data/` の下になる

### 動かす・確かめる

```bash
# ウィンドウが開く。開発のビルドでは、サイドバーの Debug（虫のアイコン。Cmd/Ctrl+Shift+D でも開く）に
# Debug Store ビューア（settings.json の中身。秘密の値は伏せる。設定フォルダを開ける）と共通の部品の
# 見本があり、テーマを切り替えてライト / ダークの見た目を確かめられる
# 起動時に設定とログのフォルダをログに出す
# 注意: Electron 版の設定があると取り込む（PAT は Keychain / 資格情報マネージャーに置く）
$ cargo run

# コミットの前に通す（CI の rust ジョブも同じことを macOS と Windows で行う）
$ cargo fmt --all
$ cargo clippy --workspace --all-targets -- -D warnings
$ cargo test --workspace

# リポジトリ全体の整形（prettier）と、リリース用スクリプトのテスト（vitest）。
# CI の check ジョブは npm run format:check と npm test を行う
$ npm run fix

# 実機の資格情報の保存場所と、実際の GitHub を使うテスト（ふだんは動かさない）
$ cargo test -p tell-app -- --ignored keyring
$ TELL_TEST_GITHUB_TOKEN=<PAT> cargo test -p tell-app -- --ignored real_github --nocapture
```

macOS の開発のビルドでは、起動したときに Keychain へのアクセスの許可を求められることがある。PAT を
置いた Keychain の項目は、置いたアプリの署名に結び付くため、ビルドし直して署名（開発のビルドでは
ad-hoc の署名）が変わると、別のアプリとして扱われる。「常に許可」を選べば続けて使える。リリースの
ビルドは同じ証明書で署名するので、更新しても求められない。

### 翻訳（英語 / 日本語）

画面の言語は、設定の画面の General の「Language」（System / English / 日本語）で選ぶ（#132）。選んだ
言語は `settings.json` の `language`（`system` / `en` / `ja`）に保存し、`slint::select_bundled_translation`
で再起動せずに切り替える（`crates/tell-app/src/language.rs`）。System のときは OS の言語が日本語なら
日本語、それ以外は英語にする（`crates/tell-core/src/language.rs`）。

- 画面の文言は、英語で `.slint` の `@tr()` に書く。英語は元の文言なので訳を持たない
- 訳は `ui/translations/ja/LC_MESSAGES/tell-app.po` に置き、build.rs が実行ファイルに組み込む。訳の
  文脈（`msgctxt`）は、`@tr()` を書いた component / global の名前になる（同じ文言でも、別の component
  なら別に訳す）
- Rust からは文言を渡さず、「種類 + 値」を渡して画面の側で `@tr()` にする（トースト・相対時刻など）。
  日時の書式（PAT の有効期限）は、Rust で言語に合わせて作る（`format_date_time`）
- Debug の画面（開発のビルドだけ）は訳さない

`@tr()` の文言を足す・変えたら、`.pot` を作り直して `.po` を更新する。要るもの:
`slint-tr-extractor`（`slint` と同じ版）と gettext（`msgmerge`）。

```bash
# 初回のみ（macOS の gettext は Homebrew で入れる）
$ cargo install slint-tr-extractor --version 1.19.1 --locked
$ brew install gettext

# 1. @tr() から .pot を作る（作った .pot はコミットしない。target/ の下に置く）
$ mkdir -p target/i18n
$ slint-tr-extractor -d tell-app --package-name tell -o target/i18n/tell-app.pot $(find ui -name '*.slint' | sort)

# 2. .po を更新する。足した文言は msgstr が空で入り、使われなくなった文言は #~ になる
$ msgmerge --update --backup=none --no-location --no-fuzzy-matching \
    ui/translations/ja/LC_MESSAGES/tell-app.po target/i18n/tell-app.pot
$ msgattrib --no-obsolete -o ui/translations/ja/LC_MESSAGES/tell-app.po \
    ui/translations/ja/LC_MESSAGES/tell-app.po

# 3. msgstr が空のところを訳す（{} の数は元の文言とそろえる）

# 4. 訳の抜けが無いことを確かめる（cargo test --workspace にも含まれる。CI でも動く）
$ cargo test -p tell-app translations
```

4 のテスト（`crates/tell-app/src/translations.rs`）は、`ui/` の `@tr()` のすべてに、空でも fuzzy でも
ない訳があること、`{}` の数が合うこと、使われなくなった訳が残っていないことを確かめる。失敗したら、
出てきた場所の文言を 1〜3 の手順で直す。

言語を足すときは、`msginit` で `ui/translations/<言語>/LC_MESSAGES/tell-app.po` を作り、
`tell_core::language` の `LanguageSetting` と `Language`、設定の画面の選択肢、`translations.rs` の
`LANGUAGES` に足す。

### アイコンを更新する

アイコンのデザインは `design/app-icon.pen`（Pencil）にある。1024×1024 のフレームが 2 つあり、同じベルの
部品（`Bell Mark`）を共有している。

- `icon-full`（`design/exports/icon-full-1024.png`）: 余白なしのフルサイズ。Windows の `.ico`、ウィンドウの
  アイコン、README・LP のロゴ、App Store の掲載用に使う
- `icon-macos`（`design/exports/icon-macos-1024.png`）: Apple のガイドラインに沿った余白付き（824px の
  角丸四角を中央に置き、周り 100px は透明）。macOS の `.icns`（`.app`・Mac App Store 版・`vpk pack --icon`）
  に使う

```bash
# 1. Pencil で design/app-icon.pen を編集する
# 2. 2 つのフレームを 1024×1024 の PNG で design/exports/ に書き出す（ファイル名は上のとおり）
# 3. アイコン一式を作り直す（macOS。magick は brew install imagemagick で入れる）
$ scripts/generate-icons.sh
```

`scripts/generate-icons.sh` が作るもの（生成したファイルもコミットする。ビルドの時には作らない）:

- `assets/icon.icns`: icon-macos から。16〜512 とそれぞれの @2x（1024px の `icon_512x512@2x.png` を含む）
- `assets/icon.ico`: icon-full から。16 / 24 / 32 / 48 / 64 / 128 / 256
- `assets/icon.png`: icon-full の 512px。Slint のウィンドウのアイコン（`ui/app-window.slint`）と README のロゴ
- `site/images/icon.png`: icon-full の 512px。LP のロゴと favicon

### macOS の .app を組み立てる

```bash
# リリースのビルドで target/macos/tell.app を作る（署名なし。開発のビルドなら PROFILE=dev）
$ packaging/macos/build-app.sh
$ open target/macos/tell.app
```

Info.plist は `packaging/macos/Info.plist.in` から作り、bundle ID は `net.noncore.tell`、版は
`Cargo.toml` の `[workspace.package]` の version を入れる。`UNIVERSAL=1` を付けると、arm64 と x86_64 で
ビルドして `lipo` で Universal にする（リリースと同じ。`rustup target add aarch64-apple-darwin
x86_64-apple-darwin` で 2 つのターゲットを入れておく）。

### Velopack のパッケージを手元で作る

リリースと同じパッケージを、署名なしで作れる。要るもの: .NET 8 SDK と `vpk`（`velopack` クレートと
同じ版。`release.yml` の `VPK_VERSION`）。

```bash
$ dotnet tool install --global vpk --version 1.2.161

# macOS: target/velopack/osx/ にできる
$ UNIVERSAL=1 packaging/macos/build-app.sh
$ VERSION=0.3.0 packaging/macos/pack.sh

# Windows（PowerShell）: target/velopack/win/ にできる
> cargo build --release --locked -p tell-app --target x86_64-pc-windows-msvc
> $env:VERSION = '0.3.0'; ./packaging/windows/pack.ps1
```

`VERSION` はアプリの版（`Cargo.toml`）と同じにする。`BASE_URL` に前の版の Release のダウンロードの URL
（`https://github.com/{owner}/{repo}/releases/download/v{version}`）を渡すと、前の版のパッケージを取って
きて差分（`*-delta.nupkg`）も作る。署名・公証の環境変数は各スクリプトの先頭のコメントにある。

### アプリ内アップデート（Velopack）

`crates/tell-app/src/updater.rs` が Velopack で更新する（#219）。Velopack を使うのはこのファイルだけ。

- 更新するのは、Velopack でインストールしたリリースのビルドだけ。開発のビルド（`cargo run`）と、
  Velopack でインストールしていないもの（`target/release/tell` を直接動かしたときなど）は更新せず、
  設定の画面のアップデートのカードに理由を出す
- 更新は `https://github.com/pkshimizu/tell/releases/latest/download/` から取る。テスト用の Release で
  確かめるときは、ビルドのときに `TELL_UPDATE_REPO=owner/name` を指定すると、そのリポジトリから取る
- Cargo のフィーチャー: `velopack`（既定）で Velopack を入れる。Mac App Store 版（#180）は
  `--no-default-features --features mas` でビルドし、Velopack を入れない（`--features mas` だけでは、
  既定の `velopack` と重なるのでビルドをエラーにしている）

```bash
$ cargo clippy -p tell-app --all-targets --no-default-features --features mas -- -D warnings
$ cargo test -p tell-app --no-default-features --features mas
```

### Mac App Store 版の .pkg を作る

`packaging/macos/mas/build-pkg.sh` が、Mac App Store 向けの `.pkg` を作る（#180。GitHub Releases 向けの
Velopack のものとは別）。

1. `--no-default-features --features mas` で arm64 と x86_64 をビルドし、Universal の `tell.app` を
   組み立てる（Velopack が入っていないことも確かめる）。Info.plist には、`packaging/macos/Info.plist.in`
   に `LSApplicationCategoryType`（`public.app-category.developer-tools`）と
   `ITSAppUsesNonExemptEncryption`（`false`）を足す
2. Provisioning Profile を `Contents/embedded.provisionprofile` に埋め込み、App Sandbox の entitlements
   （`packaging/macos/mas/tell.entitlements`。`app-sandbox` と `network.client`。App ID とチーム ID は
   Provisioning Profile から足す）を付けて、Apple Distribution の証明書で `codesign` する
3. `productbuild` で `target/mas/tell-{版}-mas.pkg` を作り、Mac Installer Distribution の証明書で署名する

```bash
$ APPLE_DISTRIBUTION_IDENTITY="Apple Distribution: Name (TEAMID)" \
  APPLE_INSTALLER_IDENTITY="3rd Party Mac Developer Installer: Name (TEAMID)" \
  PROVISIONING_PROFILE=path/to/tell.provisionprofile \
  packaging/macos/mas/build-pkg.sh

# 証明書が無い手元: ad-hoc で署名した Sandbox の .app（target/mas/tell.app）だけを作る
$ ADHOC=1 packaging/macos/mas/build-pkg.sh
```

証明書がキーチェーンに無いときは、署名の手前で止まる。Provisioning Profile（`*.provisionprofile`）は
コミットしない（`.gitignore`）。ほかの環境変数はスクリプトの先頭のコメントにある。

`.app` を組み立てたあと、実行ファイルが非公開 API（`_CGS*`・`_SLS*` のシンボル）を参照していないことを
`packaging/macos/mas/check-private-api.sh` で確かめ、参照していれば止まる（#304。審査のガイドライン 2.5.1）。
手元のビルドも同じスクリプトで確かめられる（例:
`packaging/macos/mas/check-private-api.sh target/mas/tell.app/Contents/MacOS/tell`）。

Release workflow（#183）は、`STAGE=app`（ビルドして署名していない `.app` を作る）と `STAGE=sign`
（その `.app` を署名して `.pkg` にする）を別のジョブで実行し、`.pkg` を App Store Connect に上げる
（「Release Process」）。

App Store Connect には、前に上げたビルドより大きい `CFBundleVersion`（ビルド番号）でないと上げられない。
ビルド番号の付け方は次のとおりにそろえる。

- Release workflow は、workflow の run number（`github.run_number`。例: 57）を `BUILD_NUMBER` に使う
- 手で上げるときは、Actions の Release workflow のそれまでの run number より大きい**整数**を
  `BUILD_NUMBER` に渡す（例: `BUILD_NUMBER=1000`）。`BUILD_NUMBER` を省くと既定の版の形（例: `0.4.0`）
  になり、CI で上げた番号より小さくなって断られるので、省くのは App Store Connect に上げない手元の確認だけ
- 手で上げたあとは、CI の run number がその番号を超えるまで、CI のアップロードが断られる。手で上げるのは
  CI が使えないときに限る
- `release.yml` の名前を変えたり作り直したりすると、run number は 1 に戻る。そのときは、前に上げたビルド
  番号より大きくなるよう、workflow の `BUILD_NUMBER` に番号を足す（例: `run_number` に 1000 を足す）

Apple Distribution の証明書と App Store 向けの Provisioning Profile で署名した `.app` は、手元では
起動しない。Sandbox の中の動きは、次のどちらかで確かめる。

- **本番と同じ条件**（Keychain に資格情報を保存できることを含む）: TestFlight（Mac）で入れて確かめる。
  または、`APPLE_DISTRIBUTION_IDENTITY` に Apple Development の証明書、`PROVISIONING_PROFILE` に
  Mac App Development の Provisioning Profile（同じ App ID。その Mac を登録したもの）を渡して作り、
  `target/mas/tell.app` を起動する。どちらも entitlements に `com.apple.application-identifier` と
  `com.apple.developer.team-identifier` が入るので、Keychain のアクセスグループが本番と同じになる
- **`ADHOC=1` の ad-hoc 版**: Sandbox で起動すること、GitHub の API に通信できること、設定が
  `~/Library/Containers/net.noncore.tell/` に保存されること、アップデートのカード、Electron 版の設定を
  取り込まないことは確かめられる。application-identifier と team-identifier が入らないので、Keychain に
  資格情報を保存できるか（と保存先のアクセスグループ）は本番と同じ条件では確かめられない

Windows の実行ファイルのアイコンと版のリソースは、`crates/tell-app/build.rs` が `winresource` で埋め込む
（`assets/icon.ico` と `Cargo.toml` の版）。

### LP（site/）

`site/` は LP（`https://tell.noncore.net/`）で、ビルドの無い静的なサイト（`index.html`・`style.css`・
`app.js`・`images/`・`privacy.html`）。Cloudflare Pages で配信している（#251）。

- **`main` への push で自動で反映される**。Cloudflare Pages が `main` の `site/` をそのまま配信する。
  `main` のコミットに「Cloudflare Pages」のチェックが付き、その結果で反映を確かめられる。今は `site/` 以外だけを変えた push でもデプロイが
  走る（変えたくなったら、Cloudflare Pages の設定のビルドのウォッチパスで `site/*` に絞る）
- **プライバシーポリシー**（`site/privacy.html`。`https://tell.noncore.net/privacy`）は、App Store
  Connect のプライバシーポリシーの URL に登録している（「Submitting to the Mac App Store」）。アプリが
  送る・保存するものを変えたら、このページも直す。Cloudflare Pages は `/privacy.html` を 308 で
  `/privacy` に転送するので、App Store Connect には転送の無い `https://tell.noncore.net/privacy` を登録する
- 手元では `site/index.html` をブラウザで開いて確かめる（EN / JA の切り替えとスマートフォンの幅）

Cloudflare Pages の設定（「Workers & Pages」の Pages のプロジェクト）:

| 項目                   | 値                                                                   |
| ---------------------- | -------------------------------------------------------------------- |
| プロジェクト名         | `tell`（`https://tell-9xt.pages.dev/`。`tell.pages.dev` は使えない） |
| つないだリポジトリ     | `pkshimizu/tell`（Cloudflare の GitHub App）                         |
| Production branch      | `main`                                                               |
| Framework preset       | なし                                                                 |
| Build command          | なし                                                                 |
| Build output directory | 空（Root directory のまま）                                          |
| Root directory         | `site`                                                               |
| カスタムドメイン       | `tell.noncore.net`（証明書は Cloudflare が自動で発行・更新する）     |

DNS（`noncore.net` は GoDaddy の DNS。Cloudflare には移していない）:

| タイプ | 名前   | 値                   |
| ------ | ------ | -------------------- |
| CNAME  | `tell` | `tell-9xt.pages.dev` |

作り直すときの注意: Cloudflare の新しい画面の「アプリケーションを作成する」→「Git リポジトリから」は
Workers を作る。Workers のカスタムドメインはドメインの DNS が Cloudflare にあることが要るので、Pages の
プロジェクトを `https://dash.cloudflare.com/?to=/:account/pages/new/provider/github` から作る。

## Pull Request Guidelines

1. **Branch Naming Convention**
   - Feature: `feature/issue-number-description`
   - Bug fix: `fix/issue-number-description`
   - Documentation: `docs/description`

2. **Commit Messages**
   - Can be in English or Japanese
   - Clearly describe what was changed

3. **Testing**
   - Add tests for new features
   - Ensure existing tests pass

4. **Review**
   - Request review after creating a Pull Request
   - Make changes based on feedback

## Release Process

Releases are created from a **release pull request**. Merging it is the approval of the release;
the tag, the GitHub Release and the uploads are created automatically.

### One-Time Setup

- **Settings → Actions → General → Workflow permissions**: enable
  **Allow GitHub Actions to create and approve pull requests** (Prepare Release creates the pull
  request with `GITHUB_TOKEN`). This also lets workflows _approve_ pull requests, so keep the default
  workflow permissions read-only and grant `pull-requests: write` only to Prepare Release.
- The `release` label must exist (it excludes release pull requests from the release notes).
- macOS signing secrets: `CSC_LINK` / `CSC_KEY_PASSWORD` (Developer ID Application, `.p12` in
  base64), `CSC_INSTALLER_LINK` / `CSC_INSTALLER_KEY_PASSWORD` (Developer ID Installer, for the
  `.pkg`), `APPLE_ID`, `APPLE_APP_SPECIFIC_PASSWORD`, `APPLE_TEAM_ID` (notarization). The Release
  workflow fails when any of them is missing. Windows is not code-signed yet
  ([#76](https://github.com/pkshimizu/tell/issues/76)).
- Mac App Store secrets ([#181](https://github.com/pkshimizu/tell/issues/181)): `MAS_CSC_LINK` /
  `MAS_CSC_KEY_PASSWORD` (Apple Distribution and Mac Installer Distribution in one `.p12`, base64),
  `MAS_PROVISIONING_PROFILE` (Mac App Store provisioning profile, base64), `ASC_API_KEY_ID` /
  `ASC_API_ISSUER_ID` / `ASC_API_KEY` (App Store Connect API key, `.p8` in base64) and
  `ASC_APP_APPLE_ID` (the app's numeric Apple ID). The certificates and the profile expire on
  2027-12-02. The App Store Connect secrets are not needed for a `dry_run`.
- When certificates share one private key (created from the same CSR), Keychain Access exports the
  key once per certificate, and `security import` in the Release workflow then drops the second
  certificate (for `MAS_CSC_LINK`, the Mac Installer Distribution one, failing with "has no Mac
  Installer Distribution certificate"). Rebuild such a `.p12` with one key and both certificates
  (`/usr/bin/openssl pkcs12 -export -inkey key.pem -in distribution.pem -certfile installer.pem`).
  Use `/usr/bin/openssl` (LibreSSL): its output can be read by `security import`.

### Release Steps

1. **Prepare the release pull request**: **Actions → Prepare Release → Run workflow** on `main`,
   choosing `patch`, `minor` or `major`. The workflow bumps the release version
   (`[workspace.package] version` in `Cargo.toml` and the `tell-*` entries in `Cargo.lock`) with
   `.github/scripts/cargo-version.mjs bump`, commits them
   on a `release/v{version}` branch and opens a pull request labeled `release`, with a preview of
   the release notes. It refuses to run while the current version is not published yet, while
   another release pull request is open, or when the next version already has a release.
2. **Merge the release pull request.** `main` requires the CI check (`check`) to pass, but it does
   not run on the release pull request (see the notes below). The pull request only changes the
   version, so merge it with the administrator bypass. Merge release pull requests yourself: Tasuki
   does not merge them (`docs/CONTEXT.md`).
3. **Wait for the Release workflow.** On the merge (a change of the version in `Cargo.toml`) it
   creates a **draft** release `v{version}`, builds Windows and macOS (Universal) with
   `cargo build --release`, packages them with Velopack (`vpk pack`; macOS is signed and notarized),
   verifies the artifacts (signature, notarization, Gatekeeper, Universal, version, update files),
   uploads them and then publishes the release. The release is marked as Latest only when it is
   the newest published version.
4. **Submit the Mac App Store build for review.** The same run builds the Mac App Store `.pkg`
   (`build-mas` / `package-mas`, with `packaging/macos/mas/build-pkg.sh`; `CFBundleVersion` is the
   workflow's run number), verifies it (installer and app signatures, Universal,
   `codesign --verify --deep --strict`, App Sandbox, no Velopack, version and build number) and
   uploads it to App Store Connect with `xcrun altool`. It is not attached to the GitHub Release
   (it is kept as the `macos-mas-build` artifact), and a failure there does not block the GitHub
   Release. Testing the build with TestFlight and submitting it for review are done by hand in App
   Store Connect: see [Submitting to the Mac App Store](#submitting-to-the-mac-app-store).

Notes:

- Pull requests created with `GITHUB_TOKEN` do not trigger `pull_request` workflows, so no checks run
  on the release pull request. It only changes the version, so merge it without waiting for checks.
- `main` is protected by the ruleset "default branch rules": pull requests are required, the CI check
  `check` (`.github/workflows/ci.yml`) must pass, and review conversations must be resolved. Approvals
  are not required, so Tasuki can merge its own pull requests once CI passes.
- **Do not publish or edit the draft in the GitHub UI while the workflow is running.** The upload
  job refuses to touch a draft that was published or retargeted in the meantime.
- **Avoid publishing a release manually.** Publishing moves Latest immediately, and in-app updates
  fail until the Release workflow has uploaded the artifacts and update files. If you do publish
  manually, the Release workflow still builds and uploads the artifacts.
- **If the build fails**, fix it on `main` and run **Actions → Release → Run workflow** on `main`
  (`workflow_dispatch`). It moves the existing draft to the latest commit and rebuilds it.
- **To try the build without releasing**, run **Actions → Release → Run workflow** with `dry_run`
  checked, on any branch. It builds, signs, notarizes and verifies the packages for the version in
  `Cargo.toml` and keeps them as the `macos-build` / `windows-build` / `macos-mas-build` artifacts,
  without touching any release and without uploading to App Store Connect.
- **To discard a failed draft**, delete it with `gh release delete v{version} --yes` (a draft has no
  git tag until it is published, so there is no tag to clean up). `main` still has the bumped version,
  so merge a pull request that reverts `Cargo.toml` / `Cargo.lock` to the previous version before
  running Prepare Release again (`node .github/scripts/cargo-version.mjs {previous version}`). To
  retry the same version, rebuild it instead (see above).
- A `Cargo.toml` change that does not bump the version (e.g. a dependency update) does not start a
  release. `package.json` is no longer the release version.

### Submitting to the Mac App Store

After step 4 of the Release Steps, the build is in App Store Connect, but it is not released until
it passes App Review. How the `.pkg` is built is described in
[Mac App Store 版の .pkg を作る](#mac-app-store-版の-pkg-を作る), and the secrets in
[One-Time Setup](#one-time-setup).

#### 1. Check that the build was uploaded

- In the Release workflow run, check that the `package-mas` job succeeded. A failure there does not
  block the GitHub Release, so the run can look green on the GitHub Release side while the upload
  to App Store Connect failed. Read the `xcrun altool` output in the job log.
- In App Store Connect, open the app and the **TestFlight** tab, and wait until the build (version
  `{version}`, build number = the workflow's run number) has finished processing.
- **"Missing required icon" (90236)**: the upload of 0.3.0 failed with this error because
  `assets/icon.icns` had no 1024px image. The new icon
  ([#189](https://github.com/pkshimizu/tell/issues/189)) includes it (`icon_512x512@2x.png`, made by
  `scripts/generate-icons.sh`; see [アイコンを更新する](#アイコンを更新する)), so builds from a
  release after it should pass. If the error appears again, check that the icon set still has the
  1024px image:

  ```bash
  $ iconutil -c iconset -o /tmp/tell.iconset assets/icon.icns
  $ sips -g pixelWidth -g pixelHeight /tmp/tell.iconset/icon_512x512@2x.png
  ```

  Fix the problem on `main` and make the next release; its run uploads the build with a larger
  build number (run number). Upload by hand only when CI cannot be used (see
  [Mac App Store 版の .pkg を作る](#mac-app-store-版の-pkg-を作る) for `BUILD_NUMBER`).

#### 2. Fill in the app information (first submission only)

These are kept for later versions; update them when they change.

| Item                     | Value                                                                                                                |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------- |
| Support URL              | `https://tell.noncore.net/` (set on the macOS version page; see below)                                               |
| Privacy Policy URL       | `https://tell.noncore.net/privacy` (set on the App Privacy page; see below)                                          |
| Category                 | Developer Tools (the same as `LSApplicationCategoryType` in the Info.plist)                                          |
| Screenshots              | 16:10, one of exactly 1280×800, 1440×900, 2560×1600 or 2880×1800 (see below)                                         |
| Description and keywords | Required for each language. The README's Features and the LP (`site/index.html`) can be used as the base (see below) |
| App icon                 | Taken from the build (`assets/icon.icns`)                                                                            |
| Age rating               | Answer the questionnaire                                                                                             |
| App Privacy              | **Data Not Collected** (see below)                                                                                   |
| Price                    | Free (**Pricing and Availability**)                                                                                  |
| Availability             | All countries or regions except **China mainland** (see below)                                                       |

- **The two URLs are set on different pages**, not on the **App Information** page:
  - **Privacy Policy URL**: on the **App Privacy** page. There is one for the app.
  - **Support URL**: on the macOS version page (the **Distribution** tab), in the version
    information. It is set for each language (localization), and it is carried over to the next
    version.
- **Privacy Policy URL** is the page of `site/privacy.html` (see [LP（site/）](#lpsite)). Use
  `https://tell.noncore.net/privacy`, not `https://tell.noncore.net/privacy.html`: Cloudflare Pages
  redirects `/privacy.html` to `/privacy` with a 308, so the URL without `.html` is the one that is
  served without a redirect.
- **Export compliance** is already answered by the build: `packaging/macos/mas/build-pkg.sh` sets
  `ITSAppUsesNonExemptEncryption` to `false` in the Info.plist (tell uses encryption only for HTTPS,
  with rustls through `reqwest`), so App Store Connect does not ask about encryption for each
  build. If App Store Connect still asks, check that the Info.plist in the uploaded `.pkg` has the
  key (the `macos-mas-build` artifact).
- The bundle ID is `net.noncore.tell` and the app's numeric Apple ID is the `ASC_APP_APPLE_ID`
  secret.
- **App Privacy**: answer that the app does **not** collect data (**Data Not Collected**) and
  publish it. In Apple's definition, "collect" means sending data off the device so that the
  developer or its partners can access it. tell has no server of the developer: it sends requests
  only to GitHub and to the AI provider, with the user's own Personal Access Token and API key, so
  this is not collection. This matches `site/privacy.html` ("We do not collect any data."). If a
  later version sends data to a server of the developer (or adds analytics or crash reporting),
  answer the questionnaire again and update `site/privacy.html`.
- **Screenshots**: App Store Connect accepts only the four 16:10 sizes in the table; other sizes,
  even larger ones, are not accepted. For 0.4.0, two screenshots were made at 2880×1800:
  1. Run tell with the English UI (open **Settings** with the gear icon in the sidebar, then
     **General** → **Language** → **English**), add an account and select `pkshimizu/tell`, so
     that the pull request list shows the `[Demo] Stacked PR` pull requests as a tree.
  2. Take the window without its shadow, once in the light theme and once in the dark theme:
     `screencapture -o -l <window ID> light.png` (`-o` leaves out the shadow; `-l` takes the window
     with that ID). Without the window ID, run `screencapture -i -o light.png`, press the Space
     bar to switch to the window selection and click the tell window.
  3. Put each window image in the center of a 2880×1800 background with the same blue gradient as
     the app icon (`#2196F3` → `#1976D2`).
  4. Upload them to **both** the English and the Japanese localizations of the version.
- **Description and keywords** are required for **each** localization (English and Japanese). If
  one of them is empty, **Add for Review** fails with "This field is required" and also "An
  unexpected error occurred". For the keywords:
  - Up to 100 characters (comma-separated).
  - Do not include trademarks of other companies, such as "GitHub" (App Review Guideline 2.3.7).
  - Do not include features that tell does not have, such as "notification" / 「通知」.
- **China mainland**: because tell has AI features, App Store Connect warns that distributing in
  China mainland needs a security assessment and an AIGC (AI-generated content) service filing.
  In **Pricing and Availability**, remove China mainland from the countries or regions. The warning
  stays on the version page after that, but it does not block **Add for Review** or the submission.

#### 3. Test the build with TestFlight

Before submitting, install the build with TestFlight (Mac) on a Mac **other than** the one used for
development (so that no development build or settings are left on it):

1. In the **TestFlight** tab, add the build to an internal testing group and add yourself as a
   tester.
2. On the other Mac, uninstall tell if the GitHub Releases version is installed (both versions have
   the same bundle ID), install the **TestFlight** app from the Mac App Store, accept the
   invitation and install tell.
3. Check:
   - tell launches, and the app icon is the bell.
   - **GitHub**: add an account with a Personal Access Token, select repositories and see the pull
     requests. The token is saved in the Keychain (this can only be checked with a build signed with
     the App Store or development certificate, not with `ADHOC=1`).
   - **Settings are saved**: change the theme and the repositories, quit tell and launch it again.
     The settings are kept and are stored under `~/Library/Containers/net.noncore.tell/Data/`.
   - **Settings → General** shows "Updates are delivered through the Mac App Store." and does not
     check for updates with Velopack.

   That the settings of the Electron version are not imported can't be checked on a Mac without
   them; check it with the `ADHOC=1` build on a Mac that has them (see
   [Mac App Store 版の .pkg を作る](#mac-app-store-版の-pkg-を作る)).

If something is wrong, fix it on `main` and make the next release; do not submit the build.

#### 4. Submit for review

1. In the **Distribution** tab (labeled **App Store** in older versions of App Store Connect),
   create a new macOS version with the version number of the release (`{version}`, the same as
   `Cargo.toml`). For the first submission, App Store Connect may already have a version being
   prepared (made with the app); then use it and set its version number to `{version}` instead of
   creating a new one.
2. In the **Build** section of that version, select the build tested with TestFlight.
3. In **App Review Information**, give App Review a Personal Access Token (see below).
4. Fill in **What's New in This Version** (not needed for the first version), check the other
   information and choose **Add for Review**, then submit it.
5. Choose how to release it after approval (automatically or manually).

**A Personal Access Token for App Review**: tell shows nothing without a GitHub Personal Access
Token, so without one App Review cannot try the app and may reject it (App Review Guideline 2.1).
Make a token only for the review and give it in the notes:

1. On GitHub, create a **fine-grained** personal access token:
   - **Expiration**: 60 days (long enough for the review, including a resubmission).
   - **Repository access**: **Only select repositories** → `pkshimizu/tell` (a public repository).
   - **Permissions**: **Pull requests: Read-only** only (**Metadata: Read-only** is added
     automatically). No write permission.
2. In **App Review Information** on the version page, **uncheck "Sign-in required"**. Those fields
   are for a user name and a password, which tell does not have.
3. Write how to try the app and the token in **Notes**, based on the template below. Put the token
   only there; do not write it in this repository, an issue or a pull request.
4. **After the review is finished** (approved, or rejected and not resubmitted with the same
   token), delete the token on GitHub. Make a new one for the next submission.

Template for **Notes** (replace `<token>` with the token):

```text
tell shows the open pull requests of the GitHub repositories you select. It needs a GitHub
Personal Access Token. Please use this read-only token, made only for this review:

<token>

1. Launch tell, click the gear icon (Settings) in the sidebar and open "GitHub". Paste the token
   above into "Personal Access Token" and click "Register".
2. Click "Repositories" for the registered account. In the dialog, select "pkshimizu" as the
   "Organization", click "Add" for "tell" and click "Close".
3. Click the home icon in the sidebar. The pull request list shows the "[Demo] Stacked PR" pull
   requests as a tree, with their review status and CI results.

The AI features (Settings > AI) are optional and need the user's own API key for an AI provider.
No API key is provided for the review; the app works without the AI features.
```

**If the review is rejected**, read the reasons in App Store Connect (the message from App Review).

- **Rejected because of the app** (a crash, a missing feature, a Sandbox problem, etc.): fix it on
  `main` and make the next release (`patch`). Its run uploads a new build with a larger build number
  and the new version number. Set the App Store version's number to the new release, select the new
  build, test it with TestFlight and submit it again.
  - **Non-public APIs (Guideline 2.5.1)**: 0.4.0 was rejected because winit (used by Slint)
    referenced `_CGSSetWindowBackgroundBlurRadius` ([#304](https://github.com/pkshimizu/tell/issues/304)).
    tell now uses a patched copy of winit (`third_party/winit`; see `third_party/winit/TELL-PATCHES.md`),
    and `packaging/macos/mas/check-private-api.sh` fails the MAS build (CI and the Release workflow)
    when the executable references `_CGS*` / `_SLS*` symbols. If App Review names another symbol, add
    its pattern to that script and remove the reference.
- **Rejected because of the metadata** (screenshots, description, URLs, etc.): fix the information
  in App Store Connect and submit the same build again. No new release is needed.
- If the reviewer's point is unclear or seems mistaken, reply to the message in App Store Connect
  before changing anything.

### Release Artifacts

| Platform          | Installer            | Portable                | Update packages                                                   | Update info         |
| ----------------- | -------------------- | ----------------------- | ----------------------------------------------------------------- | ------------------- |
| Windows (x64)     | `tell-win-Setup.exe` | `tell-win-Portable.zip` | `tell-{version}-full.nupkg`, `tell-{version}-delta.nupkg`         | `releases.win.json` |
| macOS (Universal) | `tell-osx-Setup.pkg` | `tell-osx-Portable.zip` | `tell-{version}-osx-full.nupkg`, `tell-{version}-osx-delta.nupkg` | `releases.osx.json` |

- The installers and the portable ZIPs are for manual installation (the README and the LP point to
  the `.pkg` first on macOS). The `.pkg` is signed with Developer ID Installer and notarized; the
  `.app` (in the `.pkg` and the portable ZIP) is signed with Developer ID Application and notarized.
- The in-app updater (Velopack, `crates/tell-app/src/updater.rs`) reads `releases.{channel}.json`
  and the packages from `https://github.com/{owner}/{repo}/releases/latest/download/`. The update
  info files are uploaded after the packages they refer to.
- Before packing, the workflow downloads the previous release's package (the newest published
  release older than this one that has the update info) to build the delta package. A delta is
  only built when such a release exists (not for the first Rust release); clients more than one
  version behind fall back to the full package.
- The app is built with `TELL_UPDATE_REPO` set to the repository the workflow runs in, so a build
  made in a test repository takes its updates from that repository.

Until the Windows installer is code-signed
([#76](https://github.com/pkshimizu/tell/issues/76)), Velopack checks the packages only against the
hashes in `releases.win.json`. That file is in the same release, so the hashes detect corruption
but not tampering: write access to releases is effectively the ability to ship code to every
Windows user. Keep repository write access and tokens tightly controlled.

### Release Notes

Release notes are generated from merged pull requests and grouped by label as configured in
`.github/release.yml`. Pull requests labeled `release` are excluded.

### Version Management

- Follow Semantic Versioning (`MAJOR.MINOR.PATCH`)
- The release version is `[workspace.package] version` in `Cargo.toml`
- Release tags format: `v{version}` (the legacy `release/v{version}` format is no longer used)
- Prepare Release and the Release workflow require a new version to be newer than the latest
  published release (a manually published release is not checked)

## License

This project is released under the MIT License. See the [LICENSE](LICENSE) file for details.

## Contact

- Issues: [GitHub Issues](https://github.com/pkshimizu/tell/issues)
- Discussions: [GitHub Discussions](https://github.com/pkshimizu/tell/discussions)
