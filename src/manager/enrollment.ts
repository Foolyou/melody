import { WebSocket } from 'ws'
import { z } from 'zod'
import { Failure, requireThat } from '../errors.js'
import { dial } from '../relay/dial.js'
import { mismatch } from '../relay/proof.js'
import { deliver, type Relay } from '../relay/wire.js'
import { tunnel, type Tunnel } from '../security/tunnel.js'
import { trustCertificate } from '../security/certificate.js'

const response = z.strictObject({ status: z.number().int(), value: z.record(z.string(), z.unknown()) })
const unavailable = '中继登记未确认。请核对连接及设备列表，勿重复提交。'

type Channel = {
  binding: string
  request: (path: string, body: unknown) => Promise<unknown>
  close: () => void
}

export function enrollmentChannel(relay: Relay, certificate: string) {
  trustCertificate(certificate)
  return new Promise<Channel>((resolve, reject) => {
    let link: Tunnel | undefined
    let pending: { accept: (value: unknown) => void; reject: (err: Failure) => void } | undefined
    let closed = false
    let timer: NodeJS.Timeout
    function close(reason = unavailable) {
      if (closed) return
      closed = true
      clearTimeout(timer)
      const failure = new Failure(reason)
      reject(failure)
      pending?.reject(failure)
      pending = undefined
      link?.close()
      ws.terminate()
    }
    function invalid() {
      close(mismatch)
    }
    const ws = dial(
      relay,
      (peer) => {
        if (closed) return
        link = tunnel(
          {
            write: (bytes) => {
              if (!deliver(peer, bytes)) close()
            },
            close: () => close(),
          },
          certificate,
          (send, binding) => {
            clearTimeout(timer)
            timer = setTimeout(() => close(), 62000)
            resolve({
              binding,
              close: () => close(),
              request: async (path, body) => {
                requireThat(!closed && !pending && ws.readyState === WebSocket.OPEN, unavailable)
                const join =
                  path === '/api/identity' ? 'identity' : path === '/api/register' ? 'register' : ''
                requireThat(join, '不允许的中继请求')
                return new Promise((accept, reject) => {
                  pending = { accept, reject }
                  send(JSON.stringify({ join, body }))
                })
              },
            })
          },
          (text) => {
            const next = pending
            if (!next) return invalid()
            const reply = response.parse(JSON.parse(text))
            pending = undefined
            if (reply.status === 200) next.accept(reply.value)
            else
              next.reject(
                new Failure(
                  reply.status === 429
                    ? '配对尝试过多，请稍后重试'
                    : '登记失败，请核对一次性配对码和设备身份',
                  reply.status,
                ),
              )
          },
          invalid,
          () => 65536,
        )
      },
      invalid,
    )
    timer = setTimeout(() => close(), 16000)
    ws.once('close', () => close())
    ws.on('message', (raw, binary) => {
      if (!link || closed) return
      if (!binary || !Buffer.isBuffer(raw)) return invalid()
      link.read(raw)
    })
  })
}
