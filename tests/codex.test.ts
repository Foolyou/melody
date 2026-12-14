import { test } from 'node:test'
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { randomBytes } from 'node:crypto'
import { mkdtempDisposableSync, realpathSync, writeFileSync, mkdirSync, symlinkSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { type AppServer, Codex } from '../src/manager/codex.js'
import { CodexTransport, type Json, type RpcId } from '../src/manager/rpc.js'
import { id, Vault } from '../src/storage.js'
import type { Assignment, Update } from '../src/model.js'

function fixture(revoke = false, waiting?: Promise<void>, write = false) {
  const dir = mkdtempDisposableSync(join(realpathSync.native(tmpdir()), 'melody-app-'))
  const store = new Vault(join(dir.path, 'local'))
  const threadId = id()
  const turnId = id()
  const job: Assignment = {
    id: id(),
    bot: '',
    issuer: '',
    target: '',
    space: id(),
    session: id(),
    node: id(),
    mode: 'chat',
    project: 'garden',
    prompt: '合成任务',
    tags: [],
    persona: '',
    memory: '',
  }
  const events: Update[] = []
  const responses: [RpcId, Json | undefined][] = []
  const commands: string[] = []
  const rpc: AppServer = {
    ready: Promise.resolve(),
    onEnd() {},
    notify() {},
    stop() {},
    async call(method, params): Promise<Json> {
      commands.push(method)
      if (method === 'config/read') return { config: {} }
      if (method === 'thread/start') {
        await waiting
        return {
          thread: { id: threadId, cwd: dir.path },
          activePermissionProfile: { id: params.permissions },
          cwd: dir.path,
          approvalPolicy: params.approvalPolicy,
          approvalsReviewer: params.approvalsReviewer,
          runtimeWorkspaceRoots: params.runtimeWorkspaceRoots,
          sandbox: { type: write ? 'workspaceWrite' : 'readOnly', networkAccess: false },
        }
      }
      if (method === 'turn/start') {
        rpc.notify('turn/started', { threadId, turn: { id: turnId } })
        return { turn: { id: turnId } }
      }
      return {}
    },
    respond(key, result) {
      responses.push([key, result])
    },
  }
  const agent = new Codex(store, join(dir.path, 'local'), write, process.execPath, [], () => rpc)
  const done = agent.execute(
    job,
    dir.path,
    (e) => events.push(e),
    () => {
      if (revoke && commands.includes('thread/start')) throw new Error('模型授权已移除')
    },
  )
  const notify = (method: string, data: Json, key?: RpcId) =>
    rpc.notify(method, { threadId, turnId, ...data }, key)
  return {
    job,
    agent,
    notify,
    done,
    events,
    responses,
    commands,
    cwd: dir.path,
    close() {
      agent.close()
      store.close()
      dir.remove()
    },
  }
}

test('Codex 在收到完整消息后才传输正文，分片中的敏感值不会到达 Server', async (t) => {
  const f = fixture()
  t.after(f.close)
  await delay(0)
  const marker = randomBytes(24).toString('hex')
  const parts = ['token=', marker]
  f.notify('item/agentMessage/delta', { delta: parts[0] })
  await delay(350)
  f.notify('item/agentMessage/delta', { delta: parts[1] })
  await delay(350)
  f.notify('item/completed', { item: { type: 'agentMessage', text: parts.join('') } })
  f.notify('turn/completed', { turn: { status: 'completed' } })
  await f.done
  assert.equal(f.events.at(-1)?.kind, 'done')
  assert.match(JSON.stringify(f.events), /已隐藏/)
  assert.ok(!JSON.stringify(f.events).includes(marker))
  assert.ok(!JSON.stringify(f.events).includes('token='))
})

test('Codex 仅回复当前轮的单次审批，拒绝外部目录、扩权和不可见指令', async (t) => {
  const f = fixture()
  t.after(f.close)
  await delay(0)
  const method = 'item/commandExecution/requestApproval'
  const action = { command: 'node --version', cwd: f.cwd }
  f.notify(method, { ...action, turnId: id() }, 1)
  f.notify(method, { ...action, cwd: tmpdir() }, 2)
  f.notify(method, { ...action, networkApprovalContext: {} }, 3)
  f.notify(method, { ...action, command: 'show' + String.fromCharCode(0x202e) + 'example' }, 4)
  f.notify('item/fileChange/requestApproval', { grantRoot: f.cwd }, 5)
  f.notify('item/permissions/requestApproval', {}, 6)
  assert.deepEqual(
    f.responses.map((x) => x[1]?.decision),
    [undefined, 'decline', 'decline', 'decline', 'decline', undefined],
  )
  assert.deepEqual(f.responses[5]![1]?.permissions, {})
  assert.equal(
    f.events.some((e) => e.kind === 'ask'),
    false,
  )
  f.notify(method, { ...action, reason: '需要确认本机版本' }, 7)
  const request = f.events.at(-1)!
  assert.equal(request.kind, 'ask')
  assert.equal(request.request.detail, action.command)
  assert.equal(request.request.reason, '需要确认本机版本')
  assert.equal(request.request.folder, '.')
  const reply = { kind: 'answer' as const, reply: { requestId: request.request.id, accept: true } }
  await f.agent.control(f.job.id, reply)
  await assert.rejects(f.agent.control(f.job.id, reply), /审批/)
  assert.deepEqual(f.responses.at(-1), [7, { decision: 'accept' }])
  await f.agent.control(f.job.id, { kind: 'stop' })
  assert.equal(f.commands.at(-1), 'turn/interrupt')
  assert.ok(!f.events.some((e) => e.kind === 'stopped'))
  f.notify('turn/completed', { turn: { status: 'interrupted' } })
  await f.done
  assert.equal(f.events.at(-1)?.kind, 'stopped')
})

test('Codex 会话准备期间撤销权限时，不向模型发送任务内容', async (t) => {
  const f = fixture(true)
  t.after(f.close)
  await assert.rejects(f.done, /授权已移除/)
  assert.ok(f.commands.includes('thread/start'))
  assert.ok(!f.commands.includes('turn/start'))
})

test('准备会话时可以撤回，稍后返回的初始化结果不能触发原任务', async (t) => {
  let finish!: () => void
  const waiting = new Promise<void>((resolve) => {
    finish = resolve
  })
  const f = fixture(false, waiting)
  t.after(f.close)
  await delay(0)
  assert.equal(f.commands.at(-1), 'thread/start')
  await f.agent.control(f.job.id, { kind: 'stop' })
  await f.done
  assert.equal(f.events.at(-1)?.kind, 'stopped')
  finish()
  await delay(0)
  assert.ok(!f.commands.includes('turn/start'))
})

if (process.platform === 'win32') {
  test(
    'Manager 在初始化期间关闭，随进程启动的 Windows 辅助进程也退出',
    { timeout: 15000 },
    async (t) => {
      const source = `
      const spawn = require('node:child_process').spawn
      const lines = require('node:readline').createInterface({input:process.stdin})
      lines.on('line',data=>{
        const value=JSON.parse(data)
        if(value.method==='initialize')console.log(JSON.stringify({id:value.id,result:{}}))
        if(value.method==='thread/start'){
          const child=spawn(process.execPath,['-e','setTimeout(()=>{},10000)'],{windowsHide:true,stdio:'ignore'})
          child.on('spawn',()=>console.log(JSON.stringify({method:'lab/ready',params:{pid:child.pid}})))
        }
      })
    `
      const rpc = new CodexTransport(tmpdir(), process.execPath, ['-e', source])
      t.after(() => rpc.stop())
      await rpc.ready
      const pid = new Promise<number>((resolve) => {
        rpc.notify = (method, params) => {
          if (method === 'lab/ready' && typeof params.pid === 'number') resolve(params.pid)
        }
      })
      const result = assert.rejects(rpc.call('thread/start', {}), /已结束/)
      const child = await pid
      const live = () => {
        try {
          process.kill(child, 0)
          return true
        } catch {
          return false
        }
      }
      assert.ok(live())
      rpc.stop()
      await result
      const limit = Date.now() + 5000
      while (live() && Date.now() < limit) await delay(40)
      assert.ok(!live())
    },
  )
}

test('仅在允许写入的项目确认本轮新增和修改，拒绝路径替换、敏感文件与扩权', async (t) => {
  const f = fixture(false, undefined, true)
  t.after(f.close)
  await delay(0)
  const marker = randomBytes(24).toString('hex')
  const requestMethod = 'item/fileChange/requestApproval'
  let n = 1
  function start(path: string, type = 'add', options: Json = {}, params: Json = {}) {
    const itemId = id()
    const changes = [{ path, kind: { type, ...options }, diff: marker }]
    f.notify('item/started', { item: { type: 'fileChange', id: itemId, changes } })
    f.notify(requestMethod, { itemId, ...params }, n++)
    return itemId
  }
  const destination = join(f.cwd, 'notes.md')
  const folder = join(f.cwd, 'real')
  const alias = join(f.cwd, 'link')
  mkdirSync(folder)
  symlinkSync(folder, alias, 'junction')
  start(join(f.cwd, '..', 'other.md'))
  start(join(alias, 'copy.md'))
  start(join(f.cwd, '.env'))
  start(join(f.cwd, 'data.pem'))
  start(join(f.cwd, '.git', 'config'))
  start(destination, 'delete')
  start(destination, 'update', { move_path: join(f.cwd, 'other.md') })
  start(destination, 'add', {}, { grantRoot: f.cwd })
  f.notify(requestMethod, { itemId: id() }, n++)
  assert.equal(f.responses.length, 9)
  assert.ok(f.responses.every(([, res]) => res?.decision === 'decline'))
  assert.ok(!f.events.some((e) => e.kind === 'ask'))
  const answer = () => {
    const pending = f.events.at(-1)!
    assert.equal(pending.kind, 'ask')
    assert.equal(pending.request.patch, true)
    return f.agent.control(f.job.id, {
      kind: 'answer',
      reply: { requestId: pending.request.id, accept: true },
    })
  }
  start(destination)
  assert.match(JSON.stringify(f.events), /新增  notes\.md/)
  await answer()
  assert.equal(f.responses.at(-1)?.[1]?.decision, 'accept')
  start(destination)
  writeFileSync(destination, 'changed')
  await assert.rejects(answer(), /已拒绝/)
  assert.equal(f.responses.at(-1)?.[1]?.decision, 'decline')
  const itemId = start(destination, 'update')
  f.notify('item/fileChange/patchUpdated', { itemId, changes: [] })
  await assert.rejects(answer(), /已拒绝/)
  start(destination, 'update')
  await answer()
  assert.equal(f.responses.at(-1)?.[1]?.decision, 'accept')
  assert.ok(!JSON.stringify(f.events).includes(marker))
  assert.ok(!JSON.stringify(f.events).includes(JSON.stringify(f.cwd).slice(1, -1)))
  f.notify('turn/completed', { turn: { status: 'completed' } })
  await f.done
})

test('执行端关闭时仍在探测版本，不得再次启动 Codex 子进程', async () => {
  using dir = mkdtempDisposableSync(join(tmpdir(), 'melody-shutdown-'))
  const db = new Vault(join(dir.path, 'agent'))
  let connections = 0
  const agent = new Codex(db, dir.path, false, process.execPath, [], () => {
    connections++
    throw new Error('不应启动')
  })
  try {
    const pending = agent.status()
    agent.close()
    await pending
    assert.equal(connections, 0)
    await agent.status()
    assert.equal(connections, 0)
  } finally {
    agent.close()
    db.close()
  }
})
