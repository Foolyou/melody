import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempDisposableSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { Registry } from '../src/server/registry.js'
import { ticket, Vault, id } from '../src/storage.js'
import { identity, SignedStream } from '../src/security/identity.js'
import { clientKeys, pack, unpack, open, seal, importRoot, authorize } from '../src/security/channel.js'
import { Controlled } from './controlled.js'
import { harness, newSession, send } from './harness.js'
import type { Call } from '../src/security/intent.js'

test('端到端密文按用途和设备隔离，篡改及跨方向替换失败', async () => {
  const key = await importRoot(ticket())
  assert.equal(key.extractable, false)
  const value = { sample: 'synthetic-garden' }
  const body = await seal(key, 'client-v3-response', value)
  assert.ok(!body.includes(value.sample))
  assert.deepEqual(await open(key, 'client-v3-response', body), value)
  await assert.rejects(open(key, 'client-v3-request', body))
  await assert.rejects(open(key, 'node-response', body))
  await assert.rejects(open(await importRoot(ticket()), 'client-v3-response', body))
  const altered = body.split('.')
  altered[3] = (altered[3]!.startsWith('a') ? 'b' : 'a') + altered[3]!.slice(1)
  await assert.rejects(open(key, 'client-v3-response', altered.join('.')))
  const header = JSON.parse(Buffer.from(altered[0]!, 'base64url').toString())
  const legacy = Buffer.from(JSON.stringify({ ...header, typ: 'legacy' })).toString('base64url')
  await assert.rejects(open(key, 'client-v3-response', legacy + body.slice(body.indexOf('.'))))
})

test('执行链路独立校验两份签名、双方随机挑战、方向与严格顺序', () => {
  using dir = mkdtempDisposableSync(join(tmpdir(), 'melody-dual-'))
  function person() {
    const db = new Vault(join(dir.path, id()))
    try {
      return identity(db)
    } finally {
      db.close()
    }
  }
  const a = person(),
    b = person(),
    c = person()
  const make = (session: string) => new SignedStream(b, a.publicKeys, session, 'coordinator')
  const link = id()
  const signer = new SignedStream(a, b.publicKeys, link, 'node')
  const packet = signer.issue({ n: 1 })
  const second = signer.issue({ n: 2 })
  const receiver = make(link)
  assert.throws(() => receiver.accept(second), /序号/)
  assert.throws(() => make(id()).accept(packet), /双签名/)
  assert.throws(() => new SignedStream(b, a.publicKeys, link, 'node').accept(packet), /双签名/)
  assert.throws(() => receiver.accept({ ...packet, body: '{}' }), /双签名/)
  const other = c.sign(Buffer.from('sample'))
  for (const k of ['ec', 'pq'] as const) {
    assert.throws(
      () => receiver.accept({ ...packet, signatures: { ...packet.signatures, [k]: other[k] } }),
      /双签名/,
    )
  }
  assert.deepEqual(receiver.accept(packet), { n: 1 })
  assert.throws(() => receiver.accept(packet), /序号/)
  assert.deepEqual(receiver.accept(second), { n: 2 })
})

test('普通客户端核对指纹前无法读取内容，通行凭据、密钥或签名任一不匹配均拒绝', async (t) => {
  const h = await harness(() => new Controlled())
  t.after(() => h.close())
  const u = h.owner
  const other = await h
    .client()
    .pair((await u.action({ type: 'pair', target: 'client' })).code!, '待确认', false)
  const state: Call = { type: 'state', space: u.space, session: '' }
  const first = await other.submit(state)
  assert.equal(first.code, 202)
  assert.deepEqual(Object.keys(first.data as object), ['fingerprint'])
  const member = (await u.view()).clients.find((c) => c.pending)!
  await assert.rejects(other.action({ type: 'newSpace', name: '无权', strict: false }), /202/)
  const submit: Call = {
    type: 'action',
    input: { space: u.space, request: id(), action: { type: 'primary', bot: '' } },
  }
  assert.equal((await other.submit(submit)).code, 403)
  await assert.rejects(
    u.action({ type: 'confirmClient', client: member.id, fingerprint: 'wrong' }),
    /403/,
  )
  await u.action({ type: 'confirmClient', client: member.id, fingerprint: member.fingerprint! })
  assert.equal((await other.submit(state)).code, 200)
  const device = other.device!
  const { parcel, nonce } = await pack(device, state)
  assert.equal((await u.fetch('/v3/packet', parcel)).code, 401)
  assert.equal((await other.fetch('/api/state')).code, 404)
  assert.equal((await other.fetch('/api/action', submit.input)).code, 404)
  const read = async () => {
    const r = await other.fetch('/v3/packet', parcel)
    assert.equal(r.code, 200)
    return (r.data as { data: string }).data
  }
  const sealed = await read()
  assert.equal((await unpack(device, nonce, sealed)).code, 200)
  await assert.rejects(unpack(device, id(), sealed))
  assert.equal((await unpack(device, nonce, await read())).code, 409)
  await h.restart()
  assert.equal((await unpack(device, nonce, await read())).code, 409)
  const bad = await pack({ ...device, signing: (await clientKeys()).signing }, state)
  const denied = await other.fetch('/v3/packet', bad.parcel)
  assert.equal((await unpack(device, bad.nonce, (denied.data as { data: string }).data)).code, 403)
  const proof = await authorize(device, state, undefined, Date.now() - 150000)
  const stale = await other.fetch('/v3/packet', {
    route: device.route,
    data: await seal(device.root, 'client-v3-request', { call: state, proof }),
  })
  assert.equal((await unpack(device, proof.nonce, (stale.data as { data: string }).data)).code, 409)
  await u.action({ type: 'revokeClient', client: member.id })
  assert.equal((await other.fetch('/v3/packet', parcel)).code, 401)
})

