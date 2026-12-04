// release-state.mjs の判定をワークフローから呼ぶための CLI。依存パッケージは使わない。
// 対象の OS とディレクトリは引数、実行時の文脈（VERSION・MODE など）と入力ファイルは環境変数で
// 受け取る。結果は標準出力と $GITHUB_OUTPUT に書き、失敗したら ::error:: を標準エラーに出して
// 終了コード 1 で終わる（標準出力を $(...) で受ける呼び出し側でもエラーがログに残るように）。
//
//   node .github/scripts/release-cli.mjs <command> [args...]
//
//   resolve                         MODE, VERSION, PREVIOUS_VERSION, RELEASES_FILE
//   base                            VERSION, REPO, RELEASES_FILE  差分の元にする Release
//                                   （base_tag, delta_platforms, <platform>_base_url）
//   verify-upload                   MODE, TAG, SHA, RELEASES_FILE
//   verify-prepare                  CURRENT_VERSION, VERSION, BRANCH, RELEASES_FILE,
//                                   OPEN_PRS_FILE, BRANCH_REFS_FILE
//   assets <platform>               VERSION, DELTA_PLATFORMS ファイル名を 1 行ずつ出す（vpk の assets.*.json を含む）
//   verify-update-info <platform> <dir>  VERSION, DELTA_PLATFORMS  成果物と releases.*.json を照合する
//   upload-list <root> <kind>       VERSION, DELTA_PLATFORMS アップロードするパスを順に出す
//                                   （kind: binaries = パッケージ、update-info = 更新情報ファイル）
//   assets-to-delete                MODE, VERSION, DELTA_PLATFORMS, EXISTING_FILE
//
// DELTA_PLATFORMS は差分を作った OS の空白区切りの一覧（base の delta_platforms）。

import { createHash } from 'node:crypto'
import { appendFileSync, createReadStream, existsSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import {
  PLATFORMS,
  assetNames,
  assetsToDelete,
  branchExistsIn,
  flattenPages,
  latestPublished,
  packageBase,
  parseDeltaPlatforms,
  platformAssets,
  releaseAssets,
  resolveRelease,
  uploadOrder,
  verifyBuiltAssets,
  verifyPrepare,
  verifyUpdateInfo,
  verifyUpload
} from './release-state.mjs'

function readJson(path) {
  // vpk は JSON の先頭に BOM を付けることがあるので外して読む
  return JSON.parse(readFileSync(path, 'utf8').replace(/^\uFEFF/, ''))
}

function readReleases(env) {
  return flattenPages(readJson(env.RELEASES_FILE))
}

function writeOutputs(env, outputs) {
  const lines = Object.entries(outputs).map(([key, value]) => `${key}=${value}`)
  for (const line of lines) console.log(line)
  if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, `${lines.join('\n')}\n`)
}

/** ファイルの SHA1 と SHA256（16 進）を求める。 */
function hashes(path) {
  return new Promise((resolve, reject) => {
    const sha1 = createHash('sha1')
    const sha256 = createHash('sha256')
    createReadStream(path)
      .on('data', (chunk) => {
        sha1.update(chunk)
        sha256.update(chunk)
      })
      .on('end', () => resolve({ sha1: sha1.digest('hex'), sha256: sha256.digest('hex') }))
      .on('error', reject)
  })
}

function requireFile(path) {
  if (!existsSync(path)) throw new Error(`Missing release asset: ${path}`)
}

function deltaPlatforms(env) {
  return parseDeltaPlatforms(env.DELTA_PLATFORMS)
}

function assetsOf(platform, env) {
  return releaseAssets(platform, env.VERSION, { delta: deltaPlatforms(env).includes(platform) })
}

/**
 * 1 つの OS の成果物がそろい、vpk が作ったファイルが期待どおりで、更新情報が実際のファイルを
 * 指していることを確かめる。
 */
async function verifyPlatformAssets(platform, dir, env) {
  const assets = assetsOf(platform, env)
  for (const name of [...assetNames(assets), assets.buildInfo]) requireFile(join(dir, name))
  verifyBuiltAssets(readJson(join(dir, assets.buildInfo)), assets)

  const feed = readJson(join(dir, assets.updateInfo))
  const actualFiles = {}
  for (const name of assets.binaries) {
    const path = join(dir, name)
    actualFiles[name] = { ...(await hashes(path)), size: statSync(path).size }
  }
  verifyUpdateInfo(feed, { version: env.VERSION, assets, actualFiles })
  console.log(`Verified ${join(dir, assets.updateInfo)}`)
}

