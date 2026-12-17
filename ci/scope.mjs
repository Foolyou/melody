import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { appleResult, github, previousJobs, verifyJobs } from './evidence.mjs'

export const runners = {
  core: 'ubuntu-24.04',
  windows: 'windows-2025',
  windows_package: 'windows-2025',
  android_x86: 'ubuntu-24.04',
  android_arm: 'ubuntu-24.04',
  ios: 'macos-26-intel',
  ios_device: 'macos-26-intel'
}
export const names = Object.keys(runners)
const sha = /^[a-f0-9]{40}$/
const git = args => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })

function inputs(file) {
  if (!file || /[\r\n\\\uFFFD]/.test(file) || file.includes('..')) return names
  if (file === 'scripts/test-mobile.py' || file === 'ci/mobile.test.py') return []
  if (/^(?:README\.md|AGENTS\.md|\.github\/pull_request_template\.md|docs\/.+\.md|docs\/icons\/[^/]+\.(png|svg))$/.test(file)) return []
  if (/^(?:packaging\/windows\/|scripts\/package-windows\.ps1$|ci\/(?:package|install)-test\.ps1$)/.test(file)) return ['windows_package']
  if (file === 'scripts/build-crypto-windows.ps1') return ['windows', 'windows_package', 'android_x86', 'android_arm']
  if (file === 'scripts/test-windows.ps1') return ['windows']
  if (/^(?:packaging\/android\/|scripts\/(?:(?:package|check|test)-android\.ps1|build-crypto-android\.(?:ps1|sh)|install-ndk-android\.sh)$)/.test(file)) return ['android_x86','android_arm']
  if (file.startsWith('ios/MelodyUITests/')) return ['ios']
  if (file.startsWith('ios/')) return ['ios','ios_device']
  return names
}

const sharedWithoutSimulator = names.filter(id => id !== 'ios')
const mobile = ['Android','iPhone']
const ordinaryModules = new Set([
  ...['access','bus','bus/stream','camera','controls','delegation','desktop','desktop/tests',
    'lib','main','network','planning','resources','settings','workspace'].map(name => 'apps/melody/src/' + name + '.rs'),
  ...['codex','codex/policy','link','link/recheck','monitor','native','pipe','runner','station',
    'wire','wire/calls','wire/commands','wire/model','wire/tests','workstation','workstation/startup',
    'workstation/supervisor'].map(name => 'crates/engine/src/' + name + '.rs'),
  'crates/engine/examples/latency_peer.rs','crates/transport/src/net.rs','crates/transport/tests/network.rs'
])

function triggered(file) {
  if (/^ios\/Melody\/(?:InvitationCamera\.swift$|Assets\.xcassets\/|(?:en|zh-Hans)\.lproj\/InfoPlist\.strings$)/.test(file)) return ['ios_device']
  if (ordinaryModules.has(file) || /^crates\/(?:(?:cli|domain)\/(?:src|tests)|engine\/tests)\/[\w/-]+\.rs$/.test(file)) {
    return sharedWithoutSimulator
  }
  return inputs(file)
}

export function scope(raw) {
  const fields = raw.split('\0')
  const unknown = { checks:names, devices:mobile }
  if (fields.pop() !== '' || !fields.length) return unknown
  const checks = new Set()
  const devices = new Set()
  for (let i = 0; i < fields.length;) {
    const status = fields[i++]
    if (!/^(?:[AMDT]|[RC](?:0\d\d|100))$/.test(status)) return unknown
    const count = /^[RC]/.test(status) ? 2 : 1
    for (let k = 0; k < count; k++) {
      const file = fields[i++]
      if (!file || /[\r\n\\\uFFFD]/.test(file) || file.includes('..')) return unknown
      for (const id of triggered(file)) checks.add(id)
      if (file === 'scripts/test-mobile.py') for (const device of mobile) devices.add(device)
      if (/^ios\/(?:Melody\/|Melody\.xcodeproj\/|BuildScripts\/)/.test(file)) devices.add('iPhone')
      if (/^(?:packaging\/android\/|scripts\/package-android\.ps1$)/.test(file)) devices.add('Android')
      if (/^(?:apps\/melody\/|crates\/(?:domain|engine|security|transport)\/(?:src\/|Cargo\.toml$)|Cargo\.(?:toml|lock)$)/.test(file)) {
        for (const device of mobile) devices.add(device)
      }
    }
  }
  return { checks:names.filter(id => checks.has(id)), devices:mobile.filter(id => devices.has(id)) }
}

export function classify(raw) {
  return scope(raw).checks
}

export function inputKeys(tree, base, pr) {
  const hashes = new Map(names.map(id => [id, createHash('sha256').update(JSON.stringify([base,pr,id,runners[id]]))]))
  const rows = tree.split('\0')
  if (rows.pop() !== '') throw new Error('Incomplete tree')
  for (const row of rows) {
    const path = row.match(/^100(?:644|755) blob [0-9a-f]{40}\t(.+)$/)?.[1]
    if (!path || path.includes('\uFFFD')) throw new Error('Unrecognized tree entry')
    for (const id of inputs(path)) hashes.get(id).update(row + '\0')
  }
  return Object.fromEntries(names.map(id => [id,hashes.get(id).digest('hex')]))
}

