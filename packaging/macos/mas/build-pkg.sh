#!/usr/bin/env bash
# Mac App Store 版（#180）の tell.app を組み立て、署名して .pkg にする（macOS のみ）。
#
# GitHub Releases 向けのもの（packaging/macos/build-app.sh と pack.sh。Velopack）とは別に作る:
#   1. `--no-default-features --features mas` で arm64 と x86_64 をビルドし、lipo で Universal にする
#      （Velopack を入れない。入っていないことも確かめる）
#   2. .app を組み立てる（Info.plist に MAS 用の項目を足す）。実行ファイルが非公開 API を参照していない
#      ことを check-private-api.sh で確かめる（#304）
#   3. Provisioning Profile を Contents/embedded.provisionprofile に埋め込み、App Sandbox の entitlements
#      （packaging/macos/mas/tell.entitlements）を付けて Apple Distribution の証明書で codesign する
#   4. productbuild で .pkg を作り、Mac Installer Distribution の証明書で署名する
#
# 証明書がキーチェーンに無いときは、署名の手前で止まる（組み立てた .app は残る）。
#
# 使い方:
#   APPLE_DISTRIBUTION_IDENTITY="Apple Distribution: Name (TEAMID)" \
#   APPLE_INSTALLER_IDENTITY="3rd Party Mac Developer Installer: Name (TEAMID)" \
#   PROVISIONING_PROFILE=path/to/tell.provisionprofile \
#     packaging/macos/mas/build-pkg.sh
#
#   # 証明書が無い手元で、Sandbox の entitlements を付けた .app を作って確かめる（ad-hoc 署名。.pkg は作らない）
#   ADHOC=1 packaging/macos/mas/build-pkg.sh
#
# 環境変数:
#   APPLE_DISTRIBUTION_IDENTITY .app の署名に使う証明書（Apple Distribution）。名前か SHA-1 で指定する。
#                               ADHOC=1 のときは要らない
#   APPLE_INSTALLER_IDENTITY    .pkg の署名に使う証明書（Mac Installer Distribution。キーチェーンでは
#                               "3rd Party Mac Developer Installer: ..." の名前）。ADHOC=1 のときは要らない
#   PROVISIONING_PROFILE        Mac App Store 向けの Provisioning Profile のパス（*.provisionprofile は
#                               .gitignore でコミットしない）。ADHOC=1 のときは要らない
#   APPLE_KEYCHAIN              署名に使うキーチェーンのパス（任意）
#   BUILD_NUMBER                CFBundleVersion（任意。既定は Cargo.toml の版）。App Store Connect には、
#                               前に上げたビルドより大きい値でないと上げられない。Release workflow は
#                               run number（例: 57）を使うので、手で上げるときは、それまでの run number
#                               より大きい整数を渡す（例: 1000）。既定の版の形は、上げない手元の確認用
#                               （workflow の名前を変えると run number は 1 に戻るので、そのときは前より
#                               大きくなるよう番号を足して渡す）
#   ADHOC                       1 なら ad-hoc で署名して止める（手元の確認用。App Store には出せない）
#   STAGE                       all（既定）・app・sign。Release workflow（#183）は、依存のビルドスクリプトが
#                               動くビルドと、証明書を扱う署名を別のジョブに分けるために使う
#                                 app:  ビルドして署名していない tell.app を組み立てて止める（証明書は要らない）
#                                 sign: OUTPUT_DIR にある tell.app（STAGE=app で作ったもの）を署名して .pkg に
#                                       する。cargo は使わない。版と BUILD_NUMBER は tell.app の Info.plist から取る
#   PROFILE                     release（既定）か dev（手元の確認用。速い）
#   OUTPUT_DIR                  出力先（既定: target/mas）。tell.app と tell-{版}-mas.pkg を置く
set -euo pipefail

fail() {
  echo "error: $*" >&2
  exit 1
}

# ---- 前提（コマンドと引数）を最初に確かめる ----

if [ "$(uname -s)" != "Darwin" ]; then
  fail "macOS で実行してください"
fi

STAGE="${STAGE:-all}"
case "$STAGE" in
  all | app | sign) ;;
  *) fail "STAGE は all・app・sign のどれかにしてください: $STAGE" ;;
esac

PLIST_BUDDY=/usr/libexec/PlistBuddy
REQUIRED_COMMANDS=(lipo plutil codesign security productbuild pkgutil "$PLIST_BUDDY")
if [ "$STAGE" != sign ]; then
  REQUIRED_COMMANDS+=(cargo)
fi
for command in "${REQUIRED_COMMANDS[@]}"; do
  if ! command -v "$command" >/dev/null 2>&1; then
    fail "コマンドがありません: ${command}（Xcode の Command Line Tools と Rust を入れてください）"
  fi
