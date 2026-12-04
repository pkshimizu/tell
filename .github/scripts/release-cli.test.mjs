import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'

const CLI = fileURLToPath(new URL('./release-cli.mjs', import.meta.url))

let dir

function run(args, env = {}) {
  return spawnSync(process.execPath, [CLI, ...args], {
    env: { PATH: process.env.PATH, ...env },
    encoding: 'utf8'
  })
}

function writeAsset(path, contents) {
  writeFileSync(path, contents)
  return {
    sha1: createHash('sha1').update(contents).digest('hex').toUpperCase(),
    sha256: createHash('sha256').update(contents).digest('hex').toUpperCase(),
    size: contents.length
  }
}

// vpk pack が出力するのと同じ形で、1 つの OS の成果物を書き出す
function writePlatformAssets(root, platform, { version = '0.3.1', delta = false } = {}) {
  const channel = platform === 'windows' ? 'win' : 'osx'
  const prefix = platform === 'windows' ? `tell-${version}` : `tell-${version}-${channel}`
  const target = join(root, platform)
  mkdirSync(target, { recursive: true })
  const installer = `tell-${channel}-Setup.${platform === 'windows' ? 'exe' : 'pkg'}`
  const portable = `tell-${channel}-Portable.zip`
  writeAsset(join(target, installer), 'installer')
  writeAsset(join(target, portable), 'portable')
  const packages = [{ Type: 'Full', FileName: `${prefix}-full.nupkg`, contents: 'full' }]
  if (delta) packages.push({ Type: 'Delta', FileName: `${prefix}-delta.nupkg`, contents: 'delta' })
  const feed = packages.map(({ Type, FileName, contents }) => {
    const hash = writeAsset(join(target, FileName), contents)
    return {
      PackageId: 'tell',
      Version: version,
      Type,
      FileName,
      SHA1: hash.sha1,
      SHA256: hash.sha256,
      Size: hash.size,
      NotesMarkdown: '',
      NotesHtml: ''
    }
  })
  // vpk は JSON に BOM を付けることがある
  writeFileSync(
    join(target, `releases.${channel}.json`),
    `\uFEFF${JSON.stringify({ Assets: feed })}`
  )
  writeFileSync(
    join(target, `assets.${channel}.json`),
    JSON.stringify([
      { RelativeFileName: installer, Type: 'Installer' },
      { RelativeFileName: portable, Type: 'Portable' },
      ...packages.map(({ Type, FileName }) => ({ RelativeFileName: FileName, Type }))
    ])
  )
  return target
}

function writeReleases(releases) {
  const path = join(dir, 'releases.json')
  writeFileSync(path, JSON.stringify([releases]))
  return path
}

function readOutput() {
  const output = join(dir, 'output.txt')
  writeFileSync(output, '')
  return { output, read: () => readFileSync(output, 'utf8') }
}

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'release-cli-'))
})

