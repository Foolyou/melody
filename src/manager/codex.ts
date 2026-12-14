import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { resolve } from 'node:path'
import { Failure, messageOf, requireThat } from '../errors.js'
import { redact, requireSafe } from '../guard.js'
import type { Assignment, Control, Request, RuntimeStatus, Update } from '../model.js'
import { id, type Vault } from '../storage.js'
import {
  array,
  CodexTransport,
  object,
  string,
  runtimeEnvironment,
  type Json,
  type RpcId,
} from './rpc.js'
import type { Engine, Report } from './engine.js'
import { commandFolder, permissionProfile, verifyProfile } from './permissions.js'
import { readDesktop } from './native.js'
import { changesFor, validChanges, type Changes } from './changes.js'
import { inputSchema, instructions, outputSchema, planFrom, promptFor } from './planner.js'

const run = promisify(execFile)
export type AppServer = Pick<CodexTransport, 'call' | 'ready' | 'notify' | 'onEnd' | 'respond' | 'stop'>
type Input = { id: RpcId; request: Request; patch?: Changes }
type Running = {
  job: Assignment
  dir: string
  thread: string
  turn?: string
  report: Report
  finish: (value: Update) => void
  input: Input[]
  changes: Map<string, Changes>
  answers: string[]
  responding: boolean
}
type ThreadRef = { thread: string; project: string; space: string; dir: string; planning: boolean }

export class Codex implements Engine {
  private closed = false
  private rpc?: AppServer
  private preparing?: Promise<AppServer>
  private connect: () => AppServer
  private jobs = new Map<string, Running>()
  private opening = new Map<string, () => void>()
  private nextThread: Promise<void> = Promise.resolve()
  private loaded = new Set<string>()
  private entry: string
  private store: Vault
  private write: boolean
  private config: Json = {}
  private protectedPaths: string[]

  constructor(
    store: Vault,
    dir: string,
    write: boolean,
    entry = 'codex',
    protectedPaths: string[] = [],
    connect: () => AppServer = () => new CodexTransport(dir, entry),
  ) {
    this.protectedPaths = [dir, ...protectedPaths]
    this.store = store
    this.connect = connect
    this.write = write
    this.entry = entry
  }

  private async connection() {
    requireThat(!this.closed, '执行端已关闭')
    if (this.preparing) return this.preparing
    this.preparing = this.initialize()
    try {
      return await this.preparing
    } finally {
      this.preparing = undefined
    }
  }

  private async initialize() {
    if (!this.rpc) {
      const transport = this.connect()
      this.rpc = transport
      transport.onEnd = () => {
        if (this.rpc !== transport) return
        this.rpc = undefined
        this.loaded.clear()
        for (const j of this.jobs.values())
          j.finish({ kind: 'unknown', text: 'Codex 连接中断，请在执行设备核对结果' })
      }
      transport.notify = (method, params, key) => {
        const job = this.jobs.get(string(params.threadId))
        if (key !== undefined) {
          if (job) this.request(transport, job, method, key, params)
          else transport.respond(key)
        } else if (job) this.event(job, method, params)
      }
      try {
        await transport.ready
        const current = object((await transport.call('config/read', {})).config)
        const none = Object.fromEntries(
          Object.keys(object(current.mcp_servers)).map((name) => [name, { enabled: false }]),
        )
        const plugins = Object.fromEntries(
          Object.keys(object(current.plugins)).map((name) => [name, { enabled: false }]),
        )
        this.config = {
          web_search: 'disabled',
          features: { apps: false, multi_agent: false },
          mcp_servers: none,
          plugins,
          shell_environment_policy: { inherit: 'core' },
        }
      } catch (err) {
        transport.stop()
        throw err
      }
    }
    await this.rpc.ready
    return this.rpc
  }

  async status() {
    let runtime: RuntimeStatus = 'unknown'
    let version = ''
    if (this.closed) return { runtime, version }
    try {
      version =
        (
          await run(this.entry, ['--version'], {
            timeout: 8000,
            windowsHide: true,
            env: runtimeEnvironment(),
          })
        ).stdout.match(/\d+\.\d+\.\d+/)?.[0] ?? ''
      const rpc = await this.connection()
      const result = await rpc.call('account/read', { refreshToken: false })
      runtime = result.account || result.requiresOpenaiAuth === false ? 'ready' : 'signedOut'
    } catch (err) {
      if (object(err).code === 'ENOENT') runtime = 'missing'
    }
    return { runtime, version }
  }

