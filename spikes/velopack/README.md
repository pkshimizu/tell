# Velopack の試作（#228 / #211）

Rust + Slint 版の tell を Velopack で配布できるか（パッケージ作り・署名・公証・差分の更新）を確かめるための
試作。本番のコードではない。`spikes/` ごと #223 で消す。

- 準備（スクリプト・試験用の workflow・この手順書）: #228（エージェント）
- 証明書を入れた実行と、できたものの確認: #211（人、`manual`）
- 元のプラン: `docs/plans/done/20261202-port-to-rust-slint.md`（ステップ 0-3）

## 構成

| パス                                         | 中身                                                                  |
| -------------------------------------------- | --------------------------------------------------------------------- |
| `Cargo.toml` / `src/`                        | 最小のアプリ（版の表示・更新の確認・`AboutSlint`）                    |
| `scripts/pack-macos.sh`                      | macOS: 2 つのアーキテクチャのビルド → Universal → `.app` → `vpk pack` |
| `scripts/pack-windows.ps1`                   | Windows（x64）: `cargo build` → `vpk pack`                            |
| `macos/entitlements.plist`                   | Hardened Runtime で署名するときの entitlements（空）                  |
| `../../.github/workflows/spike-velopack.yml` | 試験用の workflow（`workflow_dispatch` だけで動く）                   |

#226（ブリッジ用の Hello World）がまだ無いため、ここに最小のアプリを置いた。

## 最小のアプリ

- 窓に「tell と版」「更新の取得元」「更新を確認」のボタン・結果、Slint の `AboutSlint` を出す。
- 版は、Velopack でインストールされていれば Velopack が持っている版（`vpk pack --packVersion` の値）、
  そうでなければ `Cargo.toml` の版に「（未インストール）」を付けて出す。
- 「更新を確認」で、更新があればダウンロードして適用し、再起動する（`UpdateManager` の
  `check_for_updates` → `download_updates` → `apply_updates_and_restart`）。
- Velopack のログをファイルに書き、その場所を窓に出す（差分を使ったかを確かめるため）。
- 更新の取得元は、ビルドのときの環境変数で埋め込む（`.app` を Finder から起動すると、実行時の環境変数を
  渡しにくいため）。
  - `TELL_UPDATE_REPO`: 更新を取る GitHub のリポジトリ（`owner/name`）。既定は `pkshimizu/tell`
  - `TELL_UPDATE_SOURCE`: `http`（既定）か `github`。違いは「更新の取得元」の節
- macOS の bundle ID は `net.noncore.tell`、Velopack の `packId` は `tell`。

## ローカルでパッケージを作る

要るもの: Rust（rustup）、.NET 8 SDK、`vpk`（velopack クレートと同じ版にする）。

```sh
dotnet tool install --global vpk --version 1.2.161
```

