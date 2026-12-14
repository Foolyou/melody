import { journal } from '../security/audit.js'
import type { RelayState } from '../relay/wire.js'
import { z } from 'zod'
import { id } from '../storage.js'
import { Failure, requireThat } from '../errors.js'
import { envelope, proof } from '../protocol.js'
import { importRoot, open, seal, type Parcel } from '../security/channel.js'
import { callSpace } from '../security/intent.js'
import { digest, verifyIdentity } from '../security/verify.js'
import type { Hub } from './hub.js'
import type { Registry } from './registry.js'

const call = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('action'), input: envelope }),
  z.strictObject({ type: z.literal('state'), space: z.string().max(100), session: z.string().max(100) }),
  z.strictObject({ type: z.literal('watch'), space: z.uuid(), revision: z.uuid() }),
  z.strictObject({ type: z.literal('logout') }),
  z.strictObject({ type: z.literal('receipt'), space: z.uuid(), request: z.uuid() }),
])
const body = z.strictObject({ call, proof })
type Request = z.infer<typeof body>
type Used = { nonce: string; time: number }

export class Exchange {
  constructor(
    private registry: Registry,
    private hub: Hub,
    private pin: string,
    private relayPin?: string,
  ) {
    this.relay = relayPin ? 'connecting' : 'disabled'
  }
  private relay: RelayState
  setRelay(state: RelayState) {
    this.relay = state
  }

  private revisions = new Map<string, string>()
  private watching = new Set<{ actor: string; space: string; wake: () => void }>()
  private closed = false
  private revision(space: string) {
    let current = this.revisions.get(space)
    if (!current) {
      current = id()
      this.revisions.set(space, current)
    }
    return current
  }

  changed(space?: string) {
    if (space) this.revisions.delete(space)
    else this.revisions.clear()
    for (const waiter of this.watching) if (!space || waiter.space === space) waiter.wake()
  }

  close() {
    this.closed = true
    this.changed()
  }

  private async watch(actor: string, space: string, revision: string) {
    requireThat(this.registry.permits(actor, space), '空间不可用或未授权', 403)
    if (this.revision(space) !== revision) return true
    requireThat(
      this.watching.size < 128 && [...this.watching].filter((w) => w.actor === actor).length < 12,
      '等待连接过多',
      429,
    )
    await new Promise<void>((resolve) => {
      const wake = () => {
        clearTimeout(timer)
        this.watching.delete(waiter)
        resolve()
      }
      const waiter = { actor, space, wake }
      const timer = setTimeout(wake, 8000)
      this.watching.add(waiter)
    })
    return this.revision(space) !== revision
  }

  private useOnce(actor: string, proof: Request['proof']) {
    const db = this.registry.db
    db.atomic(() => {
      const key = 'replay:' + actor
      const recent = (db.get<Used[]>(key) ?? []).filter((item) => Date.now() - item.time <= 90_000)
      requireThat(!recent.some((item) => item.nonce === proof.nonce), '请勿重放已签名的请求', 409)
      requireThat(recent.length < 1024, '请求过于频繁', 429)
      recent.push({ nonce: proof.nonce, time: proof.time })
      db.put(key, recent)
    })
  }

  private async respond(route: string, { call, proof }: Request) {
    requireThat(!this.closed, '协调端已停止', 503)
    const { user, publicKey, expires } = this.registry.device(route)
    verifyIdentity(proof, callSpace(call), { id: user.id, publicKey, expires })
    requireThat(digest(call) === proof.content, '签名与内容不匹配', 403)
    this.useOnce(user.id, proof)
    if (call.type === 'logout') {
      this.hub.logout(user)
      return { code: 200, value: {} }
    }
    if (user.pending) {
      requireThat(call.type === 'state', '请先在管理端核对设备指纹', 403)
      return { code: 202, value: { fingerprint: user.fingerprint } }
    }
    if (call.type === 'receipt') {
      return { code: 200, value: { recorded: this.hub.recorded(user, call.space, call.request) } }
    }
    if (call.type === 'watch')
      return { code: 200, value: { changed: await this.watch(user.id, call.space, call.revision) } }
    if (call.type === 'state') {
      const value = this.registry.view(user, call.space || undefined, call.session || undefined)
      return {
        code: 200,
        value: {
          ...value,
          security: { pin: this.pin, relayPin: this.relayPin, relay: this.relay },
          revision: this.revision(value.space.id),
        },
      }
    }
    const result = this.hub.action(user, call.input, proof)
    return {
      code: 200,
      value: call.input.action.type === 'pair' ? { ...result, pin: this.pin } : result,
    }
  }

  async answer(parcel: Parcel) {
    const { seed } = this.registry.device(parcel.route)
    const root = await importRoot(seed)
    let request: Request
    try {
      request = body.parse(await open(root, 'client-v3-request', parcel.data))
    } catch {
      journal(this.registry.db)('packet', 'denied')
      throw new Failure('无法校验加密请求，请核对配对或客户端版本', 400)
    }
    let result
    try {
      result = await this.respond(parcel.route, request)
    } catch (err) {
      if (!this.closed) journal(this.registry.db)('packet', 'denied')
      result =
        err instanceof Failure
          ? { code: err.status, value: { error: err.message } }
          : { code: 500, value: { error: '操作未完成' } }
    }
    requireThat(!this.closed, '协调端已停止', 503)
    if (request.call.type !== 'logout') this.registry.device(parcel.route)
    return seal(root, 'client-v3-response', { nonce: request.proof.nonce, ...result })
  }
}
