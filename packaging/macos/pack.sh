#!/usr/bin/env bash
# 組み立てた tell.app を Velopack のパッケージにする（macOS のみ）。
#
# packaging/macos/build-app.sh で作った .app を vpk pack で署名・公証し、.pkg（tell-osx-Setup.pkg）・
# ポータブル版（tell-osx-Portable.zip）・更新用のパッケージ（*.nupkg）・更新情報（releases.osx.json）を作る。
# 署名・公証の環境変数が無ければ、署名なしで作る（手元で試すとき）。リリースでは release.yml が
# Secrets をそろえてから呼び、できたものの署名・公証を確かめる。
#
# 使い方:
#   UNIVERSAL=1 packaging/macos/build-app.sh
#   VERSION=0.3.0 packaging/macos/pack.sh
#
# 環境変数:
#   VERSION                     必須。パッケージの版。.app の Info.plist の版と同じでなければ失敗する
#   APP_DIR                     包む .app（既定: target/macos/tell.app）
#   OUTPUT_DIR                  出力先（既定: target/velopack/osx）。前の版のパッケージがあれば差分も作る
#   BASE_URL                    前の版の Release のダウンロードの URL
#                               （例: https://github.com/pkshimizu/tell/releases/download/v0.3.0）。
#                               指定すると、そこから前の版のパッケージを OUTPUT_DIR に取ってきて差分を作る
#   APPLE_SIGN_APP_IDENTITY     .app の署名に使う証明書（例: "Developer ID Application: Name (TEAMID)"）
#   APPLE_SIGN_INSTALL_IDENTITY .pkg の署名に使う証明書（例: "Developer ID Installer: Name (TEAMID)"）
#   APPLE_NOTARY_PROFILE        `xcrun notarytool store-credentials` で保存したプロファイルの名前
#   APPLE_KEYCHAIN              署名と公証に使うキーチェーンのパス（任意）
#   VPK                         vpk のコマンド（既定: vpk。velopack クレートと同じ版にする）
set -euo pipefail

: "${VERSION:?VERSION を指定してください（例: VERSION=0.3.0）}"

if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "::error::VERSION は 1.2.3 の形にしてください: ${VERSION}" >&2
  exit 1
fi
if [ -n "${BASE_URL:-}" ] && [[ ! "$BASE_URL" =~ ^https://[A-Za-z0-9_./-]+$ ]]; then
  echo "::error::BASE_URL は https:// で始まる URL にしてください: ${BASE_URL}" >&2
  exit 1
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_DIR="${APP_DIR:-$REPO_ROOT/target/macos/tell.app}"
OUTPUT_DIR="${OUTPUT_DIR:-$REPO_ROOT/target/velopack/osx}"
VPK="${VPK:-vpk}"
# Velopack の packId とチャンネル。.github/scripts/release-state.mjs の PACK_ID・CHANNELS と同じにする
PACK_ID="tell"
CHANNEL="osx"
APP_NAME="tell"
BUNDLE_ID="net.noncore.tell"

if [ ! -d "$APP_DIR" ]; then
  echo "::error::.app がありません: ${APP_DIR}（先に packaging/macos/build-app.sh を実行する）" >&2
  exit 1
fi
PLIST="$APP_DIR/Contents/Info.plist"
APP_VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$PLIST")"
if [ "$APP_VERSION" != "$VERSION" ]; then
  echo "::error::.app の版（${APP_VERSION}）が VERSION（${VERSION}）と違います" >&2
  exit 1
fi
APP_BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$PLIST")"
if [ "$APP_BUNDLE_ID" != "$BUNDLE_ID" ]; then
  echo "::error::.app の bundle ID（${APP_BUNDLE_ID}）が ${BUNDLE_ID} ではありません" >&2
  exit 1
fi

mkdir -p "$OUTPUT_DIR"

if [ -n "${BASE_URL:-}" ]; then
  echo "==> 前の版のパッケージを取ってくる（${BASE_URL}）"
  "$VPK" download http --url "$BASE_URL" --channel "$CHANNEL" --outputDir "$OUTPUT_DIR"
fi

PACK_ARGS=(
  pack
  --packId "$PACK_ID"
  --packVersion "$VERSION"
  --packDir "$APP_DIR"
  --packTitle "$APP_NAME"
  --mainExe "$APP_NAME"
  --bundleId "$BUNDLE_ID"
  --icon "$REPO_ROOT/assets/icon.icns"
  --channel "$CHANNEL"
  --outputDir "$OUTPUT_DIR"
)

if [ -n "${APPLE_SIGN_APP_IDENTITY:-}" ]; then
  echo "==> .app を署名する（${APPLE_SIGN_APP_IDENTITY}）"
  # 指定しないと vpk は .NET 向けの既定の entitlements（JIT などを許す）を使うため、空のものを渡す
  PACK_ARGS+=(--signAppIdentity "$APPLE_SIGN_APP_IDENTITY" --signEntitlements "$REPO_ROOT/packaging/macos/tell.entitlements")
else
  echo "::warning::APPLE_SIGN_APP_IDENTITY が無いため、.app は署名しません"
fi
if [ -n "${APPLE_SIGN_INSTALL_IDENTITY:-}" ]; then
  echo "==> .pkg を署名する（${APPLE_SIGN_INSTALL_IDENTITY}）"
  PACK_ARGS+=(--signInstallIdentity "$APPLE_SIGN_INSTALL_IDENTITY")
else
  echo "::warning::APPLE_SIGN_INSTALL_IDENTITY が無いため、.pkg は署名しません"
fi
if [ -n "${APPLE_NOTARY_PROFILE:-}" ]; then
  if [ -z "${APPLE_SIGN_APP_IDENTITY:-}" ]; then
    echo "::error::公証するには APPLE_SIGN_APP_IDENTITY が要ります" >&2
    exit 1
  fi
  echo "==> 公証する（プロファイル: ${APPLE_NOTARY_PROFILE}）"
  PACK_ARGS+=(--notaryProfile "$APPLE_NOTARY_PROFILE")
fi
if [ -n "${APPLE_KEYCHAIN:-}" ]; then
  PACK_ARGS+=(--keychain "$APPLE_KEYCHAIN")
fi

echo "==> vpk pack"
"$VPK" "${PACK_ARGS[@]}"

echo "==> できたもの（${OUTPUT_DIR}）"
ls -l "$OUTPUT_DIR"
