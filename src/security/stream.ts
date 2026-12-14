import { z } from 'zod'
import { SignedStream, type Identity, type Pair } from './identity.js'
import { importRoot, open, seal } from './channel.js'
import { id } from '../storage.js'
import { requireThat } from '../errors.js'

const challenge = z.strictObject({ nonce: z.uuid() })
export const maxFrame = 10 * 1024 * 1024
export type Wire = { write: (raw: string) => void; end: (code: number) => void }

export function stream(
  role: 'coordinator' | 'node',
  self: Identity,
  peer: Pair,
  seed: string,
  wire: Wire,
  accept: (message: unknown) => void,
  ready?: () => void,
) {
  const coordinator = role === 'coordinator'
  const nonce = id()
  const root = importRoot(seed)
  const outgoing = coordinator ? 'node-response' : 'node-request'
  const incoming = coordinator ? 'node-request' : 'node-response'
  let signed: SignedStream | undefined
  let closed = false
  let sending = Promise.resolve()
  let reading = Promise.resolve()
  let pending = 0
  let queued = 0
  let lastSent = 0
  let lastReceived = 0
  let heartbeat: NodeJS.Timeout | undefined
  const timeout = setTimeout(fail, 20_000)
  function close() {
    clearTimeout(timeout)
    clearInterval(heartbeat)
    closed = true
  }
  function fail() {
    if (closed) return
    close()
    wire.end(4000)
  }
  function push<T>(promise: Promise<T>, op: () => Promise<void>) {
    if (++pending > 512) fail()
    return promise
      .then(async () => {
        if (!closed) await op()
      })
      .catch(fail)
      .finally(() => {
        pending--
      })
  }
  function send(value: unknown) {
    if (closed || !signed) return
    const frame = signed.issue(value)
    lastSent = Date.now()
    sending = push(sending, async () => {
      const packet = await seal(await root, outgoing, frame)
      requireThat(packet.length <= maxFrame, '密文过长')
      if (!closed) wire.write(packet)
    })
  }
  function check() {
    if (Date.now() - lastReceived > 45_000) return fail()
    if (Date.now() - lastSent >= 15_000) send(null)
  }
  wire.write(JSON.stringify({ nonce }))
  return {
    close,
    end() {
      void sending.then(() => {
        if (!closed) {
          close()
          wire.end(4003)
        }
      })
    },
    send,
    read(raw: string) {
      queued += Buffer.byteLength(raw)
      if (queued > 3 * maxFrame) return fail()
      reading = push(reading, async () => {
        queued -= Buffer.byteLength(raw)
        if (!signed) {
          const other = challenge.parse(JSON.parse(raw)).nonce
          const session = coordinator ? nonce + ':' + other : other + ':' + nonce
          signed = new SignedStream(self, peer, session, role)
          ready?.()
          return
        }
        const value = signed.accept(await open(await root, incoming, raw))
        if (closed) return
        if (value !== null) accept(value)
        else requireThat(!!lastReceived, '尚未完成身份确认')
        if (closed) return
        lastReceived = Date.now()
        if (!heartbeat) {
          clearTimeout(timeout)
          heartbeat = setInterval(check, 15_000)
          heartbeat.unref()
        }
      })
    },
  }
}
