# ブリッジの試作（#226 / #209）

Electron 版（electron-updater）のアプリ内アップデートで、Rust 版（Velopack）に入れ替えられるかを、人が
実機の macOS と Windows で確かめるための試作と手順書。本番のコードではない。`spikes/` ごと #223 で消す。

- 準備（このフォルダ・試験用の workflow・この手順書）: #226（エージェント）
- 実機での確認と、移行方法の判断: #209（人、`manual`）
- 元のプラン: `docs/plans/done/20261202-port-to-rust-slint.md`（「Electron 版からの移行（ブリッジ）」、
  ステップ 0-1）

## 構成

| パス                                       | 中身                                                                                   |
| ------------------------------------------ | -------------------------------------------------------------------------------------- |
| `Cargo.toml` / `src/`                      | Rust 版の代わりの Hello World（版・設定フォルダの有無の表示と、Velopack の更新の確認） |
| `scripts/pack-macos.sh`                    | macOS: Universal の `.app` → `vpk pack` → ブリッジ用の ZIP と `latest-mac.yml`         |
| `scripts/pack-windows.ps1`                 | Windows: `vpk pack` → ブリッジ用インストーラー → `latest.yml`（2 通り）                |
| `scripts/update-info.mjs`                  | Electron 版が読む更新情報（`latest-mac.yml` / `latest.yml`）を作る。テストつき         |
| `scripts/build-electron.sh`                | 試験用のリポジトリを向いた Electron 版（版 0.0.1）を作る                               |
| `scripts/install-nsis.sh`                  | ブリッジ用インストーラーをコンパイルする NSIS を入れる                                 |
| `electron-builder.bridge.yml`              | Electron 版の設定の上書き（`publish` の向き先と版）。本番の設定は変えない              |
| `windows/bridge.nsi`                       | Windows のブリッジ用インストーラー（NSIS）                                             |
| `macos/tell.entitlements`                  | Hardened Runtime で署名するときの entitlements（空）                                   |
| `../../.github/workflows/spike-bridge.yml` | CI と、Windows 用のファイルを作る試験用の workflow                                     |

## 試験の流れ

版は次のように決めておく（すべて試験用のリポジトリの中だけの版）。

| 版    | 中身                              | 置き場所                                                               |
| ----- | --------------------------------- | ---------------------------------------------------------------------- |
| 0.0.1 | Electron 版（試験版）             | Release には置かない。手で入れる                                       |
| 0.0.2 | Rust 版（ブリッジで入れ替わる先） | Release `v0.0.2`: Velopack のファイル + `latest*.yml` + ZIP / ブリッジ |
| 0.0.3 | Rust 版（Velopack の次の更新）    | Release `v0.0.3`: Velopack のファイルだけ                              |

1. 試験版の Electron 0.0.1 を入れて起動する。
2. electron-updater が試験用のリポジトリの最新の Release（`v0.0.2`）の `latest-mac.yml` / `latest.yml` を
   読み、そこが指す Rust 版をダウンロードして入れ替える。
3. 入れ替わった Rust 版 0.0.2 が起動する（画面に「Hello, tell 0.0.2」と出る）。
4. `v0.0.3` を出して、Rust 版の「更新を確認」で 0.0.3 に上がる（Velopack の更新）。

### Rust 版（Hello World）の画面

- `Hello, tell {版}`: Velopack でインストールされていれば Velopack が持っている版。そうでなければ
  「（Velopack の管理の外）」が付く。**入れ替わったあとにこれが付いていたら、Velopack はそのアプリを
  インストール済みと見なしていない**（次の更新を受け取れない）。
- 実行ファイル、起動の引数、Electron 版の設定フォルダ（macOS: `~/Library/Application Support/tell`、
  Windows: `%APPDATA%\tell`）があるかと中のファイルの数、更新の取得元、Velopack のログの場所。
- 「更新を確認」: 更新があれば、ダウンロードして適用し、再起動する。
- bundle ID は `net.noncore.tell`、Velopack の `packId` は `tell`（どちらも本番と同じ）。
- 更新の取得元は `https://github.com/{TELL_UPDATE_REPO}/releases/latest/download/`（Velopack の
  `HttpSource`）。ビルドのときの環境変数 `TELL_UPDATE_REPO` で埋め込む。

## 要るもの

