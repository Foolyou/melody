import {pair,seal,open} from './crypto.mjs'
const $=id=>document.getElementById(id)
const input=document.querySelector('textarea')
for (const art of document.querySelectorAll('.art')) {
  for (let i=0;i<29;i++) {
    const bar=document.createElement('i')
    bar.style.height=(6+Math.sin(i/28*Math.PI)**2*(36+32*Math.cos(i*.83)))+'px'
    art.append(bar)
  }
}
import {request,storage,savePending} from './store.mjs'
let keys=await request(storage().get('keys'))
let socket,client,session,last=0,timer,retry=500,verified=false,forgetting=false
let chain=Promise.resolve()
const rows=new Map(),waiting=new Map()
function status(label,ok=false) {
  $('state').textContent=label
  $('state').className=ok?'on':''
}
function render(){
  const feed=$('feed')
  const bottom=feed.scrollHeight-feed.scrollTop-feed.clientHeight<90
  const messages=$('messages')
  messages.replaceChildren()
  const ordered=[...rows.values()].sort((a,b)=>a.seq-b.seq).concat([...waiting.values()])
  $('empty').hidden=!!ordered.length
  for (const m of ordered) {
    const article=document.createElement('article')
    article.className=m.role
    const div=document.createElement('div')
    div.textContent=m.text
    const time=document.createElement('time')
    const stamp=new Date(m.stamp).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit'})
    const labels={waiting:'等待发送',pending:'电脑已收到',uncertain:'投递未确认，请核实后再发',start:'已送达',steer:'已插话'}
    time.textContent=m.role==='user'?stamp+' · '+labels[m.status]:'Melody · '+stamp
    article.append(div,time)
    messages.append(article)
  }
  if (bottom) feed.scrollTop=feed.scrollHeight
}
async function send(data) {
  const s=socket
  if (s.readyState!==1) return
  const frame=await seal(keys.user,{...data,client,session,time:Date.now()})
  if (s===socket && s.readyState===1) s.send(frame)
}
function sync(){
  return send({type:'sync',after:last})
}
async function receive(s,data) {
  if (socket!==s || forgetting) return
  if (data==='pong') return
  const m=await open(keys.bot,data).catch(()=>null)
  if (s!==socket || forgetting || !m || (m.client && m.client!==client)) return
  if (m.online) return sync()
  if (!m.client && (!verified || m.session!==session)) return
  if (m.row) {
    const row=m.row
    if (row.seq>last+1) return sync()
    last=Math.max(last,row.seq)
    const old=rows.get(row.mid)
    if (!old || old.status==='pending') rows.set(row.mid,row)
    if (waiting.delete(row.mid)) await request(storage().delete(row.mid))
    if (!m.client) render()
  }
  if (m.synced) {
    if (!m.client) return
    if (m.more) return sync()
    verified=true
    session=m.session
    s.seen=Date.now()
    clearTimeout(timer)
    if (!$('setup').hidden) {
      await request(storage().put(keys,'keys'))
      $('code').value=''
      showChat()
    }
    render()
    for (const item of waiting.values()) await send(item)
  }
  if (verified && session===m.session) {
    status(m.status==='busy'?'正在思考…':'已连接',true)
    $('hint').textContent=m.status==='silent'?'上次会话结束时没有收到完整回复，请检查。':''
  }
}
function connect(){
  const s=socket=new WebSocket(new URL('./connect',location.href).href.replace(/^http/,'ws'))
  client=crypto.randomUUID()
  session=null
  verified=false
  s.seen=Date.now()
  status('连接中…')
  clearTimeout(timer)
  timer=setTimeout(()=>{
    if (socket!==s || verified) return
    status('等待电脑上线')
    $('error').textContent='还未连接，请检查配对码和电脑上的 Bot。'
    $('link').querySelector('button').disabled=false
  },6000)
  s.onopen=()=>{
    retry=500
    s.send(keys.room)
    sync()
  }
  const heartbeat=setInterval(()=>{
    if (s!==socket || Date.now()-s.seen>55000) return s.close()
    if (Date.now()-s.seen>30000) {verified=false; status('等待电脑上线')}
    if (s.readyState===1) {s.send('ping');sync()}
  },20000)
  s.onmessage=e=>{chain=chain.then(()=>receive(s,e.data)).catch(()=>s.close())}
  s.onclose=()=>{
    clearInterval(heartbeat)
    if (socket!==s || forgetting) return
    verified=false
    status('离线 · 自动重连中')
    if (location.protocol==='https:') {
      fetch('./icon.svg',{cache:'no-store',redirect:'manual'}).then(r=>{
        if ((r.status===403 || r.type==='opaqueredirect') && socket===s) location.reload()
      }).catch(()=>{})
    }
    setTimeout(()=>{if (socket===s && !forgetting) connect()},retry)
    retry=Math.min(10000,retry*2)
  }
}
function showChat(){
  $('setup').hidden=true
  $('chat').hidden=$('forget').hidden=false
}
$('link').onsubmit=async e=>{
  e.preventDefault()
  $('error').textContent=''
  try {
    keys=await pair($('code').value.trim())
    socket?.close()
    connect()
    $('link').querySelector('button').disabled=true
  }catch(e){$('error').textContent=e.message}
}
$('forget').onclick=async()=>{
  if (!confirm('删除此浏览器的配对和待发送消息？电脑上的记录将保留。')) return
  forgetting=true
  socket.close()
  await request(storage().clear())
  if (location.protocol==='https:') await fetch('./logout',{method:'POST'})
  location.reload()
}
input.oninput=()=>{
  input.style.height='auto'
  input.style.height=(input.scrollHeight+1)+'px'
  $('compose').querySelector('button').disabled=!input.value.trim()
}
input.onkeydown=e=>{
  if (e.key==='Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault()
    $('compose').requestSubmit()
  }
}
$('compose').onsubmit=async e=>{
  e.preventDefault()
  const text=input.value.trim()
  if (!text) return
  const item={type:'message',mid:crypto.randomUUID(),role:'user',stamp:Date.now(),status:'waiting',text}
  input.value=''
  input.oninput()
  input.focus()
  $('hint').textContent=''
  let frame
  try {
    frame=await seal(keys.cache,item)
    await savePending(item.mid,frame)
  } catch(e) {
    input.value=input.value ? text+'\n'+input.value : text
    input.oninput()
    $('hint').textContent=!frame?'加密失败，消息未发送。':
      e?.name==='QuotaExceededError'?'浏览器存储空间不足，消息未发送。':'本地保存失败，消息未发送。请重试。'
    return
  }
  waiting.set(item.mid,item)
  render()
  $('feed').scrollTop=$('feed').scrollHeight
  if (verified) {
    try { await send(item) }
    catch { $('hint').textContent='消息已保存在本机，等待重新发送。' }
  }
}
document.addEventListener('visibilitychange',()=>{
  if (document.hidden || !socket) return
  socket.close()
  connect()
})
if (keys) {
  for (const mid of await request(storage().getAllKeys())) {
    if (mid!=='keys') waiting.set(mid,await open(keys.cache,await request(storage().get(mid))))
  }
  showChat()
  render()
  connect()
} else $('setup').hidden=false
