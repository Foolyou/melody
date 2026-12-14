import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempDisposableSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { harness, newSession, send } from './harness.js'
import { Controlled } from './controlled.js'
import { generateProofKey, checkConnector, present, pinRelay, profile } from '../src/relay/keys.js'
import { checkRelay, challengeFor, type Greeting } from '../src/relay/proof.js'
import { id, ticket, Vault } from '../src/storage.js'
import { fingerprint, introduce } from '../src/security/admission.js'
import { clientKeys } from '../src/security/channel.js'
import { startManager } from '../src/manager/link.js'
import { dial } from '../src/relay/dial.js'
import { Registry } from '../src/server/registry.js'
import { verifyJournal } from '../src/security/audit.js'
import { startRelay } from '../src/relay/http.js'

test('错误协调端、替换一次性公钥或重放挑战时不交付配对材料，历史明文接口关闭', async (t) => {
  const h = await harness(() => new Controlled())
  t.after(() => h.close())
  const code = h.server.issue('owner').code
  const keys = await clientKeys()
  let requests = 0
  let locked: unknown
  const request = async (path: string, input: unknown) => {
    const res = await h.owner.fetch(path, input)
    if (path !== '/v3/identity') {
      requests++
      locked = input
    }
    assert.equal(res.code, 200)
    return res.data
  }
  await assert.rejects(introduce('pair', '0000', request), /指纹/)
  const previous = await request('/v3/identity', { purpose: 'pair', nonce: id() })
  await assert.rejects(
    introduce('pair', h.server.pin, async () => previous),
    /指纹/,
  )
  await assert.rejects(
    introduce('pair', h.server.pin, async (path, body) => {
      const data = (await request(path, body)) as { statement: { ephemeral: { x: string } } }
      data.statement.ephemeral.x = 'A'.repeat(64)
      return data
    }),
  )
  const form = { code, name: 'CLOVER-PHONE', publicKey: keys.publicKey }
  assert.equal(requests, 0)
  const packet = await introduce('pair', h.server.pin, request)
  assert.equal((await h.owner.fetch('/v3/pair', form)).code, 400)
  const result = (await packet.finish(form)) as { user: { name: string } }
  assert.equal(requests, 1)
  assert.equal(result.user.name, form.name)
  for (const marker of [form.name, code, form.publicKey])
    assert.ok(!JSON.stringify(locked).includes(marker))
  assert.equal((await h.owner.fetch('/v3/pair', locked)).code, 403)
  let contacted = false
  await assert.rejects(
    startManager({
      dir: join(h.root, 'wrong'),
      url: h.url,
      ca: h.server.cert,
      pin: '0000',
      name: 'SAMPLE',
      tags: [],
      native: false,
      write: false,
      roots: { garden: h.project },
      engine: () => new Controlled(),
      enroll: async () => {
        contacted = true
        return code
      },
    }),
    /指纹/,
  )
  assert.equal(contacted, false)
})

test('中继和连接端持有分离密钥，签名不能用于另一角色、挑战或连接', async () => {
  const relay = generateProofKey('relay')
  const connector = generateProofKey('connector')
  const hello: Greeting = { version: 2, role: 'sync', random: id() }
  const channel = ticket()
  const answer = present(relay, hello, channel)
  const nonce = await checkRelay(hello, answer, relay.publicKey, channel)
  const proof = { signature: connector.prove(challengeFor('coordinator', hello, nonce, channel)) }
  checkConnector(connector.publicKey, hello, nonce, channel, proof)
  for (const [other, binding] of [
    [{ ...hello, random: id() }, channel],
    [{ ...hello, role: 'link' }, channel],
    [hello, ticket()],
  ] as const) {
    await assert.rejects(checkRelay(other, answer, relay.publicKey, binding))
    assert.throws(() => checkConnector(connector.publicKey, other, nonce, binding, proof))
  }
  assert.throws(() => checkConnector(connector.publicKey, hello, id(), channel, proof))
  assert.throws(() =>
    checkConnector(connector.publicKey, hello, nonce, channel, { signature: answer.signature }),
  )
  await assert.rejects(checkRelay(hello, answer, connector.publicKey, channel))
})

test('固定中继公钥与地址，重新启动、临时直连和错误确认均不能静默改绑', async () => {
  using dir = mkdtempDisposableSync(join(tmpdir(), 'melody-trust-'))
  const original = { url: 'https://one.invalid', publicKey: generateProofKey('relay').publicKey }
  const changed = { ...original, publicKey: generateProofKey('relay').publicKey }
  const db = new Vault(dir.path)
  try {
    await assert.rejects(pinRelay(db, { ...original, confirm: '0000' }))
    assert.equal(db.get('pinned-relay:v2'), undefined)
    await pinRelay(db, original)
  } finally {
    db.close()
  }
  const reopened = new Vault(dir.path)
  try {
    await pinRelay(reopened)
    await assert.rejects(pinRelay(reopened, changed), /中继地址或身份已变化/)
    await assert.rejects(pinRelay(reopened, { ...original, url: 'https://two.invalid' }), /身份已变化/)
    await assert.rejects(pinRelay(reopened, { ...changed, confirm: await fingerprint(original) }))
    await pinRelay(reopened, original)
    await pinRelay(reopened, { ...changed, confirm: await fingerprint(profile(changed)) })
    await assert.rejects(pinRelay(reopened, original))
  } finally {
    reopened.close()
  }
})

