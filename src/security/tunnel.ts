import { bind } from '../relay/keys.js'
import { Duplex } from 'node:stream'
import { connect, createSecureContext, TLSSocket, type SecureContext } from 'node:tls'
import { constants } from 'node:crypto'
import { kem, tlsPolicy } from '../tls-policy.js'
import { requireThat } from '../errors.js'
import { trustCertificate, tunnelName } from './certificate.js'
import { chunk, maxBridge } from '../relay/wire.js'

export interface Pipe {
  write: (bytes: Buffer) => void
  close: () => void
}
export type Tunnel = ReturnType<typeof tunnel>
const block = 4096
const limit = 32 * 1024 * 1024
export function padded(text: string) {
  const length = Buffer.byteLength(text)
  const size = Math.ceil((length + 4) / block) * block
  requireThat(length > 0 && size <= limit, '消息超出通道上限')
  const out = Buffer.alloc(size, 32)
  out.writeUInt32BE(size - 4)
  out.write(text, 4)
  return out
}
export function tlsContext(keys: { key: string; cert: string }) {
  return createSecureContext({
    ...tlsPolicy(),
    key: keys.key,
    cert: keys.cert,
    secureOptions: constants.SSL_OP_NO_TICKET,
  })
}
export function tunnel(
  pipe: Pipe,
  peer: SecureContext | string,
  ready: (send: (text: string) => void, binding: string) => void,
  receive: (text: string) => void,
  invalid: () => void,
  receiveLimit: () => number = () => limit,
) {
  let closed = false
  let secure = false
  let pushed = 0
  function reject() {
    if (!closed) {
      invalid()
      close()
    }
  }
  const raw = new Duplex({
    read() {},
    write(data: Buffer, _, cb) {
      try {
        if (!closed) for (let i = 0; i < data.length; i += chunk) pipe.write(data.subarray(i, i + chunk))
        cb()
      } catch {
        cb(new Error('内部通道写入失败'))
      }
    },
  })
  raw.on('error', reject)
  const client = typeof peer === 'string'
  const cert = client ? trustCertificate(peer) : undefined
  const socket =
    typeof peer === 'string'
      ? connect({
          socket: raw,
          servername: tunnelName,
          ca: cert!.toString(),
          ...tlsPolicy(),
          rejectUnauthorized: true,
        })
      : new TLSSocket(raw, { isServer: true, secureContext: peer })
  const timer = setTimeout(reject, 12500)
  function close() {
    if (closed) return
    closed = true
    clearTimeout(timer)
    socket.destroy()
    raw.destroy()
    pipe.close()
  }
  function send(text: string) {
    if (!secure || closed) return
    try {
      if (socket.writableLength > maxBridge) return reject()
      socket.write(padded(text))
    } catch {
      reject()
    }
  }
  socket.on('error', reject)
  socket.on('close', close)
  socket.once(client ? 'secureConnect' : 'secure', () => {
    try {
      requireThat(socket.getProtocol() === 'TLSv1.3' && !socket.isSessionReused(), '通道版本不匹配')
      if (client) {
        const group = socket.getEphemeralKeyInfo()
        requireThat(group && 'name' in group && group.name === kem, '内部通道未协商混合组')
        requireThat(
          socket.authorized && socket.getPeerCertificate().raw.equals(cert!.raw),
          '协调端内部证书已变更',
        )
      }
      clearTimeout(timer)
      secure = true
      ready(send, bind(socket))
    } catch {
      reject()
    }
  })
  let input = Buffer.alloc(4)
  let offset = 0
  let header = true
  socket.on('data', (bytes: Buffer) => {
    if (!secure || closed) return reject()
    try {
      let cursor = 0
      while (cursor < bytes.length && !closed) {
        const count = Math.min(bytes.length - cursor, input.length - offset)
        bytes.copy(input, offset, cursor, cursor + count)
        offset += count
        cursor += count
        if (offset !== input.length) continue
        if (header) {
          const size = input.readUInt32BE()
          requireThat(
            size > 0 && size + 4 <= Math.min(limit, receiveLimit()) && (size + 4) % block === 0,
            '内部记录长度不匹配',
          )
          input = Buffer.alloc(size)
        } else {
          const text = new TextDecoder('utf-8', { fatal: true }).decode(input).trimEnd()
          input.fill(0)
          input = Buffer.alloc(4)
          receive(text)
        }
        header = !header
        offset = 0
      }
    } catch {
      reject()
    }
  })
  return {
    close,
    send,
    read(data: Buffer) {
      if (closed) return
      if (
        !data.length ||
        data.length > chunk ||
        (!secure && (pushed += data.length) > 512 * 1024) ||
        raw.readableLength > maxBridge
      )
        return reject()
      raw.push(data)
    },
  }
}
