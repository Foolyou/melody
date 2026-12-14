import { createHash } from 'node:crypto'
import { integration } from './policy.mjs'

const ttl = 6 * 60 * 60 * 1000
const receipt = /^full-([1-9]\d*)-([1-9]\d*)-([a-f0-9]{64})-([a-f0-9]{64})$/

export function fingerprint(environment) {
  if (!environment.length || !environment.every((s) => typeof s === 'string' && s.trim())) return ''
  return createHash('sha256').update(JSON.stringify(environment)).digest('hex')
}

export function simulatorVersions(runtimes) {
  const available = runtimes.filter((r) => r.isAvailable && r.identifier.includes('.iOS-'))
  if (available.some((r) => !r.buildversion)) return ''
  return available
    .map((r) => r.identifier + '@' + r.buildversion)
    .sort()
    .join(';')
}

export function matches(value, run, key) {
  return /^[0-9a-f]{64}$/.test(value) && value === key && /^[1-9]\d*$/.test(run)
}

export function matchedPlatforms(prior, current) {
  const valid =
    Number.isSafeInteger(prior?.id) &&
    prior.id > 0 &&
    Number.isSafeInteger(current?.at) &&
    Number.isSafeInteger(prior.until) &&
    current.at >= prior.until - ttl &&
    current.at < prior.until &&
    prior.ios !== prior.macos &&
    [prior.ios, prior.macos].every((key) => /^[a-f0-9]{64}$/.test(key))
  return {
    ios: valid && matches(current.ios, prior.id, prior.ios),
    macos: valid && matches(current.macos, prior.id, prior.macos),
  }
}

export function canReuse(pr, repo, attempt) {
  return (
    pr?.base.ref === 'main' &&
    pr.head.ref === integration &&
    pr.head.repo?.full_name === repo &&
    pr.base.repo.full_name === repo &&
    attempt === '1'
  )
}

export function sourceRun(run, repo, sha, workflow, now) {
  const age = now - Date.parse(run.created_at)
  return (
    Number.isSafeInteger(workflow) &&
    workflow > 0 &&
    run.workflow_id === workflow &&
    run.status === 'completed' &&
    run.conclusion === 'success' &&
    run.event === 'pull_request' &&
    run.path === '.github/workflows/checks.yml' &&
    run.repository.full_name === repo &&
    run.head_repository?.full_name === repo &&
    run.head_sha === sha &&
    run.head_branch?.startsWith('codex/') &&
    run.head_branch !== integration &&
    Number.isSafeInteger(run.id) &&
    run.id > 0 &&
    age >= 0 &&
    age < ttl
  )
}

export function readEvidence(run, artifacts, pr, repo, now) {
  const saved = artifacts.filter(
    (a) =>
      a.expired === false &&
      Date.parse(a.expires_at) > now &&
      a.workflow_run?.id === run.id &&
      a.workflow_run.head_sha === run.head_sha,
  )
  const proofs = saved.map((a) => a.name.match(receipt)).filter(Boolean)
  if (
    proofs.length !== 1 ||
    !['Melody-iOS', 'Melody-macOS'].every((name) => saved.some((a) => a.name === name))
  )
    return
  const [, number, attempt, ios, macos] = proofs[0]
  if (
    String(run.run_attempt) !== attempt ||
    String(pr.number) !== number ||
    !pr.merged ||
    pr.base.repo.full_name !== repo ||
    pr.base.ref !== integration ||
    pr.head.repo?.full_name !== repo ||
    pr.head.ref !== run.head_branch ||
    pr.head.sha !== run.head_sha ||
    pr.merge_commit_sha !== run.head_sha
  )
    return
  const until = Math.min(
    Date.parse(run.created_at) + ttl,
    ...saved
      .filter((a) => receipt.test(a.name) || ['Melody-iOS', 'Melody-macOS'].includes(a.name))
      .map((a) => Date.parse(a.expires_at)),
  )
  if (!Number.isSafeInteger(until) || now >= until || ios === macos) return
  return { id: run.id, ios, macos, until }
}

export function lookup(api, pr, repo, currentId, now = Date.now()) {
  const sha = pr.head.sha
  if (!/^[a-f0-9]{40}$/.test(sha) || !/^[1-9]\d*$/.test(currentId)) return
  const current = api('actions/runs/' + currentId)
  if (
    current.head_sha !== sha ||
    current.head_branch !== integration ||
    current.path !== '.github/workflows/checks.yml'
  )
    return
  const { workflow_runs: runs } = api(
    'actions/runs?event=pull_request&status=success&head_sha=' + sha + '&per_page=20',
  )
  for (const run of runs.filter((r) => sourceRun(r, repo, sha, current.workflow_id, now)).slice(0, 3)) {
    const { artifacts } = api('actions/runs/' + run.id + '/artifacts')
    const number = artifacts.find((a) => receipt.test(a.name))?.name.match(receipt)[1]
    if (!number) continue
    const evidence = readEvidence(run, artifacts, api('pulls/' + number), repo, now)
    if (evidence) return evidence
  }
}
