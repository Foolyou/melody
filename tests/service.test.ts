import { test } from 'node:test'
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import { readFileSync, readdirSync } from 'node:fs'
import { Controlled } from './controlled.js'
import { harness, newBot, newSession, send } from './harness.js'

test('配对码单次使用，非管理端受限，跨 Space 与撤销直接请求均拒绝', async (t) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  t.after(() => h.close())
  const u = h.owner
  const a = u.space
  const anon = h.client()
  for (const path of [
    '/',
    '/index.html',
    '/offline.js',
    '/mark.svg',
    '/assets/session.wasm',
    '/assets/pipe.js',
    '/api/events',
    '/api/state',
  ]) {
    assert.equal((await anon.fetch(path)).code, 404)
  }
  for (const path of ['/api/packet', '/api/pair']) assert.equal((await anon.fetch(path, {})).code, 404)
  assert.equal((await anon.fetch('/api/identity', { purpose: 'pair', nonce: randomUUID() })).code, 400)
  for (const origin of ['null', h.url, 'https://example.invalid'])
    assert.equal((await anon.fetch('/v3/identity', {}, { origin })).code, 403)
  assert.equal((await anon.fetch('/v3/packet', {}, { cookie: 'old' })).code, 403)
  const navigate = {
    'sec-fetch-site': 'cross-site',
    'sec-fetch-mode': 'navigate',
    'sec-fetch-dest': 'document',
  }
  assert.equal((await u.fetch('/api/state', undefined, navigate)).code, 403)
  assert.equal((await u.fetch('/api/action', {}, navigate)).code, 403)
  const invitation = await u.action({ type: 'pair', target: 'client' })
  const member = await anon.pair(invitation.code!)
  await assert.rejects(h.client().pair(invitation.code!), /403/)
  assert.equal((await member.view()).me.owner, false)
  await assert.rejects(member.action({ type: 'pair', target: 'node' }), /403/)
  assert.equal((await member.fetch('/api/action', {}, { origin: 'https://example.invalid' })).code, 403)
  const node = await h.register('检查机')
  await assert.rejects(u.action(newSession(node.id)), /不可用/)
  await h.approve(node.id, false)
  const session = (await u.action(newSession(node.id))).id!
  await member.action(send(session, '只在当前项目可见'))
  assert.equal((await u.view(session)).focus?.phase, 'blocked')
  assert.equal(engine.jobs.length, 0)
  u.space = (await u.action({ type: 'newSpace', name: '个人', strict: true })).id!
  assert.equal((await u.view()).space.sessions.length, 0)
  await assert.rejects(u.view(session), /403/)
  await assert.rejects(u.action(send(session, '跨空间')), /403/)
  await assert.rejects(u.action(newSession(node.id)), /403/)
  member.space = u.space
  await assert.rejects(member.view(), /403/)
  await assert.rejects(member.action(send(session, '直接发起')), /403/)
  const personal = await h.register('个人设备')
  await h.approve(personal.id)
  const c = (await u.action(newSession(personal.id))).id!
  await u.action(send(c, '测试严格隔离'))
  assert.match((await u.view(c)).focus!.info, /严格隔离/)
  assert.equal(engine.jobs.length, 0)
  member.space = u.space = a
  await u.action({ type: 'revokeClient', client: (await member.view()).me.id })
  await assert.rejects(member.view(), /401/)
  await u.action({ type: 'revokeNode', node: node.id })
  await assert.rejects(u.action(newSession(node.id)), /不可用/)
})

