import { test } from 'node:test'
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { join, parse } from 'node:path'
import { tmpdir, homedir } from 'node:os'
import { mkdirSync, mkdtempDisposableSync, realpathSync, readFileSync } from 'node:fs'
import { DatabaseSync } from 'node:sqlite'
import { harness, newBot, newSession, send } from './harness.js'
import { Controlled } from './controlled.js'
import { Vault, id } from '../src/storage.js'
import { redact, requireSafe } from '../src/guard.js'
import { runtimeEnvironment, type Json } from '../src/manager/rpc.js'
import { readDesktop } from '../src/manager/native.js'
import { commandFolder, verifyProfile, checkScope } from '../src/manager/permissions.js'
import { planFrom } from '../src/manager/planner.js'
import type { Assignment, Update } from '../src/model.js'

test('运行时只继承启动所需的本地配置，凭据与敏感字段不会转发', () => {
  const value = randomBytes(18).toString('hex')
  const variables = runtimeEnvironment({
    CODEX_HOME: 'runtime',
    PATH: 'bin',
    CODEX_THREAD_ID: 'parent',
    CODEX_APP_TOOLS_PIPE_PATH: 'pipe',
    MELODY_SERVER_KEY_FILE: 'state',
    OTHER_SECRET: value,
  })
  assert.deepEqual(variables, { CODEX_HOME: 'runtime', PATH: 'bin' })
  const keys = ['github' + '_pat_', 'sk' + '-proj-', 'Bearer ', 'password=', 'token: ', 'Cookie: ']
  for (const prefix of keys) {
    assert.throws(() => requireSafe(prefix + value), /敏感|凭据/)
    assert.equal(redact('text ' + prefix + value).includes(value), false)
    assert.throws(() => planFrom(JSON.stringify({ reply: prefix + value, steps: [] })))
  }
  const address = [192, 168, 4, 11].join('.')
  assert.ok(!redact(address).includes(address))
  assert.throws(() => requireSafe('user' + '@' + 'private.test'))
  assert.doesNotThrow(() => requireSafe('示例 fixture@example.invalid'))
})

test('密文被修改后拒绝读取，不能将其他记录替换到当前记录', () => {
  using fixture = mkdtempDisposableSync(join(tmpdir(), 'melody-vault-'))
  const dir = fixture.path
  const vault = new Vault(dir)
  vault.put('left', { message: 'first' })
  vault.put('right', { message: 'second' })
  const db = new DatabaseSync(join(dir, 'melody.sqlite'))
  db.exec("UPDATE records SET payload=(SELECT payload FROM records WHERE id='left') WHERE id='right'")
  assert.throws(() => vault.get('right'))
  assert.deepEqual(vault.get('left'), { message: 'first' })
  db.close()
  vault.close()
  assert.equal(readFileSync(join(dir, 'melody.sqlite')).includes('first'), false)
})

