import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import {
  bumpVersion,
  lockedVersions,
  setLockedVersions,
  setWorkspaceVersion,
  workspaceVersion
} from './cargo-version.mjs'

const CLI = fileURLToPath(new URL('./cargo-version.mjs', import.meta.url))

const TOML = `[workspace]
members = ["crates/tell-core", "crates/tell-app"]

[workspace.package]
version = "0.2.2"
edition = "2024"

[workspace.dependencies]
slint = { version = "1.19.1" }
`

const LOCK = `version = 4

[[package]]
name = "slint"
version = "1.19.1"

[[package]]
name = "tell-app"
version = "0.2.2"
dependencies = [
 "slint",
 "tell-core",
]

[[package]]
name = "tell-core"
version = "0.2.2"

[[package]]
name = "tell-other"
version = "0.2.2"
`

describe('workspaceVersion', () => {
  it('reads the version in [workspace.package] only', () => {
    const toml = '[package]\nversion = "9.9.9"\n\n[workspace.package]\nversion = "1.2.3"\n[x]\n'
    expect(workspaceVersion(toml)).toBe('1.2.3')
  })

  it('returns undefined when the section is missing', () => {
    expect(workspaceVersion('[package]\nversion = "1.0.0"\n')).toBeUndefined()
  })

  it('returns undefined when the section has no version', () => {
    expect(workspaceVersion('[workspace.package]\nedition = "2024"\n[x]\nversion = "1"\n')).toBe(
      undefined
    )
  })
})

describe('setWorkspaceVersion', () => {
  it('changes only the version in [workspace.package]', () => {
    const result = setWorkspaceVersion(TOML, '0.3.0')
    expect(result).toBe(TOML.replace('version = "0.2.2"', 'version = "0.3.0"'))
    expect(workspaceVersion(result)).toBe('0.3.0')
  })

  it('does not touch a version in another section before it', () => {
    const toml = '[package]\nversion = "9.9.9"\n\n[workspace.package]\nversion = "1.2.3"\n'
    expect(setWorkspaceVersion(toml, '1.2.4')).toBe(
      '[package]\nversion = "9.9.9"\n\n[workspace.package]\nversion = "1.2.4"\n'
    )
  })

  it('keeps CRLF line endings', () => {
    const toml = '[workspace.package]\r\nversion = "1.0.0"\r\nedition = "2024"\r\n'
    expect(setWorkspaceVersion(toml, '1.0.1')).toBe(
      '[workspace.package]\r\nversion = "1.0.1"\r\nedition = "2024"\r\n'
    )
  })

  it('fails when the section is missing', () => {
    expect(() => setWorkspaceVersion('[package]\nversion = "1.0.0"\n', '1.0.1')).toThrow(
      /\[workspace\.package\]/
    )
  })

  it('fails when the section has no version, even if a later section has one', () => {
    expect(() =>
      setWorkspaceVersion('[workspace.package]\nedition = "2024"\n[x]\nversion = "1"\n', '2.0.0')
    ).toThrow(/no version/)
  })
})

describe('lockedVersions', () => {
  it('lists the tell-* packages in order', () => {
    expect(lockedVersions(LOCK)).toEqual([
      { name: 'tell-app', version: '0.2.2' },
      { name: 'tell-core', version: '0.2.2' },
      { name: 'tell-other', version: '0.2.2' }
    ])
  })
})

describe('setLockedVersions', () => {
  it('changes only the workspace crates', () => {
    const result = setLockedVersions(LOCK, '0.3.0')
    expect(lockedVersions(result)).toEqual([
      { name: 'tell-app', version: '0.3.0' },
      { name: 'tell-core', version: '0.3.0' },
      { name: 'tell-other', version: '0.2.2' }
    ])
    // 依存先の版と、それ以外の行は変えない
    expect(result).toContain('name = "slint"\nversion = "1.19.1"')
    expect(result.replaceAll('0.3.0', '0.2.2')).toBe(LOCK)
  })

  it('keeps CRLF line endings', () => {
    const lock = LOCK.replaceAll('\n', '\r\n')
    expect(setLockedVersions(lock, '0.3.0')).toBe(
      setLockedVersions(LOCK, '0.3.0').replaceAll('\n', '\r\n')
    )
  })

  it('fails when a workspace crate is missing', () => {
    const lock = LOCK.replace('name = "tell-core"', 'name = "tell-kore"')
    expect(() => setLockedVersions(lock, '0.3.0')).toThrow(/found \[tell-app\]/)
  })

  it('fails when a workspace crate is listed twice', () => {
    const lock = `${LOCK}\n[[package]]\nname = "tell-app"\nversion = "0.1.0"\n`
    expect(() => setLockedVersions(lock, '0.3.0')).toThrow(/tell-app, tell-app, tell-core/)
  })
})

