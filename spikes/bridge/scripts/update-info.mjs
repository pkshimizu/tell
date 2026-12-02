// Electron 版（electron-updater）が読む更新情報（latest-mac.yml / latest.yml）を作る（#226 の試作）。
// ブリッジの検証（#209）で、Electron 版のアプリ内アップデートに Rust 版を指させるために使う。
// 本番のコードではない。#223 で spikes/ ごと消す。依存パッケージは使わない。
//
//   node spikes/bridge/scripts/update-info.mjs <mac|win> <version> <file> [outDir]
//
//   mac: <file> は .app を入れた ZIP。latest-mac.yml を作る
//   win: <file> はインストーラー（.exe）。latest.yml を作る
//   outDir を省くと <file> と同じフォルダに書く。RELEASE_DATE（ISO 8601）で releaseDate を指定できる

import { createHash } from 'node:crypto'
import { createReadStream, statSync, writeFileSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import { pathToFileURL } from 'node:url'

/** OS ごとの更新情報のファイル名と、指す先のファイルの拡張子。electron-updater の決まりに合わせる。 */
export const PLATFORMS = {
  mac: { updateInfo: 'latest-mac.yml', extension: '.zip' },
  win: { updateInfo: 'latest.yml', extension: '.exe' }
}

const VERSION_PATTERN = /^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/
// YAML に引用なしで書けて、URL の相対パスとしてもそのまま使えるファイル名だけを受け付ける。
const FILE_NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]*$/
const SHA512_BASE64_PATTERN = /^[A-Za-z0-9+/]{86}==$/

function platformOf(platform) {
  const value = PLATFORMS[platform]
  if (!value) throw new Error(`Unknown platform: ${platform} (mac or win)`)
  return value
}

/** 更新情報のファイル名（mac: latest-mac.yml、win: latest.yml）。 */
export function updateInfoFileName(platform) {
  return platformOf(platform).updateInfo
}

/**
 * 更新情報の中身を作る。files は { name, sha512（base64）, size } の配列で、先頭が path になる。
 * electron-updater は mac では files の中の .zip を、win では path（と files の先頭）を取りに行く。
 */
export function buildUpdateInfo({ platform, version, files, releaseDate }) {
  const { extension } = platformOf(platform)
  if (!VERSION_PATTERN.test(version ?? '')) {
    throw new Error(`Invalid version: ${version} (expected x.y.z or x.y.z-pre)`)
  }
  if (!Array.isArray(files) || files.length === 0) {
    throw new Error('At least one file is required.')
  }
  const names = new Set()
  for (const file of files) {
    if (!FILE_NAME_PATTERN.test(file.name ?? '')) throw new Error(`Invalid file name: ${file.name}`)
    if (names.has(file.name)) throw new Error(`Duplicate file: ${file.name}`)
    names.add(file.name)
    if (!SHA512_BASE64_PATTERN.test(file.sha512 ?? '')) {
      throw new Error(`Invalid sha512 for ${file.name} (expected base64 of 64 bytes)`)
    }
    if (!Number.isSafeInteger(file.size) || file.size <= 0) {
      throw new Error(`Invalid size for ${file.name}: ${file.size}`)
    }
  }
  const main = files[0]
  if (!main.name.toLowerCase().endsWith(extension)) {
    throw new Error(`The first file for ${platform} must be a ${extension} file: ${main.name}`)
  }
  const date = releaseDate ?? new Date()
  if (!(date instanceof Date) || Number.isNaN(date.getTime())) {
    throw new Error(`Invalid release date: ${releaseDate}`)
  }
  return {
    version,
    files: files.map(({ name, sha512, size }) => ({ url: name, sha512, size })),
    path: main.name,
    sha512: main.sha512,
    releaseDate: date.toISOString()
  }
}

/** electron-builder が書くのと同じ形の YAML にする。 */
export function formatUpdateInfo(info) {
  const lines = [`version: ${info.version}`, 'files:']
  for (const file of info.files) {
    lines.push(`  - url: ${file.url}`, `    sha512: ${file.sha512}`, `    size: ${file.size}`)
  }
  lines.push(`path: ${info.path}`, `sha512: ${info.sha512}`, `releaseDate: '${info.releaseDate}'`)
  return `${lines.join('\n')}\n`
}

/** ファイルの sha512（base64）と大きさ。electron-updater が確かめるのと同じ値。 */
export async function hashFile(path) {
  const hash = createHash('sha512')
  for await (const chunk of createReadStream(path)) hash.update(chunk)
  return { sha512: hash.digest('base64'), size: statSync(path).size }
}

/** ファイルから更新情報を作って書く。書いたパスを返す。 */
export async function writeUpdateInfo({ platform, version, file, outDir, releaseDate }) {
  const { sha512, size } = await hashFile(file)
  const info = buildUpdateInfo({
    platform,
    version,
    files: [{ name: basename(file), sha512, size }],
    releaseDate
  })
  const output = join(outDir ?? dirname(file), updateInfoFileName(platform))
  writeFileSync(output, formatUpdateInfo(info))
  return output
}

async function main(argv, env) {
  const [platform, version, file, outDir] = argv
  if (!platform || !version || !file) {
    throw new Error('Usage: node update-info.mjs <mac|win> <version> <file> [outDir]')
  }
  const releaseDate = env.RELEASE_DATE ? new Date(env.RELEASE_DATE) : undefined
  const output = await writeUpdateInfo({ platform, version, file, outDir, releaseDate })
  console.log(output)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2), process.env).catch((error) => {
    console.error(`::error::${error.message}`)
    process.exit(1)
  })
}