test('原生只读导入按授权目录和来源过滤，不外发原始标识，逐页读取时不调用执行方法', async (t) => {
  const fixture = mkdtempDisposableSync(join(tmpdir(), 'melody-history-'))
  const local = new Vault(join(fixture.path, 'manager'))
  t.after(() => {
    local.close()
    fixture.remove()
  })
  const cwd = fixture.path
  const second = join(cwd, 'sub')
  mkdirSync(second)
  const job: Assignment = {
    id: id(),
    session: id(),
    node: id(),
    bot: '',
    issuer: '',
    target: '',
    space: id(),
    project: 'garden',
    persona: '',
    memory: '',
    tags: [],
    mode: 'history',
    prompt: '',
  }
  const authorized = {
    source: 'vscode',
    originator: 'Codex Desktop',
    cwd,
    id: id(),
    name: '合成对话',
    updatedAt: 1,
    status: { type: 'active' },
  }
  const other = { ...authorized, cwd: second, id: id() }
  let pages = 0
  const calls: string[] = []
  const results: Update[] = []
  const rpc = {
    async call(method: string, params: Json) {
      calls.push(method)
      if (method === 'thread/list') {
        assert.equal(params.cwd, cwd)
        assert.equal(params.currentAccountOnly, true)
        return {
          data: [
            authorized,
            other,
            { ...authorized, id: id(), ephemeral: true },
            { ...authorized, id: id(), source: 'exec' },
            { ...authorized, id: id(), originator: 'melody' },
            { ...authorized, id: id(), originator: null },
            { ...authorized, id: id(), threadSource: 'melody' },
          ],
        }
      }
      assert.equal(method, 'thread/turns/list')
      assert.equal(params.threadId, authorized.id)
      pages++
      return pages === 1
        ? {
            data: [
              {
                items: [
                  { type: 'userMessage', content: [{ type: 'text', text: '第一轮' }] },
                  { type: 'commandExecution', text: '排除工具记录' },
                ],
              },
            ],
            nextCursor: 'second',
          }
        : { data: [{ items: [{ type: 'agentMessage', text: '回复' }] }] }
    },
  }
  const report = (v: Update) => {
    results.push(v)
  }
  const read = (args: Assignment) => readDesktop(rpc, args, cwd, report, () => {}, local)
  await read(job)
  const list = results[0]!
  assert.equal(list.kind, 'done')
  assert.equal(list.desktop?.length, 1)
  const external = list.desktop![0]!.id
  assert.ok(!JSON.stringify(list).includes(authorized.id))
  for (const target of [
    { external: other.id },
    { external: authorized.id },
    { external, space: id() },
    { external, node: id() },
    { external, project: 'other' },
  ]) {
    await assert.rejects(read({ ...job, ...target }), /未获授权/)
  }
  await read({ ...job, external })
  const imported = results.at(-1)!
  assert.equal(imported.kind, 'done')
  assert.deepEqual(imported.history, [
    { role: 'user', text: '第一轮' },
    { role: 'assistant', text: '回复' },
  ])
  assert.deepEqual(calls, ['thread/list', 'thread/list', 'thread/turns/list', 'thread/turns/list'])
})

test('运行时工作根、审批人、联网权限与写入策略必须全部一致', () => {
  using fixture = mkdtempDisposableSync(join(tmpdir(), 'melody-profile-'))
  const dir = realpathSync.native(fixture.path)
  assert.throws(() => checkScope(homedir()), /主目录/)
  assert.throws(() => checkScope(parse(dir).root), /根目录/)
  assert.equal(commandFolder(dir, tmpdir()), '')
  assert.equal(commandFolder(dir, dir), '.')
  assert.equal(commandFolder(dir, fixture.path), '.')
  const result = {
    activePermissionProfile: { id: 'test' },
    runtimeWorkspaceRoots: [dir],
    cwd: dir,
    approvalPolicy: 'untrusted',
    approvalsReviewer: 'user',
    sandbox: { type: 'readOnly', networkAccess: false },
  }
  const check = (overrides: Json) =>
    verifyProfile({ ...result, ...overrides }, 'test', dir, false, 'untrusted')
  check({})
  for (const bad of [
    { activePermissionProfile: null },
    { cwd: tmpdir() },
    { runtimeWorkspaceRoots: [dir, tmpdir()] },
    { approvalsReviewer: 'other' },
    { approvalPolicy: 'never' },
    { sandbox: { type: 'readOnly', networkAccess: true } },
    { sandbox: { type: 'workspaceWrite', networkAccess: false } },
  ])
    assert.throws(() => check(bad))
})

test('占用阻止新分配，已获准结果仍能返回，取消模型授权后不再同步后续内容', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const u = h.owner
  const m = await h.register('实验设备')
  await h.approve(m.id)
  const c = (await u.action(newSession(m.id))).id!
  const first = (await u.action(send(c, '先开始工作'))).id!
  await u.until((v) => v.focus?.phase === 'running', c)
  await u.action({
    type: 'manage',
    node: m.id,
    allowModel: true,
    allowNative: false,
    tags: [],
    busy: true,
  })
  e.complete(first, '原记录应保留')
  const completed = await u.until((v) => v.focus?.phase === 'completed', c)
  assert.equal(completed.focus!.messages.at(-1)?.text, '原记录应保留')
  await u.action(send(c, '占用期间不执行'))
  assert.equal((await u.view(c)).focus!.phase, 'blocked')
  await h.approve(m.id)
  const next = (await u.action(send(c, '测试撤销'))).id!
  await u.until((v) => v.focus?.phase === 'running', c)
  await h.approve(m.id, false)
  e.complete(next, '此结果不应同步')
  const view = await u.until((v) => v.focus?.phase === 'unknown', c)
  assert.ok(!JSON.stringify(view).includes('此结果不应同步'))
  await assert.rejects(u.action({ type: 'recover', run: next }), /403/)
  assert.equal(e.jobs.length, 2)
})