  private async thread(rpc: AppServer, job: Assignment, dir: string) {
    const planning = job.mode === 'plan'
    const key = 'thread:' + job.session + (planning ? ':plan' : ':chat')
    const stored = this.store.get<ThreadRef>(key)
    if (stored) {
      requireThat(
        stored.project === job.project &&
          stored.space === job.space &&
          stored.dir === dir &&
          stored.planning === planning,
        '原会话的工作目录或授权已变化',
      )
      if (this.loaded.has(stored.thread)) return stored.thread
    }
    const writing = this.write && !planning
    const { name, profiles } = permissionProfile(
      dir,
      writing,
      this.protectedPaths.filter((p) => p !== dir),
    )
    const config = {
      cwd: dir,
      approvalPolicy: planning ? 'never' : 'untrusted',
      approvalsReviewer: 'user',
      permissions: name,
      runtimeWorkspaceRoots: [dir],
      config: { ...this.config, permissions: profiles },
      developerInstructions: instructions(planning),
    }
    const result = stored
      ? await rpc.call(
          'thread/resume',
          { ...config, threadId: stored.thread, excludeTurns: true },
          3600000,
        )
      : await rpc.call('thread/start', { ...config, threadSource: 'melody' }, 3600000)
    const thread = object(result.thread)
    const threadId = string(thread.id)
    requireThat(
      threadId && (!stored || stored.thread === threadId) && resolve(string(thread.cwd)) === dir,
      'Codex 会话身份或项目目录不一致',
    )
    verifyProfile(result, name, dir, writing, config.approvalPolicy)
    requireThat(object(thread.status).type !== 'active', '原任务仍在进行，请核对状态')
    this.loaded.add(threadId)
    this.store.put(key, { thread: threadId, space: job.space, project: job.project, dir, planning })
    return threadId
  }

  private async prepareThread(rpc: AppServer, job: Assignment, dir: string, authorize: () => void) {
    let current = true
    const start = () => {
      requireThat(current, '本次请求已取消')
      authorize()
      return this.thread(rpc, job, dir)
    }
    const prepared = this.nextThread.then(start)
    if (process.platform === 'win32')
      this.nextThread = prepared.then(
        () => {},
        () => {},
      )
    let timer: NodeJS.Timeout | undefined
    const cancelled = new Promise<undefined>((resolve, reject) => {
      this.opening.set(job.id, () => resolve(undefined))
      timer = setTimeout(
        () => reject(new Failure('Codex 会话初始化超时，未发送任务。请在本机核对沙箱状态后再试。')),
        60000,
      )
    })
    try {
      return await Promise.race([prepared, cancelled])
    } finally {
      current = false
      this.opening.delete(job.id)
      clearTimeout(timer)
    }
  }

  async execute(job: Assignment, dir: string, report: Report, authorize: () => void) {
    const rpc = await this.connection()
    authorize()
    if (job.mode === 'history') return readDesktop(rpc, job, dir, report, authorize, this.store)
    const planning = job.mode === 'plan'
    const thread = await this.prepareThread(rpc, job, dir, authorize)
    if (!thread) {
      report({ kind: 'stopped', text: '已取消会话准备，本次任务未发送给模型' })
      return
    }
    authorize()
    requireThat(!this.jobs.has(thread), '会话正在执行')
    let resolveEnd: () => void = () => {}
    const done = new Promise<void>((resolve) => {
      resolveEnd = resolve
    })
    const state: Running = {
      job,
      thread,
      dir,
      report,
      input: [],
      changes: new Map(),
      answers: [],
      responding: false,
      finish: (value) => {
        if (this.jobs.get(thread) !== state) return
        this.jobs.delete(thread)
        report(value)
        resolveEnd()
      },
    }
    this.jobs.set(thread, state)
    try {
      const prompt = promptFor(job)
      requireSafe(prompt)
      const start = await rpc.call('turn/start', {
        threadId: thread,
        input: [{ type: 'text', text: prompt, text_elements: [] }],
        clientUserMessageId: job.id,
        outputSchema: planning ? outputSchema : undefined,
      })
      const turnId = string(object(start.turn).id)
      requireThat(turnId, '未能确认执行标识')
      state.turn = turnId
      this.store.put('turn:' + job.id, { thread, turn: turnId })
    } catch (err) {
      const text = messageOf(err, '未能确认 Codex 是否开始执行')
      state.finish({ kind: text.includes('超时') ? 'unknown' : 'failed', text })
    }
    return done
  }

