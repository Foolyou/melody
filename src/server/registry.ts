import { randomInt } from 'node:crypto'
import { isReady } from '../model.js'
import type { ClientInfo, Machine, NodeInfo, Space, View } from '../model.js'
import { known, requireThat } from '../errors.js'
import { Vault, hash, id, ticket } from '../storage.js'
import { History } from './history.js'

type Identity = { token: string; user: ClientInfo; expires: number }
type NodeKey = { token: string; node: string; space: string }
type Type = 'client' | 'node' | 'owner'
type Invitation = { scope: string; type: Type; digest: string; expires: number }
type Directory = {
  users: Identity[]
  keys: NodeKey[]
  spaces: string[]
  invites: Invitation[]
}

export function newSpace(name: string, strict = false): Space {
  return { id: id(), name, strict, mainBot: '', machines: [], bots: [], sessions: [], work: [] }
}

export const emptyInfo = (): NodeInfo => ({
  os: '未知',
  version: '',
  runtime: 'unknown',
  profile: '',
  tools: [],
  projects: [],
  features: [],
  available: [],
  native: false,
  write: false,
})

export class Registry {
  private history: History
  constructor(readonly db: Vault) {
    this.history = new History(db)
    this.db.atomic(() => {
      if (!this.db.get('directory')) {
        const s = newSpace('工作')
        this.save(s)
        this.store({ users: [], keys: [], spaces: [s.id], invites: [] })
      }
    })
  }

  data(): Directory {
    return this.db.get<Directory>('directory')!
  }

  restore(spaces: Space[]) {
    this.db.atomic(() => {
      const initial = this.data()
      const original = this.space(initial.spaces[0]!)
      requireThat(
        initial.spaces.length === 1 &&
          !initial.users.length &&
          !initial.keys.length &&
          !initial.invites.length &&
          !original.work.length &&
          !original.sessions.length &&
          !original.bots.length &&
          !original.machines.length,
        '只能恢复到新的协调端',
      )
      this.db.remove('index:' + original.id)
      for (const space of spaces) this.save(space)
      this.store({ spaces: spaces.map((s) => s.id), users: [], keys: [], invites: [] })
    })
  }

  private store(state: Directory) {
    this.db.put('directory', state)
  }

  space(sid: string) {
    return this.history.load(sid)
  }

  save(space: Space) {
    this.history.save(space)
  }

  newSpace(name: string, strict: boolean) {
    const d = this.data()
    const space = newSpace(name, strict)
    requireThat(!d.spaces.some((sid) => this.space(sid).name === name), '已有同名空间')
    d.spaces.push(space.id)
    this.save(space)
    this.store(d)
    return space
  }

  issue(type: Type, scope = '') {
    return this.db.atomic(() => {
      const d = this.data()
      if (type !== 'owner') requireThat(d.spaces.includes(scope), '空间不可用', 403)
      let code: string
      do {
        code = String(randomInt(10 ** 10)).padStart(10, '0')
      } while (d.invites.some((i) => i.digest === hash(code)))
      const expires = Date.now() + 10 * 60_000
      d.invites = d.invites.filter(
        (i) => i.expires > Date.now() && (i.type !== type || i.scope !== scope),
      )
      d.invites.push({ type, scope, digest: hash(code), expires })
      this.store(d)
      return { code, expires }
    })
  }

  private consume(d: Directory, code: string, type: 'node' | 'client') {
    const digest = hash(code)
    const found = d.invites.find(
      (i) =>
        i.digest === digest &&
        i.expires > Date.now() &&
        (type === 'node' ? i.type === 'node' : i.type !== 'node'),
    )
    requireThat(found, '配对码无效、已使用或已过期', 403)
    d.invites = d.invites.filter((i) => i !== found)
    return found
  }

  addClient(name: string, code: string) {
    return this.db.atomic(() => {
      const d = this.data()
      const grant = this.consume(d, code, 'client')
      const user: ClientInfo = {
        name,
        id: id(),
        owner: grant.type === 'owner',
        space: grant.scope,
        created: Date.now(),
      }
      const token = ticket()
      d.users.push({ user, token: hash(token), expires: Date.now() + 30 * 86400000 })
      this.store(d)
      return { token, user }
    })
  }

