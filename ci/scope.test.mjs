import { test } from 'node:test'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { cacheKey, cachePaths } from './cache.mjs'
import { copyDependencies } from './windows-cache.mjs'
import { risky } from './privacy.mjs'
import assert from 'node:assert/strict'
import { classify, inputKeys, jobTiming, names as all, passes, runners } from './scope.mjs'
import { accepted, previousJobs, verifyJobs } from './evidence.mjs'

const changes = (...fields) => fields.join('\0') + '\0'
test('input scope follows both sides of renames and includes deletions', () => {
  assert.deepEqual(classify(changes('D','docs/old.md','A','docs/icons/preview.svg')), [])
  assert.deepEqual(classify(changes('R100','docs/old.md','docs/new.md')), [])
  assert.deepEqual(classify(changes('M','ci/quick.mjs','M','ci/windows-cache.mjs')), [])
  assert.deepEqual(classify(changes('M','packaging/windows/Melody.iss')), ['windows_package'])
  assert.deepEqual(classify(changes('M','scripts/build-crypto-windows.ps1')), ['windows','windows_package'])
  assert.deepEqual(classify(changes('M','scripts/test-windows.ps1')), ['windows'])
  assert.deepEqual(classify(changes('D','crates/engine/src/store.rs')), all)
  assert.deepEqual(classify(changes('R087','apps/melody/src/lib.rs','docs/example.md')), all)
  assert.deepEqual(classify(changes('R087','crates/engine/src/store.rs','docs/example.md')), all)
  assert.deepEqual(classify(changes('C099','docs/old.md','new.config')), all)
  assert.deepEqual(classify(changes('M','README.md','A','unknown.md')), all)
  assert.deepEqual(classify(changes('R100','a.md')), all)
  assert.deepEqual(classify(changes('R100','packaging/windows/old','ios/archive')), ['windows_package'])
  assert.deepEqual(classify(changes('C080','packaging/android/runner.lock','crates/cli/src/linux.rs')), all)
  assert.deepEqual(classify(changes('M','scripts/build-crypto-windows.ps1','D','ios/archive')), ['windows','windows_package'])
  for (const input of ['', 'M\0docs/file.md',changes('C999','a','b'),changes('M','docs/x\n.md')]) assert.deepEqual(classify(input),all)
})

test('only Windows desktop and the two CLI platforms participate in verification', () => {
  assert.deepEqual(runners,{core:'ubuntu-24.04',windows:'windows-2025',windows_package:'windows-2025'})
  for (const file of ['ios/project','packaging/android/runner.lock','scripts/package-android.ps1',
    'scripts/install-ndk-android.sh','scripts/test-mobile.py','ci/mobile.test.py','ci/ios-release.mjs']) {
    assert.deepEqual(classify(changes('M',file)),[])
    assert.deepEqual(classify(changes('R100',file,'crates/cli/src/main.rs')),all)
    assert.deepEqual(classify(changes('M',file,'D','scripts/test-windows.ps1')),['windows'])
  }
  for (const file of ['apps/melody/src/lib.rs','apps/melody/src/desktop.rs','crates/cli/src/linux.rs',
    'crates/engine/src/linux.rs','crates/engine/src/store.rs','crates/security/src/vault.rs',
    'Cargo.lock','ci/scope.mjs','.github/workflows/verify.yml','unknown']) {
    assert.deepEqual(classify(changes('M',file)),all)
  }
  const source = file => readFileSync(new URL('../'+file,import.meta.url),'utf8').replaceAll('\r\n','\n')
  const workflow = source('.github/workflows/verify.yml')
  const labels = Array.from(workflow.matchAll(/^[ \t]*runs-on:[ \t]*(\S+)/gm),m=>m[1])
  assert.deepEqual(labels.sort(),[...Object.values(runners),runners.core,runners.core].sort())
  assert.match(workflow,/mode: \$\{\{ steps\.plan\.outputs\.mode \}\}/)
  assert.match(workflow,/needs: \[plan, core, windows, windows_package\]/)
  const linux = workflow.slice(workflow.indexOf('\n  core:\n'),workflow.indexOf('\n  windows:\n'))
  assert.match(linux,/cargo test --locked -p melody --test interface/)
  assert.match(linux,/cargo test --locked -p melody-engine --lib/)
  assert.match(linux,/cargo build --locked --no-default-features -p melody/)
  assert.doesNotMatch(linux,/melody-app|--workspace|--all(?:\s|$)(?!\s*--check)/)
  assert.match(workflow,/test-windows\.ps1 -Mode Test -Parallel/)
  assert.match(workflow,/ci\/package-test\.ps1/)
  assert.doesNotMatch(workflow + source('ci/quick.mjs'),/macos-|xcode|swift|android|ios[_/.-]|mobile[.-]|simulator|wsl\.exe|linux.gui/i)
  assert.doesNotMatch(source('apps/melody/src/desktop/tests.rs'),/Os::(?:Ios|Android|Linux)|Idiom::Phone/)
})