done

ADHOC="${ADHOC:-0}"
case "$ADHOC" in
  0 | 1) ;;
  *) fail "ADHOC は 0 か 1 にしてください: $ADHOC" ;;
esac
if [ "$ADHOC" = 1 ] && [ "$STAGE" != all ]; then
  fail "ADHOC=1 は STAGE=all でだけ使えます: STAGE=$STAGE"
fi

PROFILE="${PROFILE:-release}"
case "$PROFILE" in
  release) PROFILE_DIR="release" ;;
  dev) PROFILE_DIR="debug" ;;
  *) fail "PROFILE は release か dev にしてください: $PROFILE" ;;
esac

if [ "$ADHOC" = 0 ] && [ "$STAGE" != app ]; then
  missing=()
  for name in APPLE_DISTRIBUTION_IDENTITY APPLE_INSTALLER_IDENTITY PROVISIONING_PROFILE; do
    if [ -z "${!name:-}" ]; then
      missing+=("$name")
    fi
  done
  if [ "${#missing[@]}" -gt 0 ]; then
    fail "環境変数がありません: ${missing[*]}（使い方はこのスクリプトの先頭のコメント。証明書が無い手元では ADHOC=1 で .app だけを作れる）"
  fi
  if [ ! -f "$PROVISIONING_PROFILE" ]; then
    fail "Provisioning Profile がありません: $PROVISIONING_PROFILE"
  fi
  if [ -n "${APPLE_KEYCHAIN:-}" ] && [ ! -f "$APPLE_KEYCHAIN" ]; then
    fail "キーチェーンがありません: $APPLE_KEYCHAIN"
  fi
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
APP_NAME="tell"
BUNDLE_ID="net.noncore.tell"
TARGET_DIR="$REPO_ROOT/target"
OUTPUT_DIR="${OUTPUT_DIR:-$TARGET_DIR/mas}"
APP_DIR="$OUTPUT_DIR/$APP_NAME.app"
ENTITLEMENTS="$REPO_ROOT/packaging/macos/mas/tell.entitlements"
UNIVERSAL_TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
CARGO_ARGS=(--manifest-path "$REPO_ROOT/Cargo.toml" --locked -p tell-app --no-default-features --features mas)

PLIST="$APP_DIR/Contents/Info.plist"
EXECUTABLE="$APP_DIR/Contents/MacOS/$APP_NAME"

if [ "$STAGE" = sign ]; then
  # 組み立て済みの .app の版とビルド番号をそのまま使う
  if [ ! -f "$PLIST" ] || [ ! -f "$EXECUTABLE" ]; then
    fail "署名する tell.app がありません（STAGE=app で作ってください）: $APP_DIR"
  fi
  VERSION="$("$PLIST_BUDDY" -c 'Print :CFBundleShortVersionString' "$PLIST")"
  if [ -n "${BUILD_NUMBER:-}" ]; then
    fail "STAGE=sign では BUILD_NUMBER を使いません（STAGE=app のときに渡してください）"
  fi
  BUILD_NUMBER="$("$PLIST_BUDDY" -c 'Print :CFBundleVersion' "$PLIST")"
else
  # `cargo pkgid` は path+file:///.../crates/tell-app#tell-app@0.2.2 の形を返す
  PKGID="$(cargo pkgid --manifest-path "$REPO_ROOT/Cargo.toml" -p tell-app)"
  VERSION="${PKGID##*[@#]}"
  BUILD_NUMBER="${BUILD_NUMBER:-$VERSION}"
fi
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  fail "版を読み取れません（App Store には 1.2.3 の形で出す）: $VERSION"
fi
if [[ ! "$BUILD_NUMBER" =~ ^[0-9]+(\.[0-9]+){0,3}$ ]]; then
  fail "BUILD_NUMBER は数を . でつないだ形にしてください（例: 1000）: $BUILD_NUMBER"
fi
PKG_PATH="$OUTPUT_DIR/$APP_NAME-$VERSION-mas.pkg"

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