async function main(argv, env) {
  const [command, ...args] = argv

  if (command === 'resolve') {
    const releases = readReleases(env)
    const result = resolveRelease({
      mode: env.MODE,
      version: env.VERSION,
      previousVersion: env.PREVIOUS_VERSION || null,
      releases
    })
    console.log(result.reason)
    writeOutputs(env, {
      action: result.action,
      tag: result.tag,
      build: result.action !== 'skip',
      previous_tag: latestPublished(releases)?.tag ?? ''
    })
  } else if (command === 'base') {
    const base = packageBase(readReleases(env), env.VERSION)
    console.log(
      base.tag
        ? `Delta packages are built from ${base.tag} for: ${base.deltaPlatforms.join(' ') || '(none)'}`
        : 'There is no published release to build delta packages from.'
    )
    // 差分を作る OS には、前の版のパッケージを取ってくる URL（vpk download http --url）を出す
    const baseUrls = Object.fromEntries(
      PLATFORMS.map((platform) => [
        `${platform}_base_url`,
        base.deltaPlatforms.includes(platform)
          ? `https://github.com/${env.REPO}/releases/download/${encodeURIComponent(base.tag)}`
          : ''
      ])
    )
    writeOutputs(env, {
      base_tag: base.tag ?? '',
      delta_platforms: base.deltaPlatforms.join(' '),
      ...baseUrls
    })
  } else if (command === 'verify-upload') {
    const result = verifyUpload({
      mode: env.MODE,
      tag: env.TAG,
      sha: env.SHA,
      releases: readReleases(env)
    })
    writeOutputs(env, { publish: result.publish, latest: result.latest })
  } else if (command === 'verify-prepare') {
    const releases = readReleases(env)
    verifyPrepare({
      currentVersion: env.CURRENT_VERSION,
      nextVersion: env.VERSION,
      branch: env.BRANCH,
      releases,
      openReleasePrs: readJson(env.OPEN_PRS_FILE),
      branchExists: branchExistsIn(readJson(env.BRANCH_REFS_FILE), env.BRANCH)
    })
    writeOutputs(env, { previous_tag: latestPublished(releases)?.tag ?? '' })
  } else if (command === 'assets') {
    // 指定 OS の成果物のファイル名を、本体 → 更新情報ファイル → vpk のファイル一覧の順に 1 行ずつ出す。
    // vpk のファイル一覧（assets.*.json）は Release には上げないが、検証のために artifact に入れる
    const assets = assetsOf(args[0], env)
    for (const name of [...assetNames(assets), assets.buildInfo]) console.log(name)
  } else if (command === 'verify-update-info') {
    await verifyPlatformAssets(args[0], args[1], env)
  } else if (command === 'upload-list') {
    // 全 OS の成果物のパスを 1 行ずつ出す。binaries は本体、update-info は更新情報ファイル。
    // 本体をすべて上げてから更新情報ファイルを上げる。各 OS のファイルは <root>/<platform>/ からだけ取る。
    const [root, kind] = args
    if (kind !== 'binaries' && kind !== 'update-info') {
      throw new Error(`Unknown upload kind: ${kind} (binaries or update-info)`)
    }
    for (const { platform, name, updateInfo } of uploadOrder(env.VERSION, deltaPlatforms(env))) {
      if (updateInfo !== (kind === 'update-info')) continue
      const path = join(root, platform, name)
      requireFile(path)
      console.log(path)
    }
  } else if (command === 'assets-to-delete') {
    const all = platformAssets(env.VERSION, deltaPlatforms(env))
    const existing = readFileSync(env.EXISTING_FILE, 'utf8').split('\n').filter(Boolean)
    const names = assetsToDelete({
      mode: env.MODE,
      existing,
      expected: all.flatMap(assetNames),
      updateInfo: all.map(({ updateInfo }) => updateInfo)
    })
    for (const name of names) console.log(name)
  } else {
    throw new Error(`Unknown command: ${command}`)
  }
}

try {
  await main(process.argv.slice(2), process.env)
} catch (error) {
  console.error(`::error::${error.message}`)
  process.exit(1)
}
