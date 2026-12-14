import { WebSocket } from 'ws'
import { inbound, linkAccess, maxBridge, origin, transmit, type Relay } from '../relay/wire.js'
import { tlsPolicy } from '../tls-policy.js'
import type { Wire } from '../security/stream.js'
import type { Exchange } from './exchange.js'
import type { acceptNode } from './nodes.js'

export type BridgeOptions = Relay & { access: Buffer; status?: (message: string) => void }
export function bridge(
  options: BridgeOptions,
  exchange: Exchange,
  attach: (route: string, wire: Wire) => ReturnType<typeof acceptNode>,
) {
  const url = new URL('/sync', origin(options.url))
  url.protocol = 'wss:'
  let stopped = false
  let timer: NodeJS.Timeout | undefined
  let current: WebSocket | undefined
  let delay = 500
  const links = new Map<string, ReturnType<typeof acceptNode>>()
  function clear() {
    for (const link of links.values()) link.close()
    links.clear()
  }
  function connect() {
    if (stopped) return
    const ws = new WebSocket(url, {
      ca: options.ca,
      headers: { authorization: 'Bearer ' + linkAccess(options.access) },
      ...tlsPolicy(),
      handshakeTimeout: 10000,
      perMessageDeflate: false,
      maxPayload: maxBridge,
    })
    let requests = 0
    let lastSeen = Date.now()
    const heartbeat = setInterval(() => {
      if (Date.now() - lastSeen > 40000) ws.terminate()
    }, 15000)
    current = ws
    ws.on('open', () => {
      delay = 500
      options.status?.('密文中继已连接')
    })
    ws.on('ping', () => {
      lastSeen = Date.now()
    })
    ws.on('message', (raw) => {
      if (stopped || ws !== current) return
      lastSeen = Date.now()
      try {
        const msg = inbound.parse(JSON.parse(raw.toString()))
        const id = msg.id
        if (msg.type === 'request') {
          if (requests >= 128) {
            transmit(ws, { type: 'response', id, body: '' })
            return
          }
          requests++
          void exchange
            .answer(msg.packet)
            .catch(() => '')
            .then((body) => transmit(ws, { type: 'response', id, body }))
            .finally(() => {
              requests--
            })
        } else if (msg.type === 'attach') {
          if (links.has(id) || links.size >= 64) {
            ws.terminate()
            return
          }
          try {
            const link = attach(msg.address, {
              write: (frame) => {
                transmit(ws, { type: 'data', id, frame })
              },
              end: () => {
                links.get(id)?.close()
                links.delete(id)
                transmit(ws, { type: 'close', id })
              },
            })
            links.set(id, link)
          } catch {
            transmit(ws, { type: 'close', id })
          }
        } else if (msg.type === 'close') {
          links.get(id)?.close()
          links.delete(id)
        } else links.get(id)?.read(msg.frame)
      } catch {
        ws.terminate()
      }
    })
    ws.on('error', () => {})
    ws.on('close', () => {
      clearInterval(heartbeat)
      if (stopped || ws !== current) return
      clear()
      options.status?.('中继不可达，保留直连。请核对中继地址、连接密钥和证书。')
      timer = setTimeout(connect, delay)
      delay = Math.min(delay * 2, 12000)
    })
  }
  connect()
  return () => {
    stopped = true
    clearTimeout(timer)
    clear()
    current?.terminate()
  }
}
