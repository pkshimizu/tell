import { describe, expect, it } from 'vitest'
import {
  CHANNELS,
  assetNames,
  assetsToDelete,
  branchExistsIn,
  compareVersions,
  flattenPages,
  latestPublished,
  packageBase,
  parseDeltaPlatforms,
  platformAssets,
  releaseAssets,
  resolveRelease,
  tagVersion,
  uploadOrder,
  verifyBuiltAssets,
  verifyPrepare,
  verifyUpdateInfo,
  verifyUpload
} from './release-state.mjs'

const SHA = 'a'.repeat(40)
const OTHER_SHA = 'b'.repeat(40)

function release(tag, { draft = false, target = 'main' } = {}) {
  return { tag_name: tag, draft, target_commitish: target }
}

describe('compareVersions', () => {
  it('compares each component numerically', () => {
    expect(compareVersions('0.10.0', '0.9.9')).toBeGreaterThan(0)
    expect(compareVersions('1.0.0', '1.0.1')).toBeLessThan(0)
    expect(compareVersions('2.3.4', '2.3.4')).toBe(0)
  })

  it('rejects versions that are not x.y.z', () => {
    expect(() => compareVersions('1.0', '1.0.0')).toThrow('Invalid version: 1.0')
    expect(() => compareVersions('1.0.0', '1.0.0-beta.1')).toThrow('Invalid version')
  })
})

describe('tagVersion', () => {
  it('accepts v and the legacy release/v prefix', () => {
    expect(tagVersion('v0.2.0')).toBe('0.2.0')
    expect(tagVersion('release/v0.2.0')).toBe('0.2.0')
  })

  it('returns null for tags that are not versions', () => {
    expect(tagVersion('nightly')).toBeNull()
    expect(tagVersion(undefined)).toBeNull()
  })
})

describe('flattenPages', () => {
  it('merges the pages returned by gh api --paginate --slurp', () => {
    expect(flattenPages([[release('v0.1.0')], [release('v0.0.3')]])).toHaveLength(2)
  })

  it('returns an empty list when there are no releases', () => {
    expect(flattenPages([[]])).toEqual([])
  })

  it('returns a list that is not paginated as is', () => {
    const releases = [release('v0.1.0')]
    expect(flattenPages(releases)).toBe(releases)
  })
})

describe('branchExistsIn', () => {
  it('matches the branch exactly, not by prefix', () => {
    const refs = [{ ref: 'refs/heads/release/v0.2.0-rc' }]
    expect(branchExistsIn(refs, 'release/v0.2.0')).toBe(false)
    expect(branchExistsIn([...refs, { ref: 'refs/heads/release/v0.2.0' }], 'release/v0.2.0')).toBe(
      true
    )
  })
})

describe('latestPublished', () => {
  it('ignores drafts, non-version tags and the excluded tag', () => {
    const releases = [
      release('v0.3.0', { draft: true }),
      release('nightly'),
      release('v0.2.0'),
      release('release/v0.1.0')
    ]
    expect(latestPublished(releases)).toEqual({ version: '0.2.0', tag: 'v0.2.0' })
    expect(latestPublished(releases, 'v0.2.0')).toEqual({
      version: '0.1.0',
      tag: 'release/v0.1.0'
    })
  })

  it('returns null when nothing is published', () => {
    expect(latestPublished([release('v0.1.0', { draft: true })])).toBeNull()
  })
})

