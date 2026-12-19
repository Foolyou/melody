import {execFileSync} from 'node:child_process'
import {pathToFileURL} from 'node:url'

export const checks=['privacy','linux','windows','browser']

export function scope(base,head) {
  if(![base,head].every(s=>/^[a-f0-9]{40}$/.test(s))) throw Error('Expected two complete Git revisions')
  execFileSync('git',['merge-base','--is-ancestor',base,head])
  return checks
}

if(process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href)
  console.log('Required checks',scope(...process.argv.slice(2)).join(', '))
