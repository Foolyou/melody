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
    const job = successful(id + ' / ' + keys[id], runners[id])
    if (job) {
      proofs[id] = { run:run.id, attempt:run.run_attempt, job:job.id, head:run.head_sha,
        expires:new Date(Date.parse(run.created_at) + lifetime).toISOString() }
    }
  }
  return proofs
}

async function evidence(run, context, get) {
  if (!eligible(run,context)) return {}
  const data = await get(context.repo,'actions/runs/' + run.id + '/jobs?filter=latest&per_page=50')
  if (data.total_count !== data.jobs.length) return {}
  return accepted(run,data.jobs,context)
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