  private event(state: Running, method: string, p: Json) {
    const turn = object(p.turn)
    const turnId = string(p.turnId) || string(turn.id)
    if (turnId && state.turn && turnId !== state.turn) return
    if (method === 'turn/started') {
      state.turn = turnId
      state.report({
        kind: 'progress',
        text: state.job.mode === 'plan' ? '正在安排步骤' : 'Codex 正在执行',
      })
      return
    }
    const item = object(p.item)
    const change =
      method === 'item/fileChange/patchUpdated'
        ? p
        : method === 'item/started' && item.type === 'fileChange'
          ? item
          : undefined
    if (change && this.write && state.job.mode !== 'plan' && state.turn && turnId === state.turn) {
      const key = string(change.itemId) || string(change.id)
      const patch = changesFor(state.dir, key, change.changes)
      if (patch) state.changes.set(key, patch)
      else state.changes.delete(key)
    }
    if (method === 'item/started') {
      const operations: Record<string, string> = {
        commandExecution: '正在执行命令',
        fileChange: '正在准备项目修改',
        plan: '正在制定计划',
        reasoning: '正在分析',
        mcpToolCall: '正在使用工具',
      }
      const text = operations[string(item.type)]
      if (text) state.report({ kind: 'progress', text })
    } else if (method === 'item/agentMessage/delta' && state.job.mode !== 'plan') {
      if (!state.responding) state.report({ kind: 'progress', text: '正在回复' })
      state.responding = true
    } else if (
      method === 'item/completed' &&
      (item.type === 'commandExecution' || item.type === 'fileChange')
    ) {
      const patch = item.type === 'fileChange'
      if (patch) state.changes.delete(string(item.id))
      if (item.status === 'completed' || item.status === 'failed' || item.status === 'declined') {
        state.report({
          kind: 'operation',
          patch: patch ? true : undefined,
          outcome: item.status,
          code: typeof item.exitCode === 'number' ? item.exitCode : undefined,
        })
      }
    } else if (method === 'item/completed' && item.type === 'agentMessage') {
      state.responding = false
      if (item.phase !== 'commentary') state.answers.push(string(item.text))
      else if (state.job.mode !== 'plan' && string(item.text))
        state.report({ kind: 'progress', text: redact(string(item.text)).slice(0, 500) })
    } else if (method === 'turn/completed') {
      if (turn.status === 'interrupted')
        return state.finish({ kind: 'stopped', text: 'Codex 已确认中止' })
      if (turn.status !== 'completed')
        return state.finish({ kind: 'failed', text: 'Codex 执行失败，请核对本机登录、模型与执行环境' })
      const fallback = array(turn.items)
        .filter((i) => i.type === 'agentMessage')
        .map((i) => string(i.text))
        .at(-1)
      const text = state.answers.join('\n\n') || fallback || ''
      if (state.job.mode === 'plan') {
        try {
          state.finish({ kind: 'done', text: '', plan: planFrom(text) })
        } catch (err) {
          state.finish({ kind: 'failed', text: messageOf(err) })
        }
      } else {
        state.finish({ kind: 'done', text: redact(text || '执行已完成') })
      }
    }
  }

  private request(rpc: AppServer, state: Running, method: string, key: RpcId, p: Json) {
    let request: Request
    let patch: Changes | undefined
    if (!state.turn || string(p.turnId) !== state.turn) {
      rpc.respond(key)
      return
    }
    if (method === 'item/permissions/requestApproval') {
      rpc.respond(key, { permissions: {}, scope: 'turn' })
      return
    }
    if (method === 'item/fileChange/requestApproval') {
      patch = state.changes.get(string(p.itemId))
      const reason = string(p.reason)
      if (
        !this.write ||
        state.job.mode === 'plan' ||
        p.grantRoot != null ||
        !patch ||
        !validChanges(state.dir, patch) ||
        reason.length > 2000 ||
        redact(reason) !== reason ||
        /[\p{C}]/u.test(reason)
      ) {
        rpc.respond(key, { decision: 'decline' })
        state.report({ kind: 'progress', text: '已拒绝未授权、超出项目范围或无法核对的修改' })
        return
      }
      request = {
        kind: 'approval',
        id: id(),
        title: '允许本次项目修改？',
        patch: true,
        detail: patch.summary,
        reason,
      }
    } else if (method === 'item/commandExecution/requestApproval') {
      const command = string(p.command)
      const reason = string(p.reason)
      const folder = commandFolder(state.dir, p.cwd)
      const detail = [reason, folder, command].join('\n')
      const permitted =
        !!command.trim() &&
        !!folder &&
        folder.length <= 500 &&
        (!p.kind || p.kind === 'command') &&
        !/[\p{Cf}\x00-\x08\x0b-\x1f\x7f]/u.test(detail)
      if (
        !permitted ||
        state.job.mode === 'plan' ||
        detail.length > 7800 ||
        redact(detail) !== detail ||
        p.networkApprovalContext ||
        p.grantRoot
      ) {
        rpc.respond(key, { decision: 'decline' })
        state.report({ kind: 'progress', text: '已拒绝超出授权或可能含敏感数据的操作' })
        return
      }
      request = {
        kind: 'approval',
        id: id(),
        title: '允许本次命令？',
        detail: command,
        folder,
        reason,
      }
    } else if (method === 'item/tool/requestUserInput') {
      const parsed = inputSchema.safeParse(p.questions)
      if (!parsed.success || parsed.data.some((q) => q.isSecret)) {
        rpc.respond(key, { answers: {} })
        return
      }
      request = {
        kind: 'input',
        id: id(),
        title: '需要补充信息',
        detail: '',
        questions: parsed.data.map((q) => ({
          id: q.id,
          label: redact(q.question),
          options: (q.options ?? []).map((o) => redact(o.label)),
        })),
      }
    } else {
      rpc.respond(key)
      return
    }
    state.input.push({ id: key, request, patch })
    if (state.input.length === 1) state.report({ kind: 'ask', request })
  }