| 用途                      | 要るもの                                                                                              |
| ------------------------- | ----------------------------------------------------------------------------------------------------- |
| Rust 版のビルド           | Rust 1.95 以上（rustup。`Cargo.toml` の `rust-version` と同じ）。macOS は Xcode の Command Line Tools |
| Velopack のパッケージ作り | .NET 8 SDK と `vpk` 1.2.161（`dotnet tool install --global vpk --version 1.2.161`）                   |
| 更新情報・Electron 版     | Node.js 22 と、リポジトリのルートでの `npm ci`                                                        |
| Windows のブリッジ        | NSIS 3（`scripts/install-nsis.sh <フォルダ>` で入れられる）                                           |
| macOS の署名・公証        | Developer ID Application の証明書（今のリリースと同じもの）と、公証に使う Apple ID                    |
| 試験用の Release          | `gh`（GitHub CLI）と、試験用の公開リポジトリ                                                          |

Windows の分は、試験用の workflow（下の「Windows の準備」）で作れるので、手元に道具をそろえなくてよい。

## 1. 試験用のリポジトリを作る

本物の `pkshimizu/tell` の Release に置くと、Electron 版の利用者に届いてしまうため、試験用の**公開**
リポジトリを作る（electron-updater と Velopack は、トークン無しで Release を読む）。以下では
`TEST_REPO` と書く（例: `pkshimizu/tell-bridge-test`）。

```sh
TEST_REPO=pkshimizu/tell-bridge-test
gh repo create "$TEST_REPO" --public --description 'tell のブリッジの試験（#209）'
```

Release は「Latest」にする（Draft・Pre-release にしない）。electron-updater も Velopack も、最新の
Release しか見ない。

## 2. macOS の準備（手元の Mac で行う）

### 2-1. 署名と公証の準備

Electron 版と Rust 版を、**同じ Developer ID Application の証明書**（同じ Team ID）で署名する。
Squirrel.Mac（electron-updater が使う）は、入れ替える先の `.app` が、今のアプリと同じ designated
requirement（bundle ID と Team ID）を満たすかを確かめるため。

1. リリースに使っている Developer ID Application の証明書（`.p12`）を、ログインのキーチェーンに入れる。

   ```sh
   security find-identity -v -p codesigning   # "Developer ID Application: ... (TEAMID)" が出ること
   ```

2. 公証の資格情報をキーチェーンに保存する（Rust 版の `vpk pack` が使う）。

   ```sh
   xcrun notarytool store-credentials tell-bridge-notary \
     --apple-id "<Apple ID>" --team-id "<Team ID>" --password "<App 用パスワード>"
   ```

### 2-2. Electron 版（0.0.1）を作る

```sh
npm ci
# リリースの CI と同じ環境変数で渡す（CSC_LINK は .p12 のパスか base64）
export CSC_LINK=<Developer ID Application の .p12> CSC_KEY_PASSWORD=<.p12 のパスワード>
export APPLE_ID="<Apple ID>" APPLE_APP_SPECIFIC_PASSWORD="<App 用パスワード>" APPLE_TEAM_ID="<Team ID>"
TEST_REPO=$TEST_REPO spikes/bridge/scripts/build-electron.sh --mac
```

- リリースと同じ設定（`electron-builder.release.yml`）を extends し、版を 0.0.1、`publish` を
  `TEST_REPO` にしたもの（`electron-builder.bridge.yml`）で作る。最後に、アプリに埋め込まれた
  `app-update.yml` が `TEST_REPO` を指していることを確かめて表示する。
- `dist/tell-0.0.1-universal-mac.dmg` ができる。

### 2-3. Rust 版（0.0.2 と 0.0.3）を作る

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
IDENTITY="Developer ID Application: <名前> (<Team ID>)"
for VERSION in 0.0.2 0.0.3; do
  VERSION=$VERSION TELL_UPDATE_REPO=$TEST_REPO OUTPUT_DIR=$PWD/spikes/bridge/out/mac-$VERSION \
    APPLE_SIGN_APP_IDENTITY="$IDENTITY" APPLE_NOTARY_PROFILE=tell-bridge-notary \
    spikes/bridge/scripts/pack-macos.sh
