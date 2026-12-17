import { appendFileSync } from 'node:fs'
import { setTimeout as delay } from 'node:timers/promises'
import { pathToFileURL } from 'node:url'
import { isDeepStrictEqual } from 'node:util'

const lifetime = 6 * 60 * 60 * 1000
const positive = value => Number.isSafeInteger(value) && value > 0

export async function github(repo, route) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) throw new Error('Invalid repository')
  const headers = { Accept: 'application/vnd.github+json' }
  if (process.env.GH_TOKEN) headers.Authorization = 'Bearer ' + process.env.GH_TOKEN
  const response = await fetch('https://api.github.com/repos/' + repo + '/' + route, {
    headers, redirect: 'error', signal: AbortSignal.timeout(7000)
  })
  if (!response.ok) throw new Error('Evidence unavailable')
  return response.json()
}

function eligible(run, context) {
  const { repo, base, pr, branch, current, time, trusted } = context
  const age = time - Date.parse(run.created_at)
  return trusted && positive(run.id) && run.id < current && positive(run.run_attempt) &&
    run.status === 'completed' && run.conclusion === 'success' && run.event === 'pull_request' &&
    run.path === '.github/workflows/verify.yml' && run.head_branch === branch &&
    run.head_repository?.full_name === repo && run.repository?.full_name === repo &&
    run.display_title === 'Verify PR ' + pr + ' against ' + base &&
    run.pull_requests?.some(item => item.number === pr && item.base?.sha === base &&
      (item.head?.sha === run.head_sha || item.head?.sha === context.head)) &&
    Number.isFinite(age) && age >= 0 && age < lifetime
}

export function accepted(run, jobs, context) {
  if (!eligible(run,context)) return {}
  const { runners, keys, required } = context
  const source = context.ancestorKeys(run.head_sha)
  function successful(name, runner) {
    const matches = jobs.filter(job => job.name === name)
    if (matches.length !== 1) return
    const [job] = matches
    if (positive(job.id) && job.status === 'completed' && job.conclusion === 'success' &&
        job.run_id === run.id && job.head_sha === run.head_sha && job.run_attempt === run.run_attempt &&
        job.labels?.length === 1 && job.labels[0] === runner) return job
  }
  if (!successful('Scope and privacy',runners.core)) return {}
  const candidate = successful('Verification',runners.core)
  if (!candidate && !successful('Draft feedback',runners.core)) return {}
  const proofs = {}
  for (const id of required) {
    if ((!candidate && id !== 'core') || !source[id] || source[id] !== keys[id]) continue
    let job = successful(id + ' / ' + keys[id], runners[id])
    let apple
    if (!job && id === 'ios') {
      job = successful('iPhone test provider / ' + keys[id], runners.core)
      const receipts = job?.steps?.filter(step => step.conclusion === 'success' && /^Record Apple UI result \d+$/.test(step.name))
      if (receipts?.length !== 1) continue
      apple = Number(receipts[0].name.split(' ').at(-1))
      if (!positive(apple)) continue
    }
    if (job) {
      proofs[id] = { run:run.id, attempt:run.run_attempt, job:job.id, head:run.head_sha,
        expires:new Date(Date.parse(run.created_at) + lifetime).toISOString() }
      if (apple) proofs[id].apple = apple
    }
  }
  return proofs
}

async function evidence(run, context, get) {
  if (!eligible(run,context)) return {}
  const data = await get(context.repo,'actions/runs/' + run.id + '/jobs?filter=latest&per_page=50')
  if (data.total_count !== data.jobs.length) return {}
  const proofs = accepted(run,data.jobs,context)
  if (proofs.ios?.apple) {
    const source = await appleResult({...context,head:run.head_sha},get)
    if (source?.id !== proofs.ios.apple) delete proofs.ios
  }
  return proofs
}

export async function previousJobs(context, get) {
  if (!context.trusted || context.attempt !== 1 || !context.required.length) return {}
  try {
    const query = new URLSearchParams({event:'pull_request',branch:context.branch,status:'success',per_page:'10'})
    const runs = await get(context.repo,'actions/workflows/verify.yml/runs?' + query)
    const previous = {}
    for (const run of runs.workflow_runs) {
      const proofs = await evidence(run,context,get)
      for (const [id,proof] of Object.entries(proofs)) previous[id] ??= proof
      if (context.required.every(id => previous[id])) break
    }
    return previous
  } catch {
    console.log('Prior results unavailable. Running required checks.')
    return {}
  }
}

export async function verifyJobs(context, previous, get) {
  const ids = new Set(Object.values(previous).map(proof => proof.run))
  for (const id of ids) {
    if (!positive(id) || !context.trusted) throw new Error('Invalid source run')
    const run = await get(context.repo,'actions/runs/' + id)
    const actual = await evidence(run,context,get)
    for (const [name, proof] of Object.entries(previous)) {
      if (proof.run === id && !isDeepStrictEqual(proof,actual[name])) throw new Error('Prior job no longer valid')
    }
  }
}

export async function appleResult(context, get) {
  if (!context.trusted || !/^[0-9a-f]{40}$/.test(context.head)) return
  const data = await get(context.repo,'commits/' + context.head + '/check-runs?filter=all&per_page=100')
  if (data.total_count !== data.check_runs.length) return
  const [check] = data.check_runs.filter(item =>
    item.app?.id === 117084 && item.app.slug === 'xcode-cloud' && item.head_sha === context.head &&
    item.name === 'Melody | iPhone · Rust UI Tests | Test - iOS' && positive(item.id) &&
    item.details_url?.startsWith('https://appstoreconnect.apple.com/')
  ).sort((a,b) => Date.parse(b.started_at) - Date.parse(a.started_at) || b.id - a.id)
  if (!check) return
  const age = context.time - Date.parse(check.started_at)
  if (!Number.isFinite(age) || age < 0 || age >= lifetime) return
  if (check.status === 'queued' || check.status === 'in_progress') return { pending:true }
  if (check.status !== 'completed' || !check.completed_at) return
  if (check.conclusion === 'failure') return { failed:true }
  if (check.conclusion === 'success' && /\|Test Failures\|0\|/.test(check.output?.summary) &&
      /\|Errors\|0\|/.test(check.output?.summary)) return { id:check.id }
}

export async function selectSimulator(context, get, wait = delay) {
  if (!context.trusted || context.attempt !== 1) return
  const interval = 20000
  const polls = 12 * 60 * 1000 / interval
  let missing = context.expectApple ? 4 : 0
  for (let i = 0; i <= polls; i++) {
    const result = await appleResult({...context,time:Date.now()},get).catch(() => undefined)
    if (result?.failed) throw new Error('Xcode Cloud UI tests failed')
    if (result?.id) return result.id
    if (result?.pending) missing = 2
    else if (!missing) return
    else missing--
    if (i < polls) await wait(interval)
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const id = await selectSimulator({
    trusted: process.env.SAME_REPO === 'true' && process.env.GITHUB_EVENT_NAME === 'pull_request',
    expectApple: process.env.EXPECT_APPLE === 'true',
    attempt: Number(process.env.GITHUB_RUN_ATTEMPT), repo:process.env.GITHUB_REPOSITORY, head:process.env.HEAD_REV
  },github)
  const message = id ? 'Verified Xcode Cloud UI check ' + id : 'Using an isolated GitHub iPhone Simulator.'
  console.log(message)
  appendFileSync(process.env.GITHUB_STEP_SUMMARY,message + '\n')
  appendFileSync(process.env.GITHUB_OUTPUT,'check=' + (id || '') + '\n')
}
