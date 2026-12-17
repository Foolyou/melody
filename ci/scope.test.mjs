import { test } from 'node:test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { cacheKey, cachePaths } from './cache.mjs'
import { risky } from './privacy.mjs'
import assert from 'node:assert/strict'
import { classify, inputKeys, jobTiming, names as all, passes, runners, scope } from './scope.mjs'
import { accepted, appleResult, previousJobs, selectSimulator, verifyJobs } from './evidence.mjs'

const apple = ['ios', 'ios_device']
const android = ['android_x86','android_arm']
const withoutSimulator = all.filter(id => id !== 'ios')
const changes = (...fields) => fields.join('\0') + '\0'
test('input scope follows both sides of renames and includes deletions', () => {
  assert.deepEqual(classify(changes('D','docs/old.md','A','docs/icons/preview.svg')), [])
  assert.deepEqual(classify(changes('R100','docs/old.md','docs/new.md')), [])
  assert.deepEqual(classify(changes('M','packaging/windows/Melody.iss')), ['windows_package'])
  assert.deepEqual(classify(changes('M','scripts/build-crypto-windows.ps1')), ['windows','windows_package',...android])
  assert.deepEqual(classify(changes('M','scripts/test-windows.ps1')), ['windows'])
  assert.deepEqual(classify(changes('D','crates/engine/src/store.rs')), all)
  assert.deepEqual(classify(changes('R087','apps/melody/src/lib.rs','docs/example.md')), withoutSimulator)
  assert.deepEqual(classify(changes('R087','crates/engine/src/store.rs','docs/example.md')), all)
  assert.deepEqual(classify(changes('C099','docs/old.md','new.config')), all)
  assert.deepEqual(classify(changes('M','README.md','A','unknown.md')), all)
  assert.deepEqual(classify(changes('M','docs/one.md','D','scripts/package-android.ps1')), android)
  assert.deepEqual(classify(changes('A','scripts/install-ndk-android.sh')), android)
  assert.deepEqual(classify(changes('M','packaging/android/runner.lock')), android)
  assert.deepEqual(classify(changes('R100','a.md')), all)
  assert.deepEqual(classify(changes('M','ios/Melody/ClientLifetime.swift')), apple)
  assert.deepEqual(classify(changes('M','ios/MelodyUITests/Example.swift')), ['ios'])
  assert.deepEqual(classify(changes('R100','packaging/windows/old','ios/BuildScripts/client.sh')), ['windows_package',...apple])
  assert.deepEqual(classify(changes('M','ios/Melody/ClientLifetime.swift','D','apps/melody/src/ios.rs')), all)
  for (const input of ['', 'M\0docs/file.md',changes('C999','a','b'),changes('M','docs/x\n.md')]) assert.deepEqual(classify(input),all)
})

test('routine changes use device builds, risky or unidentified inputs keep the simulator', () => {
  for (const file of ['apps/melody/src/lib.rs','apps/melody/src/bus/stream.rs','apps/melody/src/settings.rs',
    'crates/domain/src/jobs.rs','crates/engine/src/wire/calls.rs']) {
    assert.deepEqual(scope(changes('M',file)),{checks:withoutSimulator,devices:['Android','iPhone']})
  }
  for (const file of ['ios/Melody/InvitationCamera.swift','ios/Melody/en.lproj/InfoPlist.strings',
    'ios/Melody/Assets.xcassets/AppIcon.appiconset/Contents.json']) {
    assert.deepEqual(scope(changes('M',file)),{checks:['ios_device'],devices:['iPhone']})
  }
  assert.deepEqual(scope(changes('M','scripts/package-android.ps1')),{checks:android,devices:['Android']})
  assert.deepEqual(scope(changes('M','docs/ios.md')),{checks:[],devices:[]})
  assert.deepEqual(scope(changes('M','scripts/test-mobile.py','M','ci/mobile.test.py')),
    {checks:[],devices:['Android','iPhone']})
  for (const file of ['crates/security/src/vault.rs','crates/engine/src/store.rs','crates/engine/src/ios.rs',
    'crates/engine/src/sdk.rs','crates/engine/src/history.rs','apps/melody/src/privacy.rs','Cargo.lock',
    'crates/engine/Cargo.toml','apps/melody/src/unrecognized.rs','ci/scope.mjs','.github/workflows/verify.yml']) {
    assert.deepEqual(classify(changes('M','apps/melody/src/lib.rs','D',file)),all)
    assert.deepEqual(classify(changes('R100',file,'apps/melody/src/lib.rs')),all)
    assert.deepEqual(classify(changes('C080','apps/melody/src/lib.rs',file)),all)
  }
  for (const file of ['ios/Melody/ClientLifetime.swift','ios/BuildScripts/client.sh','ios/ci_scripts/test_results.py',
    'ios/Melody.xcodeproj/project.pbxproj','ios/Melody/Unknown.swift']) {
    assert.deepEqual(classify(changes('R100',file,'ios/Melody/InvitationCamera.swift')),apple)
  }
})