macOS（署名なし）:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
VERSION=0.0.1 spikes/velopack/scripts/pack-macos.sh
# spikes/velopack/out/releases/ にできる
```

Windows（署名なし。PowerShell）:

```powershell
rustup target add x86_64-pc-windows-msvc
$env:VERSION = '0.0.1'
./spikes/velopack/scripts/pack-windows.ps1
```

署名するときの環境変数は、各スクリプトの先頭のコメントにある。同じ `OUTPUT_DIR` に続けて別の版を作ると、
前の版との差分（`*-delta.nupkg`）も作られる。

### できるもの

| macOS（チャンネル `osx`）   | Windows（チャンネル `win`） | 中身                                       |
| --------------------------- | --------------------------- | ------------------------------------------ |
| `tell-osx-Setup.pkg`        | `tell-win-Setup.exe`        | インストーラー                             |
| `tell-osx-Portable.zip`     | `tell-win-Portable.zip`     | ポータブル版（展開して使う）               |
| `tell-{版}-osx-full.nupkg`  | `tell-{版}-full.nupkg` ※    | 更新用の完全なパッケージ                   |
| `tell-{版}-osx-delta.nupkg` | `tell-{版}-delta.nupkg` ※   | 前の版からの差分（前の版があるときだけ）   |
| `releases.osx.json`         | `releases.win.json`         | 更新の一覧（アプリが読む）                 |
| `assets.osx.json`           | `assets.win.json`           | 今回作ったファイルの一覧（アップロード用） |
| `RELEASES-osx`              | `RELEASES`                  | 古い形式の一覧（今の版のアプリは読まない） |

※ Windows の nupkg には、チャンネル名（`win`）が入らない（CI で確かめた。delta は同じ規則のはず）。

Electron 版の `latest.yml` / `latest-mac.yml` / `tell-{版}-*` と名前がぶつからないので、ブリッジの間は
同じ Release に並べて置ける。

## 試験用の workflow（`.github/workflows/spike-velopack.yml`）

- 動くのは `workflow_dispatch` だけ。Actions の「Spike Velopack」→「Run workflow」で、main を選んで実行する。
- 入力:
  - `version`: パッケージの版（例: `0.0.1`）
  - `update_repo`: アプリが更新を取るリポジトリ（`owner/name`。空なら `pkshimizu/tell`）
  - `update_source`: `http` / `github`
  - `previous_repo`: 差分を作るために前の版を取ってくるリポジトリ（空なら差分を作らない）
- macOS（`macos-latest`）と Windows（`windows-latest`）でパッケージを作り、artifact の
  `velopack-macos` / `velopack-windows` に保存する（7 日）。成果物が無ければ失敗する。Release には
  書き込まない（権限は `contents: read` だけ）。
- 署名・公証は、Secrets がそろっている分だけ行う。無ければ警告を出して署名なしで作る。
  - `CSC_LINK` / `CSC_KEY_PASSWORD` があれば `.app` を署名する
  - さらに `APPLE_ID` / `APPLE_APP_SPECIFIC_PASSWORD` / `APPLE_TEAM_ID` があれば公証する
  - さらに `CSC_INSTALLER_LINK` / `CSC_INSTALLER_KEY_PASSWORD` があれば `.pkg` も署名・公証する
  - `WINDOWS_CSC_LINK` / `WINDOWS_CSC_KEY_PASSWORD` があれば Windows も署名する
- アップロードの前に確かめる: Universal（x86_64 と arm64）、bundle ID と版、署名したものは `codesign` /
  `pkgutil --check-signature`、公証したものは `stapler validate` と `spctl`。Windows は署名したときに
  `Get-AuthenticodeSignature`。
- 依存のビルドスクリプトが動くビルドは、証明書をキーチェーンに入れる前のステップで済ませる。ただし同じ
  ジョブの中なので隔離にはならない（`docs/rules/ci-workflow.md`）。本番（#221）では、ビルドと署名を
  別のジョブに分けるかを決める。

## 更新の取得元（GitHub 用 / HTTP）の比較と案

velopack クレート 1.2.161 のソース（`src/sources/github.rs`・`http.rs`・`mod.rs`・`manager.rs`）を読んで
確かめた。

|                          | `HttpSource`（`releases/latest/download/`）                                                                                                                                 | `GithubSource`（GitHub の API）                                                                                                  |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| 読むもの                 | `https://github.com/{repo}/releases/latest/download/releases.{channel}.json` と、同じ場所のパッケージ                                                                       | API の `repos/{repo}/releases?per_page=10` で最近の 10 個の Release を一覧し、各 Release の `releases.{channel}.json` をまとめる |
| API の回数制限           | 受けない（`github.com` のダウンロードの URL だけ）                                                                                                                          | 受ける。トークン無しでは IP ごとに 1 時間 60 回。確認 1 回とダウンロード 1 回でそれぞれ一覧を取る                                |
| 対象の Release           | 「Latest」の Release だけ（Draft・Pre-release は見ない）                                                                                                                    | 最近の 10 個。`prerelease` を `true` にすれば Pre-release も見る                                                                 |
| 差分の更新               | 最新の Release にある差分だけ使える。2 つ以上前の版からは、差分が古い Release にあって取れず、完全なパッケージに切り替わる（`manager.rs` で差分が失敗したら完全な方を取る） | 最近の 10 個の Release にある差分をすべて使える                                                                                  |
| トークン                 | 要らない                                                                                                                                                                    | 要らないが、無いと回数制限が厳しい。アプリにトークンを埋め込むことはできない                                                     |
| 今の Electron 版との近さ | `latest/download/latest*.yml` と同じ場所を見る                                                                                                                              | 違う                                                                                                                             |

**案: `HttpSource` で `https://github.com/pkshimizu/tell/releases/latest/download` を使う。**

- 回数制限を受けないので、会社などで同じ IP から多くの人が使っても、更新の確認が失敗しない。
- 差分を使えないのは 2 つ以上前の版からの更新だけで、そのときも完全なパッケージで更新できる。
- Pre-release を配る予定は無い。必要になったら、チャンネル（`--channel`）を分けるか、`GithubSource` に
  替えればよい（Velopack を使うコードは 1 か所にまとめる方針なので、替えやすい）。
