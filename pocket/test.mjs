import test from 'node:test'
import assert from 'node:assert/strict'
import {newSecret,open,pair,seal} from './web/crypto.mjs'

test('配对密钥不可导出，客户端、服务端与离线队列相互隔离',async()=>{
  const code=newSecret(), a=await pair(code), b=await pair(code), outsider=await pair(newSecret())
  assert.equal(a.room,b.room)
  assert.notEqual(a.room,outsider.room)
  assert.equal(a.user.extractable,false)
  const payload={text:'测试消息'}
  const frame=await seal(a.user,payload)
  assert.deepEqual(await open(b.user,frame),payload)
  assert.notEqual(frame,await seal(a.user,payload))
  for (const key of [b.bot,b.cache,outsider.user]) await assert.rejects(open(key,frame))
  const changed=(frame[0]==='X'?'Y':'X')+frame.slice(1)
  await assert.rejects(open(b.user,changed))
  await assert.rejects(pair('short'))
})

import {Ticket} from './ticket.mjs'

test('刷新、过期及重复使用使邀请失效',t=>{
  const ticket=new Ticket()
  t.mock.timers.enable({apis:['Date','setTimeout']})
  ticket.issue('first','a')
  ticket.issue('second','b')
  assert.equal(ticket.redeem('first'),null)
  assert.equal(ticket.redeem('second'),'b')
  assert.equal(ticket.redeem('second'),null)
  ticket.issue('third','c')
  t.mock.timers.tick(120000)
  assert.equal(ticket.redeem('third'),null)
})