const base = 'a'.repeat(40)
const head = 'b'.repeat(40)
const prior = 'c'.repeat(40)
const row = (path,oid = head,mode = '100644') => mode + ' blob ' + oid + '\t' + path + '\0'
const tree = row('Cargo.lock') + row('ios/project')
const keys = inputKeys(tree,base,3)
test('each check covers the complete relevant tree including file modes, tools and base', () => {
  const changed = (other,ref=base,pr=3) => {
    const next = inputKeys(other,ref,pr)
    return all.filter(id => keys[id] !== next[id])
  }
  assert.deepEqual(changed(tree + row('docs/guide.md')),[])
  assert.deepEqual(changed(row('Cargo.lock')),[])
  assert.deepEqual(changed(tree.replace('ios/project','ios/other')),[])
  assert.deepEqual(changed(tree + row('packaging/android/runner.lock')),[])
  assert.deepEqual(changed(tree + row('ci/install-test.ps1')),['windows_package'])
  assert.deepEqual(changed(tree.replace('100644','100755')),all)
  assert.deepEqual(changed(tree.replace(head,prior)),all)
  assert.deepEqual(changed(tree + row('.github/workflows/verify.yml')),all)
  assert.deepEqual(changed(tree + row('apps/melody/src/lib.rs')),all)
  assert.deepEqual(changed(tree + row('ios/Melody/InvitationCamera.swift')),[])
  assert.deepEqual(changed(tree + row('unknown')),all)
  assert.deepEqual(changed(tree,head),all)
  assert.deepEqual(changed(tree,base,7),all)
  assert.throws(() => inputKeys(tree.slice(0,-1),base,3))
})

const context = { repo:'studio/work', branch:'topic', pr:3, base, head, keys, runners, required:all, current:20,
  time:Date.now(), trusted:true, attempt:1, ancestorKeys:rev => rev === prior ? keys : {} }
const run = {
  id:10, run_attempt:1, path:'.github/workflows/verify.yml', created_at:new Date(context.time).toISOString(),
  head_sha:prior, head_branch:'topic', display_title:'Verify PR 3 against ' + base,
  repository:{full_name:context.repo}, head_repository:{full_name:context.repo},
  pull_requests:[{number:3,base:{sha:base},head:{sha:prior}}], status:'completed', conclusion:'success', event:'pull_request'
}
const jobs = [...all,'Scope and privacy','Verification'].map((id,index) => ({
  name:runners[id] ? id + ' / ' + keys[id] : id, id:100+index,
  labels:[runners[id] ?? runners.core], status:'completed', conclusion:'success',run_id:10, head_sha:prior, run_attempt:1
}))
const evidence = accepted(run,jobs,context)
test('accepts original successful jobs only from matching complete trusted runs', () => {
  assert.deepEqual(Object.keys(evidence),all)
  for (const mismatch of [
    {conclusion:'cancelled'},{conclusion:'failure'},{head_sha:head},{run_attempt:2},{head_branch:'other'},
    {created_at:new Date(context.time - 6*3600000).toISOString()},{pull_requests:[]},{display_title:'other'},
    {head_repository:{full_name:'external/fork'}},{event:'workflow_dispatch'},{id:21}
  ]) assert.deepEqual(accepted({...run,...mismatch},jobs,context),{})
  for (const change of [
    {base:head},{pr:4},{repo:'another/work'},{ancestorKeys:()=>({})},{current:10},{trusted:false}
  ]) assert.deepEqual(accepted(run,jobs,{...context,...change}),{})
  for (const change of [
    {conclusion:'skipped'},{conclusion:'failure'}, {run_id:8}, {labels:['self-hosted']},
    {run_attempt:3}, {status:'queued'}, {head_sha:head}, {id:0}
  ]) assert.equal(accepted(run,[{...jobs[0],...change},...jobs.slice(1)],context).core,undefined)
  assert.deepEqual(accepted(run,jobs.slice(0,-1),context),{})
  assert.deepEqual(accepted(run,jobs.filter(j => j.name !== 'Scope and privacy'),context),{})
  assert.equal(accepted(run,[...jobs,jobs[0]],context).core,undefined)
  assert.deepEqual(Object.keys(accepted(run,[...jobs.slice(0,-1),{...jobs.at(-1),name:'Draft feedback'}],context)),['core'])
  assert.deepEqual(Object.keys(accepted(run,jobs,{...context,keys:{...keys,windows:'new'}})),all.filter(id => id !== 'windows'))
})