test('两个 Bot 的项目记忆、自动归属、独立会话、手动调整与主会话切换互不干扰', async (t) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  t.after(() => h.close())
  const node = (await h.register('工作站')).id
  await h.approve(node)
  const u = h.owner
  const a = (await u.action({ ...newBot('茶园', node), memory: '决定使用红茶' })).id!
  const main = (await u.action(newSession(node, a))).id!
  const extra = (await u.action(newSession(node, '', '自动匹配', false))).id!
  assert.equal((await u.view(extra)).focus?.bot, a)
  const b = (await u.action({ ...newBot('花园', node), memory: '只种兰花' })).id!
  const independent = (await u.action(newSession(node, '', '多个候选', false))).id!
  assert.equal((await u.view(independent)).focus!.bot, '')
  await u.action({ type: 'primary', bot: b })
  const job = (await u.action(send(main, '查看项目'))).id!
  await u.until((v) => v.focus?.phase === 'running', main)
  await u.action({ type: 'main', session: extra })
  await assert.rejects(u.action({ type: 'main', session: main, clear: true }), /409/)
  assert.equal((await u.view(main)).focus!.phase, 'running')
  assert.equal((await u.view()).space.bots.find((x) => x.id === a)?.mainSession, extra)
  const request = (await u.action(send(independent, '独立讨论'))).id!
  await u.until((v) => v.focus?.phase === 'running', independent)
  engine.complete(request, '记录决定')
  await u.until((v) => v.focus?.phase === 'completed', independent)
  await u.action({ type: 'associate', session: independent, bot: b })
  const associated = (await u.view(independent)).focus!
  assert.equal(associated.messages.at(-1)!.text, '记录决定')
  assert.equal(associated.manuallyAssigned, true)
  assert.equal((await u.view()).space.bots.find((x) => x.id === b)?.mainSession, undefined)
  await u.action(send(independent, '继续推进'))
  await u.until((v) => v.focus?.phase === 'running', independent)
  assert.deepEqual(
    engine.jobs.map((j) => j.memory),
    ['决定使用红茶', '', '只种兰花'],
  )
  engine.complete(job)
  await u.until((v) => v.focus?.phase === 'completed', main)
  await u.action({ type: 'close', session: main, closed: true })
  await h.restart()
  const restored = await u.view()
  assert.equal(restored.space.mainBot, b)
  assert.equal(restored.space.bots.find((x) => x.id === a)?.memory, '决定使用红茶')
  assert.equal(restored.space.sessions.find((x) => x.id === independent)?.bot, b)
})

test('手机追加指令、输入、拒绝和中止均作用于同一任务，重复审批不执行', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const m = await h.register('研发机')
  await h.approve(m.id)
  const phone = await h.client().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  const c = (await u.action(newSession(m.id))).id!
  const key = randomUUID()
  const w = (await u.action(send(c, '检查版本'), key)).id!
  assert.equal((await u.action(send(c, '检查版本'), key)).id, w)
  await assert.rejects(u.action(send(c, '其他任务'), key), /409/)
  await phone.until((v) => v.focus?.phase === 'running', c)
  await phone.action({ type: 'steer', run: w, text: '补充客户端测试' })
  await u.until((v) => v.focus?.messages.at(-1)?.text === '补充客户端测试', c)
  e.ask(w, true)
  const input = await phone.until((v) => v.focus?.phase === 'input', c)
  await phone.action({
    type: 'answer',
    run: w,
    requestId: input.focus!.ask!.id,
    accept: true,
    answers: { scope: '手机' },
  })
  await u.until((v) => v.focus?.messages.at(-1)?.text === '手机', c)
  e.ask(w)
  const approval = await phone.until((v) => v.focus?.phase === 'approval', c)
  const reply = { type: 'answer', run: w, requestId: approval.focus!.ask!.id, accept: false } as const
  await phone.action(reply)
  await u.until((v) => v.focus?.messages.at(-1)?.text === '已拒绝本次操作', c)
  await assert.rejects(u.action({ ...reply, accept: true }), /409/)
  await phone.action({ type: 'stop', run: w })
  await u.until((v) => v.focus?.phase === 'stopped', c)
  assert.equal(e.jobs.length, 1)
  assert.deepEqual(
    e.controls.map((a) => a.kind),
    ['steer', 'answer', 'answer', 'stop'],
  )
  assert.equal((await u.view()).space.sessions[0]!.unread, true)
  const last = (await u.view(c)).focus!.messages.at(-1)!
  await u.action({ type: 'seen', session: c, entry: last.id })
  assert.equal((await u.view()).space.sessions[0]!.unread, false)
  assert.equal((await phone.view()).space.sessions[0]!.unread, true)
})

