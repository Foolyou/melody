import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, utimesSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { verifyProject } from '../src/manager/check.js'
import { Controlled } from './controlled.js'
import { harness, newBot, newSession, repository, send } from './harness.js'
import type { Step } from '../src/model.js'

const step = (
  key: string,
  bot: string,
  after: string[] = [],
  node = '',
  requires: string[] = [],
): Step => ({ key, goal: '处理步骤 ' + key, bot, after, node, requires })

test('项目 Bot 并行执行独立步骤，前置工作完成后再启动后续会话并返回原对话', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const n = (await h.register('项目设备')).id
  await h.approve(n)
  const a = (await u.action(newBot('甲', n))).id!
  const b = (await u.action(newBot('乙', n))).id!
  const main = (await u.action(newBot('主入口', n, [n], [a, b]))).id!
  await u.action({ type: 'primary', bot: main })
  const c = (await u.action(newSession(n, main))).id!
  e.plan = {
    reply: '先分别检查再汇总',
    steps: [step('a', a), step('b', b), step('collect', main, ['a', 'b'])],
  }
  const w = (await u.action(send(c, '按计划执行', 'plan'))).id!
  const approval = await u.until((v) => v.focus?.phase === 'approval', c)
  const reply = { type: 'answer', requestId: approval.focus!.ask!.id, run: w, accept: true } as const
  assert.equal(e.jobs.length, 1)
  await u.action(reply)
  await assert.rejects(u.action(reply))
  await u.until(() => e.live.size === 2)
  const [x, y] = [...e.live.keys()]
  e.complete(x!, '甲的核对结果')
  await u.until((v) => v.space.work.find((r) => r.id === x)?.phase === 'completed')
  assert.equal(e.jobs.length, 3)
  e.complete(y!, '乙的核对结果')
  await u.until(() => e.jobs.length === 4)
  assert.match(e.jobs[3]!.prompt, /甲的核对结果.*乙的核对结果/)
  e.complete(e.jobs[3]!.id, '两项均已核对')
  const result = await u.until((v) => v.focus?.phase === 'completed', c)
  const last = result.focus!.messages.at(-1)!
  assert.ok(
    last.text.includes('甲的核对结果') &&
      last.text.includes('乙的核对结果') &&
      last.text.includes('两项均已核对'),
  )
  assert.equal(result.space.sessions.filter((s) => s.parent === w).length, 3)
})

test('委派不能扩大授权，指定设备限制、未知依赖和依赖循环在执行前拦截', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const left = (await h.register('左')).id
  const right = (await h.register('右')).id
  await h.approve(left)
  await h.approve(right)
  const other = (await u.action(newBot('隔离项目', right))).id!
  const more = (await u.action(newBot('协作项目', right, [right, left]))).id!
  const root = (await u.action(newBot('入口', left, [left], [more]))).id!
  const session = (await u.action(newSession(left, root))).id!
  for (const steps of [
    [step('private', other)],
    [step('borrow', more, [], right)],
    [step('missing', root, ['absent'])],
    [step('circle', root, ['later']), step('later', root, ['circle'])],
  ]) {
    e.plan = { steps, reply: '测试不合规计划' }
    await u.action(send(session, '核对授权', 'plan'))
    await u.until((v) => v.focus?.phase === 'blocked', session)
  }
  assert.equal(e.jobs.filter((j) => j.mode === 'step').length, 0)
  assert.equal(
    e.jobs[0]!.catalog!.nodes.some((n) => n.id === right),
    false,
  )
  assert.equal(
    e.jobs[0]!.catalog!.bots.some((b) => b.id === other),
    false,
  )
  await assert.rejects(u.action({ ...send(session, '限制设备', 'plan'), node: right }), /授权/)
})

test('候选设备不能拼接条件，偏好只在同时满足条件的设备中生效', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const file = join(h.root, 'local.ready')
  writeFileSync(file, 'ready')
  const a = (await h.register('常用机', { probes: { 构建: file } })).id
  const b = (await h.register('测试机', { probes: { 台架: file } })).id
  await h.approve(a)
  await h.approve(b)
  const bot = (await u.action({ ...newBot('工程', a, [a, b]), preferred: a })).id!
  const c = (await u.action(newSession(a, bot))).id!
  e.plan = {
    reply: '检查设备',
    steps: [
      step('first', bot),
      step('second', bot, [], '', ['台架']),
      step('third', bot, [], '', ['台架', '构建']),
    ],
  }
  const p = (await u.action(send(c, '按条件处理', 'plan'))).id!
  const ask = await u.until((v) => !!v.focus?.ask, c)
  const plan = ask.space.work.find((w) => w.id === p)!.plan!
  assert.deepEqual(
    plan.map((x) => x.node),
    [a, b, a],
  )
  const answer = { type: 'answer' as const, run: p, requestId: ask.focus!.ask!.id, accept: true }
  plan[0]!.node = b
  const wrong = await u.submit(
    { type: 'action', input: { action: answer, request: crypto.randomUUID(), space: u.space } },
    ask.space,
  )
  assert.equal(wrong.code, 409)
  assert.equal(e.jobs.filter((j) => j.mode === 'step').length, 0)
  await u.action(answer)
  const done = await u.until(() => e.live.size === 2, c)
  const children = done.space.work.filter((w) => w.parent === p)
  assert.equal(children[0]!.node, a)
  assert.equal(children[1]!.node, b)
  assert.equal(children[2]!.phase, 'blocked')
  assert.equal(e.jobs.filter((j) => j.mode === 'step').length, 2)
})