if [ "$STAGE" != sign ]; then
  # ---- ビルド ----

  echo "==> Velopack が入らないことを確かめる"
  # パイプで grep -q に渡すと、cargo tree の失敗や（grep が先に抜けたときの）SIGPIPE を pipefail が
  # 「見つからない」と同じ扱いにして素通りする。いったんファイルに受け、cargo tree の失敗は set -e で止める
  CARGO_TREE_OUT="$WORK_DIR/cargo-tree.txt"
  cargo tree "${CARGO_ARGS[@]}" -e normal --target all --prefix none >"$CARGO_TREE_OUT"
  if grep -Eq '^velopack v' "$CARGO_TREE_OUT"; then
    fail "mas のビルドに velopack が入っています（crates/tell-app/Cargo.toml の features を確かめる）"
  fi

  echo "==> ビルド（${PROFILE}、版 ${VERSION}、ビルド番号 ${BUILD_NUMBER}、${UNIVERSAL_TARGETS[*]}）"
  for target in "${UNIVERSAL_TARGETS[@]}"; do
    cargo build "${CARGO_ARGS[@]}" --profile "$PROFILE" --target "$target"
  done

  # ---- .app の組み立て ----

  echo "==> .app の組み立て（${APP_DIR}）"
  rm -rf "$APP_DIR" "$PKG_PATH"
  mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
  BINARIES=()
  for target in "${UNIVERSAL_TARGETS[@]}"; do
    BINARIES+=("$TARGET_DIR/$target/$PROFILE_DIR/$APP_NAME")
  done
  lipo -create "${BINARIES[@]}" -output "$EXECUTABLE"

  cp "$REPO_ROOT/assets/icon.icns" "$APP_DIR/Contents/Resources/icon.icns"
  sed -e "s/@VERSION@/$VERSION/g" \
    -e "s/@APP_NAME@/$APP_NAME/g" \
    -e "s/@BUNDLE_ID@/$BUNDLE_ID/g" \
    "$REPO_ROOT/packaging/macos/Info.plist.in" >"$PLIST"
  # MAS 用の項目。暗号は HTTPS（OS と rustls）だけなので、輸出規制の申告が要らないことを示す
  "$PLIST_BUDDY" -c "Set :CFBundleVersion $BUILD_NUMBER" "$PLIST"
  "$PLIST_BUDDY" -c "Add :LSApplicationCategoryType string public.app-category.developer-tools" "$PLIST"
  "$PLIST_BUDDY" -c "Add :ITSAppUsesNonExemptEncryption bool false" "$PLIST"
  plutil -lint "$PLIST"
  # 使わない権限の説明（NS*UsageDescription）は入れない（審査で、使う理由を聞かれる）
  if grep -q 'UsageDescription' "$PLIST"; then
    fail "Info.plist に NS*UsageDescription が入っています: $PLIST"
  fi
else
  echo "==> 組み立て済みの .app を使う（${APP_DIR}、版 ${VERSION}、ビルド番号 ${BUILD_NUMBER}）"
  rm -f "$PKG_PATH"
fi

ARCHS="$(lipo -archs "$EXECUTABLE")"
for arch in x86_64 arm64; do
  if [[ " $ARCHS " != *" $arch "* ]]; then
    fail "Universal の実行ファイルに $arch がありません: $ARCHS"
  fi
done
# Velopack のクレートが入っていれば、パニックの位置の文字列（velopack-1.2.161/src/...）が残る
if LC_ALL=C grep -aqE 'velopack-[0-9]+\.[0-9]+' "$EXECUTABLE"; then
  fail "実行ファイルに Velopack が入っています: $EXECUTABLE"
fi
# 非公開 API（CGS... など）を参照していると、App Store の審査で止まる（#304。両方のアーキテクチャを見る）
"$REPO_ROOT/packaging/macos/mas/check-private-api.sh" "$EXECUTABLE"

if [ "$STAGE" = app ]; then
  echo "==> できたもの: ${APP_DIR}（署名していない。STAGE=sign で署名して .pkg にする）"
  exit 0
fi

# ---- 署名 ----

SIGN_ENTITLEMENTS="$WORK_DIR/tell.entitlements"
cp "$ENTITLEMENTS" "$SIGN_ENTITLEMENTS"
KEYCHAIN_ARGS=()
if [ -n "${APPLE_KEYCHAIN:-}" ]; then
  KEYCHAIN_ARGS=(--keychain "$APPLE_KEYCHAIN")
fi

if [ "$ADHOC" = 1 ]; then
  echo "==> ad-hoc で署名する（手元の確認用。App Store には出せない）"
  SIGN_IDENTITY="-"