test('审批签名只覆盖屏幕上的操作，变更后需重新核对', async (t) => {
  const runtime = new Controlled()
  const h = await harness(() => runtime)
  t.after(() => h.close())
  const u = h.owner
  const m = await h.register('验收设备')
  await h.approve(m.id)
  const session = (await u.action(newSession(m.id))).id!
  const run = (await u.action(send(session, '核对项目'))).id!
  await u.until((v) => v.focus?.phase === 'running', session)
  runtime.ask(run)
  const v = await u.until((v) => v.focus?.phase === 'approval', session)
  const ask = v.space.sessions.find((c) => c.id === session)!.ask!
  const input = {
    space: u.space,
    request: id(),
    action: { type: 'answer' as const, run, requestId: ask.id, accept: true },
  }
  ask.detail = '仅展示的另一个操作'
  const reply = await u.submit({ type: 'action', input }, v.space)
  assert.equal(reply.code, 409)
  assert.equal(runtime.controls.length, 0)
  const signed = await authorize(u.device!, { type: 'action', input }, v.space)
  input.action.accept = false
  const bad = {
    route: u.device!.route,
    data: await seal(u.device!.root, 'client-v3-request', {
      call: { type: 'action', input },
      proof: signed,
    }),
  }
  const res = await u.fetch('/v3/packet', bad)
  assert.equal((await unpack(u.device!, signed.nonce, (res.data as { data: string }).data)).code, 403)
  assert.equal(runtime.controls.length, 0)
  await u.action(input.action)
  await u.until(() => runtime.controls.length === 1)
})

test('旧设备升级中断后仅原凭据可以继续，不能用原令牌替换密钥或恢复权限', async (t) => {
  const h = await harness(() => new Controlled())
  t.after(() => h.close())
  const name = '升级样本'
  const initial = await h.register(name)
  await h.approve(initial.id)
  initial.close()
  await h.owner.until((v) => !v.space.machines[0]!.online)
  const manager = new Vault(join(h.root, name), undefined, true)
  const registration = manager.get<{ id: string; space: string; origin: string; token: string }>(
    'registration',
  )!
  const { token, origin, id: node, space } = registration
  const seed = ticket()
  manager.remove('identity:v1')
  const keys = identity(manager).publicKeys
  manager.put('registration', { id: node, origin, token, space, seed })
  manager.close()
  await h.restart(async () => {
    const db = new Vault(h.config.dir, undefined, true)
    const registry = new Registry(db)
    const directory = registry.data()
    db.put('directory', {
      ...directory,
      keys: directory.keys.map(({ token, node, space }) => ({ token, node, space })),
    })
    db.close()
  })
  const upgrade = async (body: unknown) => {
    try {
      await h.owner.enroll('upgrade', body)
      return { code: 200 }
    } catch (err) {
      if (err instanceof Error && /Admission failed: \d{3}/.test(err.message))
        return { code: Number(err.message.slice(-3)) }
      throw err
    }
  }
  assert.equal((await upgrade({ token, keys })).code, 400)
  assert.equal((await upgrade({ token, keys, seed })).code, 200)
  assert.equal((await upgrade({ token, keys, seed: ticket() })).code, 403)
  const other = new Vault(join(h.root, 'other'))
  const changed = identity(other).publicKeys
  other.close()
  assert.equal((await upgrade({ token, keys: changed, seed })).code, 403)
  const fresh = await h.register(name)
  assert.equal(fresh.id, initial.id)
  const device = (await h.owner.view()).space.machines[0]!
  assert.ok(device.fingerprint)
  assert.equal(device.allowModel, false)
  assert.equal(device.approved, false)
  await h.approve(node)
  assert.equal((await upgrade({ token, keys, seed })).code, 200)
  assert.ok((await h.owner.view()).space.machines[0]!.approved)
  await h.owner.action({ type: 'revokeNode', node })
  assert.notEqual((await upgrade({ token, keys, seed })).code, 200)
})
