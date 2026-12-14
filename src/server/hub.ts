import { journal } from '../security/audit.js'
import { digest, verifyIdentity } from '../security/verify.js'
import { grantsFor, type Proof } from '../security/intent.js'
import { isDeepStrictEqual } from 'node:util'
import { active, isReady, terminal, reservedCapability } from '../model.js'
import type { Bot, ClientInfo, Control, Machine, Space, ToManager, ToServer, Work } from '../model.js'
import type { Action, Envelope, Result } from '../protocol.js'
import { toManager } from '../protocol.js'
import { known, requireThat } from '../errors.js'
import { redact, sanitized, requireSafe } from '../guard.js'
import { hash, id } from '../storage.js'
import { botById, checkBot, checkGrants, machine, sessionById, within, workById } from './policy.js'
import {
  applyUpdate,
  assignment,
  checkVersion,
  dispatch,
  openSession,
  reconcile,
  record,
  refuse,
  retry,
  submit,
  transition,
  waiting,
} from './work.js'
import { Registry } from './registry.js'

type Socket = { send: (data: ToManager) => void; end: () => void }
type Connection = { socket: Socket; space: string; known: Set<string>; ready: boolean }
type SavedResult = { space?: string; fingerprint: string; result: Result }

export class Hub {
  private links = new Map<string, Connection>()
  changed: (space: string) => void = () => {}
  private registry: Registry
  constructor(registry: Registry) {
    this.registry = registry
    journal(registry.db)
    for (const sid of registry.data().spaces) {
      const s = registry.space(sid)
      for (const m of s.machines.filter((n) => n.online)) this.offline(s, m)
      this.enforceGrants(s)
      registry.save(s)
    }
  }

  private offline(s: Space, m: Machine) {
    journal(this.registry.db)('connection', 'offline', m.id)
    m.online = false
    m.lastSeen = Date.now()
    for (const w of s.work.filter(
      (w) =>
        w.node === m.id && w.delivery === 'received' && !w.children.length && !w.plan && active(w.phase),
    )) {
      transition(s, w, 'unknown', '连接中断，等待核对原任务')
      if (w.parent) reconcile(s, workById(s, w.parent))
    }
  }

  connect(route: string, socket: Socket) {
    const { node, space } = this.registry.nodeByRoute(route)
    const prior = this.links.get(node)
    const link: Connection = { socket, space, known: new Set(), ready: false }
    this.links.set(node, link)
    prior?.socket.end()
    return {
      receive: (message: ToServer) => {
        if (this.links.get(node) !== link) return
        this.receive(node, link, message)
      },
      close: () => {
        if (this.links.get(node) !== link) return
        this.links.delete(node)
        const s = this.registry.space(space)
        this.offline(s, machine(s, node))
        this.registry.save(s)
        this.changed(s.id)
      },
    }
  }

  refreshSigners() {
    for (const sid of this.registry.data().spaces) {
      const s = this.registry.space(sid)
      for (const m of s.machines) this.hello(s, m)
    }
  }
  private hello(s: Space, m: Machine) {
    const link = this.links.get(m.id)
    if (!link?.ready) return
    if (m.revoked) {
      link.socket.send({ type: 'revoke' })
      link.socket.end()
      return
    }
    const usable =
      m.approved && !s.strict ? s.bots.filter((b) => within(b, m.id) && isReady(machine(s, b.host))) : []
    const grants = usable.map(({ id, project, requires, partners }) => ({
      id,
      project,
      requires,
      partners: partners.filter((k) => usable.some((b) => b.id === k)),
    }))
    link.socket.send({
      type: 'hello',
      node: m.id,
      space: s.id,
      approved: m.approved,
      models: m.allowModel && !s.strict,
      native: m.allowNative && !s.strict,
      strict: s.strict,
      busy: m.busy,
      tags: m.tags,
      bots: usable.filter((b) => b.host === m.id),
      grants,
      signers: m.approved && !s.strict ? this.registry.signers(s.id) : [],
      withdrawn: s.work
        .filter(
          (w) =>
            w.node === m.id &&
            active(w.phase) &&
            w.delivery === 'received' &&
            !this.authorizedActor(s, w),
        )
        .map((w) => w.id),
    })
  }

