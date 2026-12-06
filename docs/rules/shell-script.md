# bash スクリプトのルール

bash のスクリプト（`packaging/` の `*.sh` など）と、`.github/workflows/` の `run:` に書く bash を
書くときに守ること。レビューで繰り返し指摘された内容をまとめる。ワークフローに固有の決まり
（`shell: bash` の明示、式展開の扱いなど）は `docs/rules/ci-workflow.md` にある。

## 前提: `set -euo pipefail` を置く

スクリプトの先頭（ワークフローでは複数行の `run:` の先頭）に `set -euo pipefail` を置く。
ただし、次の 2 つの場合は `set -e` / `pipefail` だけでは失敗を拾えない。

## 失敗を見逃したくないコマンドの出力を `cmd | grep -q` で調べない

`cmd | grep -q パターン` を if の条件に使うと、`pipefail` の下でも次の失敗が「見つからない」と
同じ扱いになり、確認を素通りする（または、本当の原因と違うメッセージで止まる）。

- `cmd` そのものの失敗（ネットワークの失敗、権限の不足など）。パイプ全体が偽になるだけで、
  if の条件の中なので `set -e` でも止まらない
- `grep -q` が一致を見つけて先に抜けたとき、まだ書いている `cmd` が SIGPIPE で落ちる。
  `pipefail` ではパイプ全体が失敗になり、「見つかった」のに偽になる

出力をいったん一時ファイルに受けてから grep する。一時ファイルは `mktemp` で作り、
`trap ... EXIT` で消す。こうすると `cmd` の失敗は `set -e` で止まり、grep は「有る / 無い」
だけを表す。

```bash
# ✅ Good（packaging/macos/mas/build-pkg.sh）
WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

CARGO_TREE_OUT="$WORK_DIR/cargo-tree.txt"
cargo tree "${CARGO_ARGS[@]}" -e normal --target all --prefix none >"$CARGO_TREE_OUT"
if grep -Eq '^velopack v' "$CARGO_TREE_OUT"; then
  fail "mas のビルドに velopack が入っています"
fi

# ❌ Bad: cargo tree が失敗しても、SIGPIPE で落ちても「入っていない」になり素通りする
if cargo tree "${CARGO_ARGS[@]}" -e normal --target all --prefix none | grep -Eq '^velopack v'; then
  fail "mas のビルドに velopack が入っています"
fi
```

出力が小さく、失敗しても困らない（結果を確かめに使わない）コマンドなら、パイプのままでよい。

## if の条件で呼ぶ関数の中では `set -e` が効かない

`if fn; then`、`if ! fn; then`、`while fn`、`fn && ...`、`fn || ...` のように、終了ステータスを
調べられる位置で呼んだ関数の中では、`set -e` が働かない（関数の中のコマンドが失敗しても、
そのまま次の行に進む）。中のコマンドの失敗が、関数の「偽」と区別できなくなる。

そうした関数の中で、失敗を見逃したくないコマンドには `|| fail "..."` を付けて明示的に止める
（`fail` は、メッセージを出して `exit 1` する関数。関数の中の `exit` は、関数をサブシェルの外で
呼んだときだけスクリプト全体を止める）。

`$(fn)` やパイプ（`fn | ...`、`... | fn`）の中で呼んだ関数はサブシェルで動くので、`exit` しても
サブシェルが終わるだけになる。呼ぶ側で、その終了ステータスを確かめる。とくに `local x="$(fn)"` は
`local` の終了ステータス（0）になり、`set -e` でも止まらない。宣言と代入を分けて書く。

```bash
# ✅ Good: 代入の終了ステータスは $(fn) の終了ステータスになり、set -e で止まる
local version
version="$(read_version)"

# ❌ Bad: read_version の中で fail しても、local が 0 を返すので次の行に進む
local version="$(read_version)"
```

```bash
fail() {
  echo "error: $*" >&2
  exit 1
}

# ✅ Good: security の失敗は「証明書が無い」ではなく、その原因のメッセージで止まる
has_identity() {
  local policy="$1" identity="$2" out
  out="$WORK_DIR/identities-$policy.txt"
  security find-identity -v -p "$policy" >"$out" ||
    fail "証明書の一覧を読めません（security find-identity -p $policy）"
  grep -Fq "\"$identity\"" "$out"
}
if ! has_identity codesigning "$APPLE_DISTRIBUTION_IDENTITY"; then
  fail "署名の証明書がキーチェーンにありません: $APPLE_DISTRIBUTION_IDENTITY"
fi

# ❌ Bad: if の条件の中なので set -e が効かず、security が失敗しても止まらない。
# 空のファイルを grep して偽になり、「証明書がキーチェーンにありません」と違う原因を伝える
has_identity() {
  local policy="$1" identity="$2" out
  out="$WORK_DIR/identities-$policy.txt"
  security find-identity -v -p "$policy" >"$out"
  grep -Fq "\"$identity\"" "$out"
}
```

関数の結果を if で使わずに済むなら、関数の中で判定して `fail` まで行い（例: `require_identity`）、
呼ぶ側は条件に入れずに単独で呼ぶ（`set -e` が効く位置で呼ぶ）形にしてもよい。
