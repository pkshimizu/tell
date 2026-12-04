// リリースに関わる版がそろっていることを確かめる。
// - 版の正は Cargo.toml の [workspace.package] version（#221）。Cargo.lock の tell-* の版も同じ値にする
//   （Prepare Release は cargo-version.mjs bump で両方を書き換える）
// - Release workflow が入れる vpk の版は、アプリに入る velopack クレートの版と同じにする
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { WORKSPACE_CRATES, lockedVersions, workspaceVersion } from './cargo-version.mjs'

function read(path) {
  return readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8')
}

const cargoVersion = workspaceVersion(read('Cargo.toml'))

describe('version sync', () => {
  it('Cargo.toml の [workspace.package] に版がある', () => {
    expect(cargoVersion).toMatch(/^\d+\.\d+\.\d+$/)
  })

  it('Cargo.lock の tell-* の版が Cargo.toml と同じ', () => {
    const locked = lockedVersions(read('Cargo.lock'))
    expect(locked.map(({ name }) => name).sort()).toEqual([...WORKSPACE_CRATES].sort())
    for (const { name, version } of locked) {
      expect({ name, version }).toEqual({ name, version: cargoVersion })
    }
  })

  it('release.yml の VPK_VERSION が Cargo.lock の velopack と同じ', () => {
    const velopack = /^name = "velopack"\r?\nversion = "([^"]+)"/m.exec(read('Cargo.lock'))?.[1]
    const vpk = /^ {2}VPK_VERSION: (\S+)$/m.exec(read('.github/workflows/release.yml'))?.[1]
    expect(velopack).toBeDefined()
    expect(vpk).toBe(velopack)
  })
})
