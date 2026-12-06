// release.yml の構成を確かめる（docs/rules/ci-workflow.md の決まりと、Mac App Store のジョブ。#183）。
// YAML の全体は解釈せず、ジョブ（2 字下げのキー）とステップ（`- name:`）の単位で文字列を見る。
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const workflow = readFileSync(new URL('../workflows/release.yml', import.meta.url), 'utf8')

/** `jobs:` の下の各ジョブの本文（ジョブ名 → 本文）。 */
function parseJobs(text) {
  const body = text.slice(text.indexOf('\njobs:\n') + '\njobs:\n'.length)
  const jobs = new Map()
  let name = null
  let lines = []
  for (const line of body.split('\n')) {
    const match = /^ {2}([a-z0-9-]+):$/.exec(line)
    if (match) {
      if (name) jobs.set(name, lines.join('\n'))
      name = match[1]
      lines = []
    } else if (name) {
      lines.push(line)
    }
  }
  if (name) jobs.set(name, lines.join('\n'))
  return jobs
}

/** ジョブの本文を、ステップの名前の一覧にする（出てくる順）。 */
function stepNames(job) {
  return [...job.matchAll(/^ {6}- name: (.+)$/gm)].map((match) => match[1])
}

/** ジョブの本文から、名前のステップの本文を取り出す。 */
function step(job, name) {
  const steps = job.split(/^(?= {6}- )/m)
  return steps.find((text) => text.startsWith(`      - name: ${name}\n`))
}

/** `needs:` の値（1 つか配列）。 */
function needs(job) {
  const value = /^ {4}needs: (.+)$/m.exec(job)?.[1] ?? ''
  return value
    .replace(/^\[|\]$/g, '')
    .split(',')
    .map((item) => item.trim())
    .filter(Boolean)
}

/** `run:` に書いたシェルの本文（複数行・1 行の両方）。 */
function runScripts(text) {
  const scripts = []
  const lines = text.split('\n')
  for (let i = 0; i < lines.length; i++) {
    const match = /^(\s*)(?:- )?run: ?(.*)$/.exec(lines[i])
    if (!match) continue
    const indent = match[1].length
    if (match[2] !== '|') {
      scripts.push(match[2])
      continue
    }
    const body = []
    for (i += 1; i < lines.length; i++) {
      const line = lines[i]
      if (line.trim() !== '' && line.length - line.trimStart().length <= indent) {
        i -= 1
        break
      }
      body.push(line)
    }
    scripts.push(body.join('\n'))
  }
  return scripts
}

const jobs = parseJobs(workflow)

describe('release.yml の決まり（docs/rules/ci-workflow.md）', () => {
  it('run: に ${{ }} を直接書かない', () => {
    const scripts = runScripts(workflow)
    expect(scripts.length).toBeGreaterThan(0)
    for (const script of scripts) {
      expect(script).not.toContain('${{')
    }
  })

  it('書き込みの権限は Release に書き込むジョブにだけ付ける', () => {
    expect(/^permissions:\n {2}contents: read$/m.test(workflow)).toBe(true)
    const writers = [...jobs].filter(([, job]) => /: write$/m.test(job)).map(([name]) => name)
    expect(writers.sort()).toEqual(['create-release', 'upload-release'])
  })

  it('checkout はすべて persist-credentials: false にする', () => {
    for (const [name, job] of jobs) {
      const checkouts = job
        .split(/^(?= {6}- )/m)
        .filter((text) => text.includes('uses: actions/checkout@'))
      for (const checkout of checkouts) {
        expect({ name, persist: /persist-credentials: false/.test(checkout) }).toEqual({
          name,
          persist: true
        })
      }
    }
  })
})

describe('Mac App Store のジョブ（#183）', () => {
  const build = jobs.get('build-mas')
  const pkg = jobs.get('package-mas')

  it('build-mas は版の確認のあとに動き、Secrets を受け取らない', () => {
    expect(build).toBeDefined()
    expect(needs(build)).toEqual(['check-version'])
    expect(build).toContain('runs-on: macos-latest')
    expect(build).not.toContain('secrets.')
    expect(build).toContain('STAGE: app')
  })

  it('package-mas は cargo build を実行せず、build-mas の .app を署名する', () => {
    expect(pkg).toBeDefined()
    expect(needs(pkg)).toContain('build-mas')
    expect(pkg).toContain('runs-on: macos-latest')
    expect(runScripts(pkg).join('\n')).not.toMatch(/\bcargo\b/)
    expect(pkg).toContain('STAGE: sign')
  })

  it('検証してから artifact に置き、最後に App Store Connect に上げる（dry_run では上げない）', () => {
    const names = stepNames(pkg)
    const order = [
      'Package',
      'Verify package',
      'Upload Mac App Store artifact',
      'Upload to App Store Connect'
    ]
    const indexes = order.map((name) => names.indexOf(name))
    expect(indexes.every((index) => index >= 0)).toBe(true)
    expect([...indexes].sort((a, b) => a - b)).toEqual(indexes)
    expect(pkg).toContain("UPLOAD: ${{ needs.create-release.outputs.mode != 'dry-run' }}")
    expect(step(pkg, 'Upload to App Store Connect')).toContain("if: env.UPLOAD == 'true'")
  })

  it('Secrets は要るステップにだけ渡す', () => {
    for (const name of stepNames(pkg)) {
      const text = step(pkg, name)
      const secrets = [...text.matchAll(/secrets\.([A-Z_]+)/g)].map((match) => match[1])
      if (name === 'Validate Mac App Store secrets') continue
      if (name === 'Prepare signing') {
        expect(secrets.sort()).toEqual([
          'MAS_CSC_KEY_PASSWORD',
          'MAS_CSC_LINK',
          'MAS_PROVISIONING_PROFILE'
        ])
      } else if (name === 'Upload to App Store Connect') {
        expect(secrets.sort()).toEqual([
          'ASC_API_ISSUER_ID',
          'ASC_API_KEY',
          'ASC_API_KEY_ID',
          'ASC_APP_APPLE_ID'
        ])
      } else {
        expect({ name, secrets }).toEqual({ name, secrets: [] })
      }
    }
  })

  it('.pkg は artifact（macos-mas-build）にだけ置き、無いときは失敗させる', () => {
    const upload = step(pkg, 'Upload Mac App Store artifact')
    expect(upload).toContain('name: macos-mas-build')
    expect(upload).toContain('if-no-files-found: error')
  })

  it('GitHub Release に書き込むジョブは Mac App Store のジョブを待たず、その成果物も扱わない', () => {
    for (const name of ['create-release', 'upload-release']) {
      const job = jobs.get(name)
      expect(needs(job)).not.toContain('build-mas')
      expect(needs(job)).not.toContain('package-mas')
      expect(job).not.toContain('macos-mas')
    }
  })
})