const base = 'a'.repeat(40)
const head = 'b'.repeat(40)
const prior = 'c'.repeat(40)
const row = (path,oid = head,mode = '100644') => mode + ' blob ' + oid + '\t' + path + '\0'
const tree = row('Cargo.lock') + row('ios/MelodyUITests/Example.swift')
const keys = inputKeys(tree,base,3)
test('each check covers the complete relevant tree including file modes, tools and base', () => {
  const changed = (other,ref=base,pr=3) => {
    const next = inputKeys(other,ref,pr)
    return all.filter(id => keys[id] !== next[id])
  }
  assert.deepEqual(changed(tree + row('docs/guide.md')),[])
  assert.deepEqual(changed(row('Cargo.lock')),['ios'])
  assert.deepEqual(changed(tree.replace('Example.swift','Other.swift')),['ios'])
  assert.deepEqual(changed(tree + row('packaging/android/runner.lock')),android)
  assert.deepEqual(changed(tree + row('ci/install-test.ps1')),['windows_package'])
  assert.deepEqual(changed(tree.replace('100644','100755')),all)
  assert.deepEqual(changed(tree.replace(head,prior)),all)
  assert.deepEqual(changed(tree + row('.github/workflows/verify.yml')),all)
  assert.deepEqual(changed(tree + row('apps/melody/src/lib.rs')),all)
  assert.deepEqual(changed(tree + row('ios/Melody/InvitationCamera.swift')),apple)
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
  assert.deepEqual(Object.keys(accepted(run,jobs,{...context,keys:{...keys,ios:'new'}})),all.filter(id => id !== 'ios'))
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
  await assert.rejects(verifyJobs(context,{...evidence,ios:{...evidence.ios,job:1}},get))
  await assert.rejects(verifyJobs(context,evidence,async () => ({...run,conclusion:'cancelled'})))
  for (const change of [{attempt:2},{trusted:false},{required:[]}]) assert.deepEqual(await previousJobs({...context,...change},get),{})
  assert.deepEqual(await previousJobs(context,async () => {throw Error()}),{})
  assert.deepEqual(await previousJobs(context,async () => ({workflow_runs:[run],total_count:20,jobs})),{})
  assert.deepEqual(await previousJobs(context,async () => ({workflow_runs:[run],total_count:jobs.length,jobs:jobs.slice(1)})),{})
})

const skipped = Object.fromEntries([...all,'apple'].map(id => [id,'skipped']))
const success = Object.fromEntries([...all,'apple'].map(id => [id,'success']))
test('only the independently computed scope can pass a draft, candidate or warm-up gate', () => {
  assert.equal(passes({...context,required:[]},{},skipped),true)
  assert.equal(passes(context,evidence,skipped),true)
  assert.equal(passes(context,{},{...success,ios:'skipped'},'123'),true)
  assert.equal(passes(context,{},{...success,ios:'skipped'}),false)
  assert.equal(passes(context,{},success),true)
  assert.equal(passes(context,{},skipped),false)
  assert.equal(passes({...context,trusted:false},evidence,skipped),false)
  const warm = {...context,trusted:false,seed:true,required:withoutSimulator}
  assert.equal(passes(warm,{},{...success,apple:'skipped',ios:'skipped'}),true)
  for (const id of withoutSimulator) {
    assert.equal(passes(warm,{},{...success,apple:'skipped',ios:'skipped',[id]:'skipped'}),false)
  }
  assert.equal(passes(warm,{},{...success,apple:'skipped'}),false)
  assert.equal(passes({...context,required:['ios']},{},{...skipped,apple:'success',ios:'success'}),true)
  for (const id of ['windows','windows_package']) {
    const partial={...context,required:[id]}
    assert.equal(passes(partial,{},{...skipped,[id]:'success'}),true)
    assert.equal(passes(partial,{},skipped),false)
    const previous={...evidence}
    delete previous[id]
    assert.equal(passes(context,previous,{...skipped,[id]:'success'}),true)
    assert.equal(passes(context,previous,skipped),false)
  }
  assert.equal(passes({...context,required:apple},{},{...skipped,apple:'success',ios:'success'}),false)
  assert.equal(passes({...context,required:['new']},{},skipped),false)
  assert.equal(passes(context,{new:1},success),false)
  assert.equal(passes(context,{ios:evidence.ios},skipped),false)
  for (const result of ['cancelled','failure',undefined,'skipped']) {
    for (const id of [...all,'apple']) assert.equal(passes(context,{},{...success,[id]:result}),false)
  }
})

