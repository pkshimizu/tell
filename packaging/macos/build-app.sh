#!/usr/bin/env bash
# Rust + Slint 版の tell.app を組み立てる（macOS のみ。署名はしない）。
#
# 使い方:
#   packaging/macos/build-app.sh            # リリースのビルドで target/macos/tell.app を作る
#   PROFILE=dev packaging/macos/build-app.sh  # 開発のビルドで作る（CI で使う。速い）
#
# 版は Cargo.toml の [workspace.package] の version から取る。
# Universal にする・署名する・Velopack で包むのは、配布の Issue（#218 など）で足す。
set -euo pipefail

if [ "$(uname -s)" != "Darwin" ]; then
  echo "error: macOS で実行してください" >&2
  exit 1
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PROFILE="${PROFILE:-release}"
case "$PROFILE" in
  release) PROFILE_DIR="release" ;;
  dev) PROFILE_DIR="debug" ;;
  *)
    echo "error: PROFILE は release か dev にしてください: $PROFILE" >&2
    exit 1
    ;;
esac

APP_NAME="tell"
BUNDLE_ID="net.noncore.tell"
TARGET_DIR="$REPO_ROOT/target"
APP_DIR="$TARGET_DIR/macos/$APP_NAME.app"

# `cargo pkgid` は path+file:///.../crates/tell-app#tell-app@0.2.2 の形を返す
PKGID="$(cargo pkgid --manifest-path "$REPO_ROOT/Cargo.toml" -p tell-app)"
VERSION="${PKGID##*[@#]}"
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  echo "error: 版を読み取れません: $PKGID" >&2
  exit 1
fi

echo "==> ビルド（${PROFILE}、版 ${VERSION}）"
cargo build --manifest-path "$REPO_ROOT/Cargo.toml" --locked --profile "$PROFILE" -p tell-app

echo "==> .app の組み立て（${APP_DIR}）"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp "$TARGET_DIR/$PROFILE_DIR/$APP_NAME" "$APP_DIR/Contents/MacOS/$APP_NAME"
cp "$REPO_ROOT/assets/icon.icns" "$APP_DIR/Contents/Resources/icon.icns"
sed -e "s/@VERSION@/$VERSION/g" \
  -e "s/@APP_NAME@/$APP_NAME/g" \
  -e "s/@BUNDLE_ID@/$BUNDLE_ID/g" \
  "$REPO_ROOT/packaging/macos/Info.plist.in" >"$APP_DIR/Contents/Info.plist"
plutil -lint "$APP_DIR/Contents/Info.plist"

if [ ! -x "$APP_DIR/Contents/MacOS/$APP_NAME" ]; then
  echo "error: 実行ファイルがありません: $APP_DIR/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

echo "==> できたもの: ${APP_DIR}"
echo "    起動: open \"$APP_DIR\""