  addNode(name: string, code: string) {
    return this.db.atomic(() => {
      const d = this.data()
      const grant = this.consume(d, code, 'node')
      const space = this.space(grant.scope)
      requireThat(!space.machines.some((m) => !m.revoked && m.name === name), '已有同名设备')
      const m: Machine = {
        id: id(),
        name,
        info: emptyInfo(),
        lastSeen: 0,
        online: false,
        approved: false,
        revoked: false,
        allowModel: false,
        allowNative: false,
        busy: false,
        tags: [],
      }
      const token = ticket()
      d.keys.push({ node: m.id, space: space.id, token: hash(token) })
      space.machines.push(m)
      this.store(d)
      this.save(space)
      return { id: m.id, space: space.id, token }
    })
  }

  resolve(token: string) {
    const digest = hash(token)
    const value = this.data().users.find((x) => x.token === digest && x.expires > Date.now())
    requireThat(value, '需要重新配对', 401)
    return value.user
  }

  resolveNode(token: string) {
    const digest = hash(token)
    const key = known(this.data().keys, (k) => k.token === digest)
    const m = known(this.space(key.space).machines, (m) => m.id === key.node && !m.revoked)
    return { node: m.id, space: key.space }
  }

  revokeNode(sid: string, node: string) {
    const d = this.data()
    d.keys = d.keys.filter((k) => !(k.space === sid && k.node === node))
    this.store(d)
  }

  revokeClient(client: string) {
    const d = this.data()
    known(d.users, (u) => u.user.id === client)
    d.users = d.users.filter((u) => u.user.id !== client)
    this.store(d)
    this.db.remove('seen:' + client)
    for (const k of this.db.list('actions:' + client + ':')) this.db.remove(k)
  }

  permits(user: string, sid: string) {
    return this.data().users.some(
      (u) => u.user.id === user && u.expires > Date.now() && (u.user.owner || u.user.space === sid),
    )
  }

  view(me: ClientInfo, sid?: string, focus?: string): View {
    const auth = this.data()
    const allowed = auth.spaces.filter((s) => me.owner || s === me.space)
    const selected = sid || allowed[0]
    requireThat(
      selected && allowed.includes(selected) && this.permits(me.id, selected),
      '空间不可用或未授权',
      403,
    )
    const s = this.space(selected)
    const seen = this.db.get<Record<string, string>>('seen:' + me.id) ?? {}
    const clients = auth.users
      .filter(
        (u) =>
          u.expires > Date.now() &&
          (me.owner ? u.user.space === selected || u.user.owner : u.user.id === me.id),
      )
      .map((u) => u.user)
    const native = new Set(
      s.machines.filter((m) => isReady(m) && m.allowNative && m.info.native).map((m) => m.id),
    )
    const references = new Map(
      s.sessions
        .filter((c) => c.imported)
        .map((c) => [c.node + ':' + c.project + ':' + c.imported, c.id]),
    )
    for (const c of s.sessions) {
      const readable = me.owner && !s.strict && native.has(c.node)
      if (c.imported) c.imported = readable && c.imported !== 'readonly' ? 'refreshable' : 'readonly'
      if (c.desktop) {
        c.desktop = readable
          ? c.desktop.map((d) => ({
              ...d,
              session: references.get(c.node + ':' + c.project + ':' + d.id),
            }))
          : []
      }
    }
    if (!me.owner) s.machines = s.machines.filter(isReady)
    const session = focus ? known(s.sessions, (c) => c.id === focus) : undefined
    const sessions = s.sessions.map((session) => {
      const { header: meta, last } = this.history.preview(session)
      return {
        ...meta,
        desktop: meta.desktop ? [] : undefined,
        preview: last?.text.slice(0, 140) ?? '',
        unread: !!last && last.role !== 'user' && seen[meta.id] !== last.id,
      }
    })
    const work = s.work.map(({ actor: _, n: __, allowed: ___, control: ____, ...w }) =>
      w.mode === 'history' ? { ...w, goal: '' } : w,
    )
    return {
      me,
      clients,
      spaces: allowed.map((id) => ({ id, name: this.space(id).name })),
      space: { ...s, sessions, work },
      focus: session ? { ...session, messages: session.messages } : undefined,
    }
  }
}