test('两个独立客户端同时作出相反决定时只执行先到的审批，撤销一台后另一台仍可查阅结果', async (t) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  t.after(() => h.close())
  const desktop = h.owner
  const invite = await desktop.action({ type: 'pair', target: 'client' })
  const phone = await h.client().pair(invite.code!, '随行设备')
  const node = (await h.register('项目设备')).id
  await h.approve(node)
  const session = (await desktop.action(newSession(node))).id!
  const run = (await phone.action(send(session, '检查示例项目'))).id!
  await desktop.until((v) => v.focus?.phase === 'running', session)
  engine.ask(run)
  const clients = [desktop, phone]
  const states = await Promise.all(
    clients.map((client) => client.until((v) => v.focus?.phase === 'approval', session)),
  )
  assert.notEqual(states[0]!.me.id, states[1]!.me.id)
  const requestId = states[0]!.focus!.ask!.id
  assert.equal(states[1]!.focus!.ask!.id, requestId)
  const outcomes = await Promise.all(
    clients.map((client, i) =>
      client.submit(
        {
          type: 'action',
          input: {
            space: client.space,
            request: randomUUID(),
            action: { type: 'answer', run, requestId, accept: i === 0 },
          },
        },
        states[i]!.space,
      ),
    ),
  )
  assert.deepEqual(outcomes.map((item) => item.code).sort(), [200, 409])
  const accept = outcomes[0]!.code === 200
  for (const client of clients) {
    const view = await client.until((v) => v.focus?.phase === 'running' && !v.focus.ask, session)
    const answers = view.focus!.messages.filter(
      (entry) =>
        entry.approval && 'command' in entry.approval && entry.approval.command === 'node --version',
    )
    assert.equal(answers.length, 1)
    assert.equal(answers[0]!.text, accept ? '已批准本次操作' : '已拒绝本次操作')
  }
  assert.equal(engine.jobs.length, 1)
  assert.equal(engine.controls.length, 1)
  const reply = engine.controls[0]!
  assert.ok(reply.kind === 'answer')
  assert.equal(reply.reply.accept, accept)
  engine.complete(run)
  await phone.until((v) => v.focus?.phase === 'completed', session)
  await desktop.action({ type: 'revokeClient', client: states[1]!.me.id })
  await assert.rejects(phone.view(session), /401/)
  assert.equal((await desktop.view(session)).focus?.phase, 'completed')
})

test('节点离线时历史可查且副本加密，恢复后去重并复核授权', async (t) => {
  const engine = new Controlled()
  engine.initial = () => ({ kind: 'done', text: 'violet-frozen-sample' })
  const h = await harness(() => engine)
  t.after(() => h.close())
  const u = h.owner
  const n = await h.register('工作节点')
  await h.approve(n.id)
  const c = (await u.action(newSession(n.id))).id!
  await u.action(send(c, 'old-dialogue-record'))
  await u.until((v) => v.focus?.phase === 'completed', c)
  n.close()
  await u.until((v) => !v.space.machines[0]!.online)
  const member = await h.client().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  assert.equal((await member.view(c)).focus?.messages.at(-1)?.text, 'violet-frozen-sample')
  const key = randomUUID()
  const msg = send(c, 'pending-message')
  const w = await u.action(msg, key)
  assert.equal((await u.view(c)).focus?.phase, 'queued')
  const other = (await member.action(newSession(n.id))).id!
  await member.action(send(other, '不再允许的任务'))
  await u.action({ type: 'revokeClient', client: (await member.view()).me.id })
  assert.equal((await u.view(other)).focus?.phase, 'blocked')
  await h.restart()
  assert.equal((await u.action(msg, key)).id, w.id)
  const next = await h.register('工作节点')
  assert.equal(next.id, n.id)
  const v = await u.until((v) => v.focus?.phase === 'completed', c)
  assert.equal(v.focus!.messages.length, 4)
  assert.equal(engine.jobs.length, 2)
  assert.equal(v.space.work.find((r) => r.id === w.id)!.delivery, 'received')
  for (const file of readdirSync(h.config.dir).filter((f) => f.includes('sqlite'))) {
    const bytes = readFileSync(join(h.config.dir, file))
    for (const value of ['old-dialogue-record', 'violet-frozen-sample', 'pending-message']) {
      assert.equal(bytes.includes(value), false)
    }
  }
})
