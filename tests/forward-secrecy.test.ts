import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mkdtempDisposableSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { Vault, ticket } from '../src/storage.js'
import { tunnelKeys } from '../src/security/certificate.js'
import { padded, tlsContext, tunnel, type Tunnel } from '../src/security/tunnel.js'
import { seal, open, importRoot } from '../src/security/channel.js'

async function until(test: () => boolean) {
  const end = Date.now() + 4500
  while (!test()) {
    if (Date.now() > end) throw Error('通道未完成预期验证')
    await delay(5)
  }
}

type Keys = Awaited<ReturnType<typeof tunnelKeys>>
async function handshake(keys: Keys, peer = keys.certificate) {
  let server: Tunnel
  let accepted = false
  let authenticated = false
  let rejected = false
  let hold = false
  const handshakeBytes: Buffer[] = []
  const records: Buffer[] = []
  const received: string[] = []
  const replies: string[] = []
  const reject = () => {
    rejected = true
  }
  const client = tunnel(
    {
      write(data) {
        const record = Buffer.from(data)
        if (hold) records.push(record)
        else {
          handshakeBytes.push(record)
          setImmediate(() => server.read(record))
        }
      },
      close() {},
    },
    peer,
    () => {
      authenticated = true
    },
    (text) => replies.push(text),
    reject,
  )
  server = tunnel(
    { write: (data) => setImmediate(() => client.read(Buffer.from(data))), close() {} },
    tlsContext(keys),
    () => {
      accepted = true
    },
    (text) => received.push(text),
    reject,
  )
  await until(() => rejected || (accepted && authenticated))
  hold = true
  return {
    client,
    server,
    received,
    replies,
    records,
    handshakeBytes,
    accepted,
    authenticated,
    failed: () => rejected,
    close() {
      client.close()
      server.close()
    },
  }
}

test('内层 TLS 仅信任配对证书，使用混合组且不能重用旧会话记录，短消息按桶对齐', async () => {
  using root = mkdtempDisposableSync(join(tmpdir(), 'melody-secrecy-'))
  assert.equal(padded('x').length, padded('示例'.repeat(500)).length)
  assert.ok(padded('x'.repeat(4094)).length > padded('x').length)
  const db = new Vault(join(root.path, 'server'))
  const other = new Vault(join(root.path, 'other'))
  const keys = await tunnelKeys(db)
  const different = await tunnelKeys(other)
  const seed = ticket()
  const inner = await seal(await importRoot(seed), 'client-v3-request', { sample: 'PLUM-284' })
  const bad = await handshake(different, keys.certificate)
  assert.ok(bad.failed() && !bad.authenticated)
  bad.close()
  const length = padded(inner).length + 5 + 1 + 16
  const first = await handshake(keys)
  try {
    assert.ok(first.accepted && first.authenticated)
    first.client.send(inner)
    await until(() => Buffer.concat(first.records).length >= length)
    for (const r of first.records) first.server.read(r)
    await until(() => first.received.length > 0)
    assert.ok(first.received[0] === inner)
    for (const r of first.records) first.server.read(r)
    await until(first.failed)
    assert.equal(first.received.length, 1)
  } finally {
    first.close()
    db.close()
    other.close()
  }
  const reopened = new Vault(join(root.path, 'server'))
  const same = await tunnelKeys(reopened)
  assert.equal(same.certificate === keys.certificate, true)
  reopened.close()
  let rejected = false
  let trusted = false
  let delivered = 0
  const replay = tunnel(
    { write() {}, close() {} },
    tlsContext(same),
    () => {
      trusted = true
    },
    () => {
      delivered++
    },
    () => {
      rejected = true
    },
  )
  try {
    assert.ok(first.handshakeBytes.length > 0)
    for (const bytes of [...first.handshakeBytes, ...first.records]) replay.read(bytes)
    await until(() => rejected)
    assert.equal(trusted, false)
    assert.equal(delivered, 0)
  } finally {
    replay.close()
  }
  const next = await handshake(same)
  try {
    assert.ok(next.authenticated)
    next.client.send(inner)
    await until(() => Buffer.concat(next.records).length >= length)
    const recorded = Buffer.concat(first.records)
    assert.ok(recorded.length > 0 && !recorded.equals(Buffer.concat(next.records)))
    assert.ok(!recorded.includes(inner) && !recorded.includes('PLUM-284'))
    const rootKey = await importRoot(seed)
    assert.deepEqual(await open(rootKey, 'client-v3-request', inner), { sample: 'PLUM-284' })
    assert.equal(recorded[0], 23)
    assert.equal(recorded.readUInt16BE(3), length - 5)
    assert.equal(recorded.length, length)
    assert.equal(Buffer.concat(next.records).length, length)
    for (const r of first.records) next.server.read(r)
    await until(next.failed)
    assert.equal(next.received.length, 0)
  } finally {
    next.close()
  }
})

test('持有中继转发权时，篡改、截断、重排或跨连接替换不能生成有效指令', async () => {
  using root = mkdtempDisposableSync(join(tmpdir(), 'melody-transport-'))
  const db = new Vault(root.path)
  const keys = await tunnelKeys(db)
  db.close()
  const marker = 'REQUEST-ALMOND'
  for (const mode of ['change', 'drop', 'reverse', 'other']) {
    const a = await handshake(keys)
    const b = await handshake(keys)
    try {
      assert.ok(a.authenticated && b.authenticated)
      a.client.send(marker)
      await until(() => a.records.length > 0)
      const initial = a.records.splice(0)
      a.client.send(marker + '-SECOND')
      await until(() => a.records.length > 0)
      const dest = mode === 'other' ? b : a
      if (mode === 'change') {
        const packet = Buffer.concat(initial)
        packet[packet.length - 2] = packet[packet.length - 2]! ^ 1
        a.server.read(packet)
      } else if (mode === 'other') {
        for (const item of initial) b.server.read(item)
      } else {
        for (const item of a.records) a.server.read(item)
        if (mode === 'reverse') for (const item of initial) a.server.read(item)
      }
      await until(dest.failed)
      assert.equal(a.received.length + b.received.length, 0)
    } finally {
      a.close()
      b.close()
    }
  }
})