describe('bumpVersion', () => {
  it('bumps one component and resets the lower ones', () => {
    expect(bumpVersion('0.2.2', 'patch')).toBe('0.2.3')
    expect(bumpVersion('0.2.2', 'minor')).toBe('0.3.0')
    expect(bumpVersion('0.2.2', 'major')).toBe('1.0.0')
    expect(bumpVersion('0.9.9', 'minor')).toBe('0.10.0')
  })

  it('rejects an unknown kind', () => {
    expect(() => bumpVersion('0.2.2', 'prerelease')).toThrow('Unknown bump kind')
    expect(() => bumpVersion('0.2.2', undefined)).toThrow('Unknown bump kind')
  })

  it('rejects versions that are not x.y.z', () => {
    for (const version of ['0.2', '0.3.0-beta.1', 'v0.2.2', undefined]) {
      expect(() => bumpVersion(version, 'patch')).toThrow('must be x.y.z')
    }
  })
})

describe('cargo-version.mjs CLI', () => {
  let dir

  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), 'cargo-version-'))
    writeFileSync(join(dir, 'Cargo.toml'), TOML)
    writeFileSync(join(dir, 'Cargo.lock'), LOCK)
  })

  function run(args) {
    return spawnSync(process.execPath, [CLI, ...args], {
      cwd: dir,
      env: { PATH: process.env.PATH },
      encoding: 'utf8'
    })
  }

  it('rewrites Cargo.toml and Cargo.lock in the current directory', () => {
    const result = run(['0.3.0'])
    expect(result.status).toBe(0)
    expect(workspaceVersion(readFileSync(join(dir, 'Cargo.toml'), 'utf8'))).toBe('0.3.0')
    expect(readFileSync(join(dir, 'Cargo.lock'), 'utf8')).toBe(setLockedVersions(LOCK, '0.3.0'))
  })

  it('rejects a missing or malformed version without writing anything', () => {
    for (const args of [[], ['v0.3.0'], ['0.3']]) {
      const result = run(args)
      expect(result.status).toBe(1)
      expect(result.stderr).toContain('::error::')
    }
    expect(readFileSync(join(dir, 'Cargo.toml'), 'utf8')).toBe(TOML)
    expect(readFileSync(join(dir, 'Cargo.lock'), 'utf8')).toBe(LOCK)
  })

  it('writes neither file when Cargo.lock is broken', () => {
    writeFileSync(join(dir, 'Cargo.lock'), 'version = 4\n')
    const result = run(['0.3.0'])
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Cargo.lock must list')
    expect(readFileSync(join(dir, 'Cargo.toml'), 'utf8')).toBe(TOML)
  })

  it('prints the workspace version of Cargo.toml, a given file or stdin', () => {
    expect(run(['get']).stdout).toBe('0.2.2\n')
    writeFileSync(join(dir, 'Other.toml'), setWorkspaceVersion(TOML, '0.1.0'))
    expect(run(['get', 'Other.toml']).stdout).toBe('0.1.0\n')
    const result = spawnSync(process.execPath, [CLI, 'get', '-'], {
      input: setWorkspaceVersion(TOML, '0.2.1'),
      encoding: 'utf8'
    })
    expect(result.stdout).toBe('0.2.1\n')
  })

  it('fails to get the version when [workspace.package] has none', () => {
    writeFileSync(join(dir, 'Cargo.toml'), '[workspace]\n')
    const result = run(['get'])
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Cargo.toml has no version')
  })

  it('bumps the version in Cargo.toml and Cargo.lock and prints it', () => {
    const result = run(['bump', 'minor'])
    expect(result.status).toBe(0)
    expect(result.stdout).toBe('0.3.0\n')
    expect(workspaceVersion(readFileSync(join(dir, 'Cargo.toml'), 'utf8'))).toBe('0.3.0')
    expect(readFileSync(join(dir, 'Cargo.lock'), 'utf8')).toBe(setLockedVersions(LOCK, '0.3.0'))
  })

  it('writes nothing when the bump kind is unknown', () => {
    const result = run(['bump', 'huge'])
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Unknown bump kind')
    expect(readFileSync(join(dir, 'Cargo.toml'), 'utf8')).toBe(TOML)
    expect(readFileSync(join(dir, 'Cargo.lock'), 'utf8')).toBe(LOCK)
  })
})
