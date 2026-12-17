import { test } from 'node:test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { risky } from './privacy.mjs'
import assert from 'node:assert/strict'
import { accept, classify, passes } from './scope.mjs'

const apple = ['ios', 'ios_device']
const all = ['core', 'windows', 'android', ...apple]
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
  assert.deepEqual(classify(changes('A','scripts/install-ndk-android.sh')), ['android'])
  assert.deepEqual(classify(changes('R100','a.md')), all)
  assert.deepEqual(classify(changes('M','ios/Melody/ClientLifetime.swift')), apple)
  assert.deepEqual(classify(changes('R100','packaging/windows/old','ios/BuildScripts/client.sh')), [...apple,'windows'])
  assert.deepEqual(classify(changes('M','ios/Melody/ClientLifetime.swift','D','apps/melody/src/ios.rs')), all)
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
  labels:[name === 'windows' ? 'windows-2025' : apple.includes(name) ? 'macos-26-intel' : 'ubuntu-24.04'], status:'completed',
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
test('reusing Apple checks requires both jobs on the trusted runner', () => {
  const iosOnly = {...context,checks:apple}
  const pair = jobs.slice(-3)
  assert.equal(accept(run,pair,iosOnly),true)
  for (const check of apple) {
    const only = pair.filter(j => j.name !== check + ' / one')
    assert.equal(accept(run,only,iosOnly),false)
    assert.equal(accept(run,pair,{...context,checks:[check]}),false)
    for (const change of [{conclusion:'failure'},{labels:['ubuntu-24.04']},{head_sha:'c'}]) {
      const replaced = pair.map(j => j.name === check + ' / one' ? {...j,...change} : j)
      assert.equal(accept(run,replaced,iosOnly),false)
    }
  }
})
test('gate rejects skipped, cancelled or missing required jobs', () => {
  const skipped={core:'skipped',windows:'skipped',android:'skipped',ios:'skipped',ios_device:'skipped'}
  assert.equal(passes([],'',skipped),true)
  assert.equal(passes(all,'10',skipped),true)
  assert.equal(passes(all,'xyz',skipped),false)
  const ok={core:'success',windows:'success',android:'success',ios:'success',ios_device:'success'}
  assert.equal(passes(all,'',ok),true)
  assert.equal(passes(all,'',skipped),false)
  for (const result of ['cancelled','failure',undefined,'skipped']) {
    assert.equal(passes(all,'',{...ok,windows:result}),false)
    for (const check of apple) {
      assert.equal(passes(all,'',{...ok,[check]:result}),false)
      assert.equal(passes(apple,'',{...skipped,ios:'success',ios_device:'success',[check]:result}),false)
    }
  }
  assert.equal(passes(apple,'',{...skipped,ios:'success',ios_device:'success'}),true)
  assert.equal(passes(['ios'],'',{...skipped,ios:'success'}),false)
  assert.equal(passes(['ios_device'],'',{...skipped,ios_device:'success'}),false)
  assert.equal(passes(['new'],'',skipped),false)
})

test('pairing, recovery and authorization examples are withheld', () => {
  for (const host of ['sample.invalid:443','[::1]:443','localhost:443']) {
    for (const marker of ['M1', 'M2', 'M12']) {
      assert.equal(risky([marker, host, 'z'.repeat(86)].join(' ')),true)
    }
  }
  for (const code of ['D'.repeat(64),Array(8).fill('BAD0C0DE').join('-')]) {
    assert.equal(risky('MR1-' + code),true)
  }
  assert.equal(risky(['Authorization', ' Bearer ', 'x'.repeat(24)].join('')),true)
  assert.equal(risky('Authorization' + ': Bearer ' + 'x'.repeat(24)),true)
  assert.equal(risky('M1 Windows and Android'),false)
})

test('CLI selects the documentation path and a working gate with actual commits', () => {
  const cwd = mkdtempSync(join(tmpdir(),'melody-scope-'))
  const env = {...process.env, SAME_REPO:'false', GITHUB_OUTPUT:join(cwd,'outputs'), GITHUB_STEP_SUMMARY:join(cwd,'notes')}
  const run = (program,args,extra={}) => execFileSync(program,args,{cwd,windowsHide:true,encoding:'utf8',env:{...env,...extra}}).trim()
  const git = (...args) => run('git',['-c','user.name=Fixture','-c','user.email=fixture.invalid','-c','commit.gpgsign=false','-c','core.autocrlf=false',...args])
  const scope = fileURLToPath(new URL('./scope.mjs',import.meta.url))
  const privacy = fileURLToPath(new URL('./privacy.mjs',import.meta.url))
  try {
    git('init','--quiet','-b','codex/fixture')
    git('commit','--allow-empty','-m','Base')
    const base=git('rev-parse','HEAD')
    mkdirSync(join(cwd,'docs'))
    writeFileSync(join(cwd,'docs','guide.md'),'Example')
    git('add','docs')
    git('commit','-m','Documentation')
    const result=run(process.execPath,[scope,base,git('rev-parse','HEAD')])
    assert.match(result,/Documentation or icon previews only/)
    const output=readFileSync(env.GITHUB_OUTPUT,'utf8').split('\n')
    for(const check of all) assert.ok(output.includes(check+'=false'))
    assert.ok(output.includes('required=[]'))
    const gate=run(process.execPath,[scope,'gate'],{REQUIRED:'[]',PRIOR:'',DECISION:'success',RESULTS:JSON.stringify({core:'skipped',windows:'skipped',android:'skipped',ios:'skipped',ios_device:'skipped'})})
    assert.match(gate,/Required checks passed/)
    git('mv','docs/guide.md','model.rs')
    git('commit','-m','Move into source')
    assert.match(run(process.execPath,[scope,base,git('rev-parse','HEAD')]),/Required checks core, windows, android, ios, ios_device/)
    assert.match(run(process.execPath,[privacy,base]),/passed for 1 files/)
    writeFileSync(join(cwd,'note.txt'),['M1','fixture.invalid:443','x'.repeat(86)].join(' '))
    git('add','note.txt')
    assert.throws(() => execFileSync(process.execPath,[privacy,base,'--staged'],{
      cwd,env,windowsHide:true,stdio:'pipe'
    }),err => err.status===1 && err.stderr.toString().includes('withheld') && !err.stderr.toString().includes('fixture.invalid'))
  } finally {
    rmSync(cwd,{recursive:true,force:true})
  }
})
