import { test } from 'node:test'
import assert from 'node:assert/strict'
import { generateProofKey } from '../src/relay/keys.js'
import { forwardPacket } from './tunnel.js'
import { mkdtempDisposableSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { setTimeout as delay } from 'node:timers/promises'
import { WebSocket } from 'ws'
import { startRelay } from '../src/relay/http.js'
import { Client, harness, newBot, newSession, send } from './harness.js'
import { Controlled } from './controlled.js'
import { pack, unpack } from '../src/security/channel.js'
import { id } from '../src/storage.js'

test('仅通过中继传递密文，伪造失败，断线重连后不重复审批或发起任务', async (t) => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-relay-'))
  const connector = generateProofKey('connector')
  const options = {
    authority: connector.publicKey,
    host: '127.0.0.1',
    port: 0,
    dir: join(tmp.path, 'relay'),
    requirePQ: true,
  }
  let relay = await startRelay(options)
  const url = 'https://' + options.host + ':' + relay.port
  const config = { connector, url, ca: relay.cert, publicKey: relay.publicKey }
  const gateway = new Client(url, relay.cert)
  const samples = ['PLANT-246', 'GARDEN-137', 'SEED-190', 'FLOWER-892']
  const transmitted: string[] = []
  const original = WebSocket.prototype.send
  const capture = t.mock.method(WebSocket.prototype, 'send', function (this: WebSocket, data: string) {
    if (typeof data === 'string' && data.startsWith('{')) transmitted.push(data)
    return original.call(this, data, {})
  })
  const engine = new Controlled()
  const h = await harness(() => engine, { relay: config, requirePQ: true })
  try {
    const u = h.owner
    await u.until(() => relay.connected())
    assert.equal((await gateway.fetch('/v3/pair', {})).code, 404)
    assert.equal((await gateway.fetch('/')).code, 404)
    const m = await h.register('观察设备', { relay: config })
    await h.approve(m.id)
    const bot = (await u.action({ ...newBot(samples[0]!, m.id), memory: samples[1]! })).id!
    const s = (await u.action(newSession(m.id, bot))).id!
    for (const origin of ['null', h.url]) {
      const socket = new WebSocket(url.replace('https:', 'wss:') + '/v2/link', {
        ca: relay.cert,
        origin,
        handshakeTimeout: 3000,
      })
      const refused = await new Promise<boolean>((resolve) => {
        socket.once('open', () => resolve(false))
        socket.once('error', () => resolve(true))
      })
      socket.terminate()
      assert.ok(refused, '不得接受网页来源的连接')
    }
    const peer = await h.client().pair((await u.action({ type: 'pair', target: 'client' })).code!)
    const device = peer.device!
    assert.equal(device.profile.relay?.url, url)
    assert.equal((await gateway.fetch('/exchange', {})).code, 404)
    const through = (packet: import('../src/security/channel.js').Parcel) =>
      forwardPacket(config, device.profile.certificate, packet)
    const view = await peer.view(s)
    const observe = async (revision: string, space = u.space) => {
      const watch = await pack(device, { type: 'watch', space, revision })
      const res = await through(watch.parcel)
      if (res.code !== 200) return { code: res.code, value: undefined }
      return unpack(device, watch.nonce, (res.data as { data: string }).data)
    }
    assert.equal((await observe(view.revision!, id())).code, 403)
    const notified = observe(view.revision!)
    const { parcel, nonce } = await pack(
      device,
      { type: 'action', input: { space: u.space, request: id(), action: send(s, samples[2]!) } },
      view.space,
    )
    const request = () => through(parcel)
    const corrupt = parcel.data.split('.')
    corrupt[3] = 'AAAA'
    assert.equal((await through({ ...parcel, data: corrupt.join('.') })).code, 403)
    const response = await request()
    const opened = await unpack(device, nonce, (response.data as { data: string }).data)
    assert.equal(opened.code, 200)
    assert.deepEqual((await notified).value, { changed: true })
    assert.deepEqual((await observe(view.revision!)).value, { changed: true })
    const run = (opened.value as { id: string }).id
    await u.until((v) => v.focus?.phase === 'running', s)
    assert.equal(engine.jobs.length, 1)
    assert.equal(engine.jobs[0]!.prompt, samples[2])
    assert.equal(engine.jobs[0]!.memory, samples[1])
    engine.ask(run, false, samples[3])
    const asking = await u.until((v) => v.focus?.phase === 'approval', s)
    const input = {
      space: u.space,
      request: id(),
      action: { type: 'answer' as const, run, requestId: asking.focus!.ask!.id, accept: true },
    }
    const approval = await pack(device, { type: 'action', input }, asking.space)
    const answer = () => through(approval.parcel)
    const result = await answer()
    assert.equal(
      (await unpack(device, approval.nonce, (result.data as { data: string }).data)).code,
      200,
    )
    await u.until((v) => v.focus?.phase === 'running' && engine.controls.length === 1, s)
    const port = relay.port
    await relay.close()
    await u.until((v) => !v.space.machines[0]?.online)
    assert.equal((await u.view(s)).focus?.phase, 'unknown')
    relay = await startRelay({ ...options, port })
    await u.until((v) => !!v.space.machines[0]?.online && v.focus?.phase === 'running', s, 20000)
    const replay = await answer()
    assert.equal(
      (await unpack(device, approval.nonce, (replay.data as { data: string }).data)).code,
      409,
    )
    assert.equal(engine.controls.length, 1)
    assert.equal(engine.jobs.length, 1)
    engine.complete(run, '全部完成')
    await u.until((v) => v.focus?.phase === 'completed', s)
    const interrupted = observe((await peer.view(s)).revision!)
    await u.action({ type: 'revokeClient', client: device.id })
    assert.equal((await interrupted).code, 403)
    assert.equal((await request()).code, 403)
    assert.ok(transmitted.length > 15)
    for (const marker of [...samples, device.id, u.space, s, m.id, run, view.revision!])
      assert.equal(
        transmitted.some((x) => x.includes(marker)),
        false,
      )
    const frames = transmitted.map((x) => JSON.parse(x))
    const sockets = frames.filter((m) => m.type === 'attach').map((m) => m.id)
    assert.ok(sockets.length > 5)
    assert.equal(new Set(sockets).size, sockets.length)
    const greetings = frames.filter((m) => m.version === 2)
    assert.ok(greetings.length >= sockets.length)
    assert.equal(new Set(greetings.map((v) => v.random)).size, greetings.length)
    assert.ok(greetings.every((v) => Object.keys(v).sort().join(',') === 'random,role,version'))
    assert.ok(frames.filter((m) => m.type === 'data').length > 10)
    assert.ok(frames.every((m) => !m.address && !m.route && !m.packet && !m.body && !m.frame))
    for (const encrypted of frames.filter((m) => m.type === 'data')) {
      const data = Buffer.from(encrypted.bytes, 'base64url').toString('latin1')
      for (const marker of [...samples, device.route, device.id, u.space, s, m.id, run, view.revision!])
        assert.ok(!data.includes(marker))
    }
    assert.deepEqual(readdirSync(options.dir).sort(), [
      'identity.key',
      'identity.key.pub',
      'server.crt',
      'server.key',
    ])
  } finally {
    capture.mock.restore()
    await h.close()
    await relay.close()
  }
})

test('错误接入密钥不能让中继取得协调端权限，也不影响本机直连', async () => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-relay-auth-'))
  const relay = await startRelay({
    authority: generateProofKey('connector').publicKey,
    host: '127.0.0.1',
    port: 0,
    dir: tmp.path,
  })
  const url = 'https://127.0.0.1:' + relay.port
  const h = await harness(() => new Controlled(), {
    relay: { connector: generateProofKey('connector'), publicKey: relay.publicKey, url, ca: relay.cert },
  })
  try {
    await delay(300)
    assert.ok(!relay.connected())
    const gateway = new Client(url, relay.cert)
    const { parcel } = await pack(h.owner.device!, { type: 'state', space: h.owner.space, session: '' })
    assert.equal((await gateway.fetch('/exchange', parcel)).code, 404)
    assert.equal((await h.owner.view()).space.id, h.owner.space)
  } finally {
    await h.close()
    await relay.close()
  }
})
