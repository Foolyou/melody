import type { Server } from 'node:https'
import type { Duplex } from 'node:stream'

export function trackConnections(server: Server) {
  const sockets = new Set<Duplex>()
  server.on('connection', (socket) => {
    sockets.add(socket)
    socket.once('close', () => sockets.delete(socket))
  })
  return () => {
    for (const socket of sockets) socket.destroy()
  }
}

export const kem = 'X25519MLKEM768'

export function tlsPolicy(requirePQ = true) {
  return {
    minVersion: 'TLSv1.3' as const,
    ecdhCurve: requirePQ ? kem : kem + ':P-384:X25519:P-256',
    honorCipherOrder: true,
  }
}
