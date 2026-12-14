import { z } from 'zod'
import { Failure, requireThat } from '../errors.js'
import { envelope, proof } from '../protocol.js'
import { importRoot, open, seal, type Parcel } from '../security/channel.js'
import { callSpace } from '../security/intent.js'
import { digest, verifyIdentity } from '../security/verify.js'
import type { Hub } from './hub.js'
import type { Registry } from './registry.js'

export const packet = z.strictObject({
  route: z.string().regex(/^[\w-]{43}$/),
  data: z.string().max(200000),
})
const call = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('action'), input: envelope }),
  z.strictObject({ type: z.literal('state'), space: z.string().max(100), session: z.string().max(100) }),
  z.strictObject({ type: z.literal('logout') }),
])
const body = z.strictObject({ call, proof })
type Request = z.infer<typeof body>
type Used = { nonce: string; time: number }

export class Exchange {
  constructor(
    private registry: Registry,
    private hub: Hub,
  ) {}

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

  private respond(route: string, { call, proof }: Request) {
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
    if (call.type === 'state')
      return {
        code: 200,
        value: this.registry.view(user, call.space || undefined, call.session || undefined),
      }
    return { code: 200, value: this.hub.action(user, call.input, proof) }
  }

  async answer(parcel: Parcel) {
    const { seed } = this.registry.device(parcel.route)
    const root = await importRoot(seed)
    let request: Request
    try {
      request = body.parse(await open(root, 'web-request', parcel.data))
    } catch {
      throw new Failure('无法校验加密请求，请核对配对或客户端版本', 400)
    }
    let result
    try {
      result = this.respond(parcel.route, request)
    } catch (err) {
      result =
        err instanceof Failure
          ? { code: err.status, value: { error: err.message } }
          : { code: 500, value: { error: '操作未完成' } }
    }
    return seal(root, 'web-response', { nonce: request.proof.nonce, ...result })
  }
}