test('only the exact Apple UI test on this commit can replace the simulator', async () => {
  const check = {name:'Melody | iPhone · Rust UI Tests | Test - iOS', id:30, app:{id:117084,slug:'xcode-cloud'},
    head_sha:head,started_at:run.created_at,completed_at:run.created_at,details_url:'https://appstoreconnect.apple.com/',
    status:'completed',conclusion:'success',output:{summary:'|Errors|0|\n|Test Failures|0|'}}
  const list = (...items) => async () => ({total_count:items.length,check_runs:items})
  const pending = {...check,id:29,status:'in_progress',conclusion:null,completed_at:null}
  assert.equal(await selectSimulator(context,list(pending,check)),30)
  for (const change of [{app:{slug:'xcode-cloud',id:1}},{head_sha:prior},{name:'Archive - iOS'},
    {conclusion:'cancelled'},{details_url:'https://example.invalid/'},{completed_at:null},{output:{}},
    {started_at:new Date(context.time - 7*3600000).toISOString()}]) {
    assert.equal(await appleResult(context,list({...check,...change})),undefined)
  }
  assert.equal(await selectSimulator({...context,trusted:false},list(check)),undefined)
  assert.equal(await selectSimulator({...context,attempt:2},list(check)),undefined)
  assert.equal(await selectSimulator(context,list(pending),async () => {}),undefined)
  assert.equal(await selectSimulator(context,async () => {throw Error()}),undefined)
  await assert.rejects(selectSimulator(context,list({...check,conclusion:'failure'})))
  let elapsed=0
  const wait=async ms => { elapsed+=ms }
  assert.equal(await selectSimulator(context,list(),wait),undefined)
  assert.equal(elapsed,0)
  assert.equal(await selectSimulator({...context,expectApple:true},list(),wait),undefined)
  assert.equal(elapsed,80000)
  elapsed=0
  const outage=async () => { throw Error('Transient outage') }
  const late=[list(),outage,list(),list(pending),outage,list(check)]
  assert.equal(await selectSimulator({...context,expectApple:true},() => late.shift()(),wait),30)
  assert.equal(elapsed,100000)
  elapsed=0
  assert.equal(await selectSimulator(context,list(pending),wait),undefined)
  assert.equal(elapsed,720000)
  const failed=[list(pending),outage,list({...check,conclusion:'failure'})]
  await assert.rejects(selectSimulator(context,() => failed.shift()(),wait),/UI tests failed/)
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
    needs.plan={result:'success',outputs}
    const current={BASE_REV:base,HEAD_REV:git('rev-parse','HEAD'),NEEDS:JSON.stringify(needs)}
    assert.match(run(process.execPath,[scope,'gate'],current),/Required checks passed/)
    git('mv','docs/guide.md','model.rs')
    git('commit','-m','Move into source')
    const head=git('rev-parse','HEAD')
    assert.ok(run(process.execPath,[scope,base,head]).includes('Required checks ' + all.join(', ')))
    assert.match(run(process.execPath,[scope,base,head],{DRAFT:'true'}),/Required checks core\n/)
    const push={GITHUB_EVENT_NAME:'push',GITHUB_REPOSITORY:'fixture'}
    writeFileSync(env.GITHUB_OUTPUT,'')
    assert.ok(run(process.execPath,[scope,base,head],push).includes('Required checks ' + withoutSimulator.join(', ')))
    const main=Object.fromEntries(readFileSync(env.GITHUB_OUTPUT,'utf8').trimEnd().split('\n').map(line=>line.split('=')))
    assert.deepEqual(JSON.parse(main.jobs),{...Object.fromEntries(all.map(id=>[id,true])),ios:false})
    assert.equal(main.expect_apple,'false')
    const prepared={...needs,plan:{result:'success',outputs:main}}
    for (const id of withoutSimulator) prepared[id]={result:'success'}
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
    mkdirSync(join(cwd,'ios','MelodyUITests'),{recursive:true})
    writeFileSync(join(cwd,'ios','MelodyUITests','Example.swift'),'Example')
    git('add','ios')
    git('commit','-m','Change only iPhone UI tests')
    const changed=candidateKeys()
    assert.deepEqual(all.filter(id => first[id] !== changed[id]),['ios'])
    writeFileSync(join(cwd,'docs','guide.md'),'Updated example')
    git('add','docs')
    git('commit','-m','Update instructions')
    assert.deepEqual(candidateKeys(),changed)
    git('rm','ios/MelodyUITests/Example.swift')
    git('commit','-m','Restore previous test inputs')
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

test('compiler caches are separate by ABI, profile, toolchain, scripts and dependency versions', () => {
  const lanes=[...all,'windows_crypto','android_arm_crypto','android_x86_crypto']
  const key=(id,input=tree,version='platform') => cacheKey(id,input,[version])
  assert.equal(new Set(lanes.map(id => key(id))).size,lanes.length)
  for (const id of lanes) {
    assert.notEqual(key(id),key(id,tree,'new image'))
    assert.notEqual(key(id),key(id,tree.replace(head,prior)))
    assert.notEqual(key(id),key(id,tree+row('crates/security/Cargo.toml')))
    assert.notEqual(key(id),key(id,tree+row('.github/actions/build-cache/action.yml')))
    assert.equal(key(id),key(id,tree+row('crates/security/src/lib.rs')))
    for(const path of cachePaths(id).filter(item => !item.startsWith('!'))) {
      assert.match(path,/^(?:~\/\.cargo\/registry\/(?:cache|index)\/index\.crates\.io-|target\/|ios\/build\/rust\/)/)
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
  for (const id of android) {
    for (const path of ['scripts/test-android.ps1','scripts/check-android.ps1']) {
      const changed = tree+row(path)
      assert.equal(key(id),key(id,changed))
      assert.equal(key(id+'_crypto'),key(id+'_crypto',changed))
      assert.notEqual(keys[id],inputKeys(changed,base,3)[id])
    }
    assert.equal(key(id+'_crypto'),key(id+'_crypto',tree+row('scripts/package-android.ps1')))
    assert.notEqual(key(id),key(id,tree+row('scripts/package-android.ps1')))
    assert.notEqual(key(id+'_crypto'),key(id+'_crypto',tree+row('scripts/build-crypto-android.sh')))
    assert.notEqual(key(id+'_crypto'),key(id+'_crypto',tree+row('scripts/install-ndk-android.sh')))
  }
  assert.equal(key('core'),key('core',tree+row('.github/actions/android/action.yml')))
  assert.notEqual(key('android_x86'),key('android_x86',tree+row('.github/actions/android/action.yml')))
  assert.notEqual(key('windows_crypto'),key('windows_crypto',tree+row('scripts/build-crypto-windows.ps1')))
  assert.notEqual(key('android_arm'),key('android_arm',tree+row('packaging/android/runner.lock')))
  assert.notEqual(key('ios'),key('ios',tree+row('ios/BuildScripts/client.sh')))
  assert.throws(() => cachePaths('unknown'))
  assert.throws(() => cachePaths('unknown_crypto'))
})

test('reusing an Apple-backed job requires the actual receipt on the original matching tree', async () => {
  const ui = {...jobs[0],id:500,name:'iPhone test provider / ' + keys.ios,
    steps:[{name:'Record Apple UI result 800',conclusion:'success'}]}
  const source = jobs.filter(job => !job.name.startsWith('ios / ')).concat(ui)
  const check = {name:'Melody | iPhone · Rust UI Tests | Test - iOS',id:800,app:{id:117084,slug:'xcode-cloud'},
    head_sha:prior,started_at:run.created_at,completed_at:run.created_at,details_url:'https://appstoreconnect.apple.com/',
    status:'completed',conclusion:'success',output:{summary:'|Errors|0|\n|Test Failures|0|'}}
  const get = (changes={}) => async (_,path) => {
    if(path.includes('workflows/')) return {workflow_runs:[run]}
    if(path.includes('/jobs')) return {jobs:source,total_count:source.length}
    if(path.includes('/check-runs')) {
      assert.ok(path.includes('/' + prior + '/'))
      return {total_count:1,check_runs:[{...check,...changes}]}
    }
    return run
  }
  const proof=await previousJobs(context,get())
  assert.equal(proof.ios.apple,800)
  await verifyJobs(context,proof,get())
  await assert.rejects(verifyJobs(context,proof,get({conclusion:'failure'})))
  assert.equal((await previousJobs(context,get({id:801}))).ios,undefined)
  assert.equal((await previousJobs(context,get({head_sha:head}))).ios,undefined)
  assert.equal((await previousJobs({...context,keys:{...keys,ios:'changed'}},get())).ios,undefined)
  ui.steps[0].conclusion='skipped'
  assert.equal((await previousJobs(context,get())).ios,undefined)
})

test('job timing excludes never-assigned runners and does not emit arbitrary job names', () => {
  const job={name:'ios / fixture',runner_id:5,steps:[{}],created_at:'2026-01-01T00:00:00Z',
    started_at:'2026-01-01T00:02:00Z',completed_at:'2026-01-01T00:02:05Z'}
  assert.match(jobTiming([job]),/\| ios \| 120 \| 5 \|/)
  assert.equal(jobTiming([{...job,runner_id:0},{...job,steps:[]},{...job,name:'unexpected'}]),'')
})