  private receive(node: string, link: Connection, msg: ToServer) {
    const s = this.registry.space(link.space)
    const m = machine(s, node)
    requireThat(!m.revoked, '已撤销授权', 403)
    if (msg.type === 'hello') {
      requireSafe(JSON.stringify(msg.info))
      const was = link.ready
      if (was && isDeepStrictEqual(m.info, msg.info) && Date.now() - m.lastSeen < 60_000) return
      if (
        m.approved &&
        (m.info.profile !== msg.info.profile ||
          m.info.write !== msg.info.write ||
          m.info.native !== msg.info.native)
      ) {
        m.approved = false
        m.allowModel = false
        m.allowNative = false
        for (const w of s.work.filter((r) => r.node === m.id && active(r.phase) && !r.children.length)) {
          if (w.delivery === 'pending') refuse(s, w, '本机项目或授权范围改变，需重新确认设备')
          else if (!w.plan) transition(s, w, 'unknown', '本机权限范围已变化，请核对原任务')
        }
      }
      if (!was) journal(this.registry.db)('connection', 'verified', m.id)
      link.ready = true
      m.online = true
      m.info = msg.info
      m.lastSeen = Date.now()
      this.registry.save(s)
      this.hello(s, m)
      this.pump(s)
      this.changed(s.id)
      return
    }
    requireThat(link.ready && isReady(m), '节点未获授权', 403)
    const w = workById(s, msg.id)
    requireThat(w.node === node, '执行方不匹配', 403)
    if (msg.type === 'rejected') {
      if (w.delivery === 'pending' && link.known.has(w.id) && active(w.phase)) {
        journal(this.registry.db)('job', 'denied', node, w.id)
        refuse(s, w, redact(msg.reason) || '执行设备拒绝接收任务')
        this.registry.save(s)
      }
    } else if (msg.type === 'received') {
      if (terminal(w.phase) || w.children.length || w.plan) return
      if (w.delivery === 'pending' && link.known.has(w.id)) {
        const reason = this.recheck(s, w)
        if (reason) refuse(s, w, reason)
        else {
          journal(this.registry.db)('job', 'confirmed', node, w.id)
          w.delivery = 'received'
          delete w.proof
          if (w.mode === 'chat' || w.mode === 'plan') w.goal = ''
          transition(
            s,
            w,
            'delivered',
            w.mode === 'check' || w.mode === 'history'
              ? '设备已接收'
              : '设备已接收，正在准备 Codex 会话',
          )
        }
        this.registry.save(s)
      }
      if (w.delivery === 'received' && link.known.has(w.id)) {
        link.socket.send({ type: 'start', id: w.id })
      }
    } else if (msg.type === 'event') {
      if (msg.n > w.n && w.delivery === 'received') {
        requireThat(msg.n === w.n + 1, '需要按序恢复')
        const event = msg.event
        const denied =
          this.recheck(s, w, true) ||
          (event.kind === 'confirmed' && w.control && !this.registry.permits(w.control.actor, s.id))
        if (denied && event.kind === 'confirmed') delete w.control
        if (denied && !terminal(w.phase) && !w.children.length && !w.plan) {
          transition(s, w, 'unknown', '权限或设备条件变化，原执行结果未同步')
          if (w.parent) reconcile(s, workById(s, w.parent))
        } else if (!denied) {
          const wasActive = !terminal(w.phase)
          const update = sanitized(event)
          const confirmed = update.kind === 'confirmed' && w.control?.key === update.key
          applyUpdate(s, w, update)
          if (confirmed && update.kind === 'confirmed')
            journal(this.registry.db)(
              'command',
              update.ok ? 'confirmed' : 'failed',
              node,
              w.id,
              update.key,
            )
          if (wasActive && update.kind === 'unknown')
            journal(this.registry.db)('result', 'uncertain', node, w.id)
          if (
            wasActive &&
            ((update.kind === 'done' && w.phase === 'completed') ||
              ((update.kind === 'failed' || update.kind === 'stopped' || update.kind === 'blocked') &&
                w.phase === update.kind))
          ) {
            w.confirmedResult = Date.now()
            journal(this.registry.db)(
              'result',
              update.kind === 'done' ? 'completed' : update.kind,
              node,
              w.id,
            )
          }
        }
        w.n = msg.n
        this.registry.save(s)
      }
      link.socket.send({ type: 'ack', id: w.id, n: msg.n })
    } else {
      if (w.delivery !== 'received' || terminal(w.phase) || w.children.length || w.plan) return
      transition(s, w, 'unknown', '设备缺少原任务记录，已停止自动执行')
      if (w.parent) reconcile(s, workById(s, w.parent))
      this.registry.save(s)
    }
    this.pump(s)
    this.changed(s.id)
  }

