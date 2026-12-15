#!/usr/bin/env bash
# Mac App Store 版の実行ファイルが、非公開 API を参照していないことを確かめる（#304。macOS のみ）。
#
# App Store の審査は、非公開 API を参照するバイナリを通さない（ガイドライン 2.5.1）。0.4.0 の審査は、
# winit の set_blur が参照する CGSSetWindowBackgroundBlurRadius で止まった（third_party/winit で消した）。
# 依存を上げたときに、同じような参照が戻っていないかを見張る。
#
# 実行ファイルの未定義のシンボル（nm -u）を、すべてのアーキテクチャ（Universal なら arm64 と x86_64）に
# ついて調べ、PRIVATE_API_PATTERN に合うものがあれば、名前を出して失敗する。
#
# 使い方:
#   packaging/macos/mas/check-private-api.sh target/mas/tell.app/Contents/MacOS/tell
#
# packaging/macos/mas/build-pkg.sh（.app を組み立てたあと）と、CI（.github/workflows/ci.yml）が使う。
set -euo pipefail

# 非公開 API のシンボルの形（拡張正規表現）。見張る名前はここだけに書く。
#   _CGS...: CoreGraphics Services（CGSMainConnectionID・CGSSetWindowBackgroundBlurRadius など）
#   _SLS...: SkyLight Services（CGS の新しい名前）
# 公開 API の CGShieldingWindowLevel（_CGShielding...）に合わないよう、接頭辞の次を大文字に限る
PRIVATE_API_PATTERN='^_(CGS|SLS)[A-Z]'

fail() {
  echo "error: $*" >&2
  exit 1
}

if [ "$#" -eq 0 ]; then
  fail "調べる実行ファイルを指定してください（例: target/mas/tell.app/Contents/MacOS/tell）"
fi
if ! command -v nm >/dev/null 2>&1; then
  fail "コマンドがありません: nm（Xcode の Command Line Tools を入れてください）"
fi

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

found=0
for executable in "$@"; do
  if [ ! -f "$executable" ]; then
    fail "実行ファイルがありません: $executable"
  fi
  # nm の失敗（壊れたファイルなど）を「見つからない」と取り違えないよう、いったんファイルに受ける。
  # -j で名前だけを出す。Universal のときはアーキテクチャごとの見出しの行も出るが、パターンには合わない
  SYMBOLS="$WORK_DIR/symbols.txt"
  nm -u -j -arch all "$executable" >"$SYMBOLS"
  if [ ! -s "$SYMBOLS" ]; then
    fail "未定義のシンボルを読み取れません（nm -u の出力が空）: $executable"
  fi
  MATCHES="$WORK_DIR/matches.txt"
  # grep は 0 = 有る、1 = 無い、2 以上 = 失敗。失敗を「無い」と取り違えないよう分ける
  status=0
  grep -E "$PRIVATE_API_PATTERN" "$SYMBOLS" >"$MATCHES" || status=$?
  case "$status" in
    0)
      echo "error: 非公開 API のシンボルを参照しています: $executable" >&2
      sort -u "$MATCHES" | sed 's/^/  /' >&2
      found=1
      ;;
    1)
      echo "非公開 API の参照はありません: $executable"
      ;;
    *)
      fail "シンボルを調べられません（grep の終了ステータス ${status}）: $executable"
      ;;
  esac
done

if [ "$found" -ne 0 ]; then
  fail "Mac App Store の審査を通りません（ガイドライン 2.5.1）。参照している依存を確かめてください（third_party/winit/TELL-PATCHES.md）"
fi
