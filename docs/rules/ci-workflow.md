# GitHub Actions ワークフローのルール

`.github/workflows/` を編集するときに守ること。レビューで繰り返し指摘された内容をまとめる。

## 式展開をシェルに直接埋め込まない

`run:` の中に `${{ ... }}` を直接書かない。値は `env:` に渡し、シェル側では
`"$VAR"`（PowerShell では `$env:VAR`）で参照する。式の中身が展開後にそのまま
シェルへ渡るため、スクリプトインジェクションの入口になる。

```yaml
# ✅ Good
- env:
    RELEASE_TAG: ${{ github.event.release.tag_name }}
  run: echo "$RELEASE_TAG"

# ❌ Bad
- run: echo "${{ github.event.release.tag_name }}"
```

`uses:` の `with:` はシェルを経由しないので、そのまま `${{ }}` を書いてよい。

## permissions は最小権限にする

トップレベルは `contents: read` にし、書き込みが必要なジョブにだけ
`permissions: contents: write` を付ける。リリース資産を書き換えられるトークンを、
依存パッケージのスクリプト（`npm ci` の postinstall、`cargo build` の build.rs など）が動く
ジョブ全体に配らない。

## checkout で認証情報を残さない

permissions の節と同じ理由で、`actions/checkout` には `persist-credentials: false`
を指定する。既定の `true` ではトークンがディスクに保存され、後続のスクリプトから
読める。checkout 後に git の認証（push・fetch など）が必要なジョブだけ、理由を
コメントで残したうえで外す。

これで塞がるのはディスク経由の漏えいだけで、同じジョブ内での隔離にはならない
（ステップ間にセキュリティ境界は無く、`npm ci` のスクリプトは `$GITHUB_PATH` や
`$GITHUB_ENV` を書き換えて後続ステップのトークンを横取りできる）。書き込み権限が
要る処理は、依存のインストールを行わないジョブに分けるのが根本対策になる。

## 成果物のアップロードは「無いときに失敗する」形にする

`for file in dist/*.zip; do if [ -f "$file" ]; ...` のようなループは、成果物が
1 つも無いときに何もせず成功する。パスを一意に確定して指定し、存在しなければ
ステップが落ちるようにする。PowerShell のループでは `$LASTEXITCODE` が最後の
コマンドの値しか持たないため、各反復で明示的に判定する。

## 検証は成果物のアップロードより前に置く

署名・公証などの検証ステップはアップロードステップより前に置く。
`continue-on-error` や `if:` で握り潰さない（後続はデフォルトの `success()` で
skip されるので、検証が落ちれば成果物は出ない）。

## bash スクリプトは前提を明示する

複数行の `run:` では `shell: bash` を明示し、先頭に `set -euo pipefail` を置く。
デフォルトの `bash -e` には `pipefail` が無く、後からパイプを足したときに失敗が
握り潰される。

クリーンアップは `trap ... EXIT` で行い、まだ実行していない後始末を走らせないよう
フラグで守る（例: マウント前に detach しない）。EXIT トラップはハンドラ内で
`exit` を呼ばない限り元の終了ステータスを保持するので、`|| true` を付けても
検証の失敗は伝播する。

`cmd | grep -q` で結果を確かめない、if の条件で呼ぶ関数の中では `set -e` が効かない、など
bash の書き方そのものの決まりは `docs/rules/shell-script.md` にある（`run:` の bash にも当てはまる）。

## 診断のための出力は失敗の判定を変えない形で足す

失敗の原因を調べるために、ステップに診断の出力（`security`・`ls`・`cat` などの結果をログに出す
コマンド）を足すときは、そのコマンドに `|| true` を付ける。`set -euo pipefail` の下では、診断の
コマンドが失敗すると（パイプでつないだときは、そのどれかが失敗すると）ステップがそこで止まり、
本来出すはずの `::error::` のメッセージが出なくなる。`|| true` はパイプ全体にかかるので、パイプの
後ろに 1 つ付ければよい。

本来の失敗の判定（`::error::` と `exit 1` など）は、診断の出力を足しても変えない。診断の出力は
判定の条件と別に書き、その結果を判定に使わない（結果を確かめに使うコマンドは `|| true` で
握り潰さない。書き方は `docs/rules/shell-script.md` にある）。

```bash
# ✅ Good（release.yml の MAS の署名の準備）: 診断が失敗しても、本来の ::error:: まで進む
if [ -z "$APP_IDENTITY" ] || [ -z "$INSTALL_IDENTITY" ]; then
  echo "Identities in the keychain (including invalid ones):"
  security find-identity "$KEYCHAIN" || true
  echo "Certificates in the keychain:"
  security find-certificate -a "$KEYCHAIN" | sed -n 's/^ *"labl"<blob>=//p' || true
fi
if [ -z "$APP_IDENTITY" ]; then
  echo "::error::MAS_CSC_LINK has no Apple Distribution certificate."
  exit 1
fi

# ❌ Bad: security が失敗するとステップがここで止まり、::error:: のメッセージが出ない
if [ -z "$APP_IDENTITY" ]; then
  security find-identity "$KEYCHAIN"
  echo "::error::MAS_CSC_LINK has no Apple Distribution certificate."
  exit 1
fi
```

## 診断の出力に秘密の情報を出さない

診断の出力には、鍵・パスワード・証明書の本体・トークンなどの秘密の情報を出さない。ログは
リポジトリを読める人に見え、GitHub の secrets のマスクは登録した値そのものにしか効かない前提で書く
（base64 から戻した `.p12` の中身や、そこから取り出した値はマスクされない）。出すのは名前と状態
だけに絞る。

- 本体を出すオプションを付けない（例: `security find-certificate` に `-p` を付けない）
- 属性をまとめて出すコマンドは、`sed` や `grep` で名前の行だけを残す
- 秘密の値が入った変数やファイルを `echo` / `cat` しない。有る・無い、長さ、指紋（ハッシュ）で足りる
  ならそれを出す

```bash
# ✅ Good: 証明書の名前（"labl" の属性）だけを出す
security find-certificate -a "$KEYCHAIN" | sed -n 's/^ *"labl"<blob>=//p' || true

# ❌ Bad: -p で証明書の本体（PEM）までログに出す
security find-certificate -a -p "$KEYCHAIN" || true
```

## 同じパスを複数のステップに書かない

成果物のパスのようにステップをまたいで使う値は、`$GITHUB_OUTPUT` に出す
ステップを 1 つ作り、以降はそれを参照する。命名規則を変えたときの追従漏れは
リリース本番でしか顕在化しない。

リリース成果物のファイル名は、ワークフローに直接書かず、
`.github/scripts/release-state.mjs` の `releaseAssets` から得る（ジョブをまたいでも同じ一覧を
使う）。vpk が作ったファイル（`assets.{channel}.json`）との一致は、アップロードの前に
`verifyBuiltAssets` で確かめる。

## 複数ジョブの artifact は名前を指定して別々に受け取る

書き込み権限を持つジョブが、`npm ci` や `cargo build` を実行したビルドジョブの artifact を受け取るときは、
`download-artifact` に `name` を指定し、ジョブごとに別のディレクトリへ展開する。
`pattern` のワイルドカードと `merge-multiple: true` で 1 か所にまとめると、乗っ取られた
片方のジョブが追加の artifact で、もう片方の成果物（署名済みの `Setup.pkg` など）を上書きできる。
