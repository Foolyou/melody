import { test } from 'node:test'
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { mkdirSync, mkdtempSync, readFileSync } from 'node:fs'
import { DatabaseSync } from 'node:sqlite'
import { harness, newBot, newSession, send } from './harness.js'
import { Controlled } from './controlled.js'
import { Vault, id } from '../src/storage.js'
import { redact, requireSafe } from '../src/guard.js'
import { runtimeEnvironment, type Json } from '../src/manager/rpc.js'
import { readDesktop } from '../src/manager/native.js'
import { commandDirectory, verifyProfile } from '../src/manager/permissions.js'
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
  const dir = mkdtempSync(join(tmpdir(), 'melody-vault-'))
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

test('原生只读导入按授权目录和来源过滤，逐页获取历史时不会调用执行方法', async () => {
  const cwd = mkdtempSync(join(tmpdir(), 'melody-history-'))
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
  await readDesktop(rpc, job, cwd, report)
  const list = results[0]!
  assert.equal(list.kind, 'done')
  assert.deepEqual(
    list.desktop?.map((v) => v.id),
    [authorized.id],
  )
  await assert.rejects(readDesktop(rpc, { ...job, external: other.id }, cwd, report), /未获授权/)
  await readDesktop(rpc, { ...job, external: authorized.id }, cwd, report)
  const imported = results.at(-1)!
  assert.equal(imported.kind, 'done')
  assert.deepEqual(imported.history, [
    { role: 'user', text: '第一轮' },
    { role: 'assistant', text: '回复' },
  ])
  assert.deepEqual(calls, [
    'thread/list',
    'thread/list',
    'thread/list',
    'thread/turns/list',
    'thread/turns/list',
  ])
})

test('运行时工作根、审批人、联网权限与写入策略必须全部一致', () => {
  const dir = mkdtempSync(join(tmpdir(), 'melody-profile-'))
  assert.equal(commandDirectory(dir, tmpdir()), false)
  assert.equal(commandDirectory(dir, dir), true)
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
