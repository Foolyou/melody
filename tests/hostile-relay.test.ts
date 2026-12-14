import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { join } from 'node:path'
import { mkdtempDisposableSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { setTimeout as delay } from 'node:timers/promises'
import { WebSocket } from 'ws'
import { startRelay } from '../src/relay/http.js'
import { generateProofKey } from '../src/relay/keys.js'
import { startManager } from '../src/manager/link.js'
import { authorize, pack, unpack, seal } from '../src/security/channel.js'
import { id } from '../src/storage.js'
import { newSession, send, harness } from './harness.js'
import { Controlled } from './controlled.js'
import { forwardPacket } from './tunnel.js'

async function environment(t: TestContext) {
  const tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-isolated-'))
  t.after(() => tmp.remove())
  const dir = join(tmp.path, 'original')
  const connector = generateProofKey('connector')
  const options = { dir, host: '127.0.0.1', port: 0, authority: connector.publicKey, requirePQ: true }
  let relay = await startRelay(options)
  t.after(() => relay.close())
  const { port, certFile } = relay
  const config = {
    url: 'https://127.0.0.1:' + port,
    ca: relay.cert,
    publicKey: relay.publicKey,
    connector,
  }
  const engine = new Controlled()
  const h = await harness(() => engine, { relay: config })
  t.after(() => h.close())
  const u = h.owner
  await u.until(() => relay.connected())
  const replace = async (alternate: boolean) => {
    await relay.close()
    const target = alternate
      ? { dir: join(tmp.path, 'alternative'), cert: certFile, key: join(dir, 'server.key') }
      : {}
    relay = await startRelay({ ...options, ...target, port })
  }
  return { h, u, replace, engine, config, connected: () => relay.connected(), port }
}

function disruption(t: TestContext, port: number) {
  let mode: 'pass' | 'alter' | 'lose' | 'duplicate' = 'pass'
  let changes = 0
  const delayed: (() => void)[] = []
  let link: WebSocket | undefined
  const original = WebSocket.prototype.send
  const route = 'wss://127.0.0.1:' + port + '/v2/sync'
  const monitor = t.mock.method(
    WebSocket.prototype,
    'send',
    function (this: WebSocket, data: string | Buffer) {
      if (mode !== 'pass' && this.url === route && typeof data === 'string') {
        const msg = JSON.parse(data)
        if (msg.type === 'data') {
          const once = mode
          if (once === 'lose' || once === 'duplicate') {
            link = this
            delayed.push(() => original.call(this, data, {}))
            if (once === 'lose') return
          } else {
            mode = 'pass'
            changes++
          }
          if (once === 'alter') {
            const bytes = Buffer.from(msg.bytes, 'base64url')
            bytes[bytes.length - 1] = bytes[bytes.length - 1]! ^ 1
            data = JSON.stringify({ ...msg, bytes: bytes.toString('base64url') })
          }
        }
      }
      return original.call(this, data, {})
    },
  )
  return {
    commit() {
      assert.ok(delayed.length && link)
      const operation = mode
      mode = 'pass'
      changes++
      if (operation === 'lose') link.terminate()
      else for (const resume of delayed) resume()
      delayed.length = 0
    },
    queued: () => delayed.length,
    set(value: typeof mode) {
      mode = value
    },
    count: () => changes,
    restore: () => monitor.mock.restore(),
  }
}

test('已配对 Manager 和协调端遇到同地址同外层证书的替身均拒绝，原线路恢复后仅补一次', async (t) => {
  const { h, u, config, replace, connected, engine } = await environment(t)
  engine.initial = () => ({ kind: 'done', text: 'GARDEN-COMPLETE' })
  const name = 'AZALEA'
  const m = await h.register(name, { relay: config })
  await h.approve(m.id)
  const session = (await u.action(newSession(m.id))).id!
  m.close()
  await u.until((v) => !v.space.machines[0]!.online)
  await replace(true)
  const job = await u.action(send(session, 'GARDEN-OFFLINE'))
  let warnings = 0
  const agent = await startManager({
    dir: join(h.root, name),
    name,
    url: h.url,
    ca: h.server.cert,
    relay: config,
    route: 'relay',
    engine: () => engine,
    roots: { garden: h.project },
    tags: [],
    native: false,
    write: false,
    status: (message) => {
      if (message.includes('中继身份核验失败')) warnings++
    },
  })
  try {
    await u.until((v) => v.security?.relay === 'identity' && warnings > 0, session)
    assert.equal(agent.id, m.id)
    assert.equal(connected(), false)
    assert.equal(engine.jobs.length, 0)
    assert.equal(engine.controls.length, 0)
    assert.equal((await u.view(session)).focus?.phase, 'queued')
    await replace(false)
    const done = await u.until((v) => v.focus?.phase === 'completed', session, 15000)
    assert.ok(done.security?.relay === 'verified')
    assert.ok(done.space.work.find((w) => w.id === job.id)?.confirmedResult)
    assert.equal(engine.jobs.length, 1)
    assert.ok(engine.jobs[0]?.id === job.id)
  } finally {
    agent.close()
  }
})

test('合法身份中继损坏发往 Manager 的已签名批准，执行为零，恢复原任务后仍需批准', async (t) => {
  const { h, u, config, engine, port } = await environment(t)
  let warned = false
  const m = await h.register('MAGNOLIA', {
    relay: config,
    status: (s) => {
      if (s.includes('核验失败')) warned = true
    },
  })
  await h.approve(m.id)
  const session = (await u.action(newSession(m.id))).id!
  const run = (await u.action(send(session, 'JUNIPER'))).id!
  await u.until((v) => v.focus?.phase === 'running', session)
  engine.ask(run)
  const state = await u.until((v) => v.focus?.phase === 'approval', session)
  const decision = { type: 'answer' as const, accept: true, requestId: state.focus!.ask!.id, run }
  const fault = disruption(t, port)
  try {
    fault.set('alter')
    await u.action(decision)
    await u.until((v) => warned && !v.space.machines[0]?.online, session)
    const back = await u.until(
      (v) => v.space.machines[0]?.online === true && v.focus?.phase === 'approval',
      session,
      14000,
    )
    assert.equal(fault.count(), 1)
    assert.equal(back.focus?.ask?.id, decision.requestId)
    assert.equal(engine.jobs.length, 1)
    assert.equal(engine.controls.length, 0)
    assert.ok(!back.space.work.find((w) => w.id === run)?.confirmedResult)
  } finally {
    fault.restore()
  }
})

test('合法中继重复发送加密指令，Manager 拒绝重复记录并且只执行一次', async (t) => {
  const { h, u, config, engine, port } = await environment(t)
  const m = await h.register('MINT', { relay: config })
  await h.approve(m.id)
  const session = (await u.action(newSession(m.id))).id!
  const run = (await u.action(send(session, 'MARIGOLD'))).id!
  await u.until((v) => v.focus?.phase === 'running', session)
  const fault = disruption(t, port)
  try {
    fault.set('duplicate')
    await u.action({ type: 'steer', run, text: 'DAHLIA' })
    await u.until(
      (v) => engine.controls.length === 1 && !!v.focus?.messages.some((m) => m.text === 'DAHLIA'),
      session,
    )
    fault.commit()
    await u.until((v) => !v.space.machines[0]?.online, session)
    await u.until((v) => !!v.space.machines[0]?.online && v.focus?.phase === 'running', session)
    assert.equal(fault.count(), 1)
    assert.equal(engine.jobs.length, 1)
    assert.equal(engine.controls.length, 1)
    engine.complete(run)
    await u.until((v) => v.focus?.phase === 'completed', session)
  } finally {
    fault.restore()
  }
})

test('中继扣留审批回执，按原请求核对后重放被拒绝，换线路也不重复执行', async (t) => {
  const { h, u, config, engine, port, connected } = await environment(t)
  const m = await h.register('IRIS')
  await h.approve(m.id)
  const session = (await u.action(newSession(m.id))).id!
  const run = (await u.action(send(session, 'TEST-APPROVAL'))).id!
  await u.until((v) => v.focus?.phase === 'running', session)
  engine.ask(run)
  const view = await u.until((v) => v.focus?.phase === 'approval', session)
  const request = id()
  const decision = { type: 'answer' as const, run, requestId: view.focus!.ask!.id, accept: true }
  const device = u.device!
  const approval = await pack(
    device,
    { type: 'action', input: { action: decision, request, space: u.space } },
    view.space,
  )
  const fault = disruption(t, port)
  try {
    const lost = assert.rejects(
      forwardPacket(config, device.profile.certificate, approval.parcel, () => fault.set('lose')),
    )
    await u.until(
      (v) =>
        engine.controls.length === 1 &&
        !!v.focus?.messages.some((m) => m.text === '已批准本次操作') &&
        fault.queued() > 0,
      session,
    )
    fault.commit()
    await lost
    await u.until(() => engine.controls.length === 1 && connected(), session)
    assert.equal(fault.count(), 1)
    assert.deepEqual((await u.submit({ type: 'receipt', space: u.space, request })).data, {
      recorded: true,
    })
    const replay = await forwardPacket(config, device.profile.certificate, approval.parcel)
    assert.equal((await unpack(device, approval.nonce, replay.data.data)).code, 409)
    await u.action(decision, request)
    await delay(80)
    assert.equal(engine.controls.length, 1)
    assert.equal(engine.jobs.length, 1)
    engine.complete(run)
    const result = await u.until((v) => v.focus?.phase === 'completed', session)
    assert.ok(result.space.work.find((w) => w.id === run)?.confirmedResult)
  } finally {
    fault.restore()
  }
})

test('经中继拒绝跨设备替换、跨空间访问、迟到决定及撤权后投递，重新授权只执行新决定', async (t) => {
  const { u, h, config, engine } = await environment(t)
  const node = await h.register('FERN', { relay: config })
  await h.approve(node.id)
  const session = (await u.action(newSession(node.id))).id!
  const otherSpace = (await u.action({ type: 'newSpace', name: '橡树', strict: false })).id!
  const member = async () => h.client().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  const peer = await member()
  const device = peer.device!
  const through = (packet: import('../src/security/channel.js').Parcel) =>
    forwardPacket(config, device.profile.certificate, packet)
  const different = await pack(device, { type: 'state', space: otherSpace, session: '' })
  const outside = await through(different.parcel)
  assert.equal((await unpack(device, different.nonce, outside.data.data)).code, 403)
  const run = (await u.action(send(session, 'DAISY'))).id!
  await u.until((v) => v.focus?.phase === 'running', session)
  engine.ask(run)
  const view = await peer.until((v) => v.focus?.phase === 'approval', session)
  const action = { type: 'answer' as const, run, requestId: view.focus!.ask!.id, accept: true }
  const call = { type: 'action' as const, input: { space: u.space, action, request: id() } }
  const current = await pack(device, call, view.space)
  assert.equal((await through({ ...current.parcel, route: u.device!.route })).code, 403)
  const proof = await authorize(device, call, view.space, Date.now() - 45000)
  const expired = await through({
    route: device.route,
    data: await seal(device.root, 'client-v3-request', { call, proof }),
  })
  assert.equal((await unpack(device, proof.nonce, expired.data.data)).code, 409)
  await u.action({ type: 'revokeClient', client: device.id })
  assert.equal((await through(current.parcel)).code, 403)
  assert.equal(engine.controls.length, 0)
  assert.equal((await u.view(session)).focus?.phase, 'approval')
  const renewed = await member()
  const active = renewed.device!
  const decision = await pack(
    active,
    { type: 'action', input: { space: u.space, action: { ...action, accept: false }, request: id() } },
    (await renewed.view(session)).space,
  )
  const result = await forwardPacket(config, active.profile.certificate, decision.parcel)
  assert.equal((await unpack(active, decision.nonce, result.data.data)).code, 200)
  await u.until((v) => v.focus?.phase === 'running' && engine.controls.length === 1, session)
  assert.equal(engine.controls[0]?.kind === 'answer' && engine.controls[0]?.reply.accept, false)
  await h.restart()
  await u.until((v) => v.focus?.phase === 'running' && !!v.space.machines[0]?.online, session, 15000)
  assert.equal((await through(current.parcel)).code, 403)
  const replay = await forwardPacket(config, active.profile.certificate, decision.parcel)
  assert.equal((await unpack(active, decision.nonce, replay.data.data)).code, 409)
  assert.equal(engine.controls.length, 1)
  assert.equal(engine.jobs.length, 1)
  engine.complete(run)
  await u.until((v) => v.focus?.phase === 'completed', session)
})
