import { journal } from '../security/audit.js'
import type { Identity } from '../security/identity.js'
import { stream, type Wire } from '../security/stream.js'
import type { Hub } from './hub.js'
import type { Registry } from './registry.js'
import { toServer } from '../protocol.js'
import { requireThat } from '../errors.js'

export function acceptNode(route: string, wire: Wire, registry: Registry, hub: Hub, keys: Identity) {
  const remote = registry.nodeByRoute(route)
  let link: ReturnType<Hub['connect']> | undefined
  const channel = stream(
    'coordinator',
    keys,
    remote.keys,
    remote.seed,
    {
      write: wire.write,
      end: (code) => {
        if (code === 4000) journal(registry.db)('connection', 'uncertain', remote.node)
        wire.end(code)
      },
    },
    (value) => {
      const message = toServer.parse(value)
      if (!link) {
        requireThat(message.type === 'hello', '设备需先完成身份确认')
        link = hub.connect(route, { send: channel.send, end: channel.end })
      }
      link.receive(message)
    },
  )
  return {
    read: channel.read,
    close() {
      channel.close()
      link?.close()
    },
  }
}
