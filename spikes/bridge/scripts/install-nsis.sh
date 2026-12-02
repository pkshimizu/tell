#!/usr/bin/env bash
# ブリッジ用インストーラー（windows/bridge.nsi）をコンパイルする NSIS を、指定のフォルダに入れる（#226）。
# electron-builder が使うのと同じ一式（app-builder-lib の toolsets/windows.js）を取ってきて、
# SHA-256 を確かめてから展開する。macOS・Linux・Windows（Git Bash）で動く。
#
#   spikes/bridge/scripts/install-nsis.sh <dir>
#
# makensis のパス（Windows では Windows の形のパス）を <dir>/makensis-path に書き、標準出力にも出す。
set -euo pipefail

DIR="${1:?入れる先のフォルダを指定してください}"
# Git Bash では Windows の形のパス（`D:\a\_temp` など）を POSIX の形に直す。GNU tar は `D:` を
# ホスト名と、`\` をエスケープと解釈するため、そのままでは展開できない。
if command -v cygpath > /dev/null; then
  DIR="$(cygpath -u "$DIR")"
fi
NSIS_URL="https://github.com/electron-userland/electron-builder-binaries/releases/download/nsis%401.2.1/nsis-bundle-3.12.tar.gz"
NSIS_SHA256="56997fdefe25e7928a1a68b4583d08b240b66cf660234053b20131a74cc082f4"

mkdir -p "$DIR"
ARCHIVE="$DIR/nsis-bundle.tar.gz"
curl --fail --silent --show-error --location --retry 3 -o "$ARCHIVE" "$NSIS_URL"
# 標準入力から読ませる。GNU の sha256sum は、ファイル名にバックスラッシュがあると
# （Windows の $RUNNER_TEMP など）行頭に `\` を付けるため、ファイル名を渡さない。
if command -v sha256sum > /dev/null; then
  ACTUAL="$(sha256sum < "$ARCHIVE" | cut -d ' ' -f 1)"
else
  ACTUAL="$(shasum -a 256 < "$ARCHIVE" | cut -d ' ' -f 1)"
fi
if [ "$ACTUAL" != "$NSIS_SHA256" ]; then
  echo "::error::NSIS の SHA-256 が合いません: $ACTUAL" >&2
  exit 1
fi
# 同じく標準入力から読ませる。GNU tar は -f の `D:\...` を「ホスト D のファイル」と解釈する。
tar -xzf - -C "$DIR" < "$ARCHIVE"
rm -f "$ARCHIVE"

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*)
    # makensis.exe は、自分のフォルダを NSISDIR として使う。
    MAKENSIS="$(cygpath -w "$DIR/nsis-bundle/windows/makensis.exe")"
    ;;
  *)
    # 同梱のラッパーが OS とアーキテクチャを見て makensis を選び、NSISDIR を設定する。
    MAKENSIS="$DIR/nsis-bundle/makensis"
    ;;
esac
printf '%s' "$MAKENSIS" > "$DIR/makensis-path"
echo "$MAKENSIS"
