import { devicePublicKey, verificationCode } from '../security/verify.js'
import { verifyPair, type Pair } from '../security/identity.js'
import { canonical, type Signer } from '../security/intent.js'
import { randomInt } from 'node:crypto'
import { isReady } from '../model.js'
import type { ClientInfo, Machine, NodeInfo, Space, View } from '../model.js'
import { known, requireThat } from '../errors.js'
import { Vault, hash, id, ticket } from '../storage.js'
import { History } from './history.js'

type Identity = {
  token: string
  user: ClientInfo
  expires: number
  publicKey: string
  route: string
  seed: string
}
type NodeKey = { token: string; node: string; space: string; keys: Pair; seed: string }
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
      const d = this.data()
      const active = d.users.filter((x) => x.publicKey && x.expires > Date.now())
      if (active.length !== d.users.length) this.store({ ...d, users: active })
    })
  }

  beginVerifiedPairing() {
    return this.db.atomic(() => {
      if (this.db.get('pairing:v3')) return false
      const previous = this.data()
      for (const entry of previous.users) this.revokeClient(entry.user.id)
      this.store({ ...previous, users: [], invites: [] })
      this.db.remove('pairing:v2')
      this.db.put('pairing:v3', true)
      return !!(previous.users.length || previous.invites.length || previous.keys.length)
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

  addClient(name: string, code: string, publicKey: string) {
    devicePublicKey(publicKey)
    return this.db.atomic(() => {
      const d = this.data()
      const grant = this.consume(d, code, 'client')
      const user: ClientInfo = {
        name,
        id: id(),
        owner: grant.type === 'owner',
        fingerprint: verificationCode(publicKey),
        pending: grant.type !== 'owner',
        space: grant.scope,
        created: Date.now(),
      }
      const token = ticket()
      const seed = ticket(),
        route = ticket()
      d.users.push({
        user,
        publicKey,
        seed,
        route,
        token: hash(token),
        expires: Date.now() + (user.pending ? 600_000 : 30 * 86400000),
      })
      this.store(d)
      return { token, user, seed, route }
    })
  }

  confirm(sid: string, client: string, fingerprint: string) {
    const d = this.data()
    const x = known(
      d.users,
      (x) =>
        x.user.pending === true &&
        x.user.space === sid &&
        x.user.id === client &&
        x.expires > Date.now() &&
        x.user.fingerprint === fingerprint,
    )
    x.user.pending = false
    x.expires = Date.now() + 30 * 86400000
    this.store(d)
  }

  device(route: string) {
    const identity = this.data().users.find((x) => x.route === route && x.expires > Date.now())
    requireThat(identity, '设备已撤销或配对过期', 401)
    return identity
  }

  signers(space: string): Signer[] {
    return this.data()
      .users.filter(
        (u) => !u.user.pending && u.expires > Date.now() && (u.user.owner || u.user.space === space),
      )
      .map(({ user, publicKey, expires }) => ({ id: user.id, publicKey, expires }))
  }

  upgrade(token: string, keys: Pair, seed: string) {
    verifyPair(keys)
    return this.db.atomic(() => {
      const d = this.data()
      const x = known(d.keys, (k) => k.token === hash(token))
      const space = this.space(x.space)
      const m = known(space.machines, (m) => !m.revoked && m.id === x.node)
      if (x.keys) {
        requireThat(canonical(x.keys) === canonical(keys) && x.seed === seed, '登记信息不匹配', 403)
        return { id: x.node, space: x.space, token, seed }
      }
      m.approved = m.allowModel = m.allowNative = false
      m.fingerprint = verificationCode(canonical(keys))
      x.keys = keys
      x.seed = seed
      this.save(space)
      this.store(d)
      return { id: x.node, space: x.space, token, seed: x.seed }
    })
  }

  addNode(name: string, code: string, keys: Pair) {
    verifyPair(keys)
    return this.db.atomic(() => {
      const d = this.data()
      const grant = this.consume(d, code, 'node')
      const space = this.space(grant.scope)
      requireThat(!space.machines.some((m) => !m.revoked && m.name === name), '已有同名设备')
      const m: Machine = {
        id: id(),
        name,
        info: emptyInfo(),
        fingerprint: verificationCode(canonical(keys)),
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
      const seed = ticket()
      d.keys.push({ node: m.id, space: space.id, token: hash(token), keys, seed })
      space.machines.push(m)
      this.store(d)
      this.save(space)
      return { id: m.id, space: space.id, token, seed }
    })
  }

  resolve(token: string) {
    const digest = hash(token)
    const value = this.data().users.find((x) => x.token === digest && x.expires > Date.now())
    requireThat(value, '需要重新配对', 401)
    return value.user
  }

  nodeByRoute(digest: string) {
    const key = known(this.data().keys, (k) => k.token === digest && !!k.keys)
    const m = known(this.space(key.space).machines, (m) => m.id === key.node && !m.revoked)
    return { node: m.id, space: key.space, keys: key.keys, seed: key.seed }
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
    this.db.remove('replay:' + client)
    for (const k of this.db.list('actions:' + client + ':')) this.db.remove(k)
  }

  permits(user: string, sid: string) {
    return this.data().users.some(
      (u) =>
        !u.user.pending &&
        u.user.id === user &&
        u.expires > Date.now() &&
        (u.user.owner || u.user.space === sid),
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
    const work = s.work.map(
      ({ actor: _, n: __, allowed: ___, control: ____, proof: _____, authorizedBy: ______, ...w }) =>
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