test('内置能力不能伪造，登录过期、缺少 Runtime 和承载设备离线均不转交他处', async (t) => {
  const changed = new Controlled()
  const h = await harness(() => changed)
  t.after(() => h.close())
  const u = h.owner
  const host = await h.register('工作节点')
  const next = await h.register('备用节点')
  await assert.rejects(h.approve(host.id, true, false, ['git']), /检测/)
  await h.approve(host.id)
  await h.approve(next.id)
  const bot = (await u.action(newBot('应用', host.id, [host.id, next.id]))).id!
  const c = (await u.action(newSession(next.id, bot))).id!
  changed.runtime = 'signedOut'
  await u.action(send(c, '临时过期'))
  await u.until((v) => v.focus?.phase === 'blocked', c)
  assert.equal(changed.jobs.length, 0)
  changed.runtime = 'ready'
  host.close()
  await u.until((v) => !v.space.machines[0]!.online)
  await u.action(send(c, '不能自动迁移'))
  assert.match((await u.view(c)).focus!.info, /承载设备离线/)
  const none = new Controlled()
  none.runtime = 'missing'
  const missing = await h.register('未安装', { customEngine: () => none })
  await h.approve(missing.id)
  const other = (await u.action(newSession(missing.id))).id!
  await u.action(send(other, '不能启动'))
  assert.match((await u.view(other)).focus!.info, /未安装/)
  assert.equal(none.jobs.length, 0)
  await u.action({ type: 'revokeNode', node: missing.id })
  assert.equal((await u.view()).space.machines.find((n) => n.id === missing.id)?.revoked, true)
})

test('只有管理端可预览候选历史，普通终端只同步已选对话，导入请求不携带 Bot 记忆', async (t) => {
  const e = new Controlled()
  const external = id()
  e.initial = (job) =>
    job.external
      ? {
          kind: 'done',
          text: '已导入',
          history: [{ role: 'assistant', text: '已确认分享的历史' }],
        }
      : {
          kind: 'done',
          text: '选取只读历史',
          desktop: [{ id: external, title: '候选原生对话', updated: 1, active: false }],
        }
  const h = await harness(() => e, { native: true })
  t.after(() => h.close())
  const u = h.owner
  const phone = await h.browser().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  const m = await h.register('测试端')
  assert.equal((await phone.view()).space.machines.length, 0)
  await h.approve(m.id, false, true)
  await u.action({ ...newBot('项目', m.id), memory: '仅用于项目工作', persona: '项目背景' })
  const session = (await u.action({ ...newSession(m.id), independent: false })).id!
  const scan = { type: 'history' as const, session, external: '' }
  await u.action(scan)
  const preview = await u.until((v) => v.focus?.phase === 'completed', session)
  assert.equal(preview.focus!.desktop![0]!.title, '候选原生对话')
  assert.ok(preview.focus!.bot)
  assert.ok(!JSON.stringify(await phone.view(session)).includes('候选原生对话'))
  await assert.rejects(phone.action({ ...scan, external }), /403/)
  await assert.rejects(phone.action(send(session, '无法注入普通请求')), /只读/)
  await h.approve(m.id, false, false)
  assert.deepEqual((await u.view(session)).focus!.desktop, [])
  await h.approve(m.id, false, true)
  await assert.rejects(u.action({ ...scan, external }), /从本项目/)
  await u.action(scan)
  await u.until((v) => v.focus?.phase === 'completed', session)
  await u.action({ ...scan, external })
  const imported = await phone.until((v) => !!v.focus?.imported, session)
  assert.equal(imported.focus!.messages[0]!.text, '已确认分享的历史')
  assert.ok(!JSON.stringify(imported).includes(external))
  assert.ok(e.jobs.every((j) => !j.persona && !j.prompt && !j.memory && j.mode === 'history'))
  await assert.rejects(phone.action(send(session, '不能继续写入')), /只读/)
})

