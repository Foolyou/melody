import { createHmac } from 'node:crypto'
import { WebSocket } from 'ws'
import { z } from 'zod'
import { requireThat } from '../errors.js'
import { maxFrame } from '../security/stream.js'

export const packet = z.strictObject({
  route: z.string().regex(/^[\w-]{43}$/),
  data: z.string().max(200000),
})
export const address = z.string().regex(/^[\da-f]{64}$/)
const id = z.uuid()
const close = z.strictObject({ type: z.literal('close'), id })
const data = z.strictObject({ type: z.literal('data'), id, frame: z.string().max(maxFrame) })
export const inbound = z.discriminatedUnion('type', [
  close,
  data,
  z.strictObject({ type: z.literal('request'), id, packet }),
  z.strictObject({ type: z.literal('attach'), id, address }),
])
export const maxBridge = 32 * 1024 * 1024
export const outbound = z.discriminatedUnion('type', [
  close,
  data,
  z.strictObject({ type: z.literal('response'), id, body: z.string().max(maxBridge) }),
])
export const linkAccess = (key: Buffer) =>
  createHmac('sha384', key).update('melody-relay-v1').digest('base64url')
export function origin(value: string) {
  const url = new URL(value)
  requireThat(
    url.protocol === 'https:' &&
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash &&
      url.pathname === '/',
    '中继需要不含凭据或路径的 HTTPS 地址',
  )
  return url.origin
}
export type Relay = { url: string; ca?: Buffer }
export function transmit(ws: WebSocket, packet: z.infer<typeof inbound> | z.infer<typeof outbound>) {
  if (ws.readyState !== WebSocket.OPEN) return false
  const data = JSON.stringify(packet)
  if (ws.bufferedAmount > maxBridge || Buffer.byteLength(data) > maxBridge) {
    ws.terminate()
    return false
  }
  ws.send(data)
  return true
}
