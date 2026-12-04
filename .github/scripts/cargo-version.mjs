// Rust 版（Cargo の workspace）の版を読み書きする。依存パッケージは使わない。
// 版の正は Cargo.toml の [workspace.package] version（#221）。Prepare Release がこのスクリプトで
// 版を上げ、Release workflow がこのスクリプトで版を読む。
//
//   node .github/scripts/cargo-version.mjs get [file]       Cargo.toml（既定はカレントディレクトリ。- なら標準入力）の版を出す
//   node .github/scripts/cargo-version.mjs bump <kind>      版を patch / minor / major だけ上げ、Cargo.toml と Cargo.lock を書き換えて新しい版を出す
//   node .github/scripts/cargo-version.mjs <version>        カレントディレクトリの Cargo.toml と Cargo.lock を指定の版にする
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
const RELEASE_VERSION = /^(\d+)\.(\d+)\.(\d+)$/

// x.y.z の版を kind（patch / minor / major）だけ上げる。下の桁は 0 にする。
// リリースの版は x.y.z だけを扱う（release-state.mjs と同じ）ので、プレリリースの版は受け付けない
export function bumpVersion(version, kind) {
  const match = RELEASE_VERSION.exec(version ?? '')
  if (!match) throw new Error(`Cannot bump ${JSON.stringify(version)}; it must be x.y.z`)
  const [major, minor, patch] = match.slice(1).map(Number)
  if (kind === 'major') return `${major + 1}.0.0`
  if (kind === 'minor') return `${major}.${minor + 1}.0`
  if (kind === 'patch') return `${major}.${minor}.${patch + 1}`
  throw new Error(`Unknown bump kind: ${JSON.stringify(kind)} (patch, minor or major)`)
}

function requireWorkspaceVersion(cargoToml) {
  const version = workspaceVersion(cargoToml)
  if (!version) throw new Error('Cargo.toml has no version in [workspace.package]')
  return version
}

function writeVersion(version) {
  const toml = setWorkspaceVersion(readFileSync('Cargo.toml', 'utf8'), version)
  const lock = setLockedVersions(readFileSync('Cargo.lock', 'utf8'), version)
  writeFileSync('Cargo.toml', toml)
  writeFileSync('Cargo.lock', lock)
}

export function main(args) {
  const [command, arg] = args
  if (command === 'get') {
    const file = arg ?? 'Cargo.toml'
    console.log(requireWorkspaceVersion(readFileSync(file === '-' ? 0 : file, 'utf8')))
    return
  }
  if (command === 'bump') {
    const version = bumpVersion(requireWorkspaceVersion(readFileSync('Cargo.toml', 'utf8')), arg)
    writeVersion(version)
    console.log(version)
    return
  }
  const version = command
  if (!version || !SEMVER.test(version)) {
    throw new Error(
      `Usage: cargo-version.mjs get [file] | bump <kind> | <version> (got ${JSON.stringify(version)})`
    )
  }
  writeVersion(version)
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