describe('resolveRelease', () => {
  const published = [release('v0.1.0')]

  describe('push', () => {
    it('skips when the version did not change', () => {
      const result = resolveRelease({
        mode: 'push',
        version: '0.1.0',
        previousVersion: '0.1.0',
        releases: published
      })
      expect(result.action).toBe('skip')
    })

    it('skips an unchanged version even while its releases are duplicated', () => {
      const result = resolveRelease({
        mode: 'push',
        version: '0.1.0',
        previousVersion: '0.1.0',
        releases: [release('v0.1.0'), release('release/v0.1.0')]
      })
      expect(result.action).toBe('skip')
    })

    it('skips when the version went down, e.g. a reverted release pull request', () => {
      const result = resolveRelease({
        mode: 'push',
        version: '0.1.0',
        previousVersion: '0.2.0',
        releases: published
      })
      expect(result).toMatchObject({ action: 'skip', reason: 'Version went down to 0.1.0.' })
    })

    it('creates a draft when the previous version is unknown', () => {
      const result = resolveRelease({
        mode: 'push',
        version: '0.2.0',
        previousVersion: null,
        releases: published
      })
      expect(result.action).toBe('create')
    })

    it('creates a draft when the version was bumped', () => {
      const result = resolveRelease({
        mode: 'push',
        version: '0.2.0',
        previousVersion: '0.1.0',
        releases: published
      })
      expect(result).toMatchObject({ action: 'create', tag: 'v0.2.0' })
    })

    it('refuses to reuse an existing release, including the legacy tag format', () => {
      for (const existing of [release('v0.2.0', { draft: true }), release('release/v0.2.0')]) {
        expect(() =>
          resolveRelease({
            mode: 'push',
            version: '0.2.0',
            previousVersion: '0.1.0',
            releases: [...published, existing]
          })
        ).toThrow('A release for 0.2.0 already exists')
      }
    })

    it('refuses a bumped version that is not newer than the latest published one', () => {
      expect(() =>
        resolveRelease({
          mode: 'push',
          version: '0.2.0',
          previousVersion: '0.1.0',
          releases: [...published, release('v0.3.0')]
        })
      ).toThrow('not newer')
    })

    it('fails when several releases match the version', () => {
      expect(() =>
        resolveRelease({
          mode: 'push',
          version: '0.2.0',
          previousVersion: '0.1.0',
          releases: [release('v0.2.0', { draft: true }), release('release/v0.2.0')]
        })
      ).toThrow('Multiple releases')
    })

    it('rejects an invalid Cargo.toml version', () => {
      expect(() =>
        resolveRelease({ mode: 'push', version: '0.2', previousVersion: null, releases: [] })
      ).toThrow('Invalid Cargo.toml version')
    })
  })

  describe('dispatch', () => {
    it('retargets an existing draft', () => {
      const result = resolveRelease({
        mode: 'dispatch',
        version: '0.2.0',
        releases: [...published, release('v0.2.0', { draft: true, target: OTHER_SHA })]
      })
      expect(result).toMatchObject({ action: 'retarget', tag: 'v0.2.0' })
    })

    it('creates a draft when none exists yet', () => {
      const result = resolveRelease({ mode: 'dispatch', version: '0.2.0', releases: published })
      expect(result.action).toBe('create')
    })

    it('refuses to create a version that is not newer than the latest published one', () => {
      expect(() =>
        resolveRelease({ mode: 'dispatch', version: '0.0.9', releases: published })
      ).toThrow('not newer')
    })

    it('refuses to touch a published release', () => {
      expect(() =>
        resolveRelease({ mode: 'dispatch', version: '0.1.0', releases: published })
      ).toThrow('already published')
    })

    it('refuses a draft that uses the legacy tag format', () => {
      expect(() =>
        resolveRelease({
          mode: 'dispatch',
          version: '0.2.0',
          releases: [release('release/v0.2.0', { draft: true })]
        })
      ).toThrow('tag format')
    })
  })

  it('rejects an unknown mode', () => {
    expect(() => resolveRelease({ mode: 'other', version: '0.2.0', releases: [] })).toThrow(
      'Unknown mode'
    )
  })
})

