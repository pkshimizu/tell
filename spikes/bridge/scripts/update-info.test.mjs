import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
// electron-updater が更新情報を読むのに使う YAML のパーサー（electron-updater の依存）で読み直して確かめる
import { load } from 'js-yaml'
import {
  buildUpdateInfo,
  formatUpdateInfo,
  hashFile,
  updateInfoFileName,
  writeUpdateInfo
} from './update-info.mjs'

const SHA_A = createHash('sha512').update('a').digest('base64')
const SHA_B = createHash('sha512').update('b').digest('base64')
const DATE = new Date('2026-12-02T01:02:03.456Z')

function file(name, sha512 = SHA_A, size = 100) {
  return { name, sha512, size }
}

describe('updateInfoFileName', () => {
  it('uses the names electron-updater reads', () => {
    expect(updateInfoFileName('mac')).toBe('latest-mac.yml')
    expect(updateInfoFileName('win')).toBe('latest.yml')
  })

  it('rejects unknown platforms', () => {
    expect(() => updateInfoFileName('linux')).toThrow('Unknown platform')
  })
})

describe('buildUpdateInfo', () => {
  it('points path and sha512 at the first file', () => {
    const info = buildUpdateInfo({
      platform: 'mac',
      version: '0.0.2',
      files: [file('tell-0.0.2-bridge-mac.zip', SHA_A, 10), file('tell.dmg', SHA_B, 20)],
      releaseDate: DATE
    })
    expect(info).toEqual({
      version: '0.0.2',
      files: [
        { url: 'tell-0.0.2-bridge-mac.zip', sha512: SHA_A, size: 10 },
        { url: 'tell.dmg', sha512: SHA_B, size: 20 }
      ],
      path: 'tell-0.0.2-bridge-mac.zip',
      sha512: SHA_A,
      releaseDate: '2026-12-02T01:02:03.456Z'
    })
  })

  it('accepts pre-release versions and defaults the date to now', () => {
    const before = Date.now()
    const info = buildUpdateInfo({
      platform: 'win',
      version: '1.2.3-beta.1',
      files: [file('bridge-setup.exe')]
    })
    expect(info.version).toBe('1.2.3-beta.1')
    expect(new Date(info.releaseDate).getTime()).toBeGreaterThanOrEqual(before)
  })

  it('requires a ZIP on mac and an installer on Windows', () => {
    expect(() =>
      buildUpdateInfo({ platform: 'mac', version: '0.0.2', files: [file('tell.dmg')] })
    ).toThrow('must be a .zip file')
    expect(() =>
      buildUpdateInfo({ platform: 'win', version: '0.0.2', files: [file('tell.zip')] })
    ).toThrow('must be a .exe file')
    expect(
      buildUpdateInfo({ platform: 'win', version: '0.0.2', files: [file('Setup.EXE')] }).path
    ).toBe('Setup.EXE')
  })

  it.each(['', '1.0', 'v1.0.0', '1.0.0 ', '1.0.0\nx: y', undefined])(
    'rejects the version %j',
    (version) => {
      expect(() => buildUpdateInfo({ platform: 'mac', version, files: [file('a.zip')] })).toThrow(
        'Invalid version'
      )
    }
  )

  it('rejects missing or empty file lists', () => {
    expect(() => buildUpdateInfo({ platform: 'mac', version: '0.0.2' })).toThrow('At least one')
    expect(() => buildUpdateInfo({ platform: 'mac', version: '0.0.2', files: [] })).toThrow(
      'At least one'
    )
  })

  it.each(['', 'a b.zip', 'dir/a.zip', '../a.zip', '.hidden.zip', "a'.zip", 'a:b.zip'])(
    'rejects the file name %j',
    (name) => {
      expect(() =>
        buildUpdateInfo({ platform: 'mac', version: '0.0.2', files: [file(name)] })
      ).toThrow('Invalid file name')
    }
  )

  it('rejects duplicate files', () => {
    expect(() =>
      buildUpdateInfo({ platform: 'mac', version: '0.0.2', files: [file('a.zip'), file('a.zip')] })
    ).toThrow('Duplicate file')
  })

  it.each(['', 'abc', 'a'.repeat(128), `${SHA_A}=`, undefined])('rejects the sha512 %j', (sha) => {
    expect(() =>
      buildUpdateInfo({
        platform: 'mac',
        version: '0.0.2',
        files: [{ name: 'a.zip', sha512: sha, size: 1 }]
      })
    ).toThrow('Invalid sha512')
  })

  it.each([0, -1, 1.5, '10', undefined])('rejects the size %j', (size) => {
    expect(() =>
      buildUpdateInfo({
        platform: 'mac',
        version: '0.0.2',
        files: [{ name: 'a.zip', sha512: SHA_A, size }]
      })
    ).toThrow('Invalid size')
  })

  it('rejects invalid dates', () => {
    expect(() =>
      buildUpdateInfo({
        platform: 'mac',
        version: '0.0.2',
        files: [file('a.zip')],
        releaseDate: new Date('not a date')
      })
    ).toThrow('Invalid release date')
  })
})