describe('release-cli', () => {
  it('prints the assets of a platform with the update info and the vpk asset list last', () => {
    const result = run(['assets', 'windows'], { VERSION: '0.3.0' })
    expect(result.status).toBe(0)
    expect(result.stdout.trim().split('\n')).toEqual([
      'tell-win-Setup.exe',
      'tell-win-Portable.zip',
      'tell-0.3.0-full.nupkg',
      'releases.win.json',
      'assets.win.json'
    ])
  })

  it('includes the delta package for the platforms in DELTA_PLATFORMS', () => {
    const env = { VERSION: '0.3.1', DELTA_PLATFORMS: 'macos' }
    expect(run(['assets', 'macos'], env).stdout).toContain('tell-0.3.1-osx-delta.nupkg')
    expect(run(['assets', 'windows'], env).stdout).not.toContain('delta')
  })

  it('rejects an unknown platform in DELTA_PLATFORMS', () => {
    const result = run(['assets', 'macos'], { VERSION: '0.3.1', DELTA_PLATFORMS: 'linux' })
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Unknown platform: linux')
  })

  it('verifies update info against the actual files', () => {
    for (const platform of ['windows', 'macos']) {
      const target = writePlatformAssets(dir, platform, { delta: true })
      const result = run(['verify-update-info', platform, target], {
        VERSION: '0.3.1',
        DELTA_PLATFORMS: 'windows macos'
      })
      expect(result.stderr).toBe('')
      expect(result.status).toBe(0)
      expect(result.stdout).toContain('Verified')
    }
  })

  it('fails when a package changed after the update info was written', () => {
    const windows = writePlatformAssets(dir, 'windows')
    writeFileSync(join(windows, 'tell-0.3.1-full.nupkg'), 'tampered')
    const result = run(['verify-update-info', 'windows', windows], { VERSION: '0.3.1' })
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Update info does not match the contents')
  })

  it('fails when vpk did not build the expected delta', () => {
    const macos = writePlatformAssets(dir, 'macos')
    writeFileSync(join(macos, 'tell-0.3.1-osx-delta.nupkg'), 'delta')
    const result = run(['verify-update-info', 'macos', macos], {
      VERSION: '0.3.1',
      DELTA_PLATFORMS: 'macos'
    })
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::vpk built')
  })

  it('fails when an expected asset is missing', () => {
    const result = run(['verify-update-info', 'windows', dir], { VERSION: '0.3.1' })
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Missing release asset')
  })

  it('lists the packages and the update info files separately', () => {
    writePlatformAssets(dir, 'windows')
    writePlatformAssets(dir, 'macos', { delta: true })
    const env = { VERSION: '0.3.1', DELTA_PLATFORMS: 'macos' }

    const binaries = run(['upload-list', dir, 'binaries'], env)
    expect(binaries.status).toBe(0)
    expect(binaries.stdout.trim().split('\n')).toEqual([
      join(dir, 'windows', 'tell-win-Setup.exe'),
      join(dir, 'windows', 'tell-win-Portable.zip'),
      join(dir, 'windows', 'tell-0.3.1-full.nupkg'),
      join(dir, 'macos', 'tell-osx-Setup.pkg'),
      join(dir, 'macos', 'tell-osx-Portable.zip'),
      join(dir, 'macos', 'tell-0.3.1-osx-full.nupkg'),
      join(dir, 'macos', 'tell-0.3.1-osx-delta.nupkg')
    ])

    const updateInfo = run(['upload-list', dir, 'update-info'], env)
    expect(updateInfo.stdout.trim().split('\n')).toEqual([
      join(dir, 'windows', 'releases.win.json'),
      join(dir, 'macos', 'releases.osx.json')
    ])
  })

  it('fails to list uploads when an asset is missing or the kind is unknown', () => {
    writePlatformAssets(dir, 'windows')
    const missing = run(['upload-list', dir, 'binaries'], { VERSION: '0.3.1' })
    expect(missing.status).toBe(1)
    expect(missing.stderr).toContain('::error::Missing release asset')

    const unknown = run(['upload-list', dir, 'all'], { VERSION: '0.3.1' })
    expect(unknown.status).toBe(1)
    expect(unknown.stderr).toContain('::error::Unknown upload kind: all')
  })

  it('writes the base release and the URLs to take the previous packages from', () => {
    const base = readOutput()
    execFileSync(process.execPath, [CLI, 'base'], {
      env: {
        PATH: process.env.PATH,
        VERSION: '0.3.1',
        REPO: 'owner/tell',
        RELEASES_FILE: writeReleases([
          { tag_name: 'v0.3.0', draft: false, assets: [{ name: 'releases.osx.json' }] },
          { tag_name: 'v0.2.2', draft: false, assets: [{ name: 'latest-mac.yml' }] }
        ]),
        GITHUB_OUTPUT: base.output
      }
    })
    expect(base.read()).toBe(
      [
        'base_tag=v0.3.0',
        'delta_platforms=macos',
        'windows_base_url=',
        'macos_base_url=https://github.com/owner/tell/releases/download/v0.3.0',
        ''
      ].join('\n')
    )

    const none = readOutput()
    execFileSync(process.execPath, [CLI, 'base'], {
      env: {
        PATH: process.env.PATH,
        VERSION: '0.3.0',
        REPO: 'owner/tell',
        RELEASES_FILE: writeReleases([]),
        GITHUB_OUTPUT: none.output
      }
    })
    expect(none.read()).toBe('base_tag=\ndelta_platforms=\nwindows_base_url=\nmacos_base_url=\n')
  })

  it('writes verify-upload results for a draft and for the manual release event', () => {
    const sha = 'a'.repeat(40)
    const draft = readOutput()
    execFileSync(process.execPath, [CLI, 'verify-upload'], {
      env: {
        PATH: process.env.PATH,
        MODE: 'draft',
        TAG: 'v0.2.0',
        SHA: sha,
        RELEASES_FILE: writeReleases([
          { tag_name: 'v0.2.1', draft: false },
          { tag_name: 'v0.2.0', draft: true, target_commitish: sha }
        ]),
        GITHUB_OUTPUT: draft.output
      }
    })
    expect(draft.read()).toBe('publish=true\nlatest=false\n')

    const event = readOutput()
    execFileSync(process.execPath, [CLI, 'verify-upload'], {
      env: {
        PATH: process.env.PATH,
        MODE: 'event',
        TAG: 'v0.2.0',
        SHA: sha,
        RELEASES_FILE: writeReleases([{ tag_name: 'v0.2.0', draft: false }]),
        GITHUB_OUTPUT: event.output
      }
    })
    expect(event.read()).toBe('publish=false\nlatest=false\n')
  })

  it('checks the open pull requests and the branch in verify-prepare', () => {
    const openPrs = join(dir, 'open-prs.json')
    const branchRefs = join(dir, 'branch-refs.json')
    const env = {
      CURRENT_VERSION: '0.1.0',
      VERSION: '0.2.0',
      BRANCH: 'release/v0.2.0',
      RELEASES_FILE: writeReleases([{ tag_name: 'v0.1.0', draft: false }]),
      OPEN_PRS_FILE: openPrs,
      BRANCH_REFS_FILE: branchRefs
    }
    writeFileSync(openPrs, '[]')
    writeFileSync(branchRefs, JSON.stringify([{ ref: 'refs/heads/release/v0.2.0-rc' }]))
    const ok = readOutput()
    execFileSync(process.execPath, [CLI, 'verify-prepare'], {
      env: { PATH: process.env.PATH, ...env, GITHUB_OUTPUT: ok.output }
    })
    expect(ok.read()).toBe('previous_tag=v0.1.0\n')

    writeFileSync(branchRefs, JSON.stringify([{ ref: 'refs/heads/release/v0.2.0' }]))
    expect(run(['verify-prepare'], env).stderr).toContain('Branch release/v0.2.0 already exists')

    writeFileSync(branchRefs, '[]')
    writeFileSync(openPrs, JSON.stringify([{ url: 'https://example.com/pull/1' }]))
    expect(run(['verify-prepare'], env).stderr).toContain('Another release pull request')
  })

  it('prints the assets to delete from a draft', () => {
    const existing = join(dir, 'existing.txt')
    writeFileSync(
      existing,
      'releases.osx.json\ntell-0.3.1-osx-delta.nupkg\ntell-0.3.1-osx-full.nupkg\nlatest.yml\n'
    )
    const env = { MODE: 'draft', VERSION: '0.3.1', EXISTING_FILE: existing }
    expect(run(['assets-to-delete'], env).stdout.trim().split('\n')).toEqual([
      'releases.osx.json',
      'tell-0.3.1-osx-delta.nupkg',
      'latest.yml'
    ])
    // 差分を作ったときは、前の実行の差分を消さずに上書きする
    expect(
      run(['assets-to-delete'], { ...env, DELTA_PLATFORMS: 'macos' })
        .stdout.trim()
        .split('\n')
    ).toEqual(['releases.osx.json', 'latest.yml'])
  })

  it('writes resolve results to GITHUB_OUTPUT', () => {
    const releases = join(dir, 'releases.json')
    const output = join(dir, 'output.txt')
    writeFileSync(releases, JSON.stringify([[{ tag_name: 'v0.1.0', draft: false }]]))
    writeFileSync(output, '')
    execFileSync(process.execPath, [CLI, 'resolve'], {
      env: {
        PATH: process.env.PATH,
        MODE: 'push',
        VERSION: '0.1.0',
        PREVIOUS_VERSION: '0.1.0',
        RELEASES_FILE: releases,
        GITHUB_OUTPUT: output
      }
    })
    expect(readFileSync(output, 'utf8')).toBe(
      'action=skip\ntag=v0.1.0\nbuild=false\nprevious_tag=v0.1.0\n'
    )
  })

  it('fails on an unknown command', () => {
    const result = run(['unknown'])
    expect(result.status).toBe(1)
    expect(result.stderr).toContain('::error::Unknown command: unknown')
  })
})
