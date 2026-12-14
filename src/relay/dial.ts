import { randomUUID } from 'node:crypto'
import type { TLSSocket } from 'node:tls'
import { WebSocket } from 'ws'
import { tlsPolicy } from '../tls-policy.js'
import { requireThat } from '../errors.js'
import { bind, type ProofKey } from './keys.js'
import { chunk, deliver, origin, type Relay } from './wire.js'
import { challengeFor, checkRelay, ready, type Greeting } from './proof.js'

export function dial(
  options: Relay,
  connected: (ws: WebSocket) => void,
  invalid: () => void,
  connector?: ProofKey,
) {
  const url = new URL(connector ? '/v2/sync' : '/v2/link', origin(options.url))
  url.protocol = 'wss:'
  const ws = new WebSocket(url, {
    ca: options.ca,
    ...tlsPolicy(),
    handshakeTimeout: 10000,
    perMessageDeflate: false,
    maxPayload: 3 * chunk,
    followRedirects: false,
    rejectUnauthorized: true,
  })
  const hello: Greeting = { version: 2, role: connector ? 'sync' : 'link', random: randomUUID() }
  const timer = setTimeout(() => ws.terminate(), 11500)
  let channel = ''
  let failed = false
  function reject() {
    if (!failed) invalid()
    failed = true
    ws.terminate()
  }
  ws.on('error', (err) => {
    if (/CERT|VERIFY|SELF_SIGNED|UNABLE_TO_GET/.test((err as NodeJS.ErrnoException).code ?? '')) reject()
  })
  ws.on('close', () => clearTimeout(timer))
  ws.once('upgrade', (res) => {
    try {
      channel = bind(res.socket as TLSSocket)
    } catch {
      reject()
    }
  })
  ws.once('open', () => {
    if (!channel) return reject()
    ws.once('message', (data, binary) => {
      const authenticate = async () => {
        requireThat(!binary && data.toString().length < 512, '中继挑战无效')
        const nonce = await checkRelay(hello, JSON.parse(data.toString()), options.publicKey, channel)
        if (ws.readyState !== WebSocket.OPEN) return
        if (connector) {
          ws.once('message', (data, binary) => {
            try {
              requireThat(!binary && data.toString().length < 128, '中继确认无效')
              ready.parse(JSON.parse(data.toString()))
              clearTimeout(timer)
              connected(ws)
            } catch {
              reject()
            }
          })
          deliver(
            ws,
            JSON.stringify({
              signature: connector.prove(challengeFor('coordinator', hello, nonce, channel)),
            }),
          )
        } else {
          deliver(ws, JSON.stringify({ ready: true }))
          clearTimeout(timer)
          connected(ws)
        }
      }
      void authenticate().catch(reject)
    })
    deliver(ws, JSON.stringify(hello))
  })
  return ws
}
