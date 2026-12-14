import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync } from 'node:fs'
import { changes, classify, git, integration, jobs, pullScope, signingInput } from './policy.mjs'
import { canReuse, lookup } from './evidence.mjs'

const env = process.env
const api = (suffix) =>
  JSON.parse(
    execFileSync('gh', ['api', 'repos/' + env.GITHUB_REPOSITORY + '/' + suffix], {
      encoding: 'utf8',
      timeout: 8000,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    }),
  )

const local = env.GITHUB_ACTIONS !== 'true'
const pr =
  !local && env.GITHUB_EVENT_NAME === 'pull_request'
    ? JSON.parse(readFileSync(env.GITHUB_EVENT_PATH, 'utf8')).pull_request
    : undefined
let paths = [],
  scope = 'full',
  proof,
  produce = false
try {
  if (local) {
    const base = process.argv[2] || 'HEAD'
    paths = changes(base, true)
    scope = classify(paths)
  } else if (
    pr &&
    git('rev-parse', 'HEAD').trim() === env.GITHUB_SHA &&
    git('rev-parse', 'HEAD^1').trim() === pr.base.sha &&
    git('rev-parse', 'HEAD^2').trim() === pr.head.sha
  ) {
    paths = changes(pr.base.sha)
    scope = pullScope(pr, env.GITHUB_REPOSITORY, paths)
    const identical = git('rev-parse', 'HEAD^{tree}').trim() === git('rev-parse', 'HEAD^2^{tree}').trim()
    if (identical && scope === 'full' && pr.head.repo?.full_name === env.GITHUB_REPOSITORY) {
      produce = pr.base.ref === integration && pr.head.ref.startsWith('codex/')
      if (canReuse(pr, env.GITHUB_REPOSITORY, env.GITHUB_RUN_ATTEMPT)) {
        proof = lookup(api, pr, env.GITHUB_REPOSITORY, env.GITHUB_RUN_ID)
      }
    }
  }
} catch {
  console.log('Unable to confirm comparison or prior checks. Running fresh full checks.')
  scope = 'full'
  produce = false
}
const messages = {
  docs: 'Documentation only. Run privacy and policy checks.',
  icon: 'Render the shared mark and validate native icon sizes.',
  theme: 'Render the mark and test both native appearances.',
  service: 'Run the server and transport suites on Windows and Linux.',
  phone: 'Run the iPhone archive, simulator and isolated UI tests.',
  mac: 'Run the Mac archive, sandbox and UI tests.',
  full: 'Integration, shared inputs, sensitive changes or an uncertain comparison. Run all checks.',
}
const plan = jobs[scope]
const note =
  [
    '### Melody · ' + scope,
    messages[scope],
    paths.length && !paths.includes('')
      ? 'Xcode Cloud inputs in this diff: ' +
        paths.filter(signingInput).length +
        '. Signing uses separate branch triggers.'
      : 'Check Xcode Cloud inputs separately.',
    'Windows & Linux: ' +
      (plan.verify ? 'verify' : 'skip') +
      ' · iOS: ' +
      plan.ios +
      ' · macOS: ' +
      plan.macos,
    proof
      ? 'Candidate [run #' +
        proof.id +
        '](https://github.com/' +
        env.GITHUB_REPOSITORY +
        '/actions/runs/' +
        proof.id +
        '). Each platform must match its environment.'
      : 'Fresh verification.',
  ].join('\n\n') + '\n'
console.log(note)
if (!local) {
  const tooling = paths.some((p) =>
    /^(ios\/Scripts\/(verify(_mac|_common)?\.sh|screens\.py)|ios\/MelodyUITests\/MobileTests\.swift|\.github\/actions\/apple\/action\.yml)$/.test(
      p,
    ),
  )
  const outputs = {
    scope,
    ...plan,
    produce,
    tooling,
    prior: proof?.id ?? '',
    ios_key: proof?.ios ?? '',
    macos_key: proof?.macos ?? '',
  }
  for (const [name, value] of Object.entries(outputs))
    appendFileSync(env.GITHUB_OUTPUT, name + '=' + value + '\n')
  appendFileSync(env.GITHUB_STEP_SUMMARY, note)
}
