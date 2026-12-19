import { DatabaseSync } from 'node:sqlite'
import { mkdirSync } from 'node:fs'
import { join,resolve } from 'node:path'
import { homedir } from 'node:os'
import WebSocket from 'ws'
import { pair,open,seal } from './web/crypto.mjs'
import { connectCodex } from './codex.mjs'

const endpoint=new URL(process.env.POCKET_URL)
if (endpoint.protocol!=='https:' || endpoint.href!==endpoint.origin+'/pocket/') throw Error('Invalid relay URL')
const home=resolve(process.env.POCKET_HOME || join(homedir(),'.melody-pocket',endpoint.host.replaceAll(':','-')))
const cwd=join(home,'empty')
mkdirSync(cwd,{recursive:true,mode:0o700})
const keys=await pair(process.env.POCKET_PAIR)
delete process.env.POCKET_PAIR
const db=new DatabaseSync(join(home,'messages.sqlite'))
db.exec(`PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; CREATE TABLE IF NOT EXISTS bot(id INTEGER PRIMARY KEY, thread TEXT);
CREATE TABLE IF NOT EXISTS log(seq INTEGER PRIMARY KEY, mid TEXT UNIQUE, role TEXT, text TEXT, stamp INTEGER, status TEXT);
UPDATE log SET status='uncertain' WHERE status='pending'; COMMIT`)
const history=db.prepare('SELECT * FROM log WHERE seq>? ORDER BY seq LIMIT 40')
const add=db.prepare('INSERT OR IGNORE INTO log(mid,role,text,stamp,status) VALUES(?,?,?,?,?)')
const find=db.prepare('SELECT * FROM log WHERE mid=?')
let stopping=false
process.once('SIGTERM',()=>{stopping=true})
process.once('SIGINT',()=>{stopping=true})
let status='offline', ws, session, incoming=Promise.resolve(), outgoing=Promise.resolve(), delay=800
function push(data) {
  const socket=ws
  if (socket?.readyState!==1) return
  const payload={...data,session,status}
  outgoing=outgoing.then(async()=>{
    const frame=await seal(keys.bot,payload)
    if (socket.readyState===1) socket.send(frame)
  }).catch(()=>socket.terminate())
}
function broadcast(mid) {
  push({row:find.get(mid)})
}
process.on('unhandledRejection',()=>{console.error('本地会话失败，请检查 Codex 登录并重启。');process.exit(1)})
const deliver=await connectCodex({
  cwd,threadId:db.prepare('SELECT thread FROM bot WHERE id=1 AND EXISTS(SELECT 1 FROM log)').get()?.thread,
  saveThread:id=>db.prepare('INSERT OR REPLACE INTO bot VALUES(1,?)').run(id),
  message(id,text) {
    const mid='bot-'+id
    add.run(mid,'bot',text,Date.now(),'sent')
    broadcast(mid)
  },
  state(s){status=s;push({})},
  end(){if(stopping) process.exit(0);console.error('Codex 已停止，请检查本机登录与 CLI 版本。');process.exit(1)}
}).catch(err=>{console.error('无法启动固定会话',err.message.split(' ')[0]);process.exit(1)})

const valid=id=>typeof id==='string' && /^[a-f0-9-]{36}$/.test(id)
async function receive(m) {
  if (!m || !valid(m.client)) return
  if (m.type==='sync' && Number.isSafeInteger(m.after) && m.after>=0) {
    const page=history.all(m.after)
    for (const row of page) push({row,client:m.client})
    push({client:m.client,synced:true,more:page.length===40})
    return
  }
  if (m.session!==session || m.type!=='message' || !valid(m.mid) || typeof m.text!=='string' ||
      !m.text.trim() || m.text.length>4000 || !Number.isFinite(m.time) || Math.abs(m.time-Date.now())>120000) return
  const inserted=add.run(m.mid,'user',m.text,Date.now(),'pending').changes
  if (!inserted) return broadcast(m.mid)
  let result='uncertain'
  try { result=await deliver(m.text) } catch {}
  db.prepare('UPDATE log SET status=? WHERE mid=?').run(result,m.mid)
  broadcast(m.mid)
  console.log('消息状态',result)
}
const headers={}
{
  const stopPath=join(home,'remote.stop')
  const started=Date.now()
  const {statSync}=await import('node:fs')
  setInterval(()=>{
    if (statSync(stopPath,{throwIfNoEntry:false})?.mtimeMs>=started) {
      ws?.terminate()
      process.emit('SIGTERM')
      setTimeout(()=>process.exit(0),2000).unref()
    }
  },1500)
  const token=process.env.POCKET_BOT_TOKEN
  if (!/^[\w-]{43}$/.test(token||'')) throw Error('Missing bot credential')
  headers.Authorization='Bearer '+token
  delete process.env.POCKET_BOT_TOKEN
}
function connect(){
  const url=new URL('machine',endpoint)
  url.protocol='wss:'
  const socket=ws=new WebSocket(url,{headers,handshakeTimeout:12000,maxPayload:65536})
  const nonce=session=crypto.randomUUID()
  let seen=Date.now()
  const heartbeat=setInterval(()=>{
    if (Date.now()-seen>65000) socket.terminate()
    else if (socket.readyState===1) socket.send('ping')
  },25000)
  socket.on('open',()=>{
    delay=800
    socket.send(keys.room)
    push({online:true})
    console.log('已连接中继')
  })
  socket.on('message',raw=>{
    const frame=raw.toString()
    if (frame==='pong') {seen=Date.now();return}
    incoming=incoming.then(async()=>{
      const m=await open(keys.user,frame).catch(()=>null)
      if (m && nonce===session) await receive(m)
    })
  })
  socket.on('error',()=>{})
  socket.on('close',()=>{
    clearInterval(heartbeat)
    session=null
    if(stopping) return
    console.log('中继断开，正在重连')
    setTimeout(connect,delay)
    delay=Math.min(15000,delay*2)
  })
}
connect()
