import type { relayEnrollment } from './enrollment.js'
import { z } from 'zod'
import { WebSocket } from 'ws'
import {
  address,
  forward,
  inbound,
  packet,
  transmit,
  type Relay,
  type RelayState,
} from '../relay/wire.js'
import { dial } from '../relay/dial.js'
import type { ProofKey } from '../relay/keys.js'
import { mismatch } from '../relay/proof.js'
import { tlsContext, tunnel, type Tunnel } from '../security/tunnel.js'
import { maxFrame, type Wire } from '../security/stream.js'
import type { Exchange } from './exchange.js'
import type { acceptNode } from './nodes.js'
import { requireThat } from '../errors.js'
import type { journal } from '../security/audit.js'

const clientMessage = z.strictObject({ id: z.uuid(), packet })
const node = z.strictObject({ node: address })
export type BridgeOptions = Relay & { connector: ProofKey; status?: (message: string) => void }
export function bridge(
  options: BridgeOptions,
  keys: { key: string; cert: string },
  exchange: Exchange,
  attach: (route: string, wire: Wire) => ReturnType<typeof acceptNode>,
  audit: ReturnType<typeof journal>,
  state: (state: RelayState) => void,
  enrollment: ReturnType<typeof relayEnrollment>,
) {
  const context = tlsContext(keys)
  let stopped = false
  let timer: NodeJS.Timeout | undefined
  let current: WebSocket | undefined
  let delay = 500
  const links = new Map<string, Tunnel>()
  function clear() {
    for (const link of links.values()) link.close()
    links.clear()
  }
  function connect() {
    if (stopped) return
    let denied = false
    function invalid() {
      if (stopped || denied) return
      denied = true
      audit('relay', 'denied')
      state('identity')
      options.status?.(mismatch)
    }
    const ws = dial(options, connected, invalid, options.connector)
    current = ws
    let requests = 0
    let lastSeen = Date.now()
    const heartbeat = setInterval(() => {
      if (Date.now() - lastSeen > 40000) ws.terminate()
    }, 15000)
    ws.on('ping', () => {
      lastSeen = Date.now()
    })
    function connected() {
      if (stopped || ws !== current) return ws.terminate()
      delay = 500
      state('verified')
      audit('relay', 'verified')
      options.status?.('密文中继已连接 · 身份已核验')
      ws.on('message', (raw, binary) => {
        if (stopped || ws !== current) return
        lastSeen = Date.now()
        try {
          if (binary) throw new Error()
          const msg = inbound.parse(JSON.parse(raw.toString()))
          const id = msg.id
          if (msg.type === 'attach') {
            requireThat(!links.has(id) && links.size < 96, '通道过多或重复')
            let manager: ReturnType<typeof acceptNode> | undefined
            let channel = ''
            let join: ReturnType<typeof enrollment> | undefined
            let joining = false
            let isClient = false
            let pending = 0
            let timeout = setTimeout(() => link.close(), 20000)
            const link = tunnel(
              {
                write(bytes) {
                  if (!forward(ws, id, bytes)) link.close()
                },
                close() {
                  clearTimeout(timeout)
                  manager?.close()
                  links.delete(id)
                  transmit(ws, { type: 'close', id })
                },
              },
              context,
              (_, binding) => {
                channel = binding
              },
              (text) => {
                if (join) {
                  if (joining) return link.close()
                  joining = true
                  void join(JSON.parse(text))
                    .then((reply) => {
                      if (!stopped && links.get(id) === link) link.send(JSON.stringify(reply))
                    })
                    .catch(() => link.close())
                  return
                }
                clearTimeout(timeout)
                if (manager) {
                  manager.read(text)
                  return
                }
                const data = JSON.parse(text)
                if (!isClient && data.join) {
                  join = enrollment(channel)
                  joining = true
                  timeout = setTimeout(() => link.close(), 65000)
                  void join(data)
                    .then((reply) => {
                      if (stopped || links.get(id) !== link) return
                      joining = reply.status !== 200
                      link.send(JSON.stringify(reply))
                    })
                    .catch(() => link.close())
                  return
                }
                if (!isClient && data.node) {
                  manager = attach(node.parse(data).node, { write: link.send, end: link.close })
                  return
                }
                isClient = true
                const request = clientMessage.parse(data)
                requireThat(requests < 128 && pending < 16, '请求过多')
                requests++
                pending++
                void exchange
                  .answer(request.packet)
                  .catch(() => '')
                  .then((data) => {
                    if (!stopped && links.get(id) === link)
                      link.send(JSON.stringify({ id: request.id, data }))
                  })
                  .finally(() => {
                    requests--
                    pending--
                  })
              },
              () => {
                if (stopped) return
                audit('connection', 'uncertain')
                state('uncertain')
              },
              () => (manager ? maxFrame + 4096 : join ? 32768 : 256 * 1024),
            )
            links.set(id, link)
          } else if (msg.type === 'close') links.get(id)?.close()
          else links.get(id)?.read(Buffer.from(msg.bytes, 'base64url'))
        } catch {
          audit('packet', 'denied')
          ws.terminate()
        }
      })
    }
    ws.on('close', () => {
      clearInterval(heartbeat)
      if (stopped || ws !== current) return
      clear()
      if (!denied) {
        audit('relay', 'offline')
        state('offline')
        options.status?.('中继不可达，保留直连。原任务结果待核对。')
      }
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