- 前提: Release ごとに、macOS と Windows の両方の `releases.{channel}.json` と、その版の
  `full.nupkg`（と `delta.nupkg`）を置く。片方を置き忘れると、その OS の更新が止まる。

決めるのは #211 で人が行う。

## 差分の更新の作り方と、Release への置き方

`vpk pack` は、出力先に前の版の `full.nupkg` と `releases.{channel}.json` があれば、差分も作る。
前の版は `vpk download` で取ってくる（スクリプトの `PREVIOUS_REPO`、workflow の `previous_repo`）。

```sh
vpk download github --repoUrl https://github.com/OWNER/REPO --channel osx --outputDir out/releases
# または HTTP から: vpk download http --url https://github.com/OWNER/REPO/releases/latest/download --channel osx --outputDir out/releases
VERSION=0.0.2 OUTPUT_DIR=out/releases spikes/velopack/scripts/pack-macos.sh
```

ローカルで 0.0.1 → 0.0.2 を続けて作り、`tell-0.0.2-osx-delta.nupkg` ができ、`releases.osx.json` に
0.0.1 の Full と 0.0.2 の Full / Delta が並ぶことを確かめた。

Release に置くのは、`assets.{channel}.json` に書かれたファイルと `releases.{channel}.json`
（`RELEASES*` は今の版のアプリは読まないので無くてよい）。`vpk upload github` も使えるが、macOS と
Windows を 1 つの Release に置くには `--merge` の扱いを確かめる必要があるため、ここでは `gh` で置く手順を
書く（下の「#211 の手順」）。

## 署名と公証に要る証明書と Secrets

### macOS

| Secret                        | 中身                                                           | 今                 |
| ----------------------------- | -------------------------------------------------------------- | ------------------ |
| `CSC_LINK`                    | Developer ID Application の証明書と秘密鍵（`.p12`）の base64   | 登録済み           |
| `CSC_KEY_PASSWORD`            | 上の `.p12` のパスワード                                       | 登録済み           |
| `CSC_INSTALLER_LINK`          | **Developer ID Installer** の証明書と秘密鍵（`.p12`）の base64 | **未登録（新規）** |
| `CSC_INSTALLER_KEY_PASSWORD`  | 上の `.p12` のパスワード                                       | **未登録（新規）** |
| `APPLE_ID`                    | 公証に使う Apple ID                                            | 登録済み           |
| `APPLE_APP_SPECIFIC_PASSWORD` | その App 用パスワード                                          | 登録済み           |
| `APPLE_TEAM_ID`               | Team ID                                                        | 登録済み           |

- 既存の 5 つは Electron 版のリリース（`release.yml`）と同じものを使う。`CSC_LINK` は base64 の文字列で
  ある前提（URL やファイルのパスにしているときは、この workflow では読めない）。
- 公証は `xcrun notarytool store-credentials` でキーチェーンにプロファイルを作り、`vpk pack --notaryProfile`
  に渡す。App Store Connect の API キー（`.p8`）に替えるときは、`store-credentials` の引数を `--key` /
  `--key-id` / `--issuer` にする。

**Developer ID Installer の証明書は、`.pkg`（`tell-osx-Setup.pkg`）を配るなら要る。** Gatekeeper は
App Store の外で配る `.pkg` に、Developer ID Installer の署名と公証を求める。Developer ID Application では
`.pkg` を署名できない（`productsign` が使うのは Installer の証明書）。
`.pkg` を配らず `tell-osx-Portable.zip` だけを配るなら、今の Developer ID Application の証明書で足りる
（今の Electron 版の `.zip` と同じ形。利用者が展開して「アプリケーション」へ移す）。
今の Secrets のまま workflow を実行すると、`.app` は署名・公証され、`.pkg` は署名なしになるので、
両方の違いを #211 で比べられる。

**案: Developer ID Installer の証明書を用意して `.pkg` を配る。** Velopack の標準のインストーラーで、
「アプリケーション」に入れる手間が無い。証明書は同じ Apple Developer Program で発行できる（#181 と合わせて
用意する）。

### Windows（任意）

| Secret                     | 中身                                |
| -------------------------- | ----------------------------------- |
| `WINDOWS_CSC_LINK`         | コード署名証明書（`.pfx`）の base64 |
| `WINDOWS_CSC_KEY_PASSWORD` | 上の `.pfx` のパスワード            |

