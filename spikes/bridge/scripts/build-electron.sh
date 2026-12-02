#!/usr/bin/env bash
# ブリッジの試験用の Electron 版を作る（#226 / #209）。
#
# 更新の取得元を試験用のリポジトリに向け、版を 0.0.1 にした Electron 版を、リリースと同じ設定
# （macOS は Developer ID の署名と公証）で作る。本番の設定とアプリのコードは変えない。
# 出力は dist/（本番のビルドと同じ場所）。
#
#   TEST_REPO=owner/tell-bridge-test spikes/bridge/scripts/build-electron.sh --mac
#   TEST_REPO=owner/tell-bridge-test spikes/bridge/scripts/build-electron.sh --win
#
# macOS の署名・公証は electron-builder の環境変数で指定する（CSC_LINK / CSC_KEY_PASSWORD か
# キーチェーンの証明書、APPLE_ID / APPLE_APP_SPECIFIC_PASSWORD / APPLE_TEAM_ID）。手順は README。
set -euo pipefail

: "${TEST_REPO:?TEST_REPO を指定してください（例: TEST_REPO=owner/tell-bridge-test）}"
if [[ ! "$TEST_REPO" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
  echo "::error::TEST_REPO は owner/name の形にしてください: $TEST_REPO" >&2
  exit 1
fi
if [ "$TEST_REPO" = "pkshimizu/tell" ]; then
  echo "::error::TEST_REPO に本番のリポジトリは指定できません" >&2
  exit 1
fi
if [ "$#" -eq 0 ]; then
  echo "::error::--mac か --win を指定してください" >&2
  exit 1
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$REPO_ROOT"

npm run build
# リリース（release.yml）と同じく、Electron 本体は公式の配布元から取る（.npmrc のミラーより優先させるため、
# npm の CLI のフラグで渡す）。
npm exec --electron_mirror=https://github.com/electron/electron/releases/download/ -- electron-builder \
  --config spikes/bridge/electron-builder.bridge.yml \
  -c.publish.owner="${TEST_REPO%%/*}" \
  -c.publish.repo="${TEST_REPO##*/}" \
  --publish never \
  "$@"

# アプリに埋め込まれた更新の設定（app-update.yml）が試験用のリポジトリを指しているかを確かめる。
found=0
while IFS= read -r file; do
  found=1
  echo "==> $file"
  cat "$file"
  grep -qx "owner: ${TEST_REPO%%/*}" "$file"
  grep -qx "repo: ${TEST_REPO##*/}" "$file"
done < <(find dist -name app-update.yml -path '*esources/*')
if [ "$found" -eq 0 ]; then
  echo "::error::dist に app-update.yml がありません" >&2
  exit 1
fi
echo "==> できたもの"
ls -l dist