done
```

- `out/mac-0.0.2/` に、Velopack のファイル（`tell-osx-Setup.pkg`・`tell-osx-Portable.zip`・
  `tell-0.0.2-osx-full.nupkg`・`releases.osx.json`・`assets.osx.json`）と、ブリッジ用の
  `tell-0.0.2-bridge-mac.zip`・`latest-mac.yml` ができる。
- ブリッジ用の ZIP は、Velopack が署名・公証した Portable の `.app`（Velopack の管理用のファイルを
  含む）を、electron-builder と同じ `ditto` の形で ZIP にし直したもの。スクリプトは、署名の検証
  （`codesign --verify`・`stapler validate`・`spctl`）と、designated requirement（`codesign -d -r-`）・
  `Contents/MacOS` の中身をログに出す。**このログは #209 の記録に貼る。**
- 版ごとに `OUTPUT_DIR` を分ける（同じにすると 0.0.3 の `latest-mac.yml` で 0.0.2 のものが上書きされる）。

## 3. Windows の準備（試験用の workflow で作る）

Actions の「Spike (Bridge)」→「Run workflow」で、main を選び、次を入れて 2 回実行する。

| 入力        | 1 回目      | 2 回目      |
| ----------- | ----------- | ----------- |
| `test_repo` | `TEST_REPO` | `TEST_REPO` |
| `version`   | `0.0.2`     | `0.0.3`     |

artifact が 3 つできる（7 日で消える）。

| artifact           | 中身                                                                                                                                                                                                                                                                |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `electron-windows` | 試験用の Electron 版のインストーラー `tell-0.0.1-win-setup.exe`（どちらの回も同じもの）                                                                                                                                                                             |
| `bridge-windows`   | Velopack のファイル（`tell-win-Setup.exe`・更新用の `*-full.nupkg`（名前は `assets.win.json` に載る）・`releases.win.json` など）、ブリッジ用インストーラー `tell-{版}-bridge-win-setup.exe`、それを指す `latest.yml`、Setup.exe をそのまま指す `direct/latest.yml` |

```sh
mkdir -p ~/tell-bridge/0.0.2 && cd ~/tell-bridge/0.0.2
gh run download <1 回目の実行の ID> --repo pkshimizu/tell
```

手元で作るときは、Windows の PowerShell で次を実行する（`makensis` が PATH に無ければ `$env:MAKENSIS` で指す）。

```powershell
$env:VERSION = '0.0.2'; $env:TELL_UPDATE_REPO = '<TEST_REPO>'
./spikes/bridge/scripts/pack-windows.ps1
```

署名はしない（今の Electron 版も Windows は署名しておらず、electron-updater は `publisherName` が無いと
署名を確かめない）。

## 4. Release `v0.0.2` を作る

macOS と Windows のファイルを 1 つの Release に並べる。Velopack のファイルと、Electron 版の
`latest*.yml` は名前がぶつからない。

```sh
MAC=~/path/to/tell/spikes/bridge/out/mac-0.0.2
WIN=~/tell-bridge/0.0.2/bridge-windows
files=()
while IFS= read -r name; do files+=("$MAC/$name"); done < <(jq -r '.[].RelativeFileName' "$MAC/assets.osx.json")
while IFS= read -r name; do files+=("$WIN/$name"); done < <(jq -r '.[].RelativeFileName' "$WIN/assets.win.json")
files+=("$MAC/releases.osx.json" "$WIN/releases.win.json")
# Electron 版が読むもの（Windows は、まず Setup.exe をそのまま指す direct の方を置く。W4 を参照）
files+=("$MAC/tell-0.0.2-bridge-mac.zip" "$MAC/latest-mac.yml" "$WIN/direct/latest.yml")
gh release create v0.0.2 --repo "$TEST_REPO" --title v0.0.2 --notes 'ブリッジの試験（#209）' "${files[@]}"
```

`v0.0.3` は、同じようにして作る。0.0.3 には `latest*.yml` とブリッジのファイルは要らない（Velopack の
ファイルと `releases.*.json` だけ）。

**Release を出す順番**: electron-updater も Velopack も Latest の Release しか見ない。`v0.0.3` には
`latest*.yml` を置かないので、`v0.0.3` が Latest になると、Electron 0.0.1 の更新の確認が失敗し、M1 / W4 /
W1 を試せなくなる。そのため、**M1・M2・W4・W1・W2 をすべて終えてから `v0.0.3` を作り**、M3 / W3 に進む。

順番を間違えたとき（または M3 / W3 のあとに M1 / W4 / W1 をやり直すとき）は、`v0.0.3` を消して `v0.0.2` を
Latest に戻す。

```sh
gh release delete v0.0.3 --repo "$TEST_REPO" --cleanup-tag --yes
gh release edit v0.0.2 --repo "$TEST_REPO" --latest   # 念のため Latest に戻す
```

消したくなければ、`gh release edit v0.0.2 --repo "$TEST_REPO" --latest` だけで `v0.0.2` を Latest に戻せる
（M3 / W3 に戻るときは `gh release edit v0.0.3 --repo "$TEST_REPO" --latest`）。

## 5. 確かめる項目（#209 の「やること」と 1 対 1）

最初に、確認の前の状態をそろえる。

- 本物の tell を入れているなら、設定フォルダを退避しておく（試験で同じフォルダを使うため）。
  macOS: `~/Library/Application Support/tell`、Windows: `%APPDATA%\tell`
- 試験版の Electron 0.0.1 を入れ、一度起動して設定フォルダを作る（PAT は架空の値でよい。設定フォルダに
  ファイルができればよい）。
- Electron 版のログ: macOS `~/Library/Logs/tell/main.log`、Windows `%APPDATA%\tell\logs\main.log`
  （`[updater]` の行に更新の経過が出る）。

### macOS

| #   | #209 の「やること」                                                | 手順                                                                                                                                                                                                           | 期待すること                                                                                                                                                               |
| --- | ------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M0  | 試験用の Release を用意し、`.app` を署名・公証する                 | 上の 1〜4                                                                                                                                                                                                      | `pack-macos.sh` のログで署名・公証の検証が通る。Electron 版と Rust 版の designated requirement の Team ID が同じ（Electron 版は `codesign -d -r- /Applications/tell.app`） |
| M1  | `/Applications` の Electron 版から Rust 版に入れ替わり、起動するか | `dist/tell-0.0.1-universal-mac.dmg` から `/Applications` に入れて起動する（`/Applications` の外では更新が無効になる）。10 秒ほどで更新の確認が始まり、ダウンロードが終わったら、再起動を促す表示から再起動する | 「Hello, tell 0.0.2」が出て、「（Velopack の管理の外）」が付いていない。実行ファイルが `/Applications/tell.app/Contents/MacOS/tell`                                        |
| M2  | 設定フォルダが残るか                                               | M1 のあとの画面の「Electron 版の設定フォルダ」を見る。Finder でも見る                                                                                                                                          | 「（あり・N 件）」で、入れ替える前と同じファイルがある                                                                                                                     |
| M3  | 入れ替わったあとに Velopack の次の版を受け取れるか                 | M1・M2 と W1・W2 のあとに `v0.0.3` を作り（4 の順番）、「更新を確認」を押す                                                                                                                                    | 再起動して「Hello, tell 0.0.3」が出る。失敗したら画面の文と、Velopack のログ（画面の「ログ:」）を記録する                                                                  |

### Windows

| #   | #209 の「やること」                                      | 手順                                                                                                                                                                                                                                    | 期待すること                                                                                                                                                                                                                                    |
| --- | -------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| W4  | Velopack の `Setup.exe` が Electron の引数のままで動くか | Release に `direct/latest.yml`（`tell-win-Setup.exe` を指す）を置いた状態で、`tell-0.0.1-win-setup.exe` を入れて起動し、更新の再起動をする。electron-updater は `Setup.exe --updated /S --force-run` を実行する                         | 動けば Rust 版 0.0.2 が `%LocalAppData%\tell` に入って起動する。動かなければ何も起きないか、エラーが出る。どちらでも Velopack のログ（`%LocalAppData%\velopack\`）と Electron 版のログを記録する                                                |
| W1  | 動かなければ、ブリッジ用インストーラーで入れ替わるか     | 状態を戻す（下の「やり直し」）。`latest.yml` をブリッジ用に替える: `gh release upload v0.0.2 --repo "$TEST_REPO" --clobber "$WIN/tell-0.0.2-bridge-win-setup.exe" "$WIN/latest.yml"`。Electron 0.0.1 を入れて起動し、更新の再起動をする | Rust 版 0.0.2 が起動する。`%LocalAppData%\Programs\tell` が消えている。`%TEMP%\tell-bridge.log` に各段の結果が出ている。デスクトップとスタートメニューの「tell」が Rust 版を開く。Rust 版が 1 つだけ起動する（下の「W1 で二重に起動したとき」） |
| W2  | 設定フォルダ（`%APPDATA%\tell`）が残るか                 | W1（W4 で入れ替わったなら W4）のあとの画面と、エクスプローラーで見る                                                                                                                                                                    | 「（あり・N 件）」で、入れ替える前と同じファイルがある。W4 で入れ替わったときは、Electron 版が残っているか（`%LocalAppData%\Programs\tell`）も記録する                                                                                          |
| W3  | 入れ替わったあとに Velopack の次の版を受け取れるか       | M1・M2 と W1・W2 のあとに `v0.0.3` を作り（4 の順番）、「更新を確認」を押す                                                                                                                                                             | 再起動して「Hello, tell 0.0.3」が出る                                                                                                                                                                                                           |

W4 は、Setup.exe が動いても動かなくても、W1 も試す（ブリッジを使うときの手順を確かめておくため）。

**W1 で二重に起動したとき**: ブリッジは、Velopack の Setup.exe を `--silent` で実行すると入れたあとに
アプリが起動しない、と見込んで、`--force-run` のときに自分で Rust 版を起動する。W1 のあと Rust 版の窓が 2 つ
出たら（タスクマネージャーで `tell.exe` が 2 つ）、Setup.exe が `--silent` でも起動している。#209 の W1 の
メモに「二重に起動した」と、`%TEMP%\tell-bridge.log` と Velopack のログを記録する。そのときは
`bridge.nsi` の 3. の `Exec` を消す（Setup.exe に起動を任せる）か、Setup.exe の起動を止める引数があれば
それを付ける、で直す見当。

### やり直し（状態を戻す）

- Rust 版を消す: Windows は「設定 → アプリ」から tell（Velopack 版）をアンインストールする。macOS は
  `/Applications/tell.app` をゴミ箱に入れる。
- electron-updater がダウンロードしたものを消す: macOS `~/Library/Caches/tell-updater`、Windows
  `%LocalAppData%\tell-updater`（`latest.yml` を差し替えたあと、古いダウンロードを使わないように）。
- Electron 0.0.1 を入れ直す。

## 6. 結果の記録のしかた

#209 に、次の形でコメントする。各項目は「できた / できなかった / 試していない」のどれかと、根拠
（画面のスクリーンショット、ログの抜き出し）を書く。

```md
## ブリッジの確認の結果

