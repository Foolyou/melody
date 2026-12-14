import { appendFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { verifyResults } from './policy.mjs'

const env = process.env
const results = JSON.parse(env.RESULTS)
if (!verifyResults(env.SCOPE, results)) throw Error('A required check failed or did not run')
const proof =
  env.PRODUCE === 'true' &&
  env.SCOPE === 'full' &&
  !env.PRIOR_RUN &&
  env.IOS_REUSED === 'false' &&
  env.MACOS_REUSED === 'false' &&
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
  ...Object.entries(results).map(([job, result]) => '- ' + job + ' · ' + result),
]
if (proof) summary.push('- Both native jobs can be matched on a fast-forward within six hours.')
if (env.IOS_REUSED === 'true' || env.MACOS_REUSED === 'true')
  summary.push(
    '- [Prior native checks](https://github.com/' +
      env.GITHUB_REPOSITORY +
      '/actions/runs/' +
      env.PRIOR_RUN +
      ') · ' +
      ['ios', 'macos'].filter((n) => env[n.toUpperCase() + '_REUSED'] === 'true').join(', '),
  )
appendFileSync(env.GITHUB_STEP_SUMMARY, summary.join('\n') + '\n')
appendFileSync(env.GITHUB_OUTPUT, 'publish=' + proof + '\n')
