import { compactDecrypt, exportJWK, generateKeyPair } from 'jose'
import { z } from 'zod'
import {
  admission,
  binding,
  challenge,
  knock,
  lockbox,
  type Anchor,
  type Destination,
} from '../security/admission.js'
import { importRoot, seal } from '../security/channel.js'
import type { Identity } from '../security/identity.js'
import { Failure, requireThat } from '../errors.js'

type RecordKey = {
  privateKey: Awaited<ReturnType<typeof generateKeyPair>>['privateKey']
  expires: number
  purpose: Destination
  channel?: string
}
const content = z.strictObject({
  nonce: z.uuid(),
  purpose: admission,
  reply: z.string().regex(/^[\w-]{43}$/),
  body: z.unknown(),
})

export class Admission {
  private waiting = new Map<string, RecordKey>()
  private processing = 0
  constructor(
    private identity: Identity,
    private profile: Anchor,
  ) {}
  expire(now = Date.now()) {
    for (const [id, entry] of this.waiting) if (now >= entry.expires) this.waiting.delete(id)
  }
  async identify(input: z.infer<typeof knock>, channel?: string, sameConnection = false) {
    this.expire()
    if (sameConnection) {
      requireThat(channel?.length === 43, '缺少配对连接绑定', 403)
      requireThat(
        [...this.waiting.values()].filter((entry) => entry.channel).length + this.processing < 48,
        '核验请求过多',
        429,
      )
    }
    requireThat(
      this.waiting.size + this.processing < 128 && !this.waiting.has(input.nonce),
      '核验请求过多',
      429,
    )
    this.processing++
    try {
      const keys = await generateKeyPair('ECDH-ES', { crv: 'P-384', extractable: false })
      const expires = Date.now() + 60000
      const statement = challenge.parse({
        ...this.profile,
        ...input,
        binding: channel,
        expires,
        ephemeral: await exportJWK(keys.publicKey),
      })
      const signatures = this.identity.sign(Buffer.from(binding(statement)))
      requireThat(!this.waiting.has(input.nonce), '重复核验', 409)
      this.waiting.set(input.nonce, {
        privateKey: keys.privateKey,
        purpose: input.purpose,
        expires,
        channel: sameConnection ? channel : undefined,
      })
      return { statement, signatures }
    } finally {
      this.processing--
    }
  }
  async unlock(purpose: Destination, value: z.infer<typeof lockbox>, channel?: string) {
    const { nonce, data } = value
    const record = this.waiting.get(nonce)
    const reason = '配对核验已失效，请重新开始'
    requireThat(record?.channel === channel, reason, 403)
    this.waiting.delete(nonce)
    requireThat(record && record.expires > Date.now() && record.purpose === purpose, reason, 403)
    try {
      const { plaintext, protectedHeader } = await compactDecrypt(data, record.privateKey, {
        keyManagementAlgorithms: ['ECDH-ES'],
        contentEncryptionAlgorithms: ['A256GCM'],
      })
      try {
        const input = content.parse(
          JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(plaintext)),
        )
        requireThat(
          protectedHeader.typ === 'melody-admission-v2' &&
            input.nonce === nonce &&
            input.purpose === purpose,
          reason,
          403,
        )
        const key = await importRoot(input.reply)
        return {
          body: input.body,
          async respond(body: unknown) {
            return { data: await seal(key, 'enroll-response', { nonce, body }) }
          },
        }
      } finally {
        plaintext.fill(0)
      }
    } catch {
      throw new Failure(reason, 403)
    }
  }
}