test('外层 TLS 信任另一个中继也不能建立桥接，直连显示身份告警并保持可用', async () => {
  using dir = mkdtempDisposableSync(join(tmpdir(), 'melody-identity-'))
  const connector = generateProofKey('connector')
  const relay = await startRelay({
    authority: connector.publicKey,
    host: '127.0.0.1',
    dir: dir.path,
    port: 0,
  })
  const config = {
    url: 'https://localhost:' + relay.port,
    ca: relay.cert,
    connector,
    publicKey: generateProofKey('relay').publicKey,
  }
  const h = await harness(() => new Controlled(), { relay: config })
  try {
    const view = await h.owner.until((v) => v.security?.relay === 'identity')
    assert.equal(view.space.id, h.owner.space)
    assert.equal(relay.connected(), false)
    assert.ok((await h.owner.view()).security?.pin === h.server.pin)
  } finally {
    await h.close()
    await relay.close()
  }
})

test('已接收与执行端已确认分开，查询丢失的回执不重新执行或泄漏其他设备的记录', async (t) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  t.after(() => h.close())
  const m = await h.register('sample')
  await h.approve(m.id)
  const u = h.owner
  const other = await h.client().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  const s = (await u.action(newSession(m.id))).id!
  const request = id()
  const query = { type: 'receipt' as const, space: u.space, request }
  const job = send(s, 'FOREST-847')
  const issued = await u.action(job, request)
  const active = await u.until((v) => v.focus?.phase === 'running', s)
  assert.equal(active.space.work.find((w) => w.id === issued.id)?.confirmedResult, undefined)
  assert.deepEqual((await u.submit(query)).data, { recorded: true })
  assert.deepEqual((await other.submit(query)).data, { recorded: false })
  assert.equal((await other.submit({ ...query, space: id() })).code, 403)
  assert.deepEqual((await u.submit({ ...query, request: id() })).data, { recorded: false })
  assert.equal((await u.action(job, request)).id, issued.id)
  assert.equal(engine.jobs.length, 1)
  engine.complete(issued.id!)
  const done = await u.until((v) => v.focus?.phase === 'completed', s)
  assert.ok(done.space.work.find((w) => w.id === issued.id)?.confirmedResult)
  await h.restart()
  assert.deepEqual((await u.submit(query)).data, { recorded: true })
  assert.equal(engine.jobs.length, 1)
})

test('升级时取消旧网页授权和邀请码，保留会话并要求旧 Manager 独立复核身份', async (t) => {
  const h = await harness(() => new Controlled())
  t.after(() => h.close())
  const label = 'VIOLET'
  const m = await h.register(label)
  await h.approve(m.id)
  const s = (await h.owner.action(newSession(m.id))).id!
  const old = h.server.issue('owner').code
  const pin = h.server.pin
  m.close()
  await h.owner.until((v) => !v.space.machines[0]?.online)
  await h.restart(async () => {
    const manager = new Vault(join(h.root, label), undefined, true)
    const directory = new Vault(h.config.dir, undefined, true)
    try {
      const registration = manager.get<Record<string, unknown>>('registration')!
      delete registration.certificate
      manager.put('registration', registration)
      directory.put('pairing:v2', true)
      directory.remove('pairing:v3')
      const registry = new Registry(directory)
      assert.ok(registry.data().users.length > 0 && registry.data().invites.length > 0)
    } finally {
      manager.close()
      directory.close()
    }
  })
  assert.ok(h.server.pin === pin)
  await assert.rejects(h.owner.view())
  await assert.rejects(h.client().pair(old))
  const fresh = await h.client().pair(h.server.issue('owner').code)
  assert.equal((await fresh.view(s)).focus?.id, s)
  const config = {
    dir: join(h.root, label),
    url: h.url,
    ca: h.server.cert,
    name: label,
    tags: [],
    native: false,
    write: false,
    roots: { garden: h.project },
    engine: () => new Controlled(),
  }
  await assert.rejects(startManager(config), /coordinator-pin/)
  await assert.rejects(startManager({ ...config, pin: '0000' }), /协调端身份已变化/)
  const restored = await startManager({ ...config, pin })
  try {
    await fresh.until((v) => !!v.space.machines.find((n) => n.id === m.id && n.online))
    assert.equal(restored.id, m.id)
  } finally {
    restored.close()
  }
  await h.restart()
  assert.equal((await fresh.view(s)).focus?.id, s)
  const db = new Vault(h.config.dir)
  try {
    let changes = 0
    verifyJournal(db, undefined, (item) => {
      if (item.category === 'identity' && item.outcome === 'changed') changes++
    })
    assert.equal(changes, 1)
  } finally {
    db.close()
  }
})

test('HTTPS 证书不受信任时不提交挑战签名，即使中继公钥正确也不上线', async () => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-untrusted-'))
  const connector = generateProofKey('connector')
  const relay = await startRelay({
    host: '127.0.0.1',
    port: 0,
    dir: tmp.path,
    authority: connector.publicKey,
  })
  const link = { url: 'https://localhost:' + relay.port, publicKey: relay.publicKey }
  try {
    let accepted = 0
    let refused = 0
    for (const key of [connector, undefined])
      await new Promise<void>((resolve) => {
        const socket = dial(
          link,
          () => {
            accepted++
            socket.terminate()
          },
          () => {
            refused++
          },
          key,
        )
        socket.on('close', () => resolve())
      })
    assert.equal(accepted, 0)
    assert.equal(refused, 2)
    assert.equal(relay.connected(), false)
  } finally {
    await relay.close()
  }
})