  private authorizedActor(s: Space, w: Work) {
    const scope = w.parent || w.scope
    return (
      this.registry.permits(w.actor, s.id) &&
      (!w.authorizedBy || this.registry.permits(w.authorizedBy, s.id)) &&
      (!scope || this.registry.permits(workById(s, scope).actor, s.id))
    )
  }

  private recheck(s: Space, w: Work, returning = false) {
    if (w.delivery === 'pending' && (!w.proof || Date.now() - w.proof.time > 86400000))
      return '签名已过期或缺失，请重新发起任务'
    return this.authorizedActor(s, w) ? checkGrants(s, w, true, returning) : '发起设备的授权已失效'
  }

  private withdraw(client: ClientInfo, effects: (() => void)[], current?: Space) {
    this.registry.revokeClient(client.id)
    const spaces = client.owner ? this.registry.data().spaces : [client.space]
    for (const sid of spaces) {
      const s = current?.id === sid ? current : this.registry.space(sid)
      this.enforceGrants(s)
      if (s !== current) this.registry.save(s)
      effects.push(() => {
        for (const m of s.machines) this.hello(s, m)
        if (s !== current) this.changed(s.id)
      })
    }
  }

  logout(client: ClientInfo) {
    const effects: (() => void)[] = []
    this.registry.db.atomic(() => this.withdraw(client, effects))
    for (const effect of effects) effect()
  }

  private activeWork(s: Space) {
    const history = new Set(s.sessions.filter((c) => c.recovered).map((c) => c.id))
    return s.work.filter((w) => active(w.phase) && !history.has(w.session))
  }

  private enforceGrants(s: Space) {
    for (const c of s.sessions) {
      if (c.desktop && (s.strict || !machine(s, c.node).allowNative)) c.desktop = []
    }
    for (const w of this.activeWork(s)) {
      if (w.children.length) continue
      const why = this.recheck(s, w, true)
      if (!why) continue
      if (w.delivery === 'pending' || w.plan) refuse(s, w, why)
      else {
        transition(s, w, 'unknown', '授权范围已变化，需核对原任务是否停止')
        if (w.parent) reconcile(s, workById(s, w.parent))
      }
    }
  }

  private pump(s: Space) {
    let modified = false
    for (const w of this.activeWork(s)) {
      if (w.children.length || w.plan || waiting(s, w)) continue
      const link = this.links.get(w.node)
      if (!link?.ready || link.space !== s.id || link.known.has(w.id)) continue
      const reason = this.recheck(s, w, w.delivery === 'received' && w.n > 0)
      if (reason) {
        if (w.delivery === 'pending') {
          refuse(s, w, reason)
          modified = true
        }
        continue
      }
      link.known.add(w.id)
      if (w.delivery === 'received') {
        link.socket.send({ type: w.n > 0 ? 'recover' : 'start', id: w.id })
      } else {
        const parsed = toManager.safeParse({ type: 'offer', job: assignment(s, w) })
        if (!parsed.success) {
          refuse(s, w, '任务内容超出传输限制')
          modified = true
          continue
        }
        link.socket.send(parsed.data)
      }
    }
    if (modified) this.registry.save(s)
  }

  recorded(me: ClientInfo, space: string, request: string) {
    requireThat(this.registry.permits(me.id, space), '空间不可用或未授权', 403)
    const prior = this.registry.db.get<SavedResult>('actions:' + me.id + ':' + hash(request))
    return prior?.space === space
  }