test('刷新原生历史保留手动归属、已读记录和同一会话，拒绝重复、截断和撤权后的读取', async (t) => {
  const e = new Controlled()
  const external = id()
  const history = [{ role: 'assistant' as const, text: '最初的决定' }]
  e.initial = (job) =>
    job.external
      ? { kind: 'done', text: '桌面历史已更新', history }
      : {
          kind: 'done',
          text: '选择历史',
          desktop: [{ id: external, title: '已选择的合成历史', updated: 1, active: false }],
        }
  const h = await harness(() => e, { native: true })
  t.after(() => h.close())
  const u = h.owner
  const phone = await h.browser().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  const m = await h.register('测试机')
  await h.approve(m.id, false, true)
  await u.action(newBot('默认项目', m.id))
  const scan = async () => {
    const session = (await u.action(newSession(m.id, '', '桌面历史', false))).id!
    await u.action({ type: 'history', session, external: '' })
    return (await u.until((v) => v.focus?.phase === 'completed', session)).focus!
  }
  const c = await scan()
  const request = { type: 'history' as const, session: c.id, external: '' }
  await u.action({ ...request, external })
  const first = (await u.until((v) => !!v.focus?.imported, c.id)).focus!
  const entry = first.messages[0]!
  assert.equal(first.name, '已选择的合成历史')
  assert.ok(!JSON.stringify(first).includes(external))
  await u.action({ type: 'seen', session: c.id, entry: entry.id })
  const b = (await u.action(newBot('手动项目', m.id))).id!
  await u.action({ type: 'associate', session: c.id, bot: b })
  await h.restart()
  await u.until((v) => v.space.machines.some((n) => n.online))
  const candidate = await scan()
  assert.equal(candidate.desktop![0]!.session, c.id)
  await assert.rejects(u.action({ ...request, session: candidate.id, external }), /409/)
  await assert.rejects(u.action({ ...request, external: id() }), /409/)
  await assert.rejects(phone.action(request), /403/)
  const update = async (phase: 'completed' | 'blocked') => {
    await u.action(request)
    return u.until((v) => v.focus?.phase === phase, c.id)
  }
  const same = await update('completed')
  assert.equal(same.space.sessions.find((s) => s.id === c.id)!.unread, false)
  history.push({ role: 'assistant', text: '新增的决定' })
  const after = await update('completed')
  assert.equal(after.focus!.bot, b)
  assert.equal(after.focus!.messages[0]!.id, entry.id)
  assert.equal(after.focus!.messages.length, 2)
  assert.equal(after.space.sessions.find((s) => s.id === c.id)!.unread, true)
  assert.equal((await phone.view(c.id)).focus!.messages.at(-1)!.text, '新增的决定')
  history.pop()
  const truncated = await update('blocked')
  assert.deepEqual(truncated.focus!.messages, after.focus!.messages)
  await h.approve(m.id, false, false)
  const count = e.jobs.length
  await assert.rejects(u.action(request), /403/)
  assert.equal((await u.view(c.id)).focus!.imported, 'readonly')
  assert.equal(e.jobs.length, count)
})

test('暂存期间取消授权立即受阻，恢复授权也不自动重放旧目标', async (t) => {
  const e = new Controlled()
  const h = await harness(() => e)
  t.after(() => h.close())
  const m = await h.register('断线测试')
  await h.approve(m.id)
  const c = (await h.owner.action(newSession(m.id))).id!
  m.close()
  await h.owner.until((v) => !v.space.machines[0]!.online)
  await h.owner.action(send(c, '暂存后取消授权'))
  assert.equal((await h.owner.view(c)).focus!.phase, 'queued')
  await h.approve(m.id, false)
  const blocked = await h.owner.view(c)
  assert.equal(blocked.focus!.phase, 'blocked')
  assert.equal(blocked.space.work[0]!.delivery, 'cancelled')
  await h.approve(m.id, true)
  await h.register('断线测试')
  await h.owner.action(send(c, '只允许新请求'))
  await h.owner.until((v) => v.focus?.phase === 'running', c)
  assert.equal(e.jobs.length, 1)
  assert.equal(e.jobs[0]!.prompt, '只允许新请求')
})