describe('formatUpdateInfo', () => {
  it('writes the same layout as electron-builder', () => {
    const info = buildUpdateInfo({
      platform: 'win',
      version: '0.0.2',
      files: [file('tell-0.0.2-bridge-win-setup.exe', SHA_A, 1234)],
      releaseDate: DATE
    })
    expect(formatUpdateInfo(info)).toBe(
      [
        'version: 0.0.2',
        'files:',
        '  - url: tell-0.0.2-bridge-win-setup.exe',
        `    sha512: ${SHA_A}`,
        '    size: 1234',
        'path: tell-0.0.2-bridge-win-setup.exe',
        `sha512: ${SHA_A}`,
        "releaseDate: '2026-12-02T01:02:03.456Z'",
        ''
      ].join('\n')
    )
  })

  it('round-trips through the YAML parser electron-updater uses', () => {
    const info = buildUpdateInfo({
      platform: 'mac',
      version: '0.0.2',
      files: [file('tell-0.0.2-bridge-mac.zip', SHA_A, 10), file('tell.dmg', SHA_B, 20)],
      releaseDate: DATE
    })
    // 版や日付が数値・日付の型に化けず、文字列のまま読めること
    expect(load(formatUpdateInfo(info))).toEqual(info)
  })
})

describe('writeUpdateInfo', () => {
  let dir

  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), 'tell-bridge-'))
  })

  afterEach(() => {
    rmSync(dir, { recursive: true, force: true })
  })

  it('hashes the file and writes latest-mac.yml next to it', async () => {
    const zip = join(dir, 'tell-0.0.2-bridge-mac.zip')
    const content = Buffer.from('zip content')
    writeFileSync(zip, content)

    const output = await writeUpdateInfo({
      platform: 'mac',
      version: '0.0.2',
      file: zip,
      releaseDate: DATE
    })

    expect(output).toBe(join(dir, 'latest-mac.yml'))
    const sha512 = createHash('sha512').update(content).digest('base64')
    expect(load(readFileSync(output, 'utf8'))).toEqual({
      version: '0.0.2',
      files: [{ url: 'tell-0.0.2-bridge-mac.zip', sha512, size: content.length }],
      path: 'tell-0.0.2-bridge-mac.zip',
      sha512,
      releaseDate: '2026-12-02T01:02:03.456Z'
    })
  })

  it('writes latest.yml to the given folder', async () => {
    const exe = join(dir, 'bridge.exe')
    writeFileSync(exe, 'exe')
    const out = mkdtempSync(join(tmpdir(), 'tell-bridge-out-'))
    try {
      const output = await writeUpdateInfo({
        platform: 'win',
        version: '0.0.2',
        file: exe,
        outDir: out
      })
      expect(output).toBe(join(out, 'latest.yml'))
      expect(load(readFileSync(output, 'utf8')).path).toBe('bridge.exe')
    } finally {
      rmSync(out, { recursive: true, force: true })
    }
  })

  it('rejects empty files', async () => {
    const exe = join(dir, 'empty.exe')
    writeFileSync(exe, '')
    await expect(writeUpdateInfo({ platform: 'win', version: '0.0.2', file: exe })).rejects.toThrow(
      'Invalid size'
    )
  })
})

describe('hashFile', () => {
  it('returns base64 sha512 and size', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'tell-bridge-hash-'))
    try {
      const path = join(dir, 'a.bin')
      writeFileSync(path, 'a')
      expect(await hashFile(path)).toEqual({ sha512: SHA_A, size: 1 })
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})
