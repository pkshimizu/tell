// package.json と Rust 版（Cargo の workspace）の版がそろっていることを確かめる。
// 版の正は今は package.json で、#221 で Cargo.toml に移すまでは両方を同じ値にする。
// Prepare Release は package.json だけを上げるので、リリースのときは Cargo.toml の
// [workspace.package] version と Cargo.lock の tell-* の版も合わせて上げる。
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const packageVersion = JSON.parse(readFileSync('package.json', 'utf8')).version

function workspaceVersion(cargoToml) {
  const section = cargoToml.split(/^\[workspace\.package\]\s*$/m)[1]?.split(/^\[/m)[0] ?? ''
  return section.match(/^version\s*=\s*"([^"]+)"/m)?.[1]
}

function lockedVersions(cargoLock) {
  return [...cargoLock.matchAll(/^name = "(tell-[^"]+)"\nversion = "([^"]+)"/gm)].map(
    ([, name, version]) => ({ name, version })
  )
}

describe('workspaceVersion', () => {
  it('reads the version in [workspace.package] only', () => {
    const toml = '[package]\nversion = "9.9.9"\n\n[workspace.package]\nversion = "1.2.3"\n[x]\n'
    expect(workspaceVersion(toml)).toBe('1.2.3')
  })

  it('returns undefined when the section is missing', () => {
    expect(workspaceVersion('[package]\nversion = "1.0.0"\n')).toBeUndefined()
  })
})

describe('version sync', () => {
  it('Cargo.toml の [workspace.package] version が package.json と同じ', () => {
    expect(workspaceVersion(readFileSync('Cargo.toml', 'utf8'))).toBe(packageVersion)
  })

  it('Cargo.lock の tell-* の版が package.json と同じ', () => {
    const locked = lockedVersions(readFileSync('Cargo.lock', 'utf8'))
    expect(locked.map(({ name }) => name).sort()).toEqual(['tell-app', 'tell-core'])
    for (const { name, version } of locked) {
      expect({ name, version }).toEqual({ name, version: packageVersion })
    }
  })
})
