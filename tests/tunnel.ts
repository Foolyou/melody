import { dial } from '../src/relay/dial.js'
import { type Relay, deliver } from '../src/relay/wire.js'
import { type Parcel } from '../src/security/channel.js'
import { id } from '../src/storage.js'
import { tunnel, type Tunnel } from '../src/security/tunnel.js'
export function forwardPacket(config: Relay, certificate: string, packet: Parcel, started?: () => void) {
  return new Promise<{ code: number; data: { data: string } }>((resolve, reject) => {
    const key = id()
    let link: Tunnel | undefined
    const timer = setTimeout(() => ws.terminate(), 12000)
    const denied = () => reject(new Error('未确认身份'))
    const ws = dial(
      config,
      (peer) => {
        link = tunnel(
          {
            write: (bytes) => {
              if (!deliver(peer, bytes)) peer.terminate()
            },
            close: () => peer.terminate(),
          },
          certificate,
          (send) => {
            started?.()
            send(JSON.stringify({ id: key, packet }))
          },
          (text) => {
            const res = JSON.parse(text)
            if (res.id !== key) denied()
            else resolve({ code: res.data ? 200 : 403, data: { data: res.data } })
            peer.terminate()
          },
          denied,
        )
        peer.on('message', (raw, binary) => {
          if (!binary || !Buffer.isBuffer(raw)) return peer.terminate()
          link?.read(raw)
        })
      },
      denied,
    )
    ws.on('close', () => {
      clearTimeout(timer)
      link?.close()
      reject(new Error('连接中断'))
    })
  })
}