  async recover(job: Assignment, dir: string): Promise<Update | undefined> {
    if (job.mode === 'history' || job.mode === 'check') return
    const prior = this.store.get<{ thread: string; turn: string }>('turn:' + job.id)
    const ref = this.store.get<ThreadRef>(
      'thread:' + job.session + (job.mode === 'plan' ? ':plan' : ':chat'),
    )
    if (
      !prior ||
      !ref ||
      prior.thread !== ref.thread ||
      dir !== ref.dir ||
      ref.space !== job.space ||
      ref.project !== job.project
    )
      return
    const rpc = await this.connection()
    const result = await rpc.call('thread/turns/list', {
      threadId: prior.thread,
      limit: 20,
      sortDirection: 'desc',
      itemsView: 'full',
    })
    const turn = array(result.data).find((t) => t.id === prior.turn)
    if (!turn) return
    if (turn.status === 'failed') return { kind: 'failed', text: '原始记录为执行失败' }
    if (turn.status !== 'completed') return
    const text = array(turn.items)
      .filter((i) => i.type === 'agentMessage' && i.phase !== 'commentary')
      .map((i) => string(i.text))
      .join('\n\n')
    if (!text) return
    if (job.mode === 'plan') return { kind: 'done', text: '', plan: planFrom(text) }
    return { kind: 'done', text: redact(text) }
  }

  async control(runId: string, action: Control) {
    const cancel = this.opening.get(runId)
    if (cancel && action.kind === 'stop') return cancel()
    const state = [...this.jobs.values()].find((j) => j.job.id === runId)
    const rpc = this.rpc
    requireThat(state?.turn && rpc, '任务尚未就绪或已结束')
    if (action.kind === 'steer') {
      requireSafe(action.text)
      await rpc.call('turn/steer', {
        threadId: state.thread,
        expectedTurnId: state.turn,
        input: [{ type: 'text', text: action.text, text_elements: [] }],
      })
    } else if (action.kind === 'stop') {
      await rpc.call('turn/interrupt', { threadId: state.thread, turnId: state.turn })
    } else {
      const q = state.input[0]
      requireThat(q && q.request.id === action.reply.requestId, '需要核对当前审批请求')
      const changed =
        q.patch &&
        action.reply.accept &&
        (state.changes.get(q.patch.item) !== q.patch || !validChanges(state.dir, q.patch))
      if (q.request.kind === 'approval') {
        rpc.respond(q.id, { decision: action.reply.accept && !changed ? 'accept' : 'decline' })
        if (q.patch) state.changes.delete(q.patch.item)
      } else {
        requireSafe(JSON.stringify(action.reply.answers ?? {}))
        const answers = Object.fromEntries(
          (q.request.questions ?? []).map((v) => [
            v.id,
            { answers: [action.reply.answers?.[v.id] ?? ''] },
          ]),
        )
        rpc.respond(q.id, { answers })
      }
      state.input.shift()
      if (state.input[0]) state.report({ kind: 'ask', request: state.input[0].request })
      else state.report({ kind: 'resumed', text: '已回复，等待 Codex 继续' })
      requireThat(!changed, '项目修改清单或路径已变化，本次已拒绝')
    }
  }

  close() {
    this.closed = true
    this.rpc?.stop()
  }
}
