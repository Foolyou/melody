import test from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {scope,checks} from './scope.mjs'
import {risky} from './privacy.mjs'

test('候选覆盖全部平台，拒绝缺失的证据',()=>{
  const workflow=readFileSync(new URL('../.github/workflows/verify.yml',import.meta.url),'utf8')
  for(const id of checks) assert.ok(workflow.includes('  '+id+':\n'))
  assert.ok(workflow.includes('needs: ['+checks.join(', ')+']'))
  assert.ok(workflow.includes('if: always()'))
  assert.ok(workflow.includes("every(job=>job.result==='success')"))
  assert.throws(()=>scope('HEAD','main'))
})
test('拒绝公开部署地址、私有文件和访问凭据，保留回环测试',()=>{
  assert.ok(risky(['203','0','113','22'].join('.')))
  assert.ok(risky(['Authorization:', 'Bearer', 'x'.repeat(24)].join(' ')))
  assert.ok(risky('https://site.'+'workers.dev'))
  assert.equal(risky('http://127.0.0.1/'),false)
  assert.equal(risky('https://chat.example.org/'),false)
})
