# Contributing to tell

This document provides information for developers who want to contribute to tell.

## Development Environment Setup

### Recommended IDE

- [VSCode](https://code.visualstudio.com/) + [ESLint](https://marketplace.visualstudio.com/items?itemName=dbaeumer.vscode-eslint) + [Prettier](https://marketplace.visualstudio.com/items?itemName=esbenp.prettier-vscode)

### Requirements

- Node.js 22.12.0 or higher (CI builds with Node.js 22)
- npm 9.0.0 or higher
- Git

### Project Setup

```bash
# Clone the repository
$ git clone https://github.com/pkshimizu/tell.git
$ cd tell

# Install dependencies
$ npm install
```

## Development

### Start Development Server

```bash
$ npm run dev
```

The development server will start with hot reload enabled. The application will automatically reload when you make changes to the code.

### Code Quality Checks

```bash
# TypeScript type checking
$ npm run typecheck

# ESLint code checking
$ npm run lint

# Prettier code formatting
$ npm run format

# Run all checks
$ npm run fix
```

### Testing

```bash
# Run tests
$ npm test

# Check test coverage
$ npm run test:coverage
```

## Building

### Building for Each Platform

```bash
# For Windows
$ npm run build:win

# For macOS (unsigned Universal ZIP for local use)
$ npm run build:mac
```

Local builds do not embed the update configuration, so they never receive in-app updates.
Releases no longer ship the Electron version: the Release workflow builds the Rust + Slint version
(see [Release Process](#release-process)).

### Build Without Packaging (for testing)

```bash
$ npm run build:unpack
```

### Build configuration

electron-builder settings are split into three files:

| File                           | Purpose                                                                        |
| ------------------------------ | ------------------------------------------------------------------------------ |
| `electron-builder.base.yml`    | Shared settings (app ID, files, icons, NSIS installer, GitHub `publish`)       |
| `electron-builder.yml`         | Local build: unsigned Universal ZIP, `publish: null` (no update configuration) |
| `electron-builder.release.yml` | Former CI release build (no longer used by the Release workflow; #223)         |

The latter two `extends` the base file. `mac.target` is intentionally declared in each
derived file instead of the base one, because `extends` concatenates arrays — putting it
in the base would produce both a ZIP and a DMG. For the same reason `publish` is a mapping,
not an array.

The release asset file names of the Rust + Slint version are defined once in
`.github/scripts/release-state.mjs` (`releaseAssets`); see [Release Artifacts](#release-artifacts).

## Rust + Slint 版（移植中）

tell を Rust + Slint に移している（#224、プランは `docs/plans/done/20261202-port-to-rust-slint.md`）。
Rust 版のコードは、リポジトリのルートの Cargo の workspace にある。`spikes/` の試作はそれぞれ独立した
workspace で、ここには入らない。

### 必要なもの

- [rustup](https://rustup.rs/)。Rust の版は `rust-toolchain.toml` で決めてあり、`cargo` を初めて動かした
  ときに rustup が入れる（自動で入らないときは `rustup toolchain install`）
- macOS: Xcode の Command Line Tools
- Windows: Visual Studio の Build Tools（C++ のワークロードと Windows SDK。リソースの埋め込みに `rc.exe`
  を使う）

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
└── translations/       # 翻訳の .po（#132。置くと build.rs が組み込む）
assets/                 # アイコン（SVG / PNG / icns / ico。#189 で差し替える）
packaging/macos/        # .app の組み立て（build-app.sh）と Velopack のパッケージ作り（pack.sh）
packaging/windows/      # Velopack のパッケージ作り（pack.ps1）
```

設定とログのフォルダ（`crates/tell-core/src/app_dirs.rs`）:

| OS      | 設定フォルダ                                      | ログフォルダ                        |
| ------- | ------------------------------------------------- | ----------------------------------- |
| macOS   | `~/Library/Application Support/net.noncore.tell/` | `~/Library/Logs/net.noncore.tell/`  |
| Windows | `%APPDATA%\noncore\tell\config\`                  | `%LOCALAPPDATA%\noncore\tell\logs\` |

Electron 版の設定フォルダ（`tell/`）とは分けている。

保存するもの（#216）:

| もの                   | 場所                                                                                    |
| ---------------------- | --------------------------------------------------------------------------------------- |
| PAT                    | OS の資格情報の保存場所（service `net.noncore.tell.github`、account はアカウントの ID） |
| アカウント・表示の設定 | 設定フォルダの `settings.json`（PAT は入れない）                                        |
| ログ                   | ログフォルダの `tell.log`（10 MB で `tell.old.log` に切り替える）                       |

- `settings.json` を読めなかったときは、元のファイルを `settings.json.broken-{日時}` に写して残し、
  読める項目だけで動かす（`crates/tell-core/src/settings_recovery.rs`）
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

# 実機の資格情報の保存場所と、実際の GitHub を使うテスト（ふだんは動かさない）
$ cargo test -p tell-app -- --ignored keyring
$ TELL_TEST_GITHUB_TOKEN=<PAT> cargo test -p tell-app -- --ignored real_github --nocapture
```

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

## Architecture

tell is a desktop application built with Electron + React + TypeScript.

### Directory Structure

```
tell/
├── src/
│   ├── main/           # Main process (Node.js environment)
│   │   ├── database/   # Database related
│   │   ├── models/     # Data models
│   │   └── repositories/# Repository pattern implementation
│   ├── preload/        # Preload scripts (IPC communication)
│   └── renderer/       # Renderer process (React)
│       ├── components/ # Common UI components
│       ├── features/   # Feature-specific components
│       ├── contexts/   # React Context
│       ├── hooks/      # Custom hooks
│       └── routes/     # Routing
├── resources/          # Application resources
├── docs/               # Documentation
└── electron.vite.config.ts # Vite configuration
```

### Database

- Using SQLite + Drizzle ORM
- Schema definitions: `src/main/database/schemas/`
- Migrations: `src/main/database/migrations/`

```bash
# Generate migrations
$ npm run db:generate

# Run migrations
$ npm run db:migrate

# Start Drizzle Studio (Database management UI)
$ npm run db:studio
```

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
   Release. When the build has finished processing in App Store Connect, select it for the new
   version and submit it for review by hand.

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
