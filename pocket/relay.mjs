import {createServer} from 'node:http'
import {createHash,timingSafeEqual} from 'node:crypto'
import {readFileSync} from 'node:fs'
import {WebSocketServer} from 'ws'
import {Ticket} from './ticket.mjs'

const files=new Map(['index.html','style.css','app.mjs','crypto.mjs','icon.svg','store.mjs','scan.html','scan.mjs'].map(name=>[
  '/'+name,readFileSync(new URL('./web/'+name,import.meta.url))
]))
const mime={html:'text/html; charset=utf-8',css:'text/css',svg:'image/svg+xml',mjs:'text/javascript'}
export function relay({PUBLIC_ORIGIN:origin,BOT_HASH:hash,AUTH_USER_HASH:expected}) {
  if(!/^[a-f0-9]{64}$/.test(expected)) throw Error('Missing authorized user')
  function authorized(req) {
    const user=req.headers['remote-user']
    return !!user && createHash('sha256').update(user).digest('hex')===expected
  }
  const url=new URL(origin)
  if(url.protocol!=='https:' || url.origin!==origin || !/^[a-f0-9]{64}$/.test(hash)) throw Error('Invalid relay configuration')
  const ticket=new Ticket()
  function bot(req) {
    const token=req.headers.authorization?.match(/^Bearer ([\w-]{43})$/)?.[1]
    return !!token && !req.headers.origin && timingSafeEqual(createHash('sha256').update(token).digest(),Buffer.from(hash,'hex'))
  }
  const server=createServer(async(req,res)=>{
    const deny=()=>res.writeHead(403).end()
    res.setHeader('Cache-Control','no-store')
    res.setHeader('Referrer-Policy','no-referrer')
    res.setHeader('X-Content-Type-Options','nosniff')
    res.setHeader('Content-Security-Policy',"default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; connect-src 'self' wss://"+url.host+"; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
    try {
      if(req.headers.host!==url.host) return deny()
      if(req.method==='POST'){
        if(req.url==='/issue' && bot(req) && req.headers['content-length']==='108'){
          let body=''
          for await(const chunk of req) body+=chunk
          const data=/^([a-f0-9]{64})\.([\w-]{43})$/.exec(body)
          if(!data) return deny()
          ticket.issue(data[1],data[2])
          return res.writeHead(204).end()
        }
        if(req.headers.origin!==origin || !authorized(req)) return deny()
        if(req.url==='/logout') return res.writeHead(204).end()
        if(req.url!=='/redeem' || req.headers['content-length']!=='64' || req.headers['content-type']!=='application/octet-stream') return deny()
        let id=''
        for await(const chunk of req) id+=chunk
        const key=ticket.redeem(id)
        return key ? res.writeHead(200,{'Content-Type':'text/plain'}).end(key) : res.writeHead(410).end()
      }
      if(req.method!=='GET') return deny()
      if(!['/scan','/scan.mjs'].includes(req.url) && !authorized(req)) {
        return deny()
      }
      const file=req.url==='/'?'/index.html':['/scan','/finish'].includes(req.url)?'/scan.html':req.url
      if(!files.has(file)) return deny()
      res.writeHead(200,{'Content-Type':mime[file.split('.').pop()]}).end(files.get(file))
    } catch {if(!res.headersSent) res.writeHead(403);res.end()}
  })
  const hub=new WebSocketServer({noServer:true,maxPayload:65536})
  server.on('upgrade',(req,socket,head)=>{
    const machine=bot(req)
    if(req.url!==(machine?'/machine':'/connect')||req.headers.host!==url.host||hub.clients.size>=12||
      (!machine && (req.headers.origin!==origin||!authorized(req)))) return socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n')
    hub.handleUpgrade(req,socket,head,ws=>{
      ws.on('error',()=>ws.terminate())
      if(!machine) {
        const timer=setTimeout(()=>ws.terminate(),300000)
        ws.on('close',()=>clearTimeout(timer))
      }
      ws.on('message',(bytes,binary)=>{
        if(binary || (!machine && !authorized(req))) return ws.close(1008)
        const data=bytes.toString()
        if(data==='ping') return ws.send('pong')
        if(!ws.room) {
          if(!/^[a-f0-9]{64}$/.test(data)) return ws.close(1008)
          ws.room=data
          return
        }
        for(const peer of hub.clients) if(peer!==ws && ws.room===peer.room && peer.readyState===1) {
          if(peer.bufferedAmount>1048576) peer.terminate()
          else peer.send(data)
        }
      })
    })
  })
  return server
}

if(import.meta.main) relay(process.env).listen('/run/melody-pocket/http.sock')
