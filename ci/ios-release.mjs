import { execFileSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'
import { releaseChecks, scope } from './scope.mjs'

const git = (...args) => execFileSync('git',args,{encoding:'utf8',maxBuffer:64*1024*1024,windowsHide:true}).trimEnd()

export function iosRelease(previous) {
  const head = git('rev-parse','HEAD')
  if (!previous) return { head, native:['simulator','device'], phone:true }
  if (!/^[a-f0-9]{7,40}$/.test(previous)) throw new Error('Expected an iOS source commit')
  const base = git('rev-parse','--verify',previous + '^{commit}')
  if (git('merge-base',base,head) !== base) throw new Error('Previous build is not an ancestor. Use full verification.')
  const changes = git('diff','--find-renames','--find-copies-harder','--name-status','-z',base,head,'--')
  if (!changes) return { head, base, native:[], phone:false }
  const { checks, devices } = scope(changes)
  return { head, base, native:releaseChecks(checks), phone:devices.includes('iPhone') }
}

function main(args) {
  const verify = args[0] === '--verify'
  if (verify) args.shift()
  if (args.length > 1) throw new Error('Expected [--verify] [previous iOS source commit]')
  const { head, base, native, phone } = iosRelease(args[0])
  console.log('iOS release plan for ' + head + (base ? ' since ' + base : ' (full)'))
  console.log('Affected native checks: ' + (native.join(', ') || 'none'))
  console.log('iPhone interactions: ' + (phone ? 'review required' : 'review for new builds'))
  if (!verify) {
    console.log('Plan only. No native checks, installation or distribution performed.')
    return
  }
  if (process.platform !== 'darwin' || process.env.CI || process.env.CI_XCODE_CLOUD) {
    throw new Error('Native verification requires a local Mac. No remote fallback.')
  }
  function clean() {
    if (git('rev-parse','HEAD') !== head || git('status','--porcelain')) throw new Error('Expected a clean, unchanged checkout')
  }
  clean()
  const run = (tool,...args) => execFileSync(tool,args,{stdio:'inherit'})
  run('python3','-B','ios/Scripts/check.py')
  run('bash','ios/Scripts/portable.sh')
  run('bash','ios/Scripts/verify.test.sh')
  if (native.includes('simulator')) run('bash','ios/Scripts/verify.sh','simulator')
  run('bash','ios/Scripts/verify.sh','device')
  clean()
  console.log('Native checks passed for ' + head + '. Signing, installation and phone acceptance remain separate.')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2))