describe('verifyUpload', () => {
  it('publishes a draft owned by this commit and marks a newer version as latest', () => {
    const releases = [release('v0.1.0'), release('v0.2.0', { draft: true, target: SHA })]
    expect(verifyUpload({ mode: 'draft', tag: 'v0.2.0', sha: SHA, releases })).toEqual({
      publish: true,
      latest: true
    })
  })

  it('does not mark an older version as latest when a newer one is already published', () => {
    const releases = [release('v0.2.1'), release('v0.2.0', { draft: true, target: SHA })]
    expect(verifyUpload({ mode: 'draft', tag: 'v0.2.0', sha: SHA, releases }).latest).toBe(false)
  })

  it('marks the first release as latest', () => {
    const releases = [release('v0.2.0', { draft: true, target: SHA })]
    expect(verifyUpload({ mode: 'draft', tag: 'v0.2.0', sha: SHA, releases }).latest).toBe(true)
  })

  it('does not mark a version as latest when the same version is published with the legacy tag', () => {
    const releases = [release('release/v0.2.0'), release('v0.2.0', { draft: true, target: SHA })]
    expect(verifyUpload({ mode: 'draft', tag: 'v0.2.0', sha: SHA, releases }).latest).toBe(false)
  })

  it('refuses when the draft was published in the meantime', () => {
    expect(() =>
      verifyUpload({
        mode: 'draft',
        tag: 'v0.2.0',
        sha: SHA,
        releases: [release('v0.2.0', { target: SHA })]
      })
    ).toThrow('no longer a draft')
  })

  it('refuses when another run retargeted the draft', () => {
    expect(() =>
      verifyUpload({
        mode: 'draft',
        tag: 'v0.2.0',
        sha: SHA,
        releases: [release('v0.2.0', { draft: true, target: OTHER_SHA })]
      })
    ).toThrow('a newer run owns it')
  })

  it('requires exactly one release with the tag', () => {
    expect(() => verifyUpload({ mode: 'draft', tag: 'v0.2.0', sha: SHA, releases: [] })).toThrow(
      'found 0'
    )
    const duplicated = [
      release('v0.2.0', { draft: true, target: SHA }),
      release('v0.2.0', { draft: true, target: SHA })
    ]
    expect(() =>
      verifyUpload({ mode: 'draft', tag: 'v0.2.0', sha: SHA, releases: duplicated })
    ).toThrow('found 2')
  })

  it('uploads to a published release for the manual release event without publishing', () => {
    expect(
      verifyUpload({ mode: 'event', tag: 'v0.2.0', sha: SHA, releases: [release('v0.2.0')] })
    ).toEqual({ publish: false, latest: false })
  })

  it.each(['release/v0.2.0', '0.2.0'])(
    'refuses the manual release event for the %s tag that is not in the v format',
    (tag) => {
      expect(() =>
        verifyUpload({ mode: 'event', tag, sha: SHA, releases: [release(tag)] })
      ).toThrow('tag format')
    }
  )

  it('refuses the manual release event while the release is a draft', () => {
    expect(() =>
      verifyUpload({
        mode: 'event',
        tag: 'v0.2.0',
        sha: SHA,
        releases: [release('v0.2.0', { draft: true })]
      })
    ).toThrow('still a draft')
  })
})

describe('verifyPrepare', () => {
  const base = {
    currentVersion: '0.1.0',
    nextVersion: '0.2.0',
    branch: 'release/v0.2.0',
    releases: [release('v0.1.0')],
    openReleasePrs: [],
    branchExists: false
  }

  it('passes when the current version is published and nothing is in flight', () => {
    expect(() => verifyPrepare(base)).not.toThrow()
  })

  it('accepts a current version published with the legacy tag format', () => {
    expect(() => verifyPrepare({ ...base, releases: [release('release/v0.1.0')] })).not.toThrow()
  })

  it('requires the current version to be published', () => {
    expect(() =>
      verifyPrepare({ ...base, releases: [release('v0.1.0', { draft: true })] })
    ).toThrow('has not been published')
  })

  it('refuses when the next version already has a release', () => {
    expect(() =>
      verifyPrepare({ ...base, releases: [...base.releases, release('v0.2.0', { draft: true })] })
    ).toThrow('A release for 0.2.0 already exists')
  })

  it('refuses when a newer version than the next one is already published', () => {
    expect(() =>
      verifyPrepare({ ...base, releases: [...base.releases, release('v0.3.0')] })
    ).toThrow('not newer')
  })

  it('refuses when another release pull request is open', () => {
    expect(() =>
      verifyPrepare({ ...base, openReleasePrs: [{ url: 'https://example.com/pull/1' }] })
    ).toThrow('Another release pull request')
  })

  it('refuses when the release branch already exists', () => {
    expect(() => verifyPrepare({ ...base, branchExists: true })).toThrow(
      'Branch release/v0.2.0 already exists'
    )
  })
})

