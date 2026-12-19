import {execFileSync} from 'node:child_process'
import {readdirSync} from 'node:fs'

const run=(program,...args)=>execFileSync(program,args,{stdio:'inherit'})
const node=(...args)=>run(process.execPath,...args)
const git=(...args)=>execFileSync('git',args,{encoding:'utf8'}).trim()
const base=process.argv[2]||git('rev-parse','origin/main')
if(!/^[a-f0-9]{40}$/.test(base)) throw Error('Invalid base')
if(git('diff','--name-only')||git('ls-files','--others','--exclude-standard')) throw Error('Stage the candidate first')
run('git','diff','--check','--cached',base)
node('ci/privacy.mjs',base,'--staged')
node('--test','ci/scope.test.mjs')
for(const folder of ['pocket','pocket/web'])
  for(const file of readdirSync(folder)) if(file.endsWith('.mjs')) node('--check',folder+'/'+file)
node('--test','pocket/test.mjs','pocket/relay.test.mjs','pocket/codex.test.mjs')
if(process.platform==='win32') {
  run('pwsh','-NoProfile','-File','ci/windows.ps1')
  node('--test','pocket/outbox.test.mjs')
}