- 今の Electron 版も Windows は署名していない。署名しなければ、SmartScreen の警告が出る（今と同じ）。
- 2023 年 6 月以降、OV のコード署名証明書は秘密鍵を HSM に置く決まりになり、`.pfx` を書き出せる証明書は
  新しく買えない。署名するなら Azure の Trusted Signing（Artifact Signing）などのクラウドの署名を使う
  ことになり、`vpk pack` の Windows の署名のオプション（`--signParams` / `--signTemplate` など）で
  つなぐ。`.pfx` の経路は、手元に既存の証明書があるときのためだけに用意した。
- Windows の署名をどうするかは、この試作の範囲の外（必要なら別の Issue にする）。

## Slint のライセンスで求められる表示

slint クレート 1.19.1 に入っている本文（`LICENSES/LicenseRef-Slint-Royalty-free-2.0.md`、
「Slint Royalty-free Desktop, Mobile, and Web Applications License」Version 2.0）を読んでまとめた。
slint クレートのライセンスは `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`
で、tell（MIT）は Royalty-free を選ぶ前提。

デスクトップのアプリに組み込んで配るとき、次の **どちらか 1 つ** を行う（2 条）:

- **(a)** `AboutSlint` のウィジェットを、アプリのトップレベルのメニューから開ける「About」の画面か
  ダイアログに出す。そういう画面が無ければ、スプラッシュ画面に出す。
- **(b)** Slint の帰属のバッジ（`MadeWithSlint-logo-whitebg.png`）を、公開の Web ページに、訪れた人が
  簡単に見つけられるように出す。アプリのバイナリをダウンロードできるページが望ましい。

ほかの決まり（3 条）:

- Slint だけを（アプリに組み込まずに）配ったり公開したりしてはいけない。
- 組み込み機器（Embedded System）では使えない。
- Slint の API の一部でも外に公開するアプリは配れない（tell は当てはまらない）。
- ソースの形のライセンスの表示（著作権表示など）を消したり変えたりしてはいけない。

tell での表示のしかたの案:

- **(b) を行う**: リポジトリの `README.md` と、Releases のページ（リリースノートの雛形）・LP に
  「Made with Slint」のバッジを置く。画面を作り足さなくてよく、ダウンロードするページに出せる。
- (a) を行うなら、macOS は `MenuBar` の「tell について」、Windows はメニューが無いのでサイドバーの
  版の表示などから開く About のダイアログに `AboutSlint` を置く。「トップレベルのメニューから開ける」に
  当たるかは、Windows の作りによって判断が分かれる。
- この試作のアプリには、見え方を確かめるために `AboutSlint` を窓に直接出している（About の画面ではない）。

決めるのは #211 で人が行う。依存のクレートの MIT / Apache-2.0 などの表示（サードパーティーの
ライセンスの一覧）は、これとは別に #221 で扱う。

## #211 の手順

### 1. Secrets を登録する

1. Developer ID Installer の証明書を発行し（#181）、秘密鍵ごと `.p12` に書き出す。
2. base64 にして登録する（リポジトリの Settings → Secrets and variables → Actions）。

   ```sh
   base64 -i DeveloperIDInstaller.p12 | gh secret set CSC_INSTALLER_LINK --repo pkshimizu/tell
   gh secret set CSC_INSTALLER_KEY_PASSWORD --repo pkshimizu/tell
   ```

3. 既存の `CSC_LINK` など 5 つは、そのまま使う。Windows を署名するなら `WINDOWS_CSC_LINK` /
   `WINDOWS_CSC_KEY_PASSWORD` も登録する。

### 2. 更新を試すリポジトリを用意する

本物の `pkshimizu/tell` の Release に試作を置くと、Electron 版の利用者に見えるため、試験用の公開
リポジトリ（例: `pkshimizu/tell-velopack-test`）を作る。以下ではこれを `TEST_REPO` と書く。

### 3. 0.0.1 を作って置く

1. Actions の「Spike Velopack」を main で実行する: `version` = `0.0.1`、`update_repo` = `TEST_REPO`、
   `update_source` = `http`（GitHub 用を試すときは `github`）、`previous_repo` = 空。
2. 実行のログで、署名・公証の警告が出ていないこと、「Verify package」が通ったことを見る。
   公証したとき、Portable.zip から展開した `.app` の `stapler validate` で落ちたら、vpk は Portable に
   staple しないということ。その結果を #211 に書き、`.app` の staple の確認を外してもう一度実行する。
