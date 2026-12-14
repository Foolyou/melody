import { execFileSync } from 'node:child_process'

const id = process.argv[2]
if (
  !/^[1-9]\d*$/.test(id) ||
  process.argv.length > 4 ||
  (process.argv[3] && process.argv[3] !== '--watch')
) {
  console.error('Usage: npm run ci:status -- RUN_ID [--watch]')
  process.exit(2)
}
const url = 'repos/{owner}/{repo}/actions/runs/' + id
function get(suffix = '') {
  try {
    return JSON.parse(
      execFileSync('gh', ['api', url + suffix], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'pipe'],
        timeout: 20000,
      }),
    )
  } catch {
    throw Error('Unable to read GitHub Actions. Check the run ID, repository and gh authentication.')
  }
}
const seconds = (start, end) =>
  start && end ? Math.max(0, Math.round((Date.parse(end) - Date.parse(start)) / 1000)) + 's' : '–'
let run = get()
if (run.path !== '.github/workflows/checks.yml') throw Error('Expected a Melody checks run')
if (process.argv[3] === '--watch' && run.status !== 'completed') {
  console.log('Waiting for Melody checks · ' + run.head_sha.slice(0, 7))
  try {
    execFileSync('gh', ['run', 'watch', id, '--interval', '20'], { stdio: 'ignore' })
  } catch {
    console.error('Live updates unavailable. Checking final status.')
  }
  run = get()
}
const { jobs } = get('/jobs?filter=all&per_page=100')
const now = new Date().toISOString()
console.log(
  'Melody checks · ' +
    run.head_sha.slice(0, 7) +
    ' · ' +
    (run.conclusion || run.status) +
    ' · ' +
    seconds(run.created_at, run.status === 'completed' ? run.updated_at : now),
)
console.log('attempt\tjob\tstate\twait\texecution')
for (const job of jobs) {
  const active = job.status !== 'completed'
  const name = /^(plan|compare|ios|macos|accept|verify( \((ubuntu|windows)-latest\))?)$/.test(job.name)
    ? job.name
    : 'other'
  const inherited =
    job.run_attempt > 1 && job.completed_at && Date.parse(job.completed_at) < Date.parse(job.created_at)
  if (inherited) {
    console.log([job.run_attempt, name, 'carried forward', '–', '–'].join('\t'))
    continue
  }
  const skipped = job.conclusion === 'skipped'
  const started = job.runner_id || job.steps?.length ? job.started_at : undefined
  const wait = skipped ? '–' : seconds(job.created_at, started || (active ? now : job.completed_at))
  const duration = skipped ? '–' : seconds(started, job.completed_at || (active ? now : null))
  console.log([job.run_attempt, name, job.conclusion || job.status, wait, duration].join('\t'))
}
if (run.conclusion !== 'success') process.exitCode = run.status === 'completed' ? 1 : 2
