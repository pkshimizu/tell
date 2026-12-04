// リリースワークフロー（prepare-release.yml / release.yml）の判定ロジック。
// GitHub API の取得とリリースの作成・更新はワークフロー側の gh が行い、ここでは
// 取得済みのデータから「何をすべきか」だけを決める純粋関数を置く。依存パッケージは
// 使わない（npm ci を実行しないジョブから呼ぶため）。CLI は release-cli.mjs。

const VERSION_PATTERN = /^(\d+)\.(\d+)\.(\d+)$/

/** `x.y.z` を数値の配列にする。形式が違えば null。 */
export function parseVersion(version) {
  const match = VERSION_PATTERN.exec(version ?? '')
  return match ? match.slice(1).map(Number) : null
}

/** a < b なら負、a > b なら正、等しければ 0。 */
export function compareVersions(a, b) {
  const [pa, pb] = [parseVersion(a), parseVersion(b)]
  if (!pa || !pb) throw new Error(`Invalid version: ${!pa ? a : b}`)
  for (let i = 0; i < 3; i++) {
    if (pa[i] !== pb[i]) return pa[i] - pb[i]
  }
  return 0
}

/** タグ名からバージョンを取り出す。`v1.2.3` と互換の `release/v1.2.3` を受け付ける。 */
export function tagVersion(tag) {
  const version = (tag ?? '').replace(/^release\//, '').replace(/^v/, '')
  return parseVersion(version) ? version : null
}

/** `gh api --paginate --slurp` の結果（ページの配列）を 1 つの配列にする。 */
export function flattenPages(pages) {
  return Array.isArray(pages) && pages.every(Array.isArray) ? pages.flat() : pages
}

/** 指定バージョンに対応する Release（Draft を含む）。 */
export function findReleases(releases, version) {
  return releases.filter((release) => tagVersion(release.tag_name) === version)
}

/** 公開済み Release の中で最大のもの。除外するタグを指定できる。無ければ null。 */
export function latestPublished(releases, excludeTag = null) {
  let latest = null
  for (const release of releases) {
    const version = tagVersion(release.tag_name)
    if (release.draft || !version || release.tag_name === excludeTag) continue
    if (!latest || compareVersions(version, latest.version) > 0) {
      latest = { version, tag: release.tag_name }
    }
  }
  return latest
}

function requireNewerThanPublished(version, releases) {
  const latest = latestPublished(releases)
  if (latest && compareVersions(version, latest.version) <= 0) {
    throw new Error(
      `Version ${version} is not newer than the latest published release ${latest.tag}.`
    )
  }
}

/**
 * release.yml の起動時に、Release をどうするかを決める。
 * - push: 直前のコミットからバージョンが上がったときだけ Draft を新規作成する
 * - dispatch: 現バージョンの Draft を今回のコミットに付け替えて作り直す（無ければ作成）
 * 戻り値の action: 'skip' | 'create' | 'retarget'
 */
export function resolveRelease({ mode, version, previousVersion, releases }) {
  if (!parseVersion(version)) throw new Error(`Invalid Cargo.toml version: ${version}`)
  const tag = `v${version}`

  // バージョンを上げていない push（依存更新や、リリース PR の revert）では何もしない
  if (mode === 'push' && previousVersion === version) {
    return { action: 'skip', tag, reason: `Version ${version} is unchanged.` }
  }
  if (
    mode === 'push' &&
    parseVersion(previousVersion) &&
    compareVersions(version, previousVersion) < 0
  ) {
    return { action: 'skip', tag, reason: `Version went down to ${version}.` }
  }

  const matches = findReleases(releases, version)
  if (matches.length > 1) {
    throw new Error(`Multiple releases exist for ${version}: ${matches.map((r) => r.tag_name)}`)
  }
  const existing = matches[0] ?? null

  if (mode === 'push') {
    if (existing) {
      throw new Error(
        `A release for ${version} already exists (${existing.tag_name}). ` +
          'Rebuild it with the workflow_dispatch trigger instead.'
      )
    }
    requireNewerThanPublished(version, releases)
    return { action: 'create', tag, reason: `Version changed to ${version}.` }
  }

  if (mode === 'dispatch') {
    if (!existing) {
      requireNewerThanPublished(version, releases)
      return { action: 'create', tag, reason: `No release for ${version} yet.` }
    }
    if (!existing.draft) {
      throw new Error(`Release ${existing.tag_name} is already published.`)
    }
    if (existing.tag_name !== tag) {
      throw new Error(`Draft ${existing.tag_name} does not use the ${tag} tag format.`)
    }
    return { action: 'retarget', tag, reason: `Rebuilding draft ${tag}.` }
  }

  throw new Error(`Unknown mode: ${mode}`)
}

/**
 * アップロード直前に Release の状態を確かめ、公開時に Latest にするかを返す。
 * - draft モード（push / dispatch）: 今回のコミットを対象にした Draft のままであること
 *   （手での公開や、別の実行による付け替え・公開の後に古い成果物を上書きしないため）
 * - event モード（手動の release: published）: 公開済みであること
 */
export function verifyUpload({ mode, tag, sha, releases }) {
  const matches = releases.filter((release) => release.tag_name === tag)
  if (matches.length !== 1) {
    throw new Error(`Expected exactly one release for ${tag}, found ${matches.length}.`)
  }
  const release = matches[0]

  if (mode === 'event') {
    if (release.draft) throw new Error(`Release ${tag} is still a draft.`)
    // 前の版のパッケージは v{version} のタグの Release から取るため、旧形式のタグには成果物を上げない
    if (!/^v\d/.test(tag)) throw new Error(`Release ${tag} does not use the v{version} tag format.`)
    return { publish: false, latest: false }
  }

  if (!release.draft) {
    throw new Error(`Release ${tag} is no longer a draft; refusing to overwrite its assets.`)
  }
  if (release.target_commitish !== sha) {
    throw new Error(
      `Draft ${tag} targets ${release.target_commitish}, not ${sha}; a newer run owns it.`
    )
  }
  const newestPublished = latestPublished(releases, tag)
  const version = tagVersion(tag)
  return {
    publish: true,
    latest: !newestPublished || compareVersions(version, newestPublished.version) > 0
  }
}

/** prepare-release.yml でリリース PR を作ってよいかを確かめる。 */
export function verifyPrepare({
  currentVersion,
  nextVersion,
  branch,
  releases,
  openReleasePrs,
  branchExists
}) {
  const current = findReleases(releases, currentVersion)
  if (!current.some((release) => !release.draft)) {
    throw new Error(
      `The current version ${currentVersion} has not been published yet. ` +
        'Finish or delete that release first.'
    )
  }
  if (findReleases(releases, nextVersion).length > 0) {
    throw new Error(`A release for ${nextVersion} already exists.`)
  }
  requireNewerThanPublished(nextVersion, releases)
  if (openReleasePrs.length > 0) {
    throw new Error(
      `Another release pull request is open: ${openReleasePrs.map((pr) => pr.url).join(', ')}`
    )
  }
  if (branchExists) {
    throw new Error(`Branch ${branch} already exists. Delete it and try again.`)
  }
}

/** `git/matching-refs/heads/<branch>` の結果（前方一致）から、そのブランチがあるかを判定する。 */
export function branchExistsIn(refs, branch) {
  return refs.some((ref) => ref.ref === `refs/heads/${branch}`)
}

/** Release に成果物を載せる OS。 */
export const PLATFORMS = ['windows', 'macos']

/** Velopack の packId（vpk pack --packId）。アプリの更新の確認もこの名前で探す。 */
export const PACK_ID = 'tell'

/** OS ごとの Velopack のチャンネル。アプリ（velopack クレート）の既定のチャンネルと同じにする。 */
export const CHANNELS = { windows: 'win', macos: 'osx' }

/** Velopack の更新情報のうち、Release に置くパッケージの種類（assets.{channel}.json の Type）。 */
const PACKAGE_TYPES = ['Installer', 'Portable', 'Full', 'Delta']

/**
 * Release に載せる成果物のファイル名。ワークフロー側の唯一の定義元で、vpk が実際に作った
 * ファイル（assets.{channel}.json）との一致は、アップロードの前に verifyBuiltAssets で確かめる。
 * - installer / portable: 手で入れるためのもの（Setup.pkg / Setup.exe とポータブル版）
 * - full / delta: アプリ内アップデートで取るパッケージ。delta は前の版から差分を作ったときだけ
 * - updateInfo: 更新情報（releases.{channel}.json）。参照先のパッケージより後にアップロードする
 * Windows の既定のチャンネル（win）では、vpk は nupkg の名前にチャンネルを入れない（#211 で確かめた）。
 */
export function releaseAssets(platform, version, { delta = false } = {}) {
  if (!parseVersion(version)) throw new Error(`Invalid version: ${version}`)
  const channel = CHANNELS[platform]
  if (!channel) throw new Error(`Unknown platform: ${platform}`)
  const installer = `${PACK_ID}-${channel}-Setup.${platform === 'windows' ? 'exe' : 'pkg'}`
  const portable = `${PACK_ID}-${channel}-Portable.zip`
  const prefix =
    platform === 'windows' ? `${PACK_ID}-${version}` : `${PACK_ID}-${version}-${channel}`
  const full = `${prefix}-full.nupkg`
  const deltaName = delta ? `${prefix}-delta.nupkg` : null
  return {
    channel,
    installer,
    portable,
    full,
    delta: deltaName,
    binaries: [installer, portable, full, ...(deltaName ? [deltaName] : [])],
    updateInfo: `releases.${channel}.json`,
    buildInfo: `assets.${channel}.json`
  }
}

/**
 * 差分を作る OS の一覧（ワークフローの出力。空白区切り）を読む。知らない OS は受け付けない。
 */
export function parseDeltaPlatforms(text) {
  const platforms = (text ?? '').split(/\s+/).filter(Boolean)
  for (const platform of platforms) {
    if (!PLATFORMS.includes(platform)) throw new Error(`Unknown platform: ${platform}`)
  }
  return platforms
}

/** OS ごとの成果物。deltaPlatforms に入っている OS だけ差分を含める。 */
export function platformAssets(version, deltaPlatforms = []) {
  return PLATFORMS.map((platform) => ({
    platform,
    ...releaseAssets(platform, version, { delta: deltaPlatforms.includes(platform) })
  }))
}

/**
 * 差分の更新を作るために、前の版のパッケージを取ってくる Release を決める。
 * 公開済みで今回より古い版のうち最大のもの。その Release に更新情報（releases.{channel}.json）が
 * ある OS だけ差分を作る（Electron 版の Release には無い）。
 * 戻り値: { tag: string | null, deltaPlatforms: string[] }
 */
export function packageBase(releases, version) {
  if (!parseVersion(version)) throw new Error(`Invalid version: ${version}`)
  let base = null
  for (const release of releases) {
    const releaseVersion = tagVersion(release.tag_name)
    if (release.draft || !releaseVersion || compareVersions(releaseVersion, version) >= 0) continue
    if (!base || compareVersions(releaseVersion, tagVersion(base.tag_name)) > 0) base = release
  }
  if (!base) return { tag: null, deltaPlatforms: [] }
  const names = (base.assets ?? []).map((asset) => asset.name)
  return {
    tag: base.tag_name,
    deltaPlatforms: PLATFORMS.filter((platform) =>
      names.includes(`releases.${CHANNELS[platform]}.json`)
    )
  }
}

/**
 * vpk が作ったファイルの一覧（assets.{channel}.json）が、releaseAssets の名前と同じかを確かめる。
 * 名前の規則が vpk の版で変わったときや、差分ができなかったときに、アップロードの前に止める。
 */
export function verifyBuiltAssets(builtAssets, assets) {
  if (!Array.isArray(builtAssets)) throw new Error(`${assets.buildInfo} is not a list.`)
  const built = builtAssets
    .filter((asset) => PACKAGE_TYPES.includes(asset.Type))
    .map((asset) => asset.RelativeFileName)
    .sort()
  const expected = [...assets.binaries].sort()
  if (built.join('\n') !== expected.join('\n')) {
    throw new Error(
      `vpk built [${built.join(', ')}], but the release expects [${expected.join(', ')}].`
    )
  }
}

/**
 * 更新情報（releases.{channel}.json）が、今回のパッケージを正しく指しているかを確かめる。
 * - 今回の版の項目は、完全なパッケージ（と、差分を作ったときは差分）だけで、名前が releaseAssets と同じ
 * - 今回の版の項目が指すファイルがあり、サイズとハッシュ（SHA1 と、あれば SHA256）が実物と同じ
 * - 今回より新しい版の項目が無く、packId がすべて同じ
 * 前の版の項目（vpk download で取ってきた分）は前の Release にあるので、ファイルは確かめない。
 * actualFiles: ファイル名 → { sha1, sha256, size }（存在するファイルだけ。ハッシュは 16 進）
 */
export function verifyUpdateInfo(feed, { version, assets, actualFiles }) {
  if (!feed || !Array.isArray(feed.Assets)) {
    throw new Error(`${assets.updateInfo} has no Assets list.`)
  }
  for (const entry of feed.Assets) {
    if (entry.PackageId !== PACK_ID) {
      throw new Error(`${assets.updateInfo} has a package of ${entry.PackageId}, not ${PACK_ID}.`)
    }
    if (!parseVersion(entry.Version)) {
      throw new Error(`${assets.updateInfo} has an invalid version: ${entry.Version}`)
    }
    if (compareVersions(entry.Version, version) > 0) {
      throw new Error(`${assets.updateInfo} has ${entry.Version}, newer than ${version}.`)
    }
  }

  const current = feed.Assets.filter((entry) => entry.Version === version)
  const expected = [
    { Type: 'Full', FileName: assets.full },
    ...(assets.delta ? [{ Type: 'Delta', FileName: assets.delta }] : [])
  ]
  const describe = (entries) =>
    entries
      .map(({ Type, FileName }) => `${Type} ${FileName}`)
      .sort()
      .join(', ')
  if (describe(current) !== describe(expected)) {
    throw new Error(
      `${assets.updateInfo} lists [${describe(current)}] for ${version}, ` +
        `but the release expects [${describe(expected)}].`
    )
  }

  for (const entry of current) {
    const actual = actualFiles[entry.FileName]
    if (!actual) throw new Error(`Update info refers to a missing file: ${entry.FileName}`)
    const sameHash = (expectedHash, actualHash) =>
      typeof expectedHash === 'string' && expectedHash.toLowerCase() === actualHash.toLowerCase()
    if (
      Number(entry.Size) !== actual.size ||
      !sameHash(entry.SHA1, actual.sha1) ||
      (entry.SHA256 && !sameHash(entry.SHA256, actual.sha256))
    ) {
      throw new Error(`Update info does not match the contents of ${entry.FileName}.`)
    }
  }
}

/** 1 つの OS の成果物のファイル名を、本体 → 更新情報ファイルの順に並べる。 */
export function assetNames(assets) {
  return [...assets.binaries, assets.updateInfo]
}

/**
 * 全 OS の成果物を、アップロードする順（全 OS の本体 → 全 OS の更新情報ファイル）に並べる。
 * 更新情報ファイルが、参照先のパッケージより先に公開済み Release に現れないようにするため。
 */
export function uploadOrder(version, deltaPlatforms = []) {
  const all = platformAssets(version, deltaPlatforms)
  return [
    ...all.flatMap(({ platform, binaries }) =>
      binaries.map((name) => ({ platform, name, updateInfo: false }))
    ),
    ...all.map(({ platform, updateInfo }) => ({ platform, name: updateInfo, updateInfo: true }))
  ]
}

/**
 * アップロード前に Release から削除するアセット。
 * - 更新情報ファイルは常に削除し、本体を上げ終えてから最後に上げ直す（再実行で中身が
 *   食い違う時間を作らないため）
 * - draft モードでは、今回の一覧に無い古いアセット（前の実行やファイル名変更の名残）も消す
 */
export function assetsToDelete({ mode, existing, expected, updateInfo }) {
  return existing.filter(
    (name) => updateInfo.includes(name) || (mode !== 'event' && !expected.includes(name))
  )
}