test('a live PR reference can advance while the source run and jobs must retain the tested commit', async () => {
  const reference = (sha,number=3,target=base) => ({...run,pull_requests:[{number,base:{sha:target},head:{sha}}]})
  const live = reference(head)
  const get = async (_,path) => path.includes('workflows/') ? {workflow_runs:[live]} :
    path.includes('/jobs') ? {total_count:jobs.length,jobs} : live
  const previous = await previousJobs(context,get)
  assert.deepEqual(previous,evidence)
  assert.ok(Object.values(previous).every(proof => proof.head === prior))
  await verifyJobs(context,previous,get)
  for (const other of [reference(base),reference(head,4),reference(head,3,prior),{...live,head_sha:head}]) {
    assert.deepEqual(accepted(other,jobs,context),{})
  }
  assert.deepEqual(accepted(live,jobs.map(job => ({...job,head_sha:head})),context),{})
  assert.deepEqual(accepted(live,jobs,{...context,ancestorKeys:() => ({})}),{})
  await assert.rejects(verifyJobs(context,previous,async () => reference(base)))
})

test('rechecks every proof at the gate and falls back on missing or partial evidence', async () => {
  const get = async (_,path) => path.includes('workflows/') ? {workflow_runs:[run]} :
    path.includes('/jobs') ? {total_count:jobs.length,jobs} : run
  assert.deepEqual(await previousJobs(context,get),evidence)
  await verifyJobs(context,evidence,get)
  await assert.rejects(verifyJobs(context,{...evidence,windows:{...evidence.windows,job:1}},get))
  await assert.rejects(verifyJobs(context,evidence,async () => ({...run,conclusion:'cancelled'})))
  for (const change of [{attempt:2},{trusted:false},{required:[]}]) assert.deepEqual(await previousJobs({...context,...change},get),{})
  assert.deepEqual(await previousJobs(context,async () => {throw Error()}),{})
  assert.deepEqual(await previousJobs(context,async () => ({workflow_runs:[run],total_count:20,jobs})),{})
  assert.deepEqual(await previousJobs(context,async () => ({workflow_runs:[run],total_count:jobs.length,jobs:jobs.slice(1)})),{})
})