3. artifact を取ってきて、`TEST_REPO` に Release を作る（Latest にする）。

   ```sh
   RUN_ID=...   # 実行の ID（URL の末尾）
   TEST_REPO=pkshimizu/tell-velopack-test
   mkdir -p ~/velopack-0.0.1 && cd ~/velopack-0.0.1
   gh run download "$RUN_ID" --repo pkshimizu/tell
   files=()
   for pair in velopack-macos:osx velopack-windows:win; do
     dir="${pair%%:*}"; channel="${pair##*:}"
     while IFS= read -r name; do files+=("$dir/$name"); done < <(jq -r '.[].RelativeFileName' "$dir/assets.$channel.json")
     files+=("$dir/releases.$channel.json")
   done
   gh release create v0.0.1 --repo "$TEST_REPO" --title v0.0.1 --notes 'Velopack の試作' "${files[@]}"
   ```

### 4. できたものを確かめる（macOS）

```sh
cd ~/velopack-0.0.1/velopack-macos
pkgutil --check-signature tell-osx-Setup.pkg   # Developer ID Installer で署名されている
xcrun stapler validate tell-osx-Setup.pkg      # 公証のチケットが付いている
spctl --assess --verbose --type install tell-osx-Setup.pkg   # accepted / source=Notarized Developer ID
```

- ブラウザで Release から `tell-osx-Setup.pkg` をダウンロードし（隔離属性が付く）、ダブルクリックで
  入れる。警告なしで入り、`/Applications/tell.app` が起動して「tell 0.0.1」と出ることを見る。
- `tell-osx-Portable.zip` も同じように、展開して起動できることを見る（`.pkg` を配らない案の確認）。

### 5. できたものを確かめる（Windows）

- Release から `tell-win-Setup.exe` をダウンロードして実行し、入って起動し「tell 0.0.1」と出ることを見る
  （署名なしなら SmartScreen の警告が出る）。
- `tell-win-Portable.zip` を展開して起動できることも見る。

### 6. 0.0.2 への差分の更新を確かめる

1. 「Spike Velopack」を実行する: `version` = `0.0.2`、`update_repo` = `TEST_REPO`、`update_source` = 3 と
   同じ、`previous_repo` = `TEST_REPO`。
2. artifact に `tell-0.0.2-osx-delta.nupkg` と、Windows の `*-delta.nupkg` があることを見る。
3. 3 と同じ手順で `v0.0.2` の Release を作る（`~/velopack-0.0.2`、タグ `v0.0.2`）。
4. 入れてある 0.0.1 のアプリで「更新を確認」を押す。再起動して「tell 0.0.2」と出ることを見る。
5. 差分で更新したかは、Velopack のログで見る。場所はアプリの窓の「ログ:」に出る（macOS:
   `~/Library/Logs/velopack_tell.log`、Windows: `%LocalAppData%\velopack\velopack_tell.log`）。
   「Beginning delta update process.」が出ていれば差分、「Falling back to full update...」なら
   完全なパッケージに切り替わっている。
6. 取得元の比較のため、`update_source` を替えて 3〜6 を繰り返す（任意）。

### 7. 決めて書き残す

- 更新の取得元（`http` / `github`）
- `.pkg` を配るか（Developer ID Installer の証明書を使うか）、Secrets の名前
- Slint のライセンスの表示のしかた（(a) / (b)）
- 結果を #211 に書き、必要ならプラン（`docs/plans/done/20261202-port-to-rust-slint.md`）を直す

## #228 で確かめたこと・確かめていないこと

確かめたこと（macOS、ローカル）:

- `cargo fmt --check` / `cargo clippy --all-targets -- -D warnings` / `cargo test` / `cargo build --release`
- `pack-macos.sh` で、署名なしの `tell-osx-Setup.pkg` / `tell-osx-Portable.zip` / `full.nupkg` /
  `releases.osx.json` ができる。中の `.app` は Universal で、bundle ID が `net.noncore.tell`
- 続けて 0.0.2 を作ると `delta.nupkg` ができる
- できた `.app` が起動して落ちない
- workflow を `actionlint`（shellcheck つき）で点検
- PR #230 の中で、一時的に `pull_request` でも動かして、試験用の workflow を Secrets なしで実行した。
  macOS と Windows の両方のジョブが通り、artifact の `velopack-macos` / `velopack-windows` に署名なしの
  パッケージが保存された（確かめたあと、`pull_request` の起動は消した）

確かめていないこと（#211 で行う）:

- 署名・公証（証明書が無いため）。`vpk` が Portable の `.app` に公証のチケットを付ける（staple）かも、
  実行して確かめる
- インストールと、GitHub Releases からの更新の受け取り
- Windows の署名（`--signParams`）。macOS の `vpk` では Windows の署名のオプションが表示されないため、
  オプション名は Windows で `vpk pack -H` を見て確かめる