  action(me: ClientInfo, input: Envelope, proof: Proof): Result {
    const { space, request, action: a } = input
    requireThat(this.registry.permits(me.id, space), '空间不可用或未授权', 403)
    const signer = this.registry.signers(space).find((v) => v.id === me.id)
    verifyIdentity(proof, space, signer, ['answer', 'stop', 'steer'].includes(a.type) ? 30000 : 90000)
    requireThat(proof.content === digest({ type: 'action', input }), '操作与签名不匹配', 403)
    requireSafe(JSON.stringify(a))
    const db = this.registry.db
    const fingerprint = hash(JSON.stringify(input))
    const saveKey = 'actions:' + me.id + ':' + hash(request)
    const previous = db.get<SavedResult>(saveKey)
    if (previous) {
      requireThat(previous.fingerprint === fingerprint, '重复的请求标识', 409)
      return previous.result
    }
    const s = this.registry.space(space)
    const effects: (() => void)[] = []
    requireThat(
      isDeepStrictEqual(proof.grants, grantsFor(a, s).map(digest)),
      '操作目标或审批内容已经变化，请刷新后重新核对',
      409,
    )
    const response = db.atomic(() => {
      const count = s.work.length
      const result = this.apply(me, s, a, effects, proof)
      const audit = journal(db)
      if (
        [
          'editSpace',
          'manage',
          'saveBot',
          'confirmClient',
          'revokeClient',
          'revokeNode',
          'pair',
        ].includes(a.type)
      )
        audit(
          'permission',
          a.type.startsWith('revoke') ? 'revoked' : 'changed',
          me.id,
          'node' in a ? a.node : 'client' in a ? a.client : result.id,
        )
      if (a.type === 'answer')
        audit('approval', a.accept ? 'accepted' : 'refused', me.id, a.run, proof.nonce)
      if (a.type === 'steer' || a.type === 'stop')
        audit('command', 'accepted', me.id, a.run, proof.nonce)
      if (a.type === 'recover' || a.type === 'retry')
        audit('recovery', 'accepted', me.id, a.run, proof.nonce)
      for (const work of s.work.slice(count)) {
        if (work.delivery === 'pending') {
          audit('job', 'accepted', me.id, work.id)
          work.authorizedBy = me.id
          work.proof = proof
        }
      }
      if (['editSpace', 'manage', 'revokeNode', 'saveBot'].includes(a.type)) this.enforceGrants(s)
      if (a.type !== 'seen') {
        this.registry.save(s)
        db.put(saveKey, { space, fingerprint, result: a.type === 'pair' ? {} : result })
      }
      return result
    })
    for (const effect of effects) effect()
    this.pump(s)
    this.changed(s.id)
    return response
  }