- 試験用のリポジトリ: <TEST_REPO>、Release: v0.0.2 / v0.0.3
- 実行した workflow: <Spike (Bridge) の実行の URL>
- 試した環境: macOS <版>（Apple Silicon / Intel）、Windows <版>

### macOS

| #   | 結果 | 根拠・メモ                                       |
| --- | ---- | ------------------------------------------------ |
| M0  |      | designated requirement（Electron 版 / Rust 版）: |
| M1  |      |                                                  |
| M2  |      |                                                  |
| M3  |      |                                                  |

### Windows

| #   | 結果 | 根拠・メモ                               |
| --- | ---- | ---------------------------------------- |
| W4  |      | Setup.exe の終了の様子、Velopack のログ: |
| W1  |      | %TEMP%\tell-bridge.log:                  |
| W2  |      |                                          |
| W3  |      |                                          |

### 決めたこと

- Windows でブリッジ用インストーラーが要るか:
- 入れ替えられない OS で、代わりの方法（最後の Electron 版でダウンロードを案内する）を採るか:
- プランの直し: あり / なし
```

## コードを読んで分かったこと・試作でできなかったこと

### electron-updater・electron-builder（`node_modules` の 6.8 / 26.17 を読んだ）

- Windows（`electron-updater/out/NsisUpdater.js` の `doInstall`）: ダウンロードしたインストーラーを
  `--updated` と、`quitAndInstall(true, true)`（tell の `update-service.ts`）なら `/S --force-run` を付けて
  起動する。終了時に入れるとき（`autoInstallOnAppQuit`）は `--force-run` が付かない。`latest.yml` の
  `sha512` は確かめるが、`publisherName` が無いので署名は確かめない。
- Electron 版のアンインストーラー（`app-builder-lib/templates/nsis/uninstaller.nsh`）: 設定フォルダ
  （`%APPDATA%\tell`）を消すのは、`--delete-app-data` を付けたときか、`deleteAppDataOnUninstall` を
  指定したときだけ。tell はどちらもしていないので、**コードの上では設定フォルダは残る**（W2 で確かめる）。
  `--keep-shortcuts` を付けると、ショートカットを消さない。
- macOS: Squirrel.Mac は、ZIP の中の `.app` が今のアプリの designated requirement を満たすかを確かめて
  から入れ替える。Rust 版を同じ bundle ID・同じ Team ID で署名すれば、入れ替えられる見込み（M1）。
- 更新情報の形は、electron-builder が書くもの（`version`・`files` の `url` / `sha512` / `size`・`path`・
  `sha512`・`releaseDate`）に合わせた。`update-info.mjs` のテストで、electron-updater が使う YAML の
  パーサー（`js-yaml`）で読み直して確かめている。手元で electron-builder に作らせた `latest-mac.yml` と、
  並びと書き方が同じことも見た。

### ブリッジ用インストーラーの作り（`windows/bridge.nsi`）

- 順番は「Velopack の Setup.exe → Electron 版を消す」。Setup.exe が失敗したら Electron 版を残して終わる
  （利用者が何も使えなくなるのを避けるため）。そのとき `--force-run` が付いていれば、残した Electron 版を
  起動し直す（electron-updater はインストーラーを起動したあとに Electron 版を終わらせるため）。
- Setup.exe は `--silent` で実行する（Velopack の文書では、`--silent` で入れたあとに起動しない）。
  そのため、`--force-run` が付いていたら、ブリッジが `%LocalAppData%\tell\tell.exe` を起動する。
- Electron 版のアンインストーラーは `_?=` を付けて、終わるまで待つ（その代わり、アンインストーラー自身と
  フォルダはブリッジが消す）。`--keep-shortcuts` を付けるのは、Velopack が先に作った同じ名前
  （`tell.lnk`）のショートカットを消させないため。**Velopack のショートカットの名前が `tell.lnk` で
  なければ、Electron 版の古いショートカットが残る**（W1 で確かめる。残るなら、アンインストールを先に
  するか、ブリッジで古いショートカットを消す）。
- 起動中の Electron 版は、アンインストーラーが（サイレントのときは）自分で終わらせる。

### 試作でできなかったこと（#209 で確かめる）

- **Velopack の Setup.exe が、知らない引数（`--updated /S --force-run`）を受け付けるか**: Setup.exe の
  ソースは velopack クレートに入っておらず、確かめられなかった（W4）。
- 実機での実行のすべて（入れ替え・起動・Velopack の更新）。署名・公証（証明書が無いため）。
- `vpk pack` の実行（この環境に .NET が無いため。Windows は試験用の workflow の PR の実行で確かめる。
  macOS の Portable.zip の一番上に `tell.app` があるかは、`pack-macos.sh` が確かめて、無ければ止まる）。
- ブリッジ用インストーラーの Windows での実行（macOS の makensis でコンパイルできることまで確かめた）。
- Electron 版が `/Applications` 以外（`~/Applications` など）に入っているときの macOS の動き。
- Electron 版を「すべてのユーザー」に入れているとき（`C:\Program Files\tell`）の Windows の動き
  （tell は one-click のユーザーごとのインストーラーなので、ふつうは起きない）。

### うまくいかなかったときの代わりの方法

- macOS で入れ替えられない: プランのとおり、最後の Electron 版で、新しい版のダウンロードページを
  案内するダイアログを出す。
- Windows で Setup.exe も ブリッジ用インストーラーも動かない: 同じく、最後の Electron 版で案内する。
- 入れ替わっても Velopack の更新を受け取れない（M3 / W3）: Rust 版の最初の起動で、自分を Velopack の
  インストールの形に直す処理が要る。プランに足す。

### 本番の設定について気づいたこと（この試作では直していない）

- 本番の `electron-builder.base.yml` の `files` は除外の一覧だけなので、`spikes/` もアプリ（`app.asar`）に
  入る（手元のビルドで確かめた）。試験用の設定（`electron-builder.bridge.yml`）では `spikes/` を除いて
  いる。本番では #223 で `spikes/` を消すまで、`'!spikes{,/**/*}'` を足すかを決める。
