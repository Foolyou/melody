import { createHash, createPublicKey, verify } from 'node:crypto'
import { requireThat, Failure } from '../errors.js'
import { canonical, statement, type Proof, type Signer } from './intent.js'

export const digest = (value: unknown) =>
  createHash('sha384').update(canonical(value)).digest('base64url')

export function browserPublicKey(publicKey: string) {
  try {
    const key = createPublicKey({
      key: Buffer.from(publicKey, 'base64url'),
      type: 'spki',
      format: 'der',
    })
    if (
      key.asymmetricKeyType === 'ec' &&
      key.asymmetricKeyDetails?.namedCurve === 'secp384r1' &&
      key.export({ type: 'spki', format: 'der' }).toString('base64url') === publicKey
    )
      return key
  } catch {}
  throw new Failure('设备公钥格式无效', 403)
}
export function verifyIdentity(proof: Proof, space: string, signer: Signer | undefined, age = 90_000) {
  const now = Date.now()
  requireThat(
    signer && signer.id === proof.client && signer.expires > now,
    '签名设备已过期或未获授权',
    403,
  )
  requireThat(proof.time <= now + 30_000 && now - proof.time <= age, '操作已过期，请核对设备时间', 409)
  requireThat(
    verify(
      'sha384',
      Buffer.from(statement(space, proof)),
      { key: browserPublicKey(signer.publicKey), dsaEncoding: 'ieee-p1363' },
      Buffer.from(proof.signature, 'base64url'),
    ),
    '设备签名校验失败',
    403,
  )
}
export const verificationCode = (publicKey: string) =>
  createHash('sha256')
    .update(publicKey)
    .digest('hex')
    .slice(0, 12)
    .toUpperCase()
    .match(/.{4}/g)!
    .join(' ')
