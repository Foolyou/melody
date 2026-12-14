import { createServer } from 'node:https'
import type { ServerResponse, IncomingMessage } from 'node:http'
import { timingSafeEqual, randomUUID } from 'node:crypto'
import { WebSocketServer, WebSocket } from 'ws'
import { tlsPolicy, trackConnections } from '../tls-policy.js'
import { tlsFiles } from '../server/tls.js'
import { maxFrame } from '../security/stream.js'
import { address, packet, outbound, maxBridge, transmit, linkAccess } from './wire.js'
import { requireThat } from '../errors.js'

type Options = {
  key?: string
  cert?: string
  access: Buffer
  dir: string
  port: number
  host: string
  requirePQ?: boolean
}
function reply(res: ServerResponse, status: number, body = '') {
  if (res.writableEnded || res.destroyed) return
  res.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8' })
  res.end(JSON.stringify(body ? { data: body } : {}))
}

export async function startRelay(options: Options) {
  const tls = await tlsFiles(options.dir, options.cert, options.key, options.host)
  const credential = Buffer.from('Bearer ' + linkAccess(options.access))
  const waiting = new Map<string, ServerResponse>()
  const devices = new Map<string, WebSocket>()
  const upstream = new WebSocketServer({
    noServer: true,
    maxPayload: maxBridge,
    perMessageDeflate: false,
  })
  const peers = new WebSocketServer({ noServer: true, maxPayload: maxFrame, perMessageDeflate: false })
  const alive = new Set<WebSocket>()
  let bridge: WebSocket | undefined
  function monitor(ws: WebSocket) {
    ws.on('error', () => ws.terminate())
    alive.add(ws)
    ws.on('pong', () => alive.add(ws))
    ws.on('close', () => alive.delete(ws))
  }
  function closeBridge(ws: WebSocket) {
    if (bridge !== ws) return
    bridge = undefined
    for (const res of waiting.values()) reply(res, 503)
    waiting.clear()
    for (const node of devices.values()) node.terminate()
    devices.clear()
  }
  function connect(ws: WebSocket) {
    bridge = ws
    monitor(ws)
    ws.on('close', () => closeBridge(ws))
    ws.on('message', (raw) => {
      try {
        const msg = outbound.parse(JSON.parse(raw.toString()))
        if (msg.type === 'response') {
          const res = waiting.get(msg.id)
          if (res) reply(res, msg.body ? 200 : 403, msg.body)
          return
        }
        const node = devices.get(msg.id)
        if (!node || node.readyState !== WebSocket.OPEN) return
        if (msg.type === 'close' || node.bufferedAmount > maxBridge) node.close()
        else node.send(msg.frame)
      } catch {
        ws.terminate()
      }
    })
  }
  async function exchange(req: IncomingMessage, res: ServerResponse) {
    res.setHeader('Cache-Control', 'no-store')
    res.setHeader('Content-Security-Policy', "default-src 'none'; frame-ancestors 'none'")
    res.setHeader('X-Content-Type-Options', 'nosniff')
    if (req.url !== '/exchange') return reply(res, 404)
    res.setHeader('Access-Control-Allow-Origin', '*')
    res.setHeader('Access-Control-Allow-Methods', 'POST, OPTIONS')
    res.setHeader('Access-Control-Allow-Headers', 'content-type, x-melody')
    if (req.method === 'OPTIONS') return reply(res, 204)
    if (
      req.method !== 'POST' ||
      req.headers.cookie ||
      req.headers.authorization ||
      req.headers['x-melody'] !== '1' ||
      req.headers['content-type'] !== 'application/json'
    )
      return reply(res, 400)
    const parts: Buffer[] = []
    let size = 0
    for await (const part of req) {
      size += part.length
      if (size > 210000) return reply(res, 413)
      parts.push(part)
    }
    const id = randomUUID()
    const data = packet.parse(JSON.parse(Buffer.concat(parts).toString()))
    if (!bridge || waiting.size >= 128 || !transmit(bridge, { type: 'request', id, packet: data }))
      return reply(res, 503)
    waiting.set(id, res)
    const timer = setTimeout(() => reply(res, 504), 12000)
    res.on('close', () => {
      clearTimeout(timer)
      waiting.delete(id)
    })
  }
  const server = createServer(
    {
      key: tls.key,
      cert: tls.cert,
      ...tlsPolicy(!!options.requirePQ),
      requestTimeout: 15000,
      headersTimeout: 8000,
    },
    (req, res) => {
      void exchange(req, res).catch(() => reply(res, 400))
    },
  )
  const disconnect = trackConnections(server)
  server.on('upgrade', (req, socket, head) => {
    if (req.headers.origin || req.headers.cookie) return socket.destroy()
    if (req.url === '/sync') {
      const supplied = Buffer.from(req.headers.authorization || '')
      if (bridge || supplied.length !== credential.length || !timingSafeEqual(supplied, credential))
        return socket.destroy()
      upstream.handleUpgrade(req, socket, head, connect)
      return
    }
    const route = address.safeParse(req.headers['x-melody-route'])
    const master = bridge
    if (!master || req.url !== '/node' || !route.success || devices.size >= 64) return socket.destroy()
    peers.handleUpgrade(req, socket, head, (ws) => {
      monitor(ws)
      const id = randomUUID()
      devices.set(id, ws)
      ws.on('close', () => {
        devices.delete(id)
        transmit(master, { type: 'close', id })
      })
      ws.on('message', (raw) => {
        if (!transmit(master, { type: 'data', id, frame: raw.toString() })) ws.terminate()
      })
      if (!transmit(master, { type: 'attach', id, address: route.data })) ws.terminate()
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
    for (const group of [upstream, peers])
      for (const ws of group.clients) {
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
    connected: () => bridge?.readyState === WebSocket.OPEN,
    async close() {
      clearInterval(check)
      if (bridge) closeBridge(bridge)
      const closing = [upstream, peers].map(
        (group) =>
          new Promise<void>((resolve) => {
            for (const ws of group.clients) ws.terminate()
            group.close(() => resolve())
          }),
      )
      const done = new Promise<void>((resolve) => server.close(() => resolve()))
      disconnect()
      await Promise.all([done, ...closing])
      credential.fill(0)
    },
  }
}