export function plan(base, head, env = process.env) {
  if (!sha.test(base) || !sha.test(head) || git(['rev-parse', 'HEAD']).trim() !== head) throw new Error('Invalid revisions or checkout')
  const {checks,devices} = scope(git(['diff','--find-renames','--find-copies-harder','--name-status','-z',base + '...' + head,'--']))
  const draft = env.DRAFT === 'true'
  const seed = env.GITHUB_EVENT_NAME === 'push'
  const pr = Number(env.PR_NUMBER || 0)
  const before = sha.test(env.PREVIOUS_HEAD) ? env.PREVIOUS_HEAD : head + '^'
  let expectApple = false
  const required = checks.filter(id => seed ? id !== 'ios' : !draft || id === 'core')
  if (required.includes('ios') && env.GITHUB_HEAD_REF?.startsWith('codex/') && env.SAME_REPO === 'true') {
    try {
      const native = git(['diff','--name-status','-z',before,head,'--','ios/'])
      expectApple = Boolean(native) && classify(native).includes('ios')
    } catch {
      expectApple = true
    }
  }
  const keysFor = revision => inputKeys(git(['ls-tree','-rz','--full-tree',revision]),base,pr)
  return {
    expectApple, repo: env.GITHUB_REPOSITORY, branch: env.GITHUB_HEAD_REF, current: Number(env.GITHUB_RUN_ID),
    trusted: env.SAME_REPO === 'true' && env.GITHUB_EVENT_NAME === 'pull_request' && Number.isSafeInteger(pr) && pr > 0,
    attempt: Number(env.GITHUB_RUN_ATTEMPT), time: Date.now(), base, head, pr, draft, seed, checks,
    required, devices,
    keys: keysFor(head), runners,
    ancestorKeys(revision) {
      if (!sha.test(revision) || git(['merge-base',head,revision]).trim() !== revision) return {}
      return keysFor(revision)
    }
  }
}

export function passes(context, previous, results, apple) {
  const { required, trusted, seed } = context
  if (!previous || typeof previous !== 'object' || Array.isArray(previous) ||
      Object.keys(previous).some(id => !trusted || !required.includes(id)) ||
      !Array.isArray(required) || required.some(id => !names.includes(id))) return false
  const route = required.includes('ios') && !previous.ios && !seed
  if (results.apple !== (route ? 'success' : 'skipped') || (apple && (!route || !trusted))) return false
  return names.every(id => {
    const execute = required.includes(id) && !Object.hasOwn(previous,id) && !(id === 'ios' && apple)
    return results[id] === (execute ? 'success' : 'skipped')
  })
}

function output(key, value) {
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT,key + '=' + JSON.stringify(value) + '\n')
}

function summary(lines) {
  console.log(lines.join('\n'))
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY,lines.join('\n\n') + '\n')
}

async function decide(context) {
  const started = performance.now()
  const previous = await previousJobs(context, github)
  const { checks, required, head, base, keys, draft, seed, repo } = context
  const jobs = Object.fromEntries(names.map(id => [id,required.includes(id) && !previous[id]]))
  output('jobs',jobs)
  output('keys',keys)
  output('previous',previous)
  output('expect_apple',context.expectApple)
  output('check_ios',checks.includes('ios') || checks.includes('ios_device'))
  summary([
    (draft ? 'Draft feedback' : seed ? 'Dependency preparation' : 'Candidate') + ' ' + head + ' against ' + base,
    ...(!seed && checks.length ? ['PR scope ' + checks.join(', ')] : []),
    'Required checks ' + (required.join(', ') || 'scope and privacy'),
    ...(!seed && context.devices.length ? ['Local device review (not run by CI): ' + context.devices.join(', ') +
      '. Record the installed build and interactions separately. See docs/build.md.'] : []),
    'Selection took ' + Math.round(performance.now() - started) + ' ms',
    ...Object.entries(previous).map(([id,p]) =>
      'Reused [' + id + ' at ' + p.head + '](https://github.com/' + repo + '/actions/runs/' + p.run + '/job/' + p.job + ')' +
        (p.apple ? ' with Xcode Cloud check ' + p.apple : '') + ' until ' + p.expires)
  ])
}

export function jobTiming(jobs) {
  const rows = []
  for (const job of jobs) {
    const role = job.name.split(' / ')[0]
    if (![...names,'Scope and privacy','iPhone test provider'].includes(role) ||
        !job.runner_id || !job.completed_at || !job.steps?.length) continue
    const wait = Date.parse(job.started_at) - Date.parse(job.created_at)
    const elapsed = Date.parse(job.completed_at) - Date.parse(job.started_at)
    if (wait >= 0 && elapsed >= 0) rows.push('| ' + role + ' | ' + Math.round(wait / 1000) + ' | ' + Math.round(elapsed / 1000) + ' |')
  }
  return rows.length ? ['| Job | Queue (s) | Execution (s) |','|---|---:|---:|',...rows].join('\n') : ''
}

async function gate(context) {
  const needs = JSON.parse(process.env.NEEDS)
  if (needs.plan.result !== 'success') throw new Error('Missing plan')
  if (context.trusted || context.seed) {
    try {
      const data = await github(context.repo,'actions/runs/' + context.current + '/jobs?filter=latest&per_page=50')
      const table = jobTiming(data.jobs)
      if (table) summary([table])
    } catch {
      console.log('Job timings unavailable.')
    }
  }
  const results = Object.fromEntries(Object.entries(needs).map(([key,value]) => [key,value.result]))
  const previous = JSON.parse(needs.plan.outputs.previous)
  const apple = needs.apple.outputs.check || ''
  if (!passes(context,previous,results,apple)) throw new Error('Verification is incomplete')
  await verifyJobs(context,previous,github)
  if (apple && String((await appleResult(context,github))?.id) !== apple) throw new Error('Apple evidence changed')
  summary(['Required checks passed for ' + context.head,
    ...context.required.map(id => id + ' — ' + (previous[id] ? 'verified job ' + previous[id].job :
      id === 'ios' && apple ? 'Xcode Cloud check ' + apple : 'executed'))])
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv[2] === 'gate') await gate(plan(process.env.BASE_REV,process.env.HEAD_REV))
  else await decide(plan(process.argv[2],process.argv[3]))
}
