import { test } from 'node:test'
import assert from 'node:assert/strict'
import { accept, classify, passes } from './scope.mjs'

const all = ['core', 'windows', 'android']
const changes = (...fields) => fields.join('\0') + '\0'
test('input scope follows both sides of renames and includes deletions', () => {
  assert.deepEqual(classify(changes('D','docs/old.md','A','docs/icons/preview.svg')), [])
  assert.deepEqual(classify(changes('R100','docs/old.md','docs/new.md')), [])
  assert.deepEqual(classify(changes('M','packaging/windows/Melody.iss')), ['windows'])
  assert.deepEqual(classify(changes('D','crates/engine/src/store.rs')), all)
  assert.deepEqual(classify(changes('R087','apps/melody/src/lib.rs','docs/example.md')), all)
  assert.deepEqual(classify(changes('C099','docs/old.md','new.config')), all)
  assert.deepEqual(classify(changes('M','README.md','A','unknown.md')), all)
  assert.deepEqual(classify(changes('M','docs/one.md','D','scripts/package-android.ps1')), ['android'])
  assert.deepEqual(classify(changes('R100','a.md')), all)
  assert.deepEqual(classify(''), all)
})

const context = { repo:'studio/work', base:'a', head:'b', key:'one', checks:all, current:20, time:Date.now() }
const run = {
  id:10, run_attempt:1, path:'.github/workflows/verify.yml', created_at:new Date(context.time).toISOString(),
  head_sha:'b', repository:{full_name:context.repo}, head_repository:{full_name:context.repo},
  pull_requests:[{base:{sha:'a'},head:{sha:'b'}}], status:'completed', conclusion:'success', event:'pull_request'
}
const jobs = [...all,'gate'].map(name => ({
  name:name === 'gate' ? 'Verification' : name + ' / one',
  labels:[name === 'windows' ? 'windows-2025' : 'ubuntu-24.04'], status:'completed',
  conclusion:'success',run_id:10, head_sha:'b', run_attempt:1
}))
test('only a complete matching prior run on trusted runners counts', () => {
  assert.equal(accept(run,jobs,context),true)
  for (const mismatch of [
    {conclusion:'cancelled'},{conclusion:'failure'},{head_sha:'c'}, {run_attempt:2},
    {created_at:new Date(context.time - 7*3600000).toISOString()}, {pull_requests:[]},
    {head_repository:{full_name:'external/fork'}},{event:'workflow_dispatch'}, {id:21}
  ]) assert.equal(accept({...run,...mismatch},jobs,context),false)
  for (const change of [
    {base:'c'},{key:'other'},{repo:'another/work'},{head:'c'},{current:10}
  ]) assert.equal(accept(run,jobs,{...context,...change}),false)
  for (const change of [
    {conclusion:'skipped'},{conclusion:'failure'}, {run_id:8}, {labels:['self-hosted']},
    {run_attempt:3}, {status:'queued'}
  ]) assert.equal(accept(run,[{...jobs[0],...change},...jobs.slice(1)],context),false)
  assert.equal(accept(run,jobs.slice(1),context),false)
  assert.equal(accept(run,jobs.slice(0,-1),context),false)
})
test('gate rejects skipped, cancelled or missing required jobs', () => {
  const skipped={core:'skipped',windows:'skipped',android:'skipped'}
  assert.equal(passes([],'',skipped),true)
  assert.equal(passes(all,'10',skipped),true)
  assert.equal(passes(all,'xyz',skipped),false)
  const ok={core:'success',windows:'success',android:'success'}
  assert.equal(passes(all,'',ok),true)
  assert.equal(passes(all,'',skipped),false)
  for (const result of ['cancelled','failure',undefined,'skipped']) {
    assert.equal(passes(all,'',{...ok,windows:result}),false)
  }
  assert.equal(passes(['new'],'',skipped),false)
})
