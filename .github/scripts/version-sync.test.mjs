// package.json と Rust 版（Cargo の workspace）の版がそろっていることを確かめる。
// 版の正は今は package.json で、#221 で Cargo.toml に移すまでは両方を同じ値にする。
// Prepare Release は package.json を上げたあと、cargo-version.mjs で Cargo.toml の
// [workspace.package] version と Cargo.lock の tell-* の版も同じ値にそろえる。
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { WORKSPACE_CRATES, lockedVersions, workspaceVersion } from './cargo-version.mjs'

const packageVersion = JSON.parse(readFileSync('package.json', 'utf8')).version

describe('version sync', () => {
  it('Cargo.toml の [workspace.package] version が package.json と同じ', () => {
    expect(workspaceVersion(readFileSync('Cargo.toml', 'utf8'))).toBe(packageVersion)
  })

  it('Cargo.lock の tell-* の版が package.json と同じ', () => {
    const locked = lockedVersions(readFileSync('Cargo.lock', 'utf8'))
    expect(locked.map(({ name }) => name).sort()).toEqual([...WORKSPACE_CRATES].sort())
    for (const { name, version } of locked) {
      expect({ name, version }).toEqual({ name, version: packageVersion })
    }
  })
})
