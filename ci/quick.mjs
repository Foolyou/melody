import { execFileSync, spawn } from 'node:child_process'
import { seedWindows } from './windows-cache.mjs'
import { performance } from 'node:perf_hooks'

const start = performance.now()
const windows = process.platform === 'win32'
const args = process.argv.slice(2)
const app = args[0] === '--app'
if (app) args.shift()
const seed = app && args[0] === '--seed'
if (seed) args.shift()
if (args.length > 1 || (args.length && !/^[a-f0-9]{7,40}$/.test(args[0]))) {
  throw new Error('Expected [--app [--seed]] [base commit]')
}
if (app && !windows) throw new Error('--app needs Windows')
const git = (...args) => execFileSync('git',args,{encoding:'utf8',windowsHide:true,maxBuffer:64*1024*1024})
const head = git('rev-parse','HEAD').trim()
const base = git('merge-base',args[0] || 'origin/main',head).trim()
const tree = git('write-tree').trim()
const tasks = []
function check(label,program,...argv) {
  tasks.push(new Promise(resolve => {
    const since = performance.now()
    const child = spawn(program,argv,{stdio:['ignore','ignore','inherit'],windowsHide:true})
    child.once('error',() => console.error('Could not start ' + label))
    child.once('close',code => {
      console.log((code === 0 ? 'PASS ' : 'FAIL ') + label + ' ' + Math.round(performance.now() - since) + ' ms')
      resolve(code === 0)
    })
  }))
}

const unstaged = () => git('status','--porcelain').split('\n').some(line => line && line[1] !== ' ')
if (unstaged()) {
  throw new Error('Stage intended files first. Unstaged or untracked files would change the result.')
}
console.log('Local feedback for staged tree ' + tree.slice(0,12) + ' against ' + base.slice(0,12))
if (seed) {
  const since = performance.now()
  seedWindows(tree)
  console.log('Prepared Windows dependencies in ' + Math.round(performance.now()-since) + ' ms')
}
check('patch','git','diff','--check',base,tree,'--')
check('privacy',process.execPath,'ci/privacy.mjs',base,'--staged')
check('scope and evidence',process.execPath,'--test','ci/scope.test.mjs')
if (app) {
  check('Windows client tests','pwsh','-NoProfile','-File','scripts/test-windows.ps1','-Mode','Test','-Package','melody-app','-Offline')
}
const results = await Promise.all(tasks)
if (git('write-tree').trim() !== tree || git('rev-parse','HEAD').trim() !== head || unstaged()) {
  throw new Error('Checkout changed during verification')
}
console.log('Local feedback in ' + ((performance.now()-start)/1000).toFixed(2) + ' s. Candidate verification and release remain separate.')
if (results.includes(false)) process.exitCode = 1
