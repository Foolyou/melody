import test from 'node:test'
import assert from 'node:assert/strict'
import {request} from 'node:http'
import {once} from 'node:events'
import {createHash} from 'node:crypto'
import WebSocket from 'ws'
import {newSecret} from './web/crypto.mjs'
import {relay} from './relay.mjs'

test('中继隔离代理用户和机器身份，限制来源，邀请只兑换一次',async t=>{
  const origin='https://chat.example.org'
  const hash=value=>createHash('sha256').update(value).digest('hex')
  const bot=newSecret()
  const env={PUBLIC_ORIGIN:origin,BOT_HASH:hash(bot),AUTH_USER_HASH:hash('owner')}
  assert.throws(()=>relay({...env,AUTH_USER_HASH:undefined}))
  const server=relay(env).listen(0,'127.0.0.1')
  await once(server,'listening')
  t.after(()=>server.close())
  const port=server.address().port,host=new URL(origin).host
  const call=(path,headers={},body)=>new Promise((resolve,reject)=>{
    const req=request({hostname:'127.0.0.1',port,path,method:body?'POST':'GET',headers:{host,...headers}},res=>{
      let text=''
      res.on('data',chunk=>text+=chunk)
      res.on('end',()=>resolve({status:res.statusCode,text}))
    })
    req.on('error',reject)
    req.end(body)
  })
  const user={'Remote-User':'owner'}
  assert.equal((await call('/app.mjs')).status,403)
  assert.equal((await call('/app.mjs',{'Remote-User':'other'})).status,403)
  assert.equal((await call('/app.mjs',user)).status,200)
  assert.equal((await call('/scan')).status,200)
  const id=hash(newSecret()),key=newSecret(),body=id+'.'+key
  assert.equal((await call('/issue',{},body)).status,403)
  assert.equal((await call('/issue',{authorization:'Bearer '+bot},body)).status,204)
  const headers={origin,'content-type':'application/octet-stream'}
  assert.equal((await call('/redeem',headers,id)).status,403)
  assert.ok((await call('/redeem',{...headers,...user},id)).text===key)
  assert.equal((await call('/redeem',{...headers,...user},id)).status,410)
  const connect=(headers,path="connect")=>new WebSocket('ws://127.0.0.1:'+port+'/'+path,{headers:{host,...headers}})
  await assert.rejects(once(connect({origin}),'open'),/403/)
  await assert.rejects(once(connect({origin:'https://other.example.org',...user}),'open'),/403/)
  await assert.rejects(once(connect({authorization:'Bearer '+newSecret()},'machine'),'open'),/403/)
  const a=connect({authorization:'Bearer '+bot},'machine'),b=connect({origin,...user})
  t.after(()=>{a.terminate();b.terminate()})
  await Promise.all([once(a,'open'),once(b,'open')])
  a.send(id)
  a.send('ping')
  await once(a,'message')
  b.send(id)
  b.send('ciphertext')
  assert.equal((await once(a,'message'))[0].toString(),'ciphertext')
})
