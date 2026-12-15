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

  // winit は、非公開 API の参照を消した写し（third_party/winit。#304）を [patch.crates-io] で使う。
  // Slint が要る winit の版を上げると、patch は警告だけを出して使われなくなり、registry の winit に戻る
  it('Cargo.lock の winit が third_party/winit の写しを指し、版が写しと同じ', () => {
    const entries = read('Cargo.lock')
      .split(/\r?\n\[\[package\]\]\r?\n/)
      .filter((entry) => /^name = "winit"$/m.test(entry))
    expect(entries).toHaveLength(1)
    const [winit] = entries
    expect(winit).not.toMatch(/^source = /m)
    expect(winit).not.toMatch(/^checksum = /m)
    const patched = /^\[package\][^[]*?^version = "([^"]+)"/m.exec(
      read('third_party/winit/Cargo.toml')
    )?.[1]
    expect(patched).toBeDefined()
    expect(/^version = "([^"]+)"/m.exec(winit)?.[1]).toBe(patched)
  })

  it('release.yml の VPK_VERSION が Cargo.lock の velopack と同じ', () => {
    const velopack = /^name = "velopack"\r?\nversion = "([^"]+)"/m.exec(read('Cargo.lock'))?.[1]
    const vpk = /^ {2}VPK_VERSION: (\S+)$/m.exec(read('.github/workflows/release.yml'))?.[1]
    expect(velopack).toBeDefined()
    expect(vpk).toBe(velopack)
  })
})
