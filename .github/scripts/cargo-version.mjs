// Rust 版（Cargo の workspace）の版を読み書きする。依存パッケージは使わない。
// 版の正は今は package.json で、#221 で Cargo.toml に移すまでは、Prepare Release が package.json を
// 上げたあとにこのスクリプトで Cargo.toml と Cargo.lock を同じ版にそろえる。
//
//   node .github/scripts/cargo-version.mjs <version>   カレントディレクトリの Cargo.toml と Cargo.lock を書き換える
//
// 失敗したら ::error:: を標準エラーに出して終了コード 1 で終わる。

import { readFileSync, writeFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

// workspace のクレート。Cargo.lock の中でこの名前の版をそろえる
export const WORKSPACE_CRATES = ['tell-app', 'tell-core']

const SECTION = /^\[workspace\.package\][ \t]*\r?$/m
const NEXT_SECTION = /^\[/m
const VERSION_LINE = /^(version[ \t]*=[ \t]*")([^"]*)(")/m
const LOCKED_PACKAGE = /^(name = "([^"]+)"\r?\nversion = ")([^"]*)(")/gm

function workspaceSection(cargoToml) {
  const match = SECTION.exec(cargoToml)
  if (!match) return undefined
  const start = match.index + match[0].length
  const rest = cargoToml.slice(start)
  const next = NEXT_SECTION.exec(rest)
  return { start, end: next ? start + next.index : cargoToml.length }
}

// [workspace.package] の version を返す。節や version が無ければ undefined
export function workspaceVersion(cargoToml) {
  const section = workspaceSection(cargoToml)
  if (!section) return undefined
  return VERSION_LINE.exec(cargoToml.slice(section.start, section.end))?.[2]
}

// Cargo.lock の tell-* の { name, version } を出てくる順に返す
export function lockedVersions(cargoLock) {
  return [...cargoLock.matchAll(LOCKED_PACKAGE)]
    .filter(([, , name]) => name.startsWith('tell-'))
    .map(([, , name, version]) => ({ name, version }))
}

// [workspace.package] の version だけを書き換える。ほかの節の version と、ほかの行は変えない
export function setWorkspaceVersion(cargoToml, version) {
  const section = workspaceSection(cargoToml)
  if (!section) throw new Error('Cargo.toml has no [workspace.package] section')
  const body = cargoToml.slice(section.start, section.end)
  if (!VERSION_LINE.test(body)) throw new Error('[workspace.package] in Cargo.toml has no version')
  const replaced = body.replace(VERSION_LINE, `$1${version}$3`)
  return cargoToml.slice(0, section.start) + replaced + cargoToml.slice(section.end)
}

// Cargo.lock の workspace のクレート（WORKSPACE_CRATES）の版だけを書き換える。
// 依存先の版は変えない。workspace のクレートがちょうど 1 つずつ無ければ失敗する
export function setLockedVersions(cargoLock, version) {
  const seen = []
  const replaced = cargoLock.replace(LOCKED_PACKAGE, (whole, head, name, _old, tail) => {
    if (!WORKSPACE_CRATES.includes(name)) return whole
    seen.push(name)
    return `${head}${version}${tail}`
  })
  const expected = [...WORKSPACE_CRATES].sort()
  const actual = [...seen].sort()
  if (actual.join(',') !== expected.join(',')) {
    throw new Error(
      `Cargo.lock must list ${expected.join(', ')} once each, but found [${actual.join(', ')}]`
    )
  }
  return replaced
}

const SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/

export function main(args) {
  const [version] = args
  if (!version || !SEMVER.test(version)) {
    throw new Error(`Usage: cargo-version.mjs <version> (got ${JSON.stringify(version)})`)
  }
  const toml = setWorkspaceVersion(readFileSync('Cargo.toml', 'utf8'), version)
  const lock = setLockedVersions(readFileSync('Cargo.lock', 'utf8'), version)
  writeFileSync('Cargo.toml', toml)
  writeFileSync('Cargo.lock', lock)
  console.log(`Cargo.toml and Cargo.lock are set to ${version}`)
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  try {
    main(process.argv.slice(2))
  } catch (error) {
    console.error(`::error::${error.message}`)
    process.exit(1)
  }
}
