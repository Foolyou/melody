import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempDisposableSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { connect, type ConnectionOptions } from 'node:tls'
import { startServer } from '../src/server/http.js'
import { kem, tlsPolicy } from '../src/tls-policy.js'

function probe(server: { port: number; cert: Buffer }, options: ConnectionOptions) {
  return new Promise<string | undefined>((resolve, reject) => {
    const socket = connect(
      { ...options, host: '127.0.0.1', servername: 'localhost', port: server.port, ca: server.cert },
      () => {
        const group = socket.getEphemeralKeyInfo()
        socket.end()
        if (!socket.authorized || socket.getProtocol() !== 'TLSv1.3') reject(new Error('未信任连接'))
        else resolve(group && 'name' in group ? group.name : undefined)
      },
    )
    socket.on('error', reject)
    socket.setTimeout(4000, () => socket.destroy(new Error('握手超时')))
  })
}

test('真实握手只接受 TLS 1.3，强制混合时拒绝仅传统密钥协商', async () => {
  using dir = mkdtempDisposableSync(join(tmpdir(), 'melody-groups-'))
  for (const requirePQ of [false, true]) {
    const server = await startServer({
      host: '127.0.0.1',
      dir: dir.path,
      web: dir.path,
      port: 0,
      requirePQ,
    })
    try {
      assert.equal(await probe(server, tlsPolicy()), kem)
      const classic = probe(server, { ecdhCurve: 'X25519' })
      if (requirePQ) await assert.rejects(classic, /alert|handshake|disconnected/i)
      else assert.equal(await classic, 'X25519')
      await assert.rejects(probe(server, { maxVersion: 'TLSv1.2' }), /alert|handshake|disconnected/i)
    } finally {
      await server.close()
    }
  }
})
