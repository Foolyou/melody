import { appendFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { matchedPlatforms } from './evidence.mjs'
import { verifyResults } from './policy.mjs'

const env = process.env
const results = JSON.parse(env.RESULTS)
const prior = env.PRIOR ? JSON.parse(env.PRIOR) : undefined
if (
  env.COMPARE_RESULT !== (prior ? 'success' : 'skipped') ||
  (prior && (env.SCOPE !== 'full' || env.PRODUCE !== 'false'))
)
  throw Error('Unexpected native comparison status')
const matched = prior ? matchedPlatforms(prior, JSON.parse(env.CHECKED || '{}')) : {}
if (!verifyResults(env.SCOPE, results, matched)) throw Error('A required check failed or did not run')
const proof =
  env.PRODUCE === 'true' &&
  env.SCOPE === 'full' &&
  !prior &&
  env.IOS_KEY !== env.MACOS_KEY &&
  [env.IOS_KEY, env.MACOS_KEY].every((v) => /^[0-9a-f]{64}$/.test(v))
if (proof) {
  const record = {
    head: env.HEAD_COMMIT,
    run: env.GITHUB_RUN_ID,
    results,
    ios: env.IOS_KEY,
    macos: env.MACOS_KEY,
  }
  writeFileSync(join(env.RUNNER_TEMP, 'verified.json'), JSON.stringify(record) + '\n')
}
const summary = [
  '### Accepted · ' + env.SCOPE,
  ...Object.entries(results).map(
    ([job, result]) => '- ' + job + ' · ' + (matched[job] ? 'matched' : result),
  ),
]
if (proof) summary.push('- Both native jobs can be matched on a fast-forward within six hours.')
if (matched.ios || matched.macos)
  summary.push(
    '- [Prior native checks](https://github.com/' +
      env.GITHUB_REPOSITORY +
      '/actions/runs/' +
      prior.id +
      ')',
  )
appendFileSync(env.GITHUB_STEP_SUMMARY, summary.join('\n') + '\n')
appendFileSync(env.GITHUB_OUTPUT, 'publish=' + proof + '\n')