describe('releaseAssets', () => {
  it('lists the Windows Setup.exe, the portable ZIP, the full package and releases.win.json', () => {
    expect(releaseAssets('windows', '0.3.0')).toEqual({
      channel: 'win',
      installer: 'tell-win-Setup.exe',
      portable: 'tell-win-Portable.zip',
      full: 'tell-0.3.0-full.nupkg',
      delta: null,
      binaries: ['tell-win-Setup.exe', 'tell-win-Portable.zip', 'tell-0.3.0-full.nupkg'],
      updateInfo: 'releases.win.json',
      buildInfo: 'assets.win.json'
    })
  })

  it('lists the macOS .pkg, the portable ZIP, the full package and releases.osx.json', () => {
    expect(releaseAssets('macos', '0.3.0')).toEqual({
      channel: 'osx',
      installer: 'tell-osx-Setup.pkg',
      portable: 'tell-osx-Portable.zip',
      full: 'tell-0.3.0-osx-full.nupkg',
      delta: null,
      binaries: ['tell-osx-Setup.pkg', 'tell-osx-Portable.zip', 'tell-0.3.0-osx-full.nupkg'],
      updateInfo: 'releases.osx.json',
      buildInfo: 'assets.osx.json'
    })
  })

  it('adds the delta package only when it is built', () => {
    expect(releaseAssets('windows', '0.3.1', { delta: true }).binaries).toEqual([
      'tell-win-Setup.exe',
      'tell-win-Portable.zip',
      'tell-0.3.1-full.nupkg',
      'tell-0.3.1-delta.nupkg'
    ])
    expect(releaseAssets('macos', '0.3.1', { delta: true })).toMatchObject({
      delta: 'tell-0.3.1-osx-delta.nupkg',
      binaries: [
        'tell-osx-Setup.pkg',
        'tell-osx-Portable.zip',
        'tell-0.3.1-osx-full.nupkg',
        'tell-0.3.1-osx-delta.nupkg'
      ]
    })
  })

  it('rejects unknown platforms and invalid versions', () => {
    expect(() => releaseAssets('linux', '0.3.0')).toThrow('Unknown platform')
    expect(() => releaseAssets('windows', '0.3')).toThrow('Invalid version')
  })

  // チャンネルはアプリ（velopack クレート）の既定と同じでなければ、アプリが更新情報を見つけられない
  it('uses the default Velopack channels of the app', () => {
    expect(CHANNELS).toEqual({ windows: 'win', macos: 'osx' })
  })
})

describe('parseDeltaPlatforms', () => {
  it('reads a space-separated list', () => {
    expect(parseDeltaPlatforms('windows macos')).toEqual(['windows', 'macos'])
    expect(parseDeltaPlatforms(' macos ')).toEqual(['macos'])
  })

  it('returns an empty list for an empty or missing value', () => {
    expect(parseDeltaPlatforms('')).toEqual([])
    expect(parseDeltaPlatforms(undefined)).toEqual([])
  })

  it('rejects unknown platforms', () => {
    expect(() => parseDeltaPlatforms('windows linux')).toThrow('Unknown platform: linux')
  })
})

describe('packageBase', () => {
  function withFeeds(tag, names, options) {
    return { ...release(tag, options), assets: names.map((name) => ({ name })) }
  }

  it('uses the newest published release older than the version', () => {
    const releases = [
      withFeeds('v0.3.0', ['releases.win.json', 'releases.osx.json']),
      withFeeds('v0.3.1', ['releases.win.json', 'releases.osx.json']),
      withFeeds('v0.3.2', ['releases.win.json', 'releases.osx.json'], { draft: true }),
      withFeeds('v0.4.0', ['releases.win.json', 'releases.osx.json']),
      withFeeds('nightly', ['releases.win.json', 'releases.osx.json'])
    ]
    expect(packageBase(releases, '0.3.2')).toEqual({
      tag: 'v0.3.1',
      deltaPlatforms: ['windows', 'macos']
    })
  })

  it('builds no delta from a release without Velopack feeds (the Electron releases)', () => {
    const releases = [withFeeds('v0.2.2', ['latest.yml', 'latest-mac.yml'])]
    expect(packageBase(releases, '0.3.0')).toEqual({ tag: 'v0.2.2', deltaPlatforms: [] })
  })

  it('builds a delta only for the platforms whose feed exists', () => {
    expect(packageBase([withFeeds('v0.3.0', ['releases.osx.json'])], '0.3.1')).toEqual({
      tag: 'v0.3.0',
      deltaPlatforms: ['macos']
    })
  })

  it('treats a release without an assets list as having no feeds', () => {
    expect(packageBase([release('v0.3.0')], '0.3.1')).toEqual({
      tag: 'v0.3.0',
      deltaPlatforms: []
    })
  })

  it('returns no base when nothing older is published', () => {
    expect(packageBase([], '0.3.0')).toEqual({ tag: null, deltaPlatforms: [] })
    expect(packageBase([withFeeds('v0.3.0', ['releases.osx.json'])], '0.3.0').tag).toBeNull()
  })

  it('rejects an invalid version', () => {
    expect(() => packageBase([], '0.3')).toThrow('Invalid version')
  })
})

