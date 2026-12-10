#!/usr/bin/env bash
# design/exports/ の 1024px の 2 枚の PNG から、アプリのアイコン一式を作る。
#
#   - assets/icon.icns   macOS の .app と vpk pack --icon 用（icon-macos から。16〜1024、@2x を含む）
#   - assets/icon.ico    Windows の実行ファイルのリソースと vpk pack --icon 用
#                        （icon-full から。16 / 24 / 32 / 48 / 64 / 128 / 256）
#   - assets/icon.png    Slint のウィンドウのアイコンと README のロゴ（icon-full の 512px）
#   - site/images/icon.png  LP のロゴと favicon（icon-full の 512px）
#
# 使い方（macOS で、リポジトリのどこからでも）:
#   scripts/generate-icons.sh
#
# 必要なコマンド: magick（ImageMagick 7。brew install imagemagick）、sips、iconutil（macOS に入っている）
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

FULL_SRC="$REPO_ROOT/design/exports/icon-full-1024.png"
MACOS_SRC="$REPO_ROOT/design/exports/icon-macos-1024.png"

ICNS_OUT="$REPO_ROOT/assets/icon.icns"
ICO_OUT="$REPO_ROOT/assets/icon.ico"
APP_PNG_OUT="$REPO_ROOT/assets/icon.png"
SITE_PNG_OUT="$REPO_ROOT/site/images/icon.png"

ICO_SIZES=(16 24 32 48 64 128 256)
PNG_SIZE=512

fail() {
  echo "error: $*" >&2
  exit 1
}

for cmd in magick sips iconutil; do
  command -v "$cmd" >/dev/null 2>&1 || fail "コマンド $cmd がありません（magick は brew install imagemagick で入れる。sips と iconutil は macOS のもの）"
done

# 入力が 1024×1024 であることを確かめる。
require_1024() {
  local src="$1" size
  [ -f "$src" ] || fail "入力の画像がありません: $src"
  size="$(magick identify -format '%wx%h' "$src")"
  [ "$size" = "1024x1024" ] || fail "入力の画像が 1024x1024 ではありません（$size）: $src"
}
require_1024 "$FULL_SRC"
require_1024 "$MACOS_SRC"

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

# PNG を指定の大きさに縮める（sips。色の管理を保ったまま縮める）。
resize_png() {
  local src="$1" size="$2" out="$3"
  sips -z "$size" "$size" "$src" --out "$out" >/dev/null
}

# macOS の .icns: iconset の 10 枚（16〜512 と、それぞれの @2x。1024px は icon_512x512@2x.png）。
ICONSET="$WORK_DIR/icon.iconset"
mkdir "$ICONSET"
for size in 16 32 128 256 512; do
  resize_png "$MACOS_SRC" "$size" "$ICONSET/icon_${size}x${size}.png"
  double=$((size * 2))
  if [ "$double" -eq 1024 ]; then
    cp "$MACOS_SRC" "$ICONSET/icon_${size}x${size}@2x.png"
  else
    resize_png "$MACOS_SRC" "$double" "$ICONSET/icon_${size}x${size}@2x.png"
  fi
done
iconutil -c icns "$ICONSET" -o "$ICNS_OUT"

# Windows の .ico: 7 つの大きさをそれぞれ縮めてから 1 つにまとめる。
ICO_PARTS=()
for size in "${ICO_SIZES[@]}"; do
  part="$WORK_DIR/ico-$size.png"
  resize_png "$FULL_SRC" "$size" "$part"
  ICO_PARTS+=("$part")
done
magick "${ICO_PARTS[@]}" "$ICO_OUT"

# ウィンドウのアイコン・README・LP 用の PNG。
resize_png "$FULL_SRC" "$PNG_SIZE" "$APP_PNG_OUT"
cp "$APP_PNG_OUT" "$SITE_PNG_OUT"

# 作ったものを確かめる。
ICO_INFO="$WORK_DIR/ico-identify.txt"
magick identify -format '%w\n' "$ICO_OUT" >"$ICO_INFO"
ico_count="$(wc -l <"$ICO_INFO" | tr -d ' ')"
[ "$ico_count" -eq "${#ICO_SIZES[@]}" ] || fail ".ico の大きさの数が ${#ICO_SIZES[@]} ではありません（$ico_count）"

CHECK_ICONSET="$WORK_DIR/check.iconset"
iconutil -c iconset "$ICNS_OUT" -o "$CHECK_ICONSET"
[ -f "$CHECK_ICONSET/icon_512x512@2x.png" ] || fail ".icns に 1024px（icon_512x512@2x.png）がありません"

echo "作りました:"
echo "  ${ICNS_OUT#"$REPO_ROOT"/}"
echo "  ${ICO_OUT#"$REPO_ROOT"/}（$(paste -sd ' ' "$ICO_INFO")）"
echo "  ${APP_PNG_OUT#"$REPO_ROOT"/}"
echo "  ${SITE_PNG_OUT#"$REPO_ROOT"/}"
