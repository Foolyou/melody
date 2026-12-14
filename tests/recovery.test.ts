import { clientKeys, authorize } from '../src/security/channel.js'
import { identity } from '../src/security/identity.js'
import { hash } from '../src/storage.js'
import { test, type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempDisposableSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { setImmediate as tick } from 'node:timers/promises'
import { id, Vault } from '../src/storage.js'
import { Hub } from '../src/server/hub.js'
import { Registry } from '../src/server/registry.js'
import { Worker } from '../src/manager/worker.js'
import type { Action } from '../src/protocol.js'
import type { ToManager, ToServer, Update } from '../src/model.js'
import { Controlled } from './controlled.js'
import { harness, newSession, send } from './harness.js'

test('丢失接收确认、重复启动包、回复后丢线和事件重投都只执行一次', (t) => replay(t, 'event'))

test('协调端保存审批后丢失确认，重连核实运行状态且不重复执行', (t) => replay(t, 'ack'))

test('核对原任务期间发起方撤权，不得补发状态或积累待发回报', (t) => replay(t, 'withdraw'))

async function replay(t: TestContext, lost: 'ack' | 'event' | 'withdraw') {
  const dir = mkdtempDisposableSync(join(tmpdir(), 'melody-replay-'))
  const state = dir.path
  const local = new Vault(join(state, 'local'))
  const remote = new Vault(join(state, 'remote'))
  const registry = new Registry(remote)
  const engine = new Controlled()
  const root = join(state, 'project')
  mkdirSync(root)
  const worker = new Worker(local, engine, {
    roots: { garden: root },
    tags: [],
    native: false,
    write: false,
  })
  t.after(() => {
    worker.close()
    local.close()
    remote.close()
    dir.remove()
  })
  const info = await worker.inventory()
  const signer = await clientKeys()
  const user = registry.addClient('客户端', registry.issue('owner').code, signer.publicKey).user
  const space = registry.data().spaces[0]!
  const node = registry.addNode(
    '工作设备',
    registry.issue('node', space).code,
    identity(local).publicKeys,
  )
  let hub = new Hub(registry)
  const toLocal: ToManager[] = []
  const toRemote: ToServer[] = []
  worker.send = (msg) => toRemote.push(structuredClone(msg))
  function connect() {
    const link = hub.connect(hash(node.token), {
      send: (msg) => toLocal.push(structuredClone(msg)),
      end: () => {},
    })
    link.receive({ type: 'hello', info })
    return link
  }
  let link = connect()
  const flush = async () => {
    for (let i = 0; i < 6; i++) {
      for (const msg of toLocal.splice(0)) worker.receive(msg)
      for (const msg of toRemote.splice(0)) link.receive(msg)
      await tick()
    }
  }
  const action = async (action: Action, request = id()) => {
    const input = { action, request, space }
    const proof = await authorize(
      { ...signer, id: user.id },
      { type: 'action', input },
      registry.space(space),
    )
    return hub.action(user, input, proof)
  }
  await action({
    type: 'manage',
    node: node.id,
    allowModel: true,
    allowNative: false,
    busy: false,
    tags: [],
  })
  await flush()
  const c = (await action(newSession(node.id))).id!
  const key = id()
  const start = send(c, '检查本地任务')
  const run = (await action(start, key)).id!
  const offer = toLocal.shift()!
  assert.equal(offer.type, 'offer')
  assert.throws(() => worker.receive({ ...offer, job: { ...offer.job, node: id() } }), /执行方/)
  assert.throws(() => worker.receive({ ...offer, job: { ...offer.job, space: id() } }), /执行方/)
  worker.receive({ ...offer, job: { ...offer.job, session: id() } })
  assert.equal(toRemote.shift()?.type, 'rejected')
  const tooLate = await authorize(
    { ...signer, id: user.id },
    { type: 'action', input: { action: start, request: key, space } },
    registry.space(space),
    Date.now() - 86401000,
  )
  worker.receive({ ...offer, job: { ...offer.job, authorization: tooLate } })
  assert.equal(toRemote.shift()?.type, 'rejected')
  worker.receive({ ...offer, job: { ...offer.job, target: id() } })
  assert.equal(toRemote.shift()?.type, 'rejected')
  assert.equal(local.list('job:').length, 0)
  worker.receive({ ...offer, job: { ...offer.job, goal: '变更任务', prompt: '变更任务' } })
  assert.equal(toRemote.shift()?.type, 'rejected')
  worker.receive(offer)
  assert.equal(toRemote.shift()?.type, 'received')
  worker.receive({ ...offer, job: { ...offer.job, memory: '不同背景' } })
  assert.equal(toRemote.shift()?.type, 'rejected')
  worker.receive({ ...offer, job: { ...offer.job, id: id() } })
  assert.equal(toRemote.shift()?.type, 'rejected')
  assert.equal(engine.jobs.length, 0)
  assert.equal(local.list('job:').length, 1)
  link.close()
  hub = new Hub(registry)
  link = connect()
  for (const msg of toLocal.splice(0)) worker.receive(msg)
  for (const msg of toRemote.splice(0)) link.receive(msg)
  const execute = toLocal.shift()!
  assert.equal(execute.type, 'start')
  assert.equal(registry.space(space).work[0]!.delivery, 'received')
  assert.equal(registry.space(space).work[0]!.goal, '')
  worker.receive(execute)
  worker.receive(execute)
  await flush()
  assert.equal(engine.jobs.length, 1)
  const view = () => registry.view(user, space, c).focus!
  const dropAcknowledgments = () => {
    for (const msg of toRemote.splice(0)) link.receive(msg)
    assert.ok(toLocal.length > 0 && toLocal.every((m) => m.type === 'ack'))
    toLocal.length = 0
  }
  engine.ask(run)
  if (lost === 'ack') {
    dropAcknowledgments()
    const original = view().ask!.id
    link.close()
    link = connect()
    await flush()
    assert.equal(view().ask!.id, original)
    assert.equal(engine.controls.length, 0)
  } else await flush()
  assert.equal(view().phase, 'approval')
  const answer: Action = { type: 'answer', run, requestId: view().ask!.id, accept: true }
  const input = { action: answer, request: id(), space }
  const old = await authorize(
    { ...signer, id: user.id },
    { type: 'action', input },
    registry.space(space),
    Date.now() - 32000,
  )
  assert.throws(() => hub.action(user, input, old), /过期/)
  assert.equal(toLocal.length, 0)
  await action(answer)
  const command = toLocal.shift()!
  assert.equal(command.type, 'command')
  assert.throws(() => worker.receive({ ...command, action: { kind: 'stop' } }), /指令与本机/)
  assert.throws(() => worker.receive({ ...command, key: id() }), /序号/)
  assert.throws(
    () => worker.receive({ ...command, proof: { ...command.proof, time: Date.now() - 120000 } }),
    /过期/,
  )
  assert.equal(engine.controls.length, 0)
  worker.receive(command)
  worker.receive(command)
  await tick()
  assert.equal(engine.controls.length, 1)
  if (lost === 'event') toRemote.length = 0
  else {
    dropAcknowledgments()
    assert.equal(view().phase, 'running')
  }
  link.close()
  assert.equal(view().phase, 'unknown')
  hub = new Hub(registry)
  link = connect()
  if (lost === 'withdraw') {
    const hello = toLocal.find((msg) => msg.type === 'hello')!
    for (const msg of toLocal.splice(0)) worker.receive(msg)
    for (const msg of toRemote.splice(0)) link.receive(msg)
    assert.equal(view().phase, 'unknown')
    assert.ok(toLocal.length > 0 && toLocal.every((msg) => msg.type === 'ack'))
    worker.receive({ ...hello, withdrawn: [run] })
    for (const ack of toLocal.splice(0)) {
      worker.receive(ack)
      worker.receive(ack)
    }
    assert.equal(toRemote.length, 0)
    assert.deepEqual(local.get<{ updates: unknown[] }>('job:' + run)!.updates, [])
    assert.equal(engine.controls.length, 1)
    assert.equal(engine.jobs.length, 1)
    link.close()
    return
  }
  await flush()
  assert.equal(view().phase, 'running')
  assert.equal(engine.controls.length, 1)
  assert.equal(engine.jobs.length, 1)
  assert.equal(view().messages.filter((x) => x.text === '已批准本次操作').length, 1)
  await assert.rejects(action(answer))
  engine.complete(run, '原任务完成')
  const final = toRemote[0]!
  assert.equal(final.type, 'event')
  link.receive(final)
  link.receive(final)
  toLocal.length = 0
  toRemote.length = 0
  link.close()
  hub = new Hub(registry)
  link = connect()
  await flush()
  assert.equal(view().phase, 'completed')
  assert.equal(view().messages.filter((x) => x.text === '原任务完成').length, 1)
  assert.equal(engine.jobs.length, 1)
  assert.equal((await action(start, key)).id, run)
  const localJob = local.get<{ updates: unknown[]; history: Update[] }>('job:' + run)!
  assert.equal(localJob.updates.length, 0)
  assert.ok(localJob.history.some((v) => v.kind === 'done'))
  assert.equal(localJob.history.filter((v) => v.kind === 'ask').length, 1)
  link.close()
}

test('Manager 重启无法确认时保留原状态，随后仅从同一次执行记录恢复', async (t) => {
  class Recoverable extends Controlled {
    saved?: Update
    lookups = 0
    async recover() {
      this.lookups++
      return this.saved
    }
  }
  const first = new Controlled()
  const second = new Recoverable()
  const h = await harness(() => first)
  t.after(() => h.close())
  const u = h.owner
  const m = await h.register('终端')
  await h.approve(m.id)
  const c = (await u.action(newSession(m.id))).id!
  const work = (await u.action(send(c, '等待结束'))).id!
  await u.until((v) => v.focus?.phase === 'running', c)
  m.close()
  await u.until((v) => v.focus?.phase === 'unknown', c)
  const fresh = await h.register('终端', { customEngine: () => second })
  assert.equal(fresh.id, m.id)
  await u.until((v) => !!v.focus?.info.includes('原记录无法确认'), c)
  assert.equal(second.jobs.length, 0)
  assert.equal(second.lookups, 1)
  await assert.rejects(u.action(send(c, '不应自动重跑')), /409/)
  second.saved = { kind: 'done', text: '从本机记录恢复的原结果' }
  await u.action({ type: 'recover', run: work })
  const result = await u.until((v) => v.focus?.phase === 'completed', c)
  assert.equal(result.focus!.messages.at(-1)?.text, '从本机记录恢复的原结果')
  assert.equal(result.focus!.current, work)
  assert.equal(second.lookups, 2)
  assert.equal(second.jobs.length, 0)
  assert.equal(first.jobs.length, 1)
})

test('目录代号不能静默改指，新增加的目录需要重新确认设备', async (t) => {
  const h = await harness(() => new Controlled())
  t.after(() => h.close())
  const u = h.owner
  const first = await h.register('桌面')
  await h.approve(first.id)
  first.close()
  await u.until((v) => !v.space.machines[0]!.online)
  const extra = join(h.root, 'extra')
  mkdirSync(extra)
  await assert.rejects(h.register('桌面', { roots: { garden: extra } }), /项目代号/)
  const m = await h.register('桌面', { roots: { garden: h.project, extra } })
  assert.equal(m.id, first.id)
  const next = (await u.view()).space.machines[0]!
  assert.equal(next.approved, false)
  assert.equal(next.allowModel, false)
  await assert.rejects(u.action(newSession(m.id)), /未授权/)
  await h.approve(m.id)
  assert.ok((await u.action(newSession(m.id))).id)
})