test('跨空间撤销管理端或退出配对时，已送达但尚未调用模型的请求不再发送', async (t) => {
  const control = new Controlled()
  let authorizeModel: (() => void) | undefined
  let proceed: (() => void) | undefined
  const sent: string[] = []
  let settled = 0
  const h = await harness(() => ({
    status: () => control.status(),
    control: (run, input) => control.control(run, input),
    close: () => {
      proceed?.()
      control.close()
    },
    async execute(job, _dir, report, authorize) {
      try {
        if (job.prompt.includes('准备')) {
          authorizeModel = authorize
          await new Promise<void>((resolve) => {
            proceed = resolve
            report({ kind: 'progress', text: '正在准备' })
          })
        }
        authorize()
        sent.push(job.prompt)
        report({ kind: 'done', text: '执行已完成' })
      } finally {
        settled++
      }
    },
  }))
  t.after(() => h.close())
  const u = h.owner
  const sid = u.space
  const other = (await u.action({ type: 'newSpace', name: '第二空间', strict: false })).id!
  const m = await h.register('准备测试')
  await h.approve(m.id)
  for (const mode of ['撤销', '退出']) {
    const client =
      mode === '撤销'
        ? await h.browser().pair(h.server.issue('owner').code)
        : await h.browser().pair((await u.action({ type: 'pair', target: 'client' })).code!)
    const c = (await client.action(newSession(m.id))).id!
    const count = settled
    await client.action(send(c, '准备并等待'))
    await u.until((v) => v.focus?.phase === 'running', c)
    assert.doesNotThrow(() => authorizeModel!())
    if (mode === '撤销') {
      u.space = other
      await u.action({ type: 'revokeClient', client: (await client.view()).me.id })
      u.space = sid
    } else {
      assert.equal((await client.submit({ type: 'logout' })).code, 200)
    }
    await u.until((v) => {
      if (v.focus?.phase !== 'unknown') return false
      try {
        authorizeModel!()
        return false
      } catch {
        return true
      }
    }, c)
    assert.throws(() => authorizeModel!(), /已撤销/)
    proceed!()
    await u.until(() => settled === count + 1)
    assert.deepEqual(sent, [])
    await assert.rejects(client.view(), /401/)
  }
  const fresh = (await u.action(newSession(m.id))).id!
  await u.action(send(fresh, '已授权的新请求'))
  await u.until((v) => v.focus?.phase === 'completed', fresh)
  assert.deepEqual(sent, ['已授权的新请求'])
})

test('首次查找签名绑定项目与会话，撤权或匹配变化不产生空会话，重复提交只读取一次', async (t) => {
  const runtime = new Controlled()
  runtime.initial = () => ({ kind: 'done', text: '已读取', desktop: [] })
  const h = await harness(() => runtime, { native: true })
  t.after(() => h.close())
  const u = h.owner
  const m = await h.register('样本终端')
  const phone = await h.browser().pair((await u.action({ type: 'pair', target: 'client' })).code!)
  const scan = { type: 'discover' as const, draft: id(), node: m.id, project: 'garden' }
  await h.approve(m.id, false, false)
  await assert.rejects(u.action(scan), /403/)
  await h.approve(m.id, false, true)
  await assert.rejects(phone.action(scan), /403/)
  const stale = (await u.view()).space
  const bot = (await u.action({ ...newBot('样本项目', m.id), memory: '不参与历史读取' })).id!
  const request = id()
  const response = await u.submit(
    { type: 'action', input: { space: stale.id, request, action: scan } },
    stale,
  )
  assert.equal(response.code, 409)
  assert.equal((await u.view()).space.sessions.length, 0)
  assert.equal(runtime.jobs.length, 0)
  assert.equal((await u.action(scan, request)).id, scan.draft)
  const result = await u.until((v) => v.focus?.phase === 'completed', scan.draft)
  assert.equal(result.focus!.bot, bot)
  assert.equal((await u.action(scan, request)).id, scan.draft)
  await assert.rejects(u.action(scan), /409/)
  assert.equal((await u.view()).space.sessions.length, 1)
  assert.equal(runtime.jobs.length, 1)
  assert.equal(runtime.jobs[0]!.memory, '')
  assert.equal(runtime.jobs[0]!.session, scan.draft)
})
