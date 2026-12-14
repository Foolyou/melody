import { WebSocket } from 'ws'
import { z } from 'zod'
import { requireThat } from '../errors.js'

export const packet = z.strictObject({
  route: z.string().regex(/^[\w-]{43}$/),
  data: z.string().max(200000),
})
export const address = z.string().regex(/^[\da-f]{64}$/)
const id = z.uuid()
const close = z.strictObject({ type: z.literal('close'), id })
export const chunk = 128 * 1024
const data = z.strictObject({
  type: z.literal('data'),
  id,
  bytes: z
    .string()
    .max(2 * chunk)
    .regex(/^[\w-]+$/),
})
export const inbound = z.discriminatedUnion('type', [
  close,
  data,
  z.strictObject({ type: z.literal('attach'), id }),
])
export const maxBridge = 48 * 1024 * 1024
export const outbound = z.discriminatedUnion('type', [close, data])
export function origin(value: string) {
  const url = new URL(value)
  requireThat(
    url.protocol === 'https:' &&
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash &&
      url.pathname === '/' &&
      value.length < 2048,
    '中继需要不含凭据或路径的 HTTPS 地址',
  )
  return url.origin
}
export type RelayState = 'disabled' | 'connecting' | 'verified' | 'offline' | 'identity' | 'uncertain'
export type Relay = { url: string; ca?: Buffer; publicKey: string; confirm?: string }
export function deliver(ws: WebSocket, data: string | Buffer) {
  if (ws.readyState !== WebSocket.OPEN) return false
  if (ws.bufferedAmount > maxBridge || Buffer.byteLength(data) > 3 * chunk) {
    ws.terminate()
    return false
  }
  ws.send(data)
  return true
}
export function transmit(ws: WebSocket, message: z.infer<typeof inbound>) {
  return deliver(ws, JSON.stringify(message))
}
export function forward(ws: WebSocket, id: string, bytes: Buffer) {
  for (let offset = 0; offset < bytes.length; offset += chunk) {
    if (
      !transmit(ws, {
        type: 'data',
        id,
        bytes: bytes.subarray(offset, offset + chunk).toString('base64url'),
      })
    )
      return false
  }
  return true
}
