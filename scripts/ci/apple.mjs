import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync } from 'node:fs'
import { git } from './policy.mjs'
import { fingerprint, matches } from './evidence.mjs'

const env = process.env
const lane = process.argv[2]
if (
  !['ios', 'macos'].includes(lane) ||
  !['full', 'smoke', 'icon'].includes(env.MODE) ||
  (env.MODE === 'icon' && lane !== 'macos')
)
  throw Error('Unexpected platform or scope')
const run = (tool, ...args) =>
  execFileSync(tool, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
function key() {
  if (env.MODE !== 'full' || (!env.PRIOR_RUN && env.PRODUCE !== 'true')) return ''
  const platform = lane === 'ios' ? 'iphoneos' : 'macosx'
  const inputs = [
    env.HEAD_COMMIT,
    git('rev-parse', 'HEAD^{tree}').trim(),
    lane,
    env.ImageOS || env.RUNNER_OS,
    env.ImageVersion,
    process.arch,
    process.version,
    run('npm', '--version'),
    run('sw_vers', '-buildVersion'),
    run('xcodebuild', '-version'),
    run('xcrun', '--sdk', platform, '--show-sdk-build-version'),
    readFileSync('native/go.mod', 'utf8').match(/^go (\S+)$/m)?.[1],
  ]
  if (lane === 'ios') {
    const list = JSON.parse(run('xcrun', 'simctl', 'list', 'runtimes', 'available', '-j'))
    inputs.push(
      list.runtimes
        .filter((r) => r.isAvailable && r.identifier.includes('.iOS-'))
        .map((r) => (r.buildversion ? r.identifier + '@' + r.buildversion : ''))
        .sort()
        .join(';'),
    )
  }
  const digest = fingerprint(inputs)
  if (!digest)
    console.log(
      'Incomplete native environment, missing inputs: ' +
        inputs.flatMap((item, i) => (item ? [] : [i])).join(','),
    )
  return digest
}

let value = ''
try {
  value = key()
} catch {
  console.log('Environment unavailable. Performing native checks.')
}
const reuse = matches(value, env.PRIOR_RUN, env.PRIOR_KEY)
const note = reuse
  ? 'Verified the same commit, tree, runner and toolchain. [Original ' +
    lane +
    ' results and artifacts](https://github.com/' +
    env.GITHUB_REPOSITORY +
    '/actions/runs/' +
    env.PRIOR_RUN +
    ').'
  : 'Running ' + lane + ' checks · ' + env.MODE
console.log(note)
const image = fingerprint([env.ImageVersion, process.arch])
appendFileSync(env.GITHUB_OUTPUT, 'image=' + image + '\nreuse=' + reuse + '\nkey=' + value + '\n')
appendFileSync(env.GITHUB_STEP_SUMMARY, note + '\n')