const skipped = Object.fromEntries(all.map(id => [id,'skipped']))
const success = Object.fromEntries(all.map(id => [id,'success']))
test('only the independently computed scope can pass a draft, candidate or warm-up gate', () => {
  const docs = {...context,required:[]}
  assert.equal(passes(docs,{},skipped),true)
  assert.equal(passes(docs,evidence,skipped),false)
  assert.equal(passes(context,evidence,skipped),true)
  assert.equal(passes(context,{},success),true)
  assert.equal(passes(context,{},skipped),false)
  assert.equal(passes({...context,trusted:false},evidence,skipped),false)
  const warm = {...context,trusted:false,seed:true}
  assert.equal(passes(warm,{},success),true)
  for (const id of all) {
    const partial={...context,required:[id]}
    assert.equal(passes(partial,{},{...skipped,[id]:'success'}),true)
    assert.equal(passes(partial,{},skipped),false)
    const previous={...evidence}
    delete previous[id]
    assert.equal(passes(context,previous,{...skipped,[id]:'success'}),true)
    assert.equal(passes(context,previous,skipped),false)
    assert.equal(passes(warm,{},{...success,[id]:'skipped'}),false)
    for (const result of ['cancelled','failure',undefined,'skipped']) {
      assert.equal(passes(context,{},{...success,[id]:result}),false)
    }
  }
  assert.equal(passes({...context,required:['new']},{},skipped),false)
  assert.equal(passes(context,{new:1},success),false)
  assert.equal(passes(context,{},{...success,extra:'success'}),false)
  assert.equal(passes(context,{},undefined),false)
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
  const env = {...process.env, SAME_REPO:'false', DRAFT:'false', GITHUB_EVENT_NAME:'pull_request', GITHUB_OUTPUT:join(cwd,'outputs'), GITHUB_STEP_SUMMARY:join(cwd,'notes')}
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
    assert.match(result,/Required checks scope and privacy/)
    const output=readFileSync(env.GITHUB_OUTPUT,'utf8').split('\n')
    const outputs=Object.fromEntries(output.filter(Boolean).map(line => line.split('=')))
    for (const id of all) assert.equal(JSON.parse(outputs.jobs)[id],false)
    const needs=Object.fromEntries(Object.entries(skipped).map(([id,result]) => [id,{result,outputs:{}}]))
    assert.deepEqual(Object.keys(outputs).sort(),['jobs','keys','mode','previous'])
    assert.equal(outputs.mode,'Candidate')
    needs.plan={result:'success',outputs}
    const current={BASE_REV:base,HEAD_REV:git('rev-parse','HEAD'),NEEDS:JSON.stringify(needs)}
    assert.match(run(process.execPath,[scope,'gate'],current),/Required checks passed/)
    git('mv','docs/guide.md','model.rs')
    git('commit','-m','Move into source')
    const head=git('rev-parse','HEAD')
    assert.ok(run(process.execPath,[scope,base,head]).includes('Required checks ' + all.join(', ')))
    assert.match(run(process.execPath,[scope,base,head],{DRAFT:'true'}),/Required checks core\n/)
    const draftNeeds={...needs,plan:{result:'success',outputs:{...outputs,mode:'Draft feedback'}},core:{result:'success'}}
    const draftEnv={BASE_REV:base,HEAD_REV:head,NEEDS:JSON.stringify(draftNeeds)}
    assert.match(run(process.execPath,[scope,'gate'],{...draftEnv,DRAFT:'true'}),/Required checks passed/)
    assert.throws(() => execFileSync(process.execPath,[scope,'gate'],{
      cwd,env:{...env,...draftEnv},windowsHide:true,stdio:'pipe'
    }),err => err.status===1 && err.stderr.toString().includes('different plan'))
    const push={GITHUB_EVENT_NAME:'push',GITHUB_REPOSITORY:'fixture'}
    writeFileSync(env.GITHUB_OUTPUT,'')
    assert.ok(run(process.execPath,[scope,base,head],push).includes('Required checks ' + all.join(', ')))
    const main=Object.fromEntries(readFileSync(env.GITHUB_OUTPUT,'utf8').trimEnd().split('\n').map(line=>line.split('=')))
    assert.deepEqual(JSON.parse(main.jobs),Object.fromEntries(all.map(id=>[id,true])))
    assert.equal(main.mode,'Dependency preparation')
    const prepared={...needs,plan:{result:'success',outputs:main}}
    for (const id of all) prepared[id]={result:'success'}
    assert.match(run(process.execPath,[scope,'gate'],{...push,BASE_REV:base,HEAD_REV:head,
      NEEDS:JSON.stringify(prepared)}),/Required checks passed/)
    assert.throws(() => execFileSync(process.execPath,[scope,'gate'],{
      cwd,env:{...env,BASE_REV:base,HEAD_REV:head,NEEDS:JSON.stringify(prepared)},windowsHide:true,stdio:'pipe'
    }),err => err.status===1 && err.stderr.toString().includes('incomplete'))
    assert.throws(() => execFileSync(process.execPath,[scope,'gate'],{
      cwd,env:{...env,...current,HEAD_REV:head},windowsHide:true,stdio:'pipe'
    }),err => err.status===1 && err.stderr.toString().includes('incomplete'))
    assert.match(run(process.execPath,[privacy,base]),/passed for 1 files/)
    function candidateKeys() {
      writeFileSync(env.GITHUB_OUTPUT,'')
      const full=run(process.execPath,[scope,base,git('rev-parse','HEAD')])
      assert.ok(full.includes('Required checks ' + all.join(', ')))
      return JSON.parse(readFileSync(env.GITHUB_OUTPUT,'utf8').match(/^keys=(.+)$/m)[1])
    }
    const first=candidateKeys()
    mkdirSync(join(cwd,'ios'))
    writeFileSync(join(cwd,'ios','archive'),'archived')
    git('add','ios')
    git('commit','-m','Change inactive files')
    assert.deepEqual(candidateKeys(),first)
    const paused=run(process.execPath,[scope,head,git('rev-parse','HEAD')])
    assert.match(paused,/Required checks scope and privacy/)
    assert.doesNotMatch(paused,/android|ios|simulator|device/i)
    writeFileSync(join(cwd,'docs','guide.md'),'Updated example')
    git('add','docs')
    git('commit','-m','Update instructions')
    assert.deepEqual(candidateKeys(),first)
    writeFileSync(join(cwd,'note.txt'),['M1','fixture.invalid:443','x'.repeat(86)].join(' '))
    git('add','note.txt')
    assert.throws(() => execFileSync(process.execPath,[privacy,base,'--staged'],{
      cwd,env,windowsHide:true,stdio:'pipe'
    }),err => err.status===1 && err.stderr.toString().includes('withheld') && !err.stderr.toString().includes('fixture.invalid'))
  } finally {
    rmSync(cwd,{recursive:true,force:true})
  }
})

