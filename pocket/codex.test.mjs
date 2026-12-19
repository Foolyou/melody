import test from 'node:test'
import assert from 'node:assert/strict'
import {EventEmitter} from 'node:events'
import {PassThrough} from 'node:stream'
import {connectCodex} from './codex.mjs'

test('同一 Bot 支持插话，只接收所属会话的消息工具',async()=>{
  const cp=Object.assign(new EventEmitter(),{stdin:new PassThrough(),stdout:new PassThrough()})
  const emit=m=>cp.stdout.write(JSON.stringify(m)+'\n')
  const calls=[],replies=[],visible=[]
  cp.stdin.on('data',chunk=>{
    const {id,method,params,...response}=JSON.parse(chunk)
    if(!method) return replies.push(response)
    if(!id) return
    calls.push({method,params})
    const result={
      initialize:{},'config/read':{config:{}},'mcpServerStatus/list':{data:[]},
      'thread/start':{thread:{id:'thread'}},'turn/start':{turn:{id:'first'}},'turn/steer':{}
    }[method]
    assert.ok(result)
    queueMicrotask(()=>emit({id,result}))
  })
  const send=await connectCodex({
    cwd:'.',saveThread:id=>assert.equal(id,'thread'),state(){},end(){},
    message:(_,text)=>visible.push(text)
  },(_,args,opts)=>{
    assert.ok(args.includes('stdio://') && args.includes('shell_tool'))
    assert.ok(!Object.keys(opts.env).some(k=>k.startsWith('POCKET_')))
    return cp
  })
  const config=calls.find(c=>c.method==='thread/start').params
  assert.equal(config.sandbox,'read-only')
  assert.equal(config.approvalPolicy,'never')
  assert.deepEqual(config.dynamicTools.map(tool=>tool.name),['send_message'])
  assert.equal(await send('first'),'start')
  assert.equal(await send('second'),'steer')
  assert.equal(calls.at(-1).params.expectedTurnId,'first')
  for(const [threadId,tool] of [['other','send_message'],['thread','shell'],['thread','send_message']])
    emit({id:100+replies.length,method:'item/tool/call',params:{threadId,tool,turnId:'first',arguments:{text:'example'}}})
  assert.deepEqual(replies.map(r=>!!r.error),[true,true,false])
  assert.deepEqual(visible,['example'])
  cp.stdout.end()
})