describe('verifyBuiltAssets', () => {
  const assets = releaseAssets('macos', '0.3.1', { delta: true })
  const built = [
    { RelativeFileName: 'tell-osx-Setup.pkg', Type: 'Installer' },
    { RelativeFileName: 'tell-osx-Portable.zip', Type: 'Portable' },
    { RelativeFileName: 'tell-0.3.1-osx-full.nupkg', Type: 'Full' },
    { RelativeFileName: 'tell-0.3.1-osx-delta.nupkg', Type: 'Delta' }
  ]

  it('passes when vpk built the expected packages, ignoring other kinds of files', () => {
    expect(() =>
      verifyBuiltAssets([...built, { RelativeFileName: 'RELEASES-osx', Type: 'Release' }], assets)
    ).not.toThrow()
  })

  it('rejects a package whose name differs from releaseAssets', () => {
    const renamed = built.map((asset) =>
      asset.Type === 'Full' ? { ...asset, RelativeFileName: 'tell-0.3.1-full.nupkg' } : asset
    )
    expect(() => verifyBuiltAssets(renamed, assets)).toThrow('vpk built')
  })

  it('rejects a missing delta when one is expected', () => {
    expect(() => verifyBuiltAssets(built.slice(0, 3), assets)).toThrow('vpk built')
  })

  it('rejects an unexpected delta', () => {
    expect(() => verifyBuiltAssets(built, releaseAssets('macos', '0.3.1'))).toThrow('vpk built')
  })

  it('rejects a file that is not a list', () => {
    expect(() => verifyBuiltAssets({}, assets)).toThrow('assets.osx.json is not a list')
  })
})

