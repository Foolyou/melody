import { base64url, CompactEncrypt, importJWK } from 'jose'
import { z } from 'zod'
import { canonical } from './intent.js'
import { open, importRoot } from './channel.js'
import { Failure, requireThat } from '../errors.js'

const binary = z.string().regex(/^[\w-]+$/)
export const proofKey = binary.max(240)
export const coordinator = z.strictObject({ ec: proofKey, pq: binary.max(3000) })
export const admission = z.enum(['pair', 'register', 'upgrade'])
export const knock = z.strictObject({ purpose: admission, nonce: z.uuid() })
export const relayProfile = z.strictObject({ url: z.string().max(2048), publicKey: proofKey })
export const anchor = z.strictObject({
  coordinator,
  certificate: binary.max(6000),
  relay: relayProfile.optional(),
})
export type Anchor = z.infer<typeof anchor>
export type RelayProfile = z.infer<typeof relayProfile>
export type Destination = z.infer<typeof admission>
export const challenge = z.strictObject({
  ...anchor.shape,
  ...knock.shape,
  binding: binary.length(43).optional(),
  expires: z.int().positive(),
  ephemeral: z.strictObject({
    kty: z.literal('EC'),
    crv: z.literal('P-384'),
    x: binary.length(64),
    y: binary.length(64),
  }),
})
const proof = z.strictObject({
  statement: challenge,
  signatures: z.strictObject({ ec: binary.length(128), pq: binary.max(4600) }),
})
export const lockbox = z.strictObject({ nonce: z.uuid(), data: z.string().max(16000) })
export const binding = (doc: z.infer<typeof challenge>) =>
  new TextEncoder().encode(canonical(['melody-admission-v2', doc]))

export function formatPin(value: string) {
  return (
    value
      .toUpperCase()
      .replace(/[\s-]/g, '')
      .match(/.{1,4}/g)
      ?.join('-') ?? ''
  )
}
export async function fingerprint(value: unknown) {
  const bytes = new Uint8Array(
    await crypto.subtle.digest('SHA-256', new TextEncoder().encode(canonical(value))),
  )
  return formatPin([...bytes.slice(0, 16)].map((v) => v.toString(16).padStart(2, '0')).join(''))
}
export async function confirmSignature(
  publicKey: string,
  data: Uint8Array<ArrayBuffer>,
  signature: string,
) {
  const key = await crypto.subtle.importKey(
    'spki',
    new Uint8Array(base64url.decode(publicKey)),
    { name: 'ECDSA', namedCurve: 'P-384' },
    false,
    ['verify'],
  )
  return crypto.subtle.verify(
    { name: 'ECDSA', hash: 'SHA-384' },
    key,
    new Uint8Array(base64url.decode(signature)),
    data,
  )
}
export const pinError = '协调端身份不匹配，配对码未发送。请从可信终端核对指纹。'
export async function introduce(
  purpose: Destination,
  pin: string,
  request: (path: string, input: unknown) => Promise<unknown>,
  verifyNative?: (peer: Anchor['coordinator'], data: Uint8Array, signature: string) => void,
  channel?: string,
) {
  const nonce = crypto.randomUUID()
  const prefix = purpose === 'pair' ? '/v3/' : '/api/'
  const remote = proof.safeParse(await request(prefix + 'identity', { purpose, nonce }))
  requireThat(remote.success, pinError, 403)
  const { statement: info, signatures } = remote.data
  const { coordinator, certificate, relay, expires } = info
  const signed = binding(info)
  requireThat(
    info.nonce === nonce &&
      (channel === undefined || (channel.length === 43 && info.binding === channel)) &&
      purpose === info.purpose &&
      Date.now() < expires &&
      expires <= Date.now() + 90000 &&
      (await fingerprint(coordinator)) === formatPin(pin) &&
      (await confirmSignature(coordinator.ec, signed, signatures.ec)),
    pinError,
    403,
  )
  verifyNative?.(coordinator, signed, signatures.pq)
  const profile: Anchor = { coordinator, certificate, relay }
  return {
    profile,
    async finish(body: unknown) {
      if (Date.now() >= expires) throw new Failure('身份核验已过期，请重新配对')
      const secret = crypto.getRandomValues(new Uint8Array(32))
      const reply = base64url.encode(secret)
      secret.fill(0)
      const key = await importJWK(info.ephemeral, 'ECDH-ES')
      const data = await new CompactEncrypt(
        new TextEncoder().encode(JSON.stringify({ reply, nonce, purpose, body })),
      )
        .setProtectedHeader({ alg: 'ECDH-ES', enc: 'A256GCM', typ: 'melody-admission-v2' })
        .encrypt(key)
      const result = z
        .strictObject({ data: z.string() })
        .parse(await request(prefix + purpose, { nonce, data }))
      const answer = z
        .strictObject({ nonce: z.literal(nonce), body: z.unknown() })
        .parse(await open(await importRoot(reply), 'enroll-response', result.data))
      return answer.body
    },
  }
}