  private apply(me: ClientInfo, s: Space, a: Action, effects: (() => void)[], proof: Proof): Result {
    if (
      [
        'newSpace',
        'editSpace',
        'pair',
        'confirmClient',
        'revokeClient',
        'manage',
        'revokeNode',
        'saveBot',
        'primary',
      ].includes(a.type)
    ) {
      requireThat(me.owner, '此操作需要管理权限', 403)
    }
    if ('session' in a && a.type !== 'seen')
      requireThat(!sessionById(s, a.session).recovered, '恢复记录仅供查阅', 403)
    if ('run' in a)
      requireThat(!sessionById(s, workById(s, a.run).session).recovered, '恢复记录仅供查阅', 403)
    switch (a.type) {
      case 'newSpace':
        return { id: this.registry.newSpace(a.name, a.strict).id }
      case 'editSpace': {
        requireThat(
          !this.registry
            .data()
            .spaces.some((sid) => sid !== s.id && this.registry.space(sid).name === a.name),
          '已有同名空间',
        )
        s.name = a.name
        s.strict = a.strict
        effects.push(() => s.machines.forEach((m) => this.hello(s, m)))
        break
      }
      case 'pair':
        return this.registry.issue(a.target, s.id)
      case 'confirmClient': {
        this.registry.confirm(s.id, a.client, a.fingerprint)
        effects.push(() => s.machines.forEach((n) => this.hello(s, n)))
        break
      }
      case 'revokeClient': {
        requireThat(a.client !== me.id, '请从另一台管理设备撤销本机')
        const identity = known(this.registry.data().users, (u) => u.user.id === a.client)
        requireThat(identity.user.owner || identity.user.space === s.id, '设备不属于该空间', 403)
        this.withdraw(identity.user, effects, s)
        break
      }
      case 'manage': {
        const m = machine(s, a.node)
        requireThat(!m.revoked, '请重新配对')
        requireThat(m.approved || m.online, '请等待设备连接后再确认')
        requireThat(!a.allowNative || m.info.native, '本机未允许读取原生会话')
        requireThat(!a.tags.some(reservedCapability), '操作系统和内置工具能力由设备检测，无法手动声明')
        Object.assign(m, {
          approved: true,
          allowModel: a.allowModel,
          allowNative: a.allowNative,
          tags: [...new Set(a.tags)],
          busy: a.busy,
        })
        effects.push(() => s.machines.forEach((n) => this.hello(s, n)))
        break
      }
      case 'revokeNode': {
        const m = machine(s, a.node)
        this.registry.revokeNode(s.id, m.id)
        m.revoked = true
        m.approved = false
        m.allowModel = false
        m.allowNative = false
        this.offline(s, m)
        effects.push(() => s.machines.forEach((n) => this.hello(s, n)))
        break
      }
      case 'saveBot': {
        const { bot, type: _, ...config } = a
        const entry: Bot = bot ? botById(s, bot) : { ...config, id: id() }
        if (bot)
          requireThat(
            (entry.host === a.host || !!entry.recovered) && entry.project === a.project,
            '已有 Bot 不能自动迁移或变更项目',
          )
        Object.assign(entry, config)
        delete entry.recovered
        checkBot(s, entry)
        if (!bot) s.bots.push(entry)
        effects.push(() => s.machines.forEach((n) => this.hello(s, n)))
        return { id: entry.id }
      }
      case 'primary':
        if (a.bot) botById(s, a.bot)
        s.mainBot = a.bot
        break
      case 'session': {
        const c = openSession(
          s,
          a.name,
          a.node,
          a.project,
          a.independent ? '' : a.bot,
          a.independent || !!a.bot,
        )
        if (c.bot && a.bot) {
          const bot = botById(s, c.bot)
          if (!bot.mainSession) bot.mainSession = c.id
        }
        return { id: c.id }
      }
      case 'associate': {
        const c = sessionById(s, a.session)
        requireThat(!active(c.phase) && !c.parent, '执行中或委派会话不可调整归属')
        if (a.bot) {
          const b = botById(s, a.bot)
          requireThat(within(b, c.node) && b.project === c.project, '只能关联到获准使用该目录的 Bot')
        }
        if (c.bot && a.bot !== c.bot) {
          const prev = botById(s, c.bot)
          if (prev.mainSession === c.id) delete prev.mainSession
        }
        c.bot = a.bot
        c.manuallyAssigned = true
        break
      }
      case 'main': {
        const c = sessionById(s, a.session)
        requireThat(c.bot && !c.closed && !c.imported && !c.desktop && !c.parent, '请选择可用的项目会话')
        const b = botById(s, c.bot)
        if (a.clear) {
          requireThat(b.mainSession === c.id, '主会话已变化，请重新核对', 409)
          delete b.mainSession
        } else b.mainSession = c.id
        break
      }
      case 'rename':
        sessionById(s, a.session).name = a.name
        break
      case 'close': {
        const c = sessionById(s, a.session)
        requireThat(!active(c.phase), '请等当前工作完成后再结束会话')
        if (a.closed && c.bot && botById(s, c.bot).mainSession === c.id)
          delete botById(s, c.bot).mainSession
        c.closed = a.closed
        break
      }
      case 'seen': {
        const c = sessionById(s, a.session)
        if (c.messages.at(-1)?.id === a.entry) {
          const key = 'seen:' + me.id
          this.registry.db.put(key, {
            ...this.registry.db.get<Record<string, string>>(key),
            [a.session]: a.entry,
          })
        }
        break
      }
      case 'send':
        return { id: submit(s, sessionById(s, a.session), me.id, a.mode, a.text, a.node, a.requires).id }
      case 'check':
        return { id: checkVersion(s, sessionById(s, a.session), me.id, a.version, a.nodes).id }
      case 'recover': {
        const w = workById(s, a.run)
        requireThat(
          w.phase === 'unknown' && !w.children.length && w.delivery === 'received',
          '请选择待确认的原任务',
        )
        const target = this.links.get(w.node)
        requireThat(target?.ready && !this.recheck(s, w, true), '请先核对设备连接和授权', 403)
        effects.push(() => target.socket.send({ type: 'recover', id: w.id }))
        transition(s, w, 'unknown', '正在核对原任务记录，不会重新执行')
        break
      }
      case 'retry': {
        const task = workById(s, a.run)
        requireThat(
          task.parent && this.registry.permits(workById(s, task.parent).actor, s.id),
          '原任务授权已失效',
          403,
        )
        return { id: retry(s, task, me.id).id }
      }
      case 'discover': {
        requireThat(me.owner, '原生历史需要管理权限', 403)
        const c = openSession(s, '桌面历史', a.node, a.project, '', false, a.draft)
        submit(s, c, me.id, 'history', '', '', [], '')
        return { id: c.id }
      }
      case 'history': {
        requireThat(me.owner, '原生历史需要管理权限', 403)
        return { id: submit(s, sessionById(s, a.session), me.id, 'history', '', '', [], a.external).id }
      }
      case 'steer':
      case 'answer':
      case 'stop':
        return this.control(s, me, a, effects, proof)
    }
    return {}
  }