describe('verifyUpdateInfo', () => {
  const version = '0.3.1'
  const assets = releaseAssets('windows', version, { delta: true })
  const full = { sha1: 'aa11', sha256: 'bb22', size: 100 }
  const delta = { sha1: 'cc33', sha256: 'dd44', size: 10 }
  const actualFiles = { [assets.full]: full, [assets.delta]: delta }

  function entry(fileName, type, actual, entryVersion = version) {
    return {
      PackageId: 'tell',
      Version: entryVersion,
      Type: type,
      FileName: fileName,
      SHA1: actual.sha1.toUpperCase(),
      SHA256: actual.sha256.toUpperCase(),
      Size: actual.size,
      NotesMarkdown: '',
      NotesHtml: ''
    }
  }

  const previous = entry('tell-0.3.0-full.nupkg', 'Full', full, '0.3.0')
  const feed = {
    Assets: [previous, entry(assets.full, 'Full', full), entry(assets.delta, 'Delta', delta)]
  }

  function verify(target, options = {}) {
    return () => verifyUpdateInfo(target, { version, assets, actualFiles, ...options })
  }

  it('passes when the current packages match, ignoring older versions', () => {
    expect(verify(feed)).not.toThrow()
  })

  it('accepts a feed without SHA256 (checked by SHA1 only)', () => {
    const noSha256 = { Assets: feed.Assets.map((item) => ({ ...item, SHA256: '' })) }
    expect(verify(noSha256)).not.toThrow()
  })

  it('rejects a file that is not a feed', () => {
    expect(verify({})).toThrow('releases.win.json has no Assets list')
  })

  it('rejects a feed without the full package of this version', () => {
    expect(verify({ Assets: [previous, feed.Assets[2]] })).toThrow('lists [Delta')
  })

  it('rejects a feed without the expected delta, or with an unexpected one', () => {
    expect(verify({ Assets: feed.Assets.slice(0, 2) })).toThrow('but the release expects')
    expect(
      verify(feed, {
        assets: releaseAssets('windows', version),
        actualFiles: { [assets.full]: full }
      })
    ).toThrow('but the release expects')
  })

  it('rejects a package name that differs from releaseAssets', () => {
    const renamed = {
      Assets: [entry('tell-0.3.1-win-full.nupkg', 'Full', full), feed.Assets[2]]
    }
    expect(verify(renamed)).toThrow('but the release expects')
  })

  it('rejects a newer version, another package and an invalid version', () => {
    expect(verify({ Assets: [...feed.Assets, entry('x', 'Full', full, '0.4.0')] })).toThrow(
      'newer than 0.3.1'
    )
    expect(verify({ Assets: [...feed.Assets, { ...previous, PackageId: 'other' }] })).toThrow(
      'package of other'
    )
    expect(verify({ Assets: [...feed.Assets, { ...previous, Version: '0.3' }] })).toThrow(
      'invalid version'
    )
  })

  it('rejects a referenced file that does not exist', () => {
    expect(verify(feed, { actualFiles: { [assets.full]: full } })).toThrow(
      `missing file: ${assets.delta}`
    )
  })

  it('rejects a file whose contents changed after the feed was written', () => {
    for (const changed of [
      { ...full, size: 101 },
      { ...full, sha1: 'ff' },
      { ...full, sha256: 'ff' }
    ]) {
      expect(verify(feed, { actualFiles: { ...actualFiles, [assets.full]: changed } })).toThrow(
        `does not match the contents of ${assets.full}`
      )
    }
  })
})

describe('assetsToDelete', () => {
  const expected = ['tell-win-Setup.exe', 'releases.win.json']
  const updateInfo = ['releases.win.json', 'releases.osx.json']
  const existing = ['tell-win-Setup.exe', 'releases.win.json', 'latest.yml']

  it('removes update info and stale assets from a draft', () => {
    expect(assetsToDelete({ mode: 'draft', existing, expected, updateInfo })).toEqual([
      'releases.win.json',
      'latest.yml'
    ])
  })

  it('removes only update info from a manually published release', () => {
    expect(assetsToDelete({ mode: 'event', existing, expected, updateInfo })).toEqual([
      'releases.win.json'
    ])
  })
})

describe('platformAssets', () => {
  it('includes the delta only for the given platforms', () => {
    const [windows, macos] = platformAssets('0.3.1', ['macos'])
    expect(windows).toMatchObject({ platform: 'windows', delta: null })
    expect(macos).toMatchObject({ platform: 'macos', delta: 'tell-0.3.1-osx-delta.nupkg' })
  })
})

describe('uploadOrder', () => {
  it('uploads every package of every platform before any update info file', () => {
    const order = uploadOrder('0.3.1', ['windows', 'macos'])
    const firstUpdateInfo = order.findIndex(({ updateInfo }) => updateInfo)
    expect(order.slice(firstUpdateInfo)).toEqual([
      { platform: 'windows', name: 'releases.win.json', updateInfo: true },
      { platform: 'macos', name: 'releases.osx.json', updateInfo: true }
    ])
    expect(order.slice(0, firstUpdateInfo).map(({ name }) => name)).toEqual([
      ...releaseAssets('windows', '0.3.1', { delta: true }).binaries,
      ...releaseAssets('macos', '0.3.1', { delta: true }).binaries
    ])
  })

  it('leaves out the delta packages when none were built', () => {
    expect(uploadOrder('0.3.0').some(({ name }) => name.includes('delta'))).toBe(false)
  })
})

describe('assetNames', () => {
  it('lists the binaries followed by the update info file', () => {
    expect(assetNames(releaseAssets('windows', '0.3.0'))).toEqual([
      'tell-win-Setup.exe',
      'tell-win-Portable.zip',
      'tell-0.3.0-full.nupkg',
      'releases.win.json'
    ])
  })
})