test('compiler caches are separate by job, profile, toolchain, scripts and dependency versions', () => {
  const lanes=[...all,'windows_crypto']
  const key=(id,input=tree,version='platform') => cacheKey(id,input,[version])
  assert.equal(new Set(lanes.map(id => key(id))).size,lanes.length)
  for (const id of lanes) {
    assert.notEqual(key(id),key(id,tree,'new image'))
    assert.notEqual(key(id),key(id,tree.replace(head,prior)))
    assert.notEqual(key(id),key(id,tree+row('crates/security/Cargo.toml')))
    assert.notEqual(key(id),key(id,tree+row('.github/actions/build-cache/action.yml')))
    assert.equal(key(id),key(id,tree+row('crates/security/src/lib.rs')))
    for(const path of cachePaths(id).filter(item => !item.startsWith('!'))) {
      assert.match(path,/^(?:~\/\.cargo\/registry\/(?:cache|index)\/index\.crates\.io-|target\/)/)
      assert.doesNotMatch(path,/\.nsh\/|\.android|credentials|DerivedData|incremental|artifacts|sqlite|\.apk/)
    }
  }
  assert.equal(key('windows_crypto'),key('windows_crypto',tree+row('scripts/test-windows.ps1')))
  assert.equal(key('windows_package'),key('windows_package',tree+row('scripts/test-windows.ps1')))
  assert.equal(key('windows'),key('windows',tree+row('scripts/package-windows.ps1')))
  assert.notEqual(key('windows_package'),key('windows_package',tree+row('scripts/package-windows.ps1')))
  assert.notEqual(key('windows'),key('windows',tree+row('scripts/test-windows.ps1')))
  for (const id of ['windows','windows_package','windows_crypto']) {
    assert.notEqual(key(id),key(id,tree+row('.github/actions/windows-dependencies/action.yml')))
  }
  assert.notEqual(key('windows_crypto'),key('windows_crypto',tree+row('scripts/build-crypto-windows.ps1')))
  for (const id of ['android_x86','android_arm','android_arm_crypto','ios','ios_device','linux_gui']) {
    assert.throws(() => cachePaths(id))
  }
  assert.throws(() => cachePaths('unknown'))
  assert.throws(() => cachePaths('unknown_crypto'))
})

test('job timing excludes never-assigned runners and does not emit arbitrary job names', () => {
  const job={name:'windows / fixture',runner_id:5,steps:[{}],created_at:'2026-01-01T00:00:00Z',
    started_at:'2026-01-01T00:02:00Z',completed_at:'2026-01-01T00:02:05Z'}
  assert.match(jobTiming([job]),/\| windows \| 120 \| 5 \|/)
  assert.equal(jobTiming([{...job,runner_id:0},{...job,steps:[]},{...job,name:'unexpected'}]),'')
})

test('a new worktree receives only build inputs and no previous Melody binaries or fingerprints', () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(),'melody-local-')))
  const source = join(root,'primary')
  const destination = join(root,'linked')
  mkdirSync(destination)
  try {
    const copy = ['windows-crypto/lib/libssl.lib','windows-crypto/include/openssl/ssl.h',
      'windows-crypto/source.sha256','debug/deps/libexternal-abc.rlib','debug/.fingerprint/external-abc/lib-x',
      'debug/build/external-abc/out/dependency.lib']
    const skip = ['debug/deps/libmelody_engine-abc.rlib','debug/deps/melody_app-abc.d','debug/deps/test.exe',
      'debug/deps/example.pdb','debug/build/melody-app-abc/out/result.res','debug/.fingerprint/melody-abc/test',
      'debug/build/external-abc/out/sample.key','debug/build/external-abc/out/state.sqlite-wal',
      'release/deps/libexternal-abc.rlib','debug/incremental/external/data','windows-crypto/lib/other.dll']
    for (const name of [...copy,...skip]) {
      const path=join(source,'target',name)
      mkdirSync(join(path,'..'),{recursive:true})
      writeFileSync(path,'sample')
    }
    copyDependencies(source,destination)
    for (const name of copy) assert.equal(readFileSync(join(destination,'target',name),'utf8'),'sample')
    for (const name of skip) assert.equal(existsSync(join(destination,'target',name)),false)
    writeFileSync(join(destination,'target',copy[0]),'local')
    assert.equal(readFileSync(join(source,'target',copy[0]),'utf8'),'sample')
    assert.throws(() => copyDependencies(source,destination),/without target/)
  } finally {
    rmSync(root,{recursive:true,force:true})
  }
})