test('Server 重启期间 Manager 独立完成任务，回传原结果且不重跑', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const n = (await h.register('工作机')).id
  await h.approve(n)
  const c = (await h.owner.action(newSession(n))).id!
  const w = (await h.owner.action(send(c, '原任务'))).id!
  await h.owner.until((v) => v.focus?.phase === 'running', c)
  await h.restart(async () => {
    assert.equal(e.jobs.length, 1)
    assert.ok(e.live.has(w))
    e.complete(w, '断线期间完成')
    assert.equal(e.live.has(w), false)
  })
  const result = await h.owner.until((v) => v.focus?.phase === 'completed', c)
  assert.equal(e.jobs.length, 1)
  assert.equal(result.focus!.messages.filter((m) => m.text === '断线期间完成').length, 1)
  assert.equal(result.focus!.current, w)
  assert.ok(result.space.work.find((item) => item.id === w)?.confirmedResult)
})

test('同一版本的真实 Git 检查、版本不符与离线未执行分别显示，恢复后仅补缺失步骤', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const target = repository(h.root, '目标版本')
  const older = repository(h.root, '历史版本')
  const nested = mkdtempSync(join(target.path, 'nested-'))
  await assert.rejects(
    verifyProject(nested, target.version, () => {}, new AbortController().signal),
    /仓库根目录/,
  )
  const a = await h.register('构建设备', { roots: { garden: target.path } })
  const b = await h.register('验证设备', { roots: { garden: target.path } })
  const d = await h.register('旧版本设备', { roots: { garden: older.path } })
  for (const node of [a, b, d]) await h.approve(node.id)
  const bot = (await u.action(newBot('构建项目', b.id, [a.id, b.id, d.id]))).id!
  b.close()
  await u.until((v) => v.space.machines.some((m) => m.id === b.id && !m.online))
  const c = (await u.action(newSession(a.id, bot))).id!
  const p = (
    await u.action({ type: 'check', version: target.version, session: c, nodes: [a.id, b.id, d.id] })
  ).id!
  const initial = await u.until((v) => v.focus?.phase === 'failed' || v.focus?.phase === 'blocked', c)
  assert.equal(initial.focus!.phase, 'failed')
  const steps = initial.space.work.filter((w) => w.parent === p)
  assert.deepEqual(
    steps.map((w) => w.phase),
    ['completed', 'blocked', 'failed'],
  )
  const receipt = steps[0]!.result!
  assert.equal(receipt.version, target.version)
  assert.equal(receipt.checked, 2)
  await h.register('验证设备', { roots: { garden: target.path } })
  const current = (await u.action(send(c, '核对刚才的状态'))).id!
  await u.until((v) => v.focus?.phase === 'running', c)
  await assert.rejects(u.action({ type: 'retry', run: steps[1]!.id }), /409/)
  e.complete(current, '继续原对话')
  await u.until((v) => v.focus?.phase === 'completed', c)
  const again = (await u.action({ type: 'retry', run: steps[1]!.id })).id!
  const after = await u.until((v) => v.space.work.find((w) => w.id === again)?.phase === 'completed', c)
  assert.equal(after.space.work.find((w) => w.id === again)!.result!.digest, receipt.digest)
  assert.equal(after.space.work.length, 6)
  assert.equal(after.space.work.find((w) => w.id === steps[0]!.id)!.updated, steps[0]!.updated)
  assert.ok(after.focus!.messages.some((m) => m.run === current && m.text === '继续原对话'))
  assert.equal(e.jobs.length, 1)
  assert.equal(after.focus!.current, p)
  await assert.rejects(u.action({ type: 'retry', run: steps[1]!.id }), /409/)
})

test('自定义能力只有声明或本机状态过期时不能启动工作，执行前重新核实', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const file = join(h.root, 'probe.ready')
  writeFileSync(file, 'ready')
  const m = await h.register('测试机', { tags: ['手动声明'], probes: { 台架: file } })
  await h.approve(m.id, true, false, ['补充设备'])
  const c = (await u.action(newSession(m.id))).id!
  const start = async (tag: string) => {
    await u.action({ ...send(c, '验证能力'), requires: [tag] })
    return u.until((v) => v.focus?.phase === 'blocked' || v.focus?.phase === 'running', c)
  }
  for (const tag of ['手动声明', '补充设备']) {
    const view = await start(tag)
    assert.match(view.focus!.info, /未确认/)
  }
  const old = new Date(Date.now() - 120000)
  utimesSync(file, old, old)
  const refused = await start('台架')
  assert.match(refused.focus!.info, /未确认/)
  assert.equal(e.jobs.length, 0)
  writeFileSync(file, 'ready\n')
  assert.equal((await start('台架')).focus!.phase, 'running')
  assert.equal(e.jobs.length, 1)
})
