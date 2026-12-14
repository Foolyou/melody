import {
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  sign,
  verify,
  type KeyObject,
} from 'node:crypto'
import { z } from 'zod'
import { requireThat } from '../errors.js'
import type { Vault } from '../storage.js'
import { canonical } from './intent.js'
import { browserPublicKey } from './verify.js'

const binary = z.string().regex(/^[A-Za-z0-9_-]+$/)
export const publicPair = z.strictObject({ ec: binary.max(240), pq: binary.max(3000) })
const signatures = z.strictObject({ ec: binary.length(128), pq: binary.max(4600) })
export type Pair = z.infer<typeof publicPair>
type Keys = { ec: KeyObject; pq: KeyObject }

function read(key: string) {
  return createPrivateKey({ key: Buffer.from(key, 'base64url'), type: 'pkcs8', format: 'der' })
}
const encode = (key: KeyObject) => key.export({ format: 'der', type: 'pkcs8' }).toString('base64url')
const publish = (key: KeyObject) => key.export({ format: 'der', type: 'spki' }).toString('base64url')

export function verifyPair(pair: Pair): Keys {
  const ec = browserPublicKey(pair.ec)
  const pq = createPublicKey({ key: Buffer.from(pair.pq, 'base64url'), type: 'spki', format: 'der' })
  requireThat(pq.asymmetricKeyType === 'ml-dsa-65' && publish(pq) === pair.pq, '设备公钥不匹配', 403)
  return { ec, pq }
}

export function identity(db: Vault) {
  const label = 'identity:v1'
  let material = db.get<Pair>(label)
  if (!material) {
    const ec = generateKeyPairSync('ec', { namedCurve: 'secp384r1' })
    const pq = generateKeyPairSync('ml-dsa-65')
    material = { ec: encode(ec.privateKey), pq: encode(pq.privateKey) }
    db.put(label, material)
  }
  const keys = { ec: read(material.ec), pq: read(material.pq) }
  const publicKeys = { ec: publish(createPublicKey(keys.ec)), pq: publish(createPublicKey(keys.pq)) }
  verifyPair(publicKeys)
  return {
    publicKeys,
    sign: (data: Buffer) => ({
      ec: sign('sha384', data, { key: keys.ec, dsaEncoding: 'ieee-p1363' }).toString('base64url'),
      pq: sign(null, data, keys.pq).toString('base64url'),
    }),
  }
}
export type Identity = ReturnType<typeof identity>
const frame = z.strictObject({
  count: z.int().positive(),
  time: z.int().positive(),
  body: z.string(),
  signatures,
})

export class SignedStream {
  private peer: Keys
  private out = 0
  private incoming = 0
  constructor(
    private self: Identity,
    remote: Pair,
    private session: string,
    private sender: 'node' | 'coordinator',
  ) {
    this.peer = verifyPair(remote)
  }
  private bytes(role: string, count: number, time: number, body: string) {
    return Buffer.from(
      canonical(['melody-link-v1/ES384+ML-DSA-65', this.session, role, count, time, body]),
    )
  }
  issue(value: unknown) {
    const count = ++this.out
    const time = Date.now()
    const body = JSON.stringify(value)
    return { count, time, body, signatures: this.self.sign(this.bytes(this.sender, count, time, body)) }
  }
  accept(packet: unknown): unknown {
    const { count, time, body, signatures } = frame.parse(packet)
    requireThat(
      count === this.incoming + 1 && Math.abs(Date.now() - time) <= 60_000,
      '消息过期或序号不匹配',
      403,
    )
    const role = this.sender === 'node' ? 'coordinator' : 'node'
    const data = this.bytes(role, count, time, body)
    requireThat(
      verify(
        'sha384',
        data,
        { key: this.peer.ec, dsaEncoding: 'ieee-p1363' },
        Buffer.from(signatures.ec, 'base64url'),
      ) && verify(null, data, this.peer.pq, Buffer.from(signatures.pq, 'base64url')),
      '未通过设备双签名校验',
      403,
    )
    this.incoming = count
    return JSON.parse(body)
  }
}
