import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { join } from 'node:path'
import { mkdtempDisposableSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { setTimeout as delay } from 'node:timers/promises'
import { createServer, connect, type Socket } from 'node:net'
import { startRelay } from '../src/relay/http.js'
import { generateProofKey, profile } from '../src/relay/keys.js'
import { startManager } from '../src/manager/link.js'
import { managerProfile, certifiedAddress } from '../src/connection.js'
import { id, ticket } from '../src/storage.js'
import { relayEnrollment } from '../src/server/enrollment.js'
import { Admission } from '../src/server/admission.js'
import { enrollmentChannel } from '../src/manager/enrollment.js'
import { introduce } from '../src/security/admission.js'
import { newSession, send, harness } from './harness.js'
import { Controlled } from './controlled.js'

async function environment(t: TestContext) {
  const tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-route-'))
  const finish: (() => void | Promise<void>)[] = [() => tmp.remove()]
  t.after(async () => {
    for (const close of finish.reverse()) await close()
  })
  const connector = generateProofKey('connector')
  const host = '127.0.0.1'
  const gateway = await startRelay({
    dir: join(tmp.path, 'gateway'),
    port: 0,
    host,
    authority: connector.publicKey,
    requirePQ: true,
  })
  finish.push(() => gateway.close())
  const relay = {
    url: 'https://' + host + ':' + gateway.port,
    ca: gateway.cert,
    publicKey: gateway.publicKey,
    connector,
  }
  const engine = new Controlled()
  const h = await harness(() => engine, { relay, requirePQ: true, directOrigin: true })
  finish.push(() => h.close())
  await h.owner.until(() => gateway.connected())
  const preset = {
    version: 1,
    relay: profile(relay),
    relayCertificate: certifiedAddress(relay.url, relay.ca, false).certificate,
    tunnelCertificate: h.server.tunnelCertificate,
  }
  const connections = new Set<Socket>()
  let calls = 0
  const proxy = createServer((client) => {
    calls++
    const upstream = connect(h.server.port, host)
    for (const s of [client, upstream]) {
      connections.add(s)
      s.on('error', () => s.destroy())
      s.on('close', () => {
        connections.delete(s)
        client.destroy()
        upstream.destroy()
      })
    }
    client.pipe(upstream).pipe(client)
  })
  const listen = async (port = 0) => {
    await new Promise<void>((resolve, reject) => {
      proxy.once('error', reject)
      proxy.listen(port, host, () => {
        proxy.off('error', reject)
        resolve()
      })
    })
    const address = proxy.address()
    assert.ok(address && typeof address !== 'string')
    return address.port
  }
  const down = async () => {
    for (const s of connections) s.destroy()
    if (proxy.listening) await new Promise<void>((resolve) => proxy.close(() => resolve()))
  }
  finish.push(down)
  const port = await listen()
  await down()
  const direct = certifiedAddress('https://' + host + ':' + port, h.server.cert, true)
  let enrollments = 0
  const options = {
    ...managerProfile({ ...preset, direct }),
    pin: h.server.pin,
    engine: () => engine,
    dir: join(tmp.path, 'node'),
    name: 'MOSS',
    roots: { garden: h.project },
    tags: [],
    native: false,
    write: false,
    probeInterval: 250,
    enroll: async () => {
      enrollments++
      return h.server.issue('node', h.owner.space).code
    },
  }
  return {
    h,
    finish,
    engine,
    relay,
    options,
    preset,
    direct,
    calls: () => calls,
    up: () => listen(port),
    down,
    enrollments: () => enrollments,
  }
}

async function waitFor(ok: () => boolean) {
  const until = Date.now() + 16000
  while (!ok() && Date.now() < until) await delay(50)
  assert.ok(ok(), '未能在期限内完成路径切换')
}

test('Manager 无私网首次配对，网络恢复后自动回切，断线不重复创建或执行', async (t) => {
  const { options, h, engine, enrollments, up, down, finish } = await environment(t)
  const manager = await startManager(options)
  finish.push(() => manager.close())
  await waitFor(() => manager.route() === 'relay')
  assert.equal(enrollments(), 1)
  const before = await h.owner.view()
  assert.equal(before.space.machines.length, 1)
  assert.equal(before.space.machines[0]!.approved, false)
  await h.approve(manager.id)
  const session = (await h.owner.action(newSession(manager.id))).id!
  const run = (await h.owner.action(send(session, 'MOSS-TASK'))).id!
  await h.owner.until((v) => v.focus?.phase === 'running', session)
  await up()
  await waitFor(() => manager.route() === 'direct')
  await down()
  await waitFor(() => manager.route() === 'relay')
  engine.complete(run)
  const end = await h.owner.until((v) => v.focus?.phase === 'completed', session)
  assert.equal(end.space.machines.length, 1)
  assert.equal(engine.jobs.length, 1)
  assert.equal(engine.jobs[0]?.id, run)
  assert.equal(enrollments(), 1)
  await up()
  await waitFor(() => manager.route() === 'direct')
  manager.close()
  await h.owner.until((v) => !v.space.machines[0]?.online)
  const restored = await startManager(options)
  finish.push(() => restored.close())
  await waitFor(() => restored.route() === 'direct')
  assert.equal(restored.id, manager.id)
  assert.equal(enrollments(), 1)
})

test('显式路由不改道，错误身份不读取配对码，配置不接受公网直连和多余字段', async (t) => {
  const { h, options, calls, up, enrollments, preset, finish } = await environment(t)
  assert.throws(() => managerProfile({ ...preset, secret: 'extra' }))
  assert.throws(() => certifiedAddress('https://example.invalid', h.server.cert, true))
  await assert.rejects(startManager({ ...options, route: 'direct' }), /直连/)
  await up()
  await assert.rejects(startManager({ ...options, route: 'relay', pin: '0000' }), /指纹/)
  await assert.rejects(
    startManager({
      ...options,
      route: 'relay',
      relay: { ...options.relay, publicKey: generateProofKey('relay').publicKey },
    }),
    /中继/,
  )
  assert.equal(enrollments(), 0)
  assert.equal(calls(), 0)
  await assert.rejects(startManager({ ...options, ca: options.relay.ca }), /证书/)
  assert.equal(enrollments(), 0)
  const count = calls()
  const only = await startManager({ ...options, route: 'relay' })
  finish.push(() => only.close())
  await waitFor(() => only.route() === 'relay')
  await delay(550)
  assert.equal(calls(), count)
  assert.equal(enrollments(), 1)
})

test('仅有中继入口的独立 Manager 能登记并在撤销后退出，不需要直连地址', async (t) => {
  const { options, preset, h, finish } = await environment(t)
  const manager = await startManager({ ...options, ...managerProfile(preset) })
  finish.push(() => manager.close())
  await waitFor(() => manager.route() === 'relay')
  await h.approve(manager.id)
  await h.owner.action({ type: 'revokeNode', node: manager.id })
  await h.owner.until((v) => !v.space.machines.some((m) => m.id === manager.id && m.online))
})

test('中继配对挑战绑定内层通道，不能在直连或另一个隧道上提交', async (t) => {
  const { options, h, finish } = await environment(t)
  const a = await enrollmentChannel(options.relay, options.tunnelCertificate)
  const b = await enrollmentChannel(options.relay, options.tunnelCertificate)
  finish.push(() => {
    a.close()
    b.close()
  })
  assert.notEqual(a.binding, b.binding)
  let nonce = ''
  const intro = await introduce(
    'register',
    h.server.pin,
    async (path, body) => {
      if (path === '/api/identity') {
        nonce = (body as { nonce: string }).nonce
        return a.request(path, body)
      }
      await assert.rejects(b.request(path, body))
      const res = await h.owner.fetch(path, body)
      assert.equal(res.code, 403)
      return a.request(path, body)
    },
    undefined,
    a.binding,
  )
  assert.equal(intro.profile.certificate, h.server.tunnelCertificate)
  await assert.rejects(intro.finish({}))
  assert.ok(nonce)
  const c = await enrollmentChannel(options.relay, options.tunnelCertificate)
  finish.push(() => c.close())
  await assert.rejects(introduce('register', h.server.pin, c.request, undefined, a.binding), /指纹/)
})

test('同一连接的挑战超时失效，不能跨入口，也不能重复使用', async () => {
  const proof = () => ({ ec: 'x', pq: 'y' })
  const admission = new Admission(
    { publicKeys: { ec: 'x', pq: 'y' }, sign: proof },
    { coordinator: { ec: 'x', pq: 'y' }, certificate: 'z' },
  )
  const nonce = id(),
    channel = ticket()
  await admission.identify({ nonce, purpose: 'pair' }, channel, true)
  await assert.rejects(admission.identify({ nonce, purpose: 'pair' }, channel, true))
  const payload = { nonce, data: 'invalid' }
  await assert.rejects(admission.unlock('pair', payload, ticket()))
  await assert.rejects(admission.unlock('pair', payload))
  await assert.rejects(admission.identify({ nonce, purpose: 'pair' }, channel, true))
  admission.expire(Date.now() + 91000)
  await admission.identify({ nonce, purpose: 'pair' }, channel, true)
})

test('中继共享配对失败预算，拒绝升级和并发超额尝试，直连仍可核验', async () => {
  const admission = new Admission(
    { publicKeys: { ec: 'x', pq: 'y' }, sign: () => ({ ec: 'x', pq: 'y' }) },
    { coordinator: { ec: 'x', pq: 'y' }, certificate: 'z' },
  )
  let denied = 0
  let unlock!: () => void
  const gate = new Promise<void>((resolve) => {
    unlock = resolve
  })
  const open = relayEnrollment(
    admission,
    async () => {
      await gate
      throw new Error()
    },
    () => {
      denied++
    },
  )
  const challenge = (nonce: string, purpose = 'pair') => ({ join: 'identity', body: { nonce, purpose } })
  assert.equal((await open(ticket())(challenge(id(), 'upgrade'))).status, 403)
  const pending = []
  for (let i = 0; i < 8; i++) {
    const next = open(ticket())
    const nonce = id()
    assert.equal((await next(challenge(nonce))).status, 200)
    pending.push(next({ join: 'pair', body: { nonce, data: 'no' } }))
  }
  assert.equal((await open(ticket())(challenge(id()))).status, 429)
  unlock()
  for (const r of await Promise.all(pending)) assert.equal(r.status, 400)
  assert.equal(denied, 8)
  assert.equal((await open(ticket())(challenge(id()))).status, 429)
  await admission.identify({ nonce: id(), purpose: 'register' })
})
