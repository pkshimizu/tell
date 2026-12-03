#!/usr/bin/env bash
# macOS 用の Velopack のパッケージを作る（#228 の試作）。
#
# 2 つのアーキテクチャでビルド → lipo で Universal → .app の組み立て → vpk pack。
# 署名・公証の環境変数が無ければ、署名なしで作る。
#
# 環境変数:
#   VERSION                     必須。パッケージの版（例: 0.0.1）
#   OUTPUT_DIR                  出力先（既定: spikes/velopack/out/releases）
#   CHANNEL                     Velopack のチャンネル（既定: osx）
#   PREVIOUS_REPO               前の版を取ってくる GitHub のリポジトリ（owner/name）。
#                               指定すると、その最新の Release を OUTPUT_DIR に取ってきて差分を作る
#   GITHUB_TOKEN                PREVIOUS_REPO から取るときのトークン（任意。無いと API の回数制限が厳しい）
#   TELL_UPDATE_REPO            アプリが更新を取るリポジトリ（owner/name。既定: pkshimizu/tell）
#   TELL_UPDATE_SOURCE          アプリの更新の取得元（http / github。既定: http）
#   APPLE_SIGN_APP_IDENTITY     .app の署名に使う証明書（例: "Developer ID Application: Name (TEAMID)"）
#   APPLE_SIGN_INSTALL_IDENTITY .pkg の署名に使う証明書（例: "Developer ID Installer: Name (TEAMID)"）
#   APPLE_NOTARY_PROFILE        `xcrun notarytool store-credentials` で保存したプロファイルの名前
#   APPLE_KEYCHAIN              署名と公証に使うキーチェーンのパス（任意）
#   VPK                         vpk のコマンド（既定: vpk）
set -euo pipefail

: "${VERSION:?VERSION を指定してください（例: VERSION=0.0.1）}"

# workflow の入力から来る値は、Info.plist や URL に埋め込む前に形を確かめる。
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  echo "::error::VERSION は 1.2.3 や 1.2.3-beta.1 の形にしてください: $VERSION" >&2
  exit 1
fi
if [ -n "${PREVIOUS_REPO:-}" ] && [[ ! "$PREVIOUS_REPO" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
  echo "::error::PREVIOUS_REPO は owner/name の形にしてください: $PREVIOUS_REPO" >&2
  exit 1
fi

SPIKE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO_ROOT="$(cd "$SPIKE_DIR/../.." && pwd)"
OUTPUT_DIR="${OUTPUT_DIR:-$SPIKE_DIR/out/releases}"
CHANNEL="${CHANNEL:-osx}"
VPK="${VPK:-vpk}"
PACK_ID="tell"
BUNDLE_ID="net.noncore.tell"
APP_NAME="tell"
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)

STAGE_DIR="$SPIKE_DIR/out/stage-macos"
APP_DIR="$STAGE_DIR/$APP_NAME.app"

echo "==> ビルド（${TARGETS[*]}）"
# 更新の取得元はビルドのときに埋め込む（src/update.rs の option_env!）。
echo "更新の取得元: TELL_UPDATE_SOURCE=${TELL_UPDATE_SOURCE:-（既定）} TELL_UPDATE_REPO=${TELL_UPDATE_REPO:-（既定）}"
for target in "${TARGETS[@]}"; do
  cargo build --release --locked --manifest-path "$SPIKE_DIR/Cargo.toml" --target "$target"
done

echo "==> .app の組み立て"
rm -rf "$STAGE_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
BINARIES=()
for target in "${TARGETS[@]}"; do
  BINARIES+=("$SPIKE_DIR/target/$target/release/$APP_NAME")
done
lipo -create "${BINARIES[@]}" -output "$APP_DIR/Contents/MacOS/$APP_NAME"
cp "$REPO_ROOT/build/icon.icns" "$APP_DIR/Contents/Resources/icon.icns"
cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>ja</string>
  <key>CFBundleDisplayName</key>
  <string>$APP_NAME</string>
  <key>CFBundleExecutable</key>
  <string>$APP_NAME</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>$APP_NAME</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$VERSION</string>
  <key>CFBundleVersion</key>
  <string>$VERSION</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST
plutil -lint "$APP_DIR/Contents/Info.plist"

ARCHS="$(lipo -archs "$APP_DIR/Contents/MacOS/$APP_NAME")"
for arch in x86_64 arm64; do
  if [[ " $ARCHS " != *" $arch "* ]]; then
    echo "::error::Universal のバイナリに $arch がありません: $ARCHS" >&2
    exit 1
  fi
done

mkdir -p "$OUTPUT_DIR"

if [ -n "${PREVIOUS_REPO:-}" ]; then
  echo "==> 前の版を取ってくる（${PREVIOUS_REPO}）"
  DOWNLOAD_ARGS=(download github --repoUrl "https://github.com/$PREVIOUS_REPO" --channel "$CHANNEL" --outputDir "$OUTPUT_DIR")
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    DOWNLOAD_ARGS+=(--token "$GITHUB_TOKEN")
  fi
  "$VPK" "${DOWNLOAD_ARGS[@]}"
fi

PACK_ARGS=(
  pack
  --packId "$PACK_ID"
  --packVersion "$VERSION"
  --packDir "$APP_DIR"
  --packTitle "$APP_NAME"
  --mainExe "$APP_NAME"
  --bundleId "$BUNDLE_ID"
  --icon "$REPO_ROOT/build/icon.icns"
  --channel "$CHANNEL"
  --outputDir "$OUTPUT_DIR"
)

if [ -n "${APPLE_SIGN_APP_IDENTITY:-}" ]; then
  echo "==> .app を署名する（${APPLE_SIGN_APP_IDENTITY}）"
  # 指定しないと vpk は .NET 向けの既定の entitlements（JIT などを許す）を使うため、空のものを渡す。
  PACK_ARGS+=(--signAppIdentity "$APPLE_SIGN_APP_IDENTITY" --signEntitlements "$SPIKE_DIR/macos/entitlements.plist")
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
  # .app だけ署名して公証することもできる（.pkg は署名・公証されない）。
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

# 期待する成果物がそろっているかを確かめる（無ければ失敗させる）。
for name in \
  "$PACK_ID-$CHANNEL-Setup.pkg" \
  "$PACK_ID-$CHANNEL-Portable.zip" \
  "$PACK_ID-$VERSION-$CHANNEL-full.nupkg" \
  "releases.$CHANNEL.json"; do
  if [ ! -f "$OUTPUT_DIR/$name" ]; then
    echo "::error::$OUTPUT_DIR/$name ができていません" >&2
    exit 1
  fi
done

echo "==> できたもの"
ls -l "$OUTPUT_DIR"
