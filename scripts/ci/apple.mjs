import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync } from 'node:fs'
import { git } from './policy.mjs'
import { fingerprint, matchedPlatforms, simulatorVersions } from './evidence.mjs'

const env = process.env
const lane = process.argv[2]
const run = (tool, ...args) =>
  execFileSync(tool, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
function key(lane) {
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
    inputs.push(simulatorVersions(list.runtimes))
  }
  const digest = fingerprint(inputs)
  if (!digest)
    console.log(
      'Incomplete native environment, missing inputs: ' +
        inputs.flatMap((item, i) => (item ? [] : [i])).join(','),
    )
  return digest
}

function measure(lane) {
  try {
    return key(lane)
  } catch {
    console.log('Environment unavailable for ' + lane + '. Performing native checks.')
    return ''
  }
}

function report(outputs, note) {
  for (const [name, value] of Object.entries(outputs))
    appendFileSync(env.GITHUB_OUTPUT, name + '=' + value + '\n')
  console.log(note)
  appendFileSync(env.GITHUB_STEP_SUMMARY, note + '\n')
}

if (lane === 'compare') {
  const prior = JSON.parse(env.PRIOR)
  const current = { ios: measure('ios'), macos: measure('macos'), at: Date.now() }
  const matched = matchedPlatforms(prior, current)
  const lines = Object.entries(matched).map(([platform, valid]) =>
    valid
      ? '- ' + platform + ': verified the same commit, tree, runner and toolchain.'
      : '- ' + platform + ': no current match. Run full native checks.',
  )
  report(
    { ...matched, checked: JSON.stringify(current) },
    '[Original results and artifacts](https://github.com/' +
      env.GITHUB_REPOSITORY +
      '/actions/runs/' +
      prior.id +
      ')\n\n' +
      lines.join('\n'),
  )
} else {
  if (
    !['ios', 'macos'].includes(lane) ||
    !['full', 'smoke', 'icon'].includes(env.MODE) ||
    (env.MODE === 'icon' && lane !== 'macos')
  )
    throw Error('Unexpected platform or scope')
  const value = env.MODE === 'full' && env.PRODUCE === 'true' ? measure(lane) : ''
  const image = fingerprint([env.ImageVersion, process.arch])
  report({ image, key: value }, 'Running ' + lane + ' checks · ' + env.MODE)
}
