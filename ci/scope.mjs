import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

const platforms = {
  core: 'ubuntu-24.04',
  windows: 'windows-2025',
  android: 'ubuntu-24.04',
  ios: 'macos-26-intel',
  ios_device: 'macos-26-intel'
}
const names = Object.keys(platforms)
const sha = /^[a-f0-9]{40}$/

export function classify(raw) {
  const fields = raw.split('\0')
  const files = []
  if (fields.pop() !== '') return names
  for (let i = 0; i < fields.length;) {
    const status = fields[i++]
    if (!/^(?:[AMDT]|[RC]\d{1,3})$/.test(status)) return names
    const count = /^[RC]/.test(status) ? 2 : 1
    for (let k = 0; k < count; k++) {
      const file = fields[i++]
      if (!file || /[\r\n\\]/.test(file) || file.includes('..')) return names
      files.push(file)
    }
  }
  if (!files.length) return names
  const required = new Set()
  for (const file of files) {
    if (/^(?:README\.md|AGENTS\.md|\.github\/pull_request_template\.md|docs\/.+\.md|docs\/icons\/[^/]+\.(png|svg))$/.test(file)) continue
    if (/^(packaging\/windows\/|scripts\/(?:package|build-crypto|test-install)-windows\.ps1$)/.test(file)) {
      required.add('windows')
    } else if (/^scripts\/(?:package-android\.ps1|build-crypto-android\.(?:ps1|sh)|install-ndk-android\.sh)$/.test(file)) {
      required.add('android')
    } else if (file.startsWith('ios/')) {
      required.add('ios')
      required.add('ios_device')
    } else {
      return names
    }
  }
  return [...required].sort()
}

function validScope(checks) {
  return Array.isArray(checks) && checks.every(id => names.includes(id)) &&
    checks.includes('ios') === checks.includes('ios_device')
}

export function accept(run, jobs, context) {
  const { repo, head, base, key, checks, time, current } = context
  const age = time - Date.parse(run.created_at)
  if (!validScope(checks) || !checks.length || !Number.isSafeInteger(run.id) || run.id >= current ||
      run.status !== 'completed' || run.conclusion !== 'success' || run.event !== 'pull_request' ||
      run.path !== '.github/workflows/verify.yml' || run.head_sha !== head ||
      run.head_repository?.full_name !== repo || run.repository?.full_name !== repo ||
      !run.pull_requests?.some(pr => pr.base?.sha === base && pr.head?.sha === head) ||
      !Number.isFinite(age) || age < 0 || age > 6 * 3600000) return false
  return [...checks, 'gate'].every(name => {
    const expected = name === 'gate' ? 'Verification' : name + ' / ' + key
    const matching = jobs.filter(j => j.name === expected)
    return matching.length === 1 && matching.every(j => j.run_id === run.id &&
      j.run_attempt === run.run_attempt && j.head_sha === head &&
      j.status === 'completed' && j.conclusion === 'success' &&
      j.labels?.includes(platforms[name] ?? platforms.core))
  })
}

export function passes(required, previous, results) {
  if (!validScope(required)) return false
  if (previous && (!/^[1-9][0-9]+$/.test(previous) || !required.length)) return false
  return names.every(id => results[id] === (required.includes(id) && !previous ? 'success' : 'skipped'))
}

async function previousRun(context) {
  if (!context.checks.length || process.env.SAME_REPO !== 'true' ||
      process.env.GITHUB_RUN_ATTEMPT !== '1') return ''
  async function get(route) {
    const url = 'https://api.github.com/repos/' + context.repo + '/actions/' + route
    const response = await fetch(url, {
      headers: { Accept: 'application/vnd.github+json' },
      redirect: 'error', signal: AbortSignal.timeout(6000)
    })
    if (!response.ok) throw new Error('Evidence unavailable')
    return response.json()
  }
  try {
    const runs = await get('workflows/verify.yml/runs?event=pull_request&per_page=8&head_sha=' + context.head)
    for (const run of runs.workflow_runs) {
      if (!Number.isSafeInteger(run.id) || run.id >= context.current || run.conclusion !== 'success') continue
      const jobs = await get('runs/' + run.id + '/jobs?filter=latest&per_page=40')
      if (jobs.total_count === jobs.jobs.length && accept(run, jobs.jobs, context)) return String(run.id)
    }
  } catch {
    console.log('No reliable prior result. Running all required checks.')
  }
  return ''
}

function selection(checks) {
  if (checks.length === 0) return 'Documentation or icon previews only'
  if (checks.length === names.length) return 'Shared code, build policy or unrecognized changes'
  return 'Platform packaging changes'
}

function plan(base, head) {
  if (!sha.test(base) || !sha.test(head)) throw new Error('Missing revisions')
  const git = args => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  if (git(['rev-parse', 'HEAD']).trim() !== head) throw new Error('Wrong checkout')
  const raw = git(['diff', '--find-renames', '--name-status', '-z', base + '...' + head, '--'])
  const checks = classify(raw)
  const key = createHash('sha256').update(JSON.stringify([base,head,platforms,checks])).digest('hex')
  return { repo: process.env.GITHUB_REPOSITORY, head, base, key, checks,
    time: Date.now(), current: Number(process.env.GITHUB_RUN_ID) }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv[2] === 'gate') {
    const { REQUIRED, PRIOR, RESULTS, DECISION } = process.env
    if (DECISION !== 'success' || !passes(JSON.parse(REQUIRED), PRIOR, JSON.parse(RESULTS))) {
      throw new Error('Verification is incomplete')
    }
    console.log('Required checks passed.')
  } else {
    const started = performance.now()
    const context = plan(process.argv[2], process.argv[3])
    const prior = await previousRun(context)
    const description = [
      'Checked ' + context.head + ' against ' + context.base,
      selection(context.checks),
      'Required checks ' + (context.checks.join(', ') || 'documentation and privacy'),
      'Selection took ' + Math.round(performance.now() - started) + ' ms',
      prior ? 'Reused run ' + prior : 'No reused builds'
    ]
    console.log(description.join('\n'))
    if (process.env.GITHUB_OUTPUT) {
      const output = { key: context.key, required: JSON.stringify(context.checks), prior }
      for (const id of names) output[id] = String(context.checks.includes(id) && !prior)
      for (const [id, value] of Object.entries(output)) appendFileSync(process.env.GITHUB_OUTPUT, id + '=' + value + '\n')
      appendFileSync(process.env.GITHUB_STEP_SUMMARY, description.join('\n\n') + '\n')
    }
  }
}
