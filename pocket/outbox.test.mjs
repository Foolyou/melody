import test from 'node:test'
import assert from 'node:assert/strict'
import {chromium} from 'playwright'
import {readFileSync} from 'node:fs'
import {newSecret,pair,seal,open} from './web/crypto.mjs'

test('加密跨过事件循环后仍可保存，刷新后重发同一条消息，确认后清理',async t=>{
  const browser=await chromium.launch({channel:'chrome'})
  t.after(()=>browser.close())
  const page=await browser.newPage()
  page.setDefaultTimeout(4000)
  const code=newSecret(),keys=await pair(code),received=[]
  await page.route('**/*',route=>{
    const path=new URL(route.request().url()).pathname.slice('/pocket/'.length)||'index.html'
    const contentType={html:'text/html; charset=utf-8',mjs:'text/javascript',css:'text/css',svg:'image/svg+xml'}[path.split('.').pop()]
    if(!contentType || path.includes('/')) return route.abort()
    return route.fulfill({contentType,body:readFileSync(new URL('./web/'+path,import.meta.url))})
  })
  await page.routeWebSocket('**/connect',ws=>ws.onMessage(async frame=>{
    if(frame===keys.room || frame==='ping') return
    const m=await open(keys.user,frame)
    const state={session:'test',client:m.client}
    if(m.type==='sync') ws.send(await seal(keys.bot,{...state,synced:true}))
    else {
      received.push(m.mid)
      if(received.length===2) ws.send(await seal(keys.bot,{...state,synced:true,row:{...m,seq:1,status:'start'}}))
    }
  }))
  await page.addInitScript(()=>{
    const encrypt=SubtleCrypto.prototype.encrypt
    SubtleCrypto.prototype.encrypt=async function(...args){
      await new Promise(resolve=>setTimeout(resolve,30))
      return encrypt.apply(this,args)
    }
  })
  await page.goto('https://example.org/pocket/')
  await page.fill('#code',code)
  await page.click('#link button')
  await page.fill('textarea','queue test')
  await page.click('#compose button')
  await page.waitForSelector('#hint:not(:empty),article')
  assert.equal(await page.textContent('#hint'),'')
  for(let i=0;!received.length && i<50;i++) await new Promise(resolve=>setTimeout(resolve,20))
  assert.equal(received.length,1)
  await page.waitForFunction(()=>document.querySelector('article')?.textContent.includes('等待发送'))
  const count=()=>page.evaluate(async()=>{
    const {request,storage}=await import('./store.mjs')
    return (await request(storage().getAllKeys())).filter(k=>k!=='keys').length
  })
  assert.equal(await count(),1)
  await page.reload()
  await page.getByText(/已送达/).waitFor()
  assert.equal(received.length,2)
  assert.equal(received[0],received[1])
  assert.equal(await count(),0)
})
