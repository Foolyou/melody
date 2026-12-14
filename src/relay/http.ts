import { createServer } from 'node:https'
import { randomUUID } from 'node:crypto'
import { WebSocketServer, WebSocket } from 'ws'
import { tlsPolicy, trackConnections } from '../tls-policy.js'
import { tlsFiles } from '../server/tls.js'
import { browserPublicKey } from '../security/verify.js'
import { requireThat } from '../errors.js'
import { outbound, chunk, deliver, transmit, forward } from './wire.js'
import { bind, checkConnector, present, relayIdentity } from './keys.js'
import { greeting, ready } from './proof.js'

type Options = {
  key?: string
  cert?: string
  authority: string
  dir: string
  port: number
  host: string
  requirePQ?: boolean
}
export async function startRelay(options: Options) {
  browserPublicKey(options.authority)
  const tls = await tlsFiles(options.dir, options.cert, options.key, options.host)
  const identity = relayIdentity(options.dir)
  requireThat(options.authority !== identity.publicKey, '请分开保管中继和连接身份')
  const clients = new WebSocketServer({
    noServer: true,
    maxPayload: 3 * chunk,
    perMessageDeflate: false,
  })
  const tunnels = new Map<string, WebSocket>()
  const alive = new Set<WebSocket>()
  let upstream: WebSocket | undefined
  function connect(ws: WebSocket) {
    if (upstream) return ws.terminate()
    upstream = ws
    ws.on('close', () => {
      if (upstream !== ws) return
      upstream = undefined
      for (const peer of tunnels.values()) peer.terminate()
      tunnels.clear()
    })
    ws.on('message', (raw, binary) => {
      try {
        if (binary || ws !== upstream) return ws.terminate()
        const msg = outbound.parse(JSON.parse(raw.toString()))
        const peer = tunnels.get(msg.id)
        if (!peer) return
        if (msg.type === 'close') peer.terminate()
        else deliver(peer, Buffer.from(msg.bytes, 'base64url'))
      } catch {
        ws.terminate()
      }
    })
    deliver(ws, JSON.stringify({ ready: true }))
  }
  function attach(ws: WebSocket) {
    const bridge = upstream
    if (!bridge || tunnels.size >= 96) return ws.terminate()
    const id = randomUUID()
    tunnels.set(id, ws)
    ws.on('close', () => {
      tunnels.delete(id)
      transmit(bridge, { type: 'close', id })
    })
    ws.on('message', (bytes, binary) => {
      if (!binary || !Buffer.isBuffer(bytes) || !bytes.length || !forward(bridge, id, bytes))
        ws.terminate()
    })
    if (!transmit(bridge, { type: 'attach', id })) ws.terminate()
  }
  const server = createServer(
    {
      key: tls.key,
      cert: tls.cert,
      ...tlsPolicy(!!options.requirePQ),
      requestTimeout: 12000,
      headersTimeout: 8000,
    },
    (_, res) => {
      res.writeHead(404, {
        'Content-Type': 'application/json',
        'Cache-Control': 'no-store',
        'Content-Security-Policy': "default-src 'none'; frame-ancestors 'none'",
        'X-Content-Type-Options': 'nosniff',
      })
      res.end('{}')
    },
  )
  const disconnect = trackConnections(server)
  server.on('upgrade', (req, socket, head) => {
    const web = req.headers.origin === 'null'
    const sync = req.url === '/v2/sync'
    if (
      (!sync && req.url !== '/v2/link') ||
      req.headers.authorization ||
      req.headers.cookie ||
      req.headers.referer ||
      (req.headers.origin !== undefined && (!web || sync)) ||
      clients.clients.size >= 144
    )
      return socket.destroy()
    let channel: string
    try {
      channel = web ? '' : bind(req.socket as import('node:tls').TLSSocket)
    } catch {
      return socket.destroy()
    }
    clients.handleUpgrade(req, socket, head, (ws) => {
      const timer = setTimeout(() => ws.terminate(), 8000)
      ws.on('error', () => ws.terminate())
      ws.on('close', () => {
        clearTimeout(timer)
        alive.delete(ws)
      })
      alive.add(ws)
      ws.on('pong', () => alive.add(ws))
      ws.once('message', (raw, binary) => {
        try {
          requireThat(!binary && raw.toString().length < 512, '握手无效')
          const hello = greeting.parse(JSON.parse(raw.toString()))
          requireThat(hello.role === (sync ? 'sync' : web ? 'browser' : 'link'), '角色不匹配')
          const proof = present(identity, hello, channel)
          ws.once('message', (raw, binary) => {
            try {
              requireThat(!binary && raw.toString().length < 512, '握手无效')
              const body = JSON.parse(raw.toString())
              clearTimeout(timer)
              if (sync) {
                checkConnector(options.authority, hello, proof.nonce, channel, body)
                connect(ws)
              } else {
                ready.parse(body)
                attach(ws)
              }
            } catch {
              ws.terminate()
            }
          })
          deliver(ws, JSON.stringify(proof))
        } catch {
          ws.terminate()
        }
      })
    })
  })
  await new Promise<void>((resolve, reject) => {
    server.once('error', reject)
    server.listen(options.port, options.host, () => {
      server.off('error', reject)
      resolve()
    })
  })
  const local = server.address()
  requireThat(local && typeof local !== 'string', '中继服务启动失败')
  const check = setInterval(() => {
    for (const ws of clients.clients) {
      if (!alive.delete(ws)) ws.terminate()
      else if (ws.readyState === WebSocket.OPEN) ws.ping()
    }
  }, 12000)
  check.unref()
  return {
    port: local.port,
    cert: tls.cert,
    fingerprint: tls.fingerprint,
    certFile: tls.certFile,
    publicKey: identity.publicKey,
    connected: () => upstream?.readyState === WebSocket.OPEN,
    async close() {
      clearInterval(check)
      for (const ws of clients.clients) ws.terminate()
      const closing = new Promise<void>((resolve) => clients.close(() => resolve()))
      const done = new Promise<void>((resolve) => server.close(() => resolve()))
      disconnect()
      await Promise.all([done, closing])
    },
  }
}