  private control(
    s: Space,
    me: ClientInfo,
    a: Extract<Action, { run: string }> & { type: 'steer' | 'answer' | 'stop' },
    effects: (() => void)[],
    proof: Proof,
  ): Result {
    const w = workById(s, a.run)
    const c = sessionById(s, w.session)
    requireThat(active(w.phase) && c.current === w.id, '任务已结束或已处理', 409)
    requireThat(!w.children.length, '请进入具体步骤操作')
    if (w.plan) {
      const accepted = a.type === 'answer' && a.accept
      requireThat(
        a.type === 'stop' || (a.type === 'answer' && c.ask?.id === a.requestId),
        '计划已变化',
        409,
      )
      if (accepted) {
        requireThat(!this.recheck(s, w), '授权或设备状态已变化')
        dispatch(s, w)
      } else {
        transition(s, w, 'stopped', '计划已取消')
        record(c, 'system', '调度计划未执行', w.id)
      }
      return {}
    }
    if (a.type === 'stop' && w.delivery === 'pending') {
      w.delivery = 'cancelled'
      transition(s, w, 'stopped', '已取消暂存的任务')
      record(c, 'system', '任务已取消，尚未执行', w.id)
      if (w.parent) reconcile(s, workById(s, w.parent))
      return {}
    }
    const link = this.links.get(w.node)
    requireThat(link?.ready && w.delivery === 'received', '请等待设备确认任务', 409)
    if (a.type !== 'stop') requireThat(!this.recheck(s, w), '执行方授权或状态已变化', 403)
    let action: Control
    if (a.type === 'answer') {
      requireThat(
        c.ask?.id === a.requestId && ['approval', 'input'].includes(w.phase),
        '请求已处理或等待设备确认',
        409,
      )
      if (c.ask.kind === 'input') {
        requireThat(
          a.accept &&
            c.ask.questions?.every(
              (q) => Object.hasOwn(a.answers ?? {}, q.id) && a.answers?.[q.id]?.trim(),
            ),
          '请回答所有问题',
        )
        requireThat(Object.keys(a.answers ?? {}).length === c.ask.questions?.length, '请仅回答本次问题')
      } else requireThat(!a.answers, '授权请求只接受批准或拒绝')
      action = {
        kind: 'answer',
        reply: { requestId: a.requestId, accept: a.accept, answers: a.answers },
      }
    } else if (a.type === 'steer') {
      requireThat(w.phase === 'running' && !c.ask && w.mode !== 'check', '当前任务暂不能补充输入')
      action = { kind: 'steer', text: a.text }
    } else {
      action = { kind: 'stop' }
    }
    requireThat(!w.control || w.control.until < Date.now(), '操作已发送，请等待确认', 409)
    const key = proof.nonce
    const approval =
      a.type === 'answer' && c.ask?.kind === 'approval'
        ? c.ask.patch
          ? { changes: c.ask.detail }
          : { command: c.ask.detail, folder: c.ask.folder }
        : undefined
    w.control = { key, action, until: Date.now() + 30000, actor: me.id, approval }
    effects.push(() => {
      link.socket.send({ type: 'command', id: w.id, key, action, proof })
    })
    return {}
  }
}
