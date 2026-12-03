#!/usr/bin/env bash
# macOS 用の、ブリッジの試作のパッケージを作る（#226 / #209）。
#
# 2 つのアーキテクチャでビルド → lipo で Universal → .app の組み立て → vpk pack（Velopack の更新用）
# → Velopack の Portable.zip の .app を ZIP にし直したもの（tell-{版}-bridge-mac.zip）と、
#   それを指す latest-mac.yml（Electron 版の electron-updater が読む）を作る。
# 署名・公証の環境変数が無ければ、署名なしで作る（署名なしでは Electron 版から入れ替えられない）。
#
# 環境変数:
#   VERSION                     必須。パッケージの版（例: 0.0.2）。Electron の試験版より大きくする
#   TELL_UPDATE_REPO            必須。Rust 版が Velopack の更新を取るリポジトリ（owner/name）
#   OUTPUT_DIR                  出力先（既定: spikes/bridge/out/releases）
#   APPLE_SIGN_APP_IDENTITY     .app の署名に使う証明書（例: "Developer ID Application: Name (TEAMID)"）
#   APPLE_SIGN_INSTALL_IDENTITY .pkg の署名に使う証明書（任意。ブリッジの確認には要らない）
#   APPLE_NOTARY_PROFILE        `xcrun notarytool store-credentials` で保存したプロファイルの名前
#   APPLE_KEYCHAIN              署名と公証に使うキーチェーンのパス（任意）
#   VPK                         vpk のコマンド（既定: vpk）
set -euo pipefail

: "${VERSION:?VERSION を指定してください（例: VERSION=0.0.2）}"
: "${TELL_UPDATE_REPO:?TELL_UPDATE_REPO を指定してください（例: TELL_UPDATE_REPO=owner/tell-bridge-test）}"

# Info.plist や URL に埋め込む前に形を確かめる。
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "::error::VERSION は 1.2.3 の形にしてください: $VERSION" >&2
  exit 1
fi
if [[ ! "$TELL_UPDATE_REPO" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
  echo "::error::TELL_UPDATE_REPO は owner/name の形にしてください: $TELL_UPDATE_REPO" >&2
  exit 1
fi
export TELL_UPDATE_REPO

SPIKE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO_ROOT="$(cd "$SPIKE_DIR/../.." && pwd)"
OUTPUT_DIR="${OUTPUT_DIR:-$SPIKE_DIR/out/releases}"
VPK="${VPK:-vpk}"
CHANNEL="osx"
PACK_ID="tell"
BUNDLE_ID="net.noncore.tell"
APP_NAME="tell"
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
BRIDGE_ZIP="$PACK_ID-$VERSION-bridge-mac.zip"

STAGE_DIR="$SPIKE_DIR/out/stage-macos"
APP_DIR="$STAGE_DIR/$APP_NAME.app"
EXTRACT_DIR="$SPIKE_DIR/out/extract-macos"

echo "==> ビルド（${TARGETS[*]}、更新の取得元: ${TELL_UPDATE_REPO}）"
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
  echo "::warning::APPLE_SIGN_APP_IDENTITY が無いため、.app は署名しません（Electron 版からは入れ替えられません）"
fi
if [ -n "${APPLE_SIGN_INSTALL_IDENTITY:-}" ]; then
  PACK_ARGS+=(--signInstallIdentity "$APPLE_SIGN_INSTALL_IDENTITY")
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

mkdir -p "$OUTPUT_DIR"
echo "==> vpk pack"
"$VPK" "${PACK_ARGS[@]}"

PORTABLE="$OUTPUT_DIR/$PACK_ID-$CHANNEL-Portable.zip"
for name in "$PORTABLE" "$OUTPUT_DIR/$PACK_ID-$VERSION-$CHANNEL-full.nupkg" "$OUTPUT_DIR/releases.$CHANNEL.json"; do
  if [ ! -f "$name" ]; then
    echo "::error::$name ができていません" >&2
    exit 1
  fi
done

echo "==> ブリッジ用の ZIP（${BRIDGE_ZIP}）"
# Velopack が署名・公証した .app（Velopack の管理用のファイルを含む）を、electron-builder と同じ
# ditto の形の ZIP にし直す。Squirrel.Mac は ZIP の一番上にある .app を取り出して入れ替える。
rm -rf "$EXTRACT_DIR"
mkdir -p "$EXTRACT_DIR"
ditto -x -k "$PORTABLE" "$EXTRACT_DIR"
BRIDGE_APP="$EXTRACT_DIR/$APP_NAME.app"
if [ ! -d "$BRIDGE_APP" ]; then
  echo "::error::Portable.zip の一番上に $APP_NAME.app がありません" >&2
  ls -la "$EXTRACT_DIR" >&2
  exit 1
fi
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$BRIDGE_APP/Contents/Info.plist")" = "$BUNDLE_ID"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$BRIDGE_APP/Contents/Info.plist")" = "$VERSION"
echo "Contents/MacOS の中身（Velopack が足したファイルを #209 の記録に残す）:"
ls -la "$BRIDGE_APP/Contents/MacOS"
if [ -n "${APPLE_SIGN_APP_IDENTITY:-}" ]; then
  codesign --verify --deep --strict --verbose=2 "$BRIDGE_APP"
  echo "designated requirement（Electron 版と同じ Team ID と identifier であること）:"
  codesign -d -r- "$BRIDGE_APP"
fi
if [ -n "${APPLE_NOTARY_PROFILE:-}" ]; then
  xcrun stapler validate "$BRIDGE_APP"
  spctl --assess --verbose --type exec "$BRIDGE_APP"
fi
rm -f "$OUTPUT_DIR/$BRIDGE_ZIP"
ditto -c -k --sequesterRsrc --keepParent "$BRIDGE_APP" "$OUTPUT_DIR/$BRIDGE_ZIP"
rm -rf "$EXTRACT_DIR"

echo "==> latest-mac.yml"
node "$SPIKE_DIR/scripts/update-info.mjs" mac "$VERSION" "$OUTPUT_DIR/$BRIDGE_ZIP"
cat "$OUTPUT_DIR/latest-mac.yml"

echo "==> できたもの"
ls -l "$OUTPUT_DIR"