else
  # 証明書が無ければ、ここで止める（組み立てた .app は残る）
  # 証明書は名前（"Apple Distribution: Name (TEAMID)"）でも SHA-1（40 桁の 16 進）でも指定できる
  # （codesign と productbuild はどちらも受け付ける）。security の出力はファイルに受けてから探す
  # （パイプで grep -q に渡すと、pipefail の下で security の失敗を「無い」と区別できない）
  has_identity() {
    local policy="$1" identity="$2" out
    out="$WORK_DIR/identities-$policy.txt"
    # if の条件で呼ぶ関数の中では set -e が効かないので、security の失敗は明示的に止める
    # （止めないと、空の一覧を探して「証明書が無い」という違う原因で止まる）
    security find-identity -v -p "$policy" ${APPLE_KEYCHAIN:+"$APPLE_KEYCHAIN"} >"$out" ||
      fail "証明書の一覧を読めません（security find-identity -v -p $policy ${APPLE_KEYCHAIN:-}）"
    if grep -Fq "\"$identity\"" "$out"; then
      return 0
    fi
    if [[ "$identity" =~ ^[0-9A-Fa-f]{40}$ ]]; then
      # 出力の行は `  1) <SHA-1（大文字）> "名前"` の形
      grep -Eq "^[[:space:]]*[0-9]+\)[[:space:]]+$(printf '%s' "$identity" | tr '[:lower:]' '[:upper:]')[[:space:]]" "$out"
      return
    fi
    return 1
  }
  if ! has_identity codesigning "$APPLE_DISTRIBUTION_IDENTITY"; then
    fail "署名の証明書がキーチェーンにありません: $APPLE_DISTRIBUTION_IDENTITY
       署名の手前で止めました（署名していない .app: ${APP_DIR}）。
       証明書は security find-identity -v -p codesigning で確かめられます"
  fi
  if ! has_identity basic "$APPLE_INSTALLER_IDENTITY"; then
    fail ".pkg の署名の証明書がキーチェーンにありません: $APPLE_INSTALLER_IDENTITY
       署名の手前で止めました（署名していない .app: ${APP_DIR}）。
       証明書は security find-identity -v -p basic で確かめられます"
  fi

  echo "==> Provisioning Profile を確かめて埋め込む"
  PROFILE_PLIST="$WORK_DIR/profile.plist"
  security cms -D -i "$PROVISIONING_PROFILE" >"$PROFILE_PLIST"
  TEAM_ID="$("$PLIST_BUDDY" -c 'Print :TeamIdentifier:0' "$PROFILE_PLIST")"
  APPLICATION_ID="$("$PLIST_BUDDY" -c 'Print :Entitlements:com.apple.application-identifier' "$PROFILE_PLIST")"
  if [ "$APPLICATION_ID" != "$TEAM_ID.$BUNDLE_ID" ]; then
    fail "Provisioning Profile の App ID（${APPLICATION_ID}）が $TEAM_ID.$BUNDLE_ID ではありません"
  fi
  cp "$PROVISIONING_PROFILE" "$APP_DIR/Contents/embedded.provisionprofile"
  # App ID とチーム ID は Provisioning Profile と同じものを entitlements に入れる（Keychain の
  # アクセスグループにも使われる）
  "$PLIST_BUDDY" -c "Add :com.apple.application-identifier string $APPLICATION_ID" "$SIGN_ENTITLEMENTS"
  "$PLIST_BUDDY" -c "Add :com.apple.developer.team-identifier string $TEAM_ID" "$SIGN_ENTITLEMENTS"
  SIGN_IDENTITY="$APPLE_DISTRIBUTION_IDENTITY"
  echo "==> .app を署名する（${SIGN_IDENTITY}）"
fi
plutil -lint "$SIGN_ENTITLEMENTS"
codesign --force --sign "$SIGN_IDENTITY" --entitlements "$SIGN_ENTITLEMENTS" ${KEYCHAIN_ARGS[@]+"${KEYCHAIN_ARGS[@]}"} "$APP_DIR"

echo "==> 署名と entitlements を確かめる"
codesign --verify --strict --verbose=2 "$APP_DIR"
SIGNED_ENTITLEMENTS="$WORK_DIR/signed.entitlements"
codesign -d --entitlements - --xml "$APP_DIR" >"$SIGNED_ENTITLEMENTS"
for key in com.apple.security.app-sandbox com.apple.security.network.client; do
  value="$("$PLIST_BUDDY" -c "Print :$key" "$SIGNED_ENTITLEMENTS" 2>/dev/null || true)"
  if [ "$value" != true ]; then
    fail "署名した .app の entitlements で $key が true ではありません（${value:-無い}）"
  fi
done

if [ "$ADHOC" = 1 ]; then
  echo "==> できたもの: ${APP_DIR}（ad-hoc 署名。.pkg は作らない）"
  echo "    起動: open \"$APP_DIR\""
  exit 0
fi

# ---- .pkg ----

echo "==> .pkg を作って署名する（${APPLE_INSTALLER_IDENTITY}）"
productbuild --component "$APP_DIR" /Applications --sign "$APPLE_INSTALLER_IDENTITY" ${KEYCHAIN_ARGS[@]+"${KEYCHAIN_ARGS[@]}"} "$PKG_PATH"
pkgutil --check-signature "$PKG_PATH"

echo "==> できたもの: ${PKG_PATH}"
