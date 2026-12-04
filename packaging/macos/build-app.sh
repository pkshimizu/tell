#!/usr/bin/env bash
# Rust + Slint 版の tell.app を組み立てる（macOS のみ。署名はしない）。
#
# 使い方:
#   packaging/macos/build-app.sh            # リリースのビルドで target/macos/tell.app を作る
#   PROFILE=dev packaging/macos/build-app.sh  # 開発のビルドで作る（CI で使う。速い）
#   UNIVERSAL=1 packaging/macos/build-app.sh  # arm64 と x86_64 でビルドし、lipo で Universal にする
#                                             # （リリースで使う。rustup target add で 2 つのターゲットを入れておく）
#
# 版は Cargo.toml の [workspace.package] の version から取る。
# アプリの更新の取得元は、ビルドのときの環境変数 TELL_UPDATE_REPO（owner/name）で替えられる。
# 署名と Velopack で包むのは packaging/macos/pack.sh で行う。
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

UNIVERSAL_TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)

if [ "${UNIVERSAL:-}" = 1 ]; then
  echo "==> ビルド（${PROFILE}、版 ${VERSION}、${UNIVERSAL_TARGETS[*]}）"
  for target in "${UNIVERSAL_TARGETS[@]}"; do
    cargo build --manifest-path "$REPO_ROOT/Cargo.toml" --locked --profile "$PROFILE" -p tell-app --target "$target"
  done
else
  echo "==> ビルド（${PROFILE}、版 ${VERSION}）"
  cargo build --manifest-path "$REPO_ROOT/Cargo.toml" --locked --profile "$PROFILE" -p tell-app
fi

echo "==> .app の組み立て（${APP_DIR}）"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
if [ "${UNIVERSAL:-}" = 1 ]; then
  BINARIES=()
  for target in "${UNIVERSAL_TARGETS[@]}"; do
    BINARIES+=("$TARGET_DIR/$target/$PROFILE_DIR/$APP_NAME")
  done
  lipo -create "${BINARIES[@]}" -output "$APP_DIR/Contents/MacOS/$APP_NAME"
  ARCHS="$(lipo -archs "$APP_DIR/Contents/MacOS/$APP_NAME")"
  for arch in x86_64 arm64; do
    if [[ " $ARCHS " != *" $arch "* ]]; then
      echo "error: Universal の実行ファイルに $arch がありません: $ARCHS" >&2
      exit 1
    fi
  done
else
  cp "$TARGET_DIR/$PROFILE_DIR/$APP_NAME" "$APP_DIR/Contents/MacOS/$APP_NAME"
fi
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
