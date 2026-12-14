import {
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  sign,
  verify,
  randomUUID,
} from 'node:crypto'
import type { TLSSocket } from 'node:tls'
import { existsSync, lstatSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { writePrivate, protectManagedKey } from '../private-files.js'
import { browserPublicKey } from '../security/verify.js'
import { fingerprint, formatPin, type RelayProfile } from '../security/admission.js'
import { journal } from '../security/audit.js'
import { requireThat } from '../errors.js'
import type { Vault } from '../storage.js'
import { challengeFor, signed, type Greeting } from './proof.js'
import { origin, type Relay } from './wire.js'

type Purpose = 'relay' | 'connector'
const prefix = (role: Purpose) => Buffer.from('melody-v2/' + role + '\0')
const err = '接入密钥用途不匹配，请使用独立的连接签名私钥和公开验证文件'
function pair(role: Purpose) {
  const { publicKey, privateKey } = generateKeyPairSync('ec', { namedCurve: 'P-384' })
  return {
    raw: Buffer.concat([prefix(role), privateKey.export({ format: 'der', type: 'pkcs8' })]),
    publicKey: publicKey.export({ format: 'der', type: 'spki' }).toString('base64url'),
  }
}
function decode(raw: Buffer, role: Purpose) {
  try {
    const header = prefix(role)
    requireThat(raw.subarray(0, header.length).equals(header), err)
    const key = createPrivateKey({ key: raw.subarray(header.length), format: 'der', type: 'pkcs8' })
    const publicKey = createPublicKey(key).export({ format: 'der', type: 'spki' }).toString('base64url')
    browserPublicKey(publicKey)
    return {
      publicKey,
      prove: (payload: Uint8Array) =>
        sign('sha384', payload, { key, dsaEncoding: 'ieee-p1363' }).toString('base64url'),
    }
  } finally {
    raw.fill(0)
  }
}
export type ProofKey = ReturnType<typeof decode>
export function generateProofKey(role: Purpose) {
  return decode(pair(role).raw, role)
}
export function provision(file: string, role: Purpose) {
  requireThat(!existsSync(file) && !existsSync(file + '.pub'), '密钥或公开文件已存在，请指定新位置')
  const { raw, publicKey } = pair(role)
  try {
    writePrivate(file, raw)
    writeFileSync(file + '.pub', JSON.stringify({ version: 2, role, publicKey }) + '\n', {
      flag: 'wx',
      mode: 0o600,
    })
    return publicKey
  } finally {
    raw.fill(0)
  }
}
export function readAuthority(path: string, role: Purpose) {
  const stat = lstatSync(path)
  requireThat(stat.isFile() && stat.size < 1024 && stat.size > 0, err)
  let data
  try {
    data = JSON.parse(readFileSync(path, 'utf8'))
  } catch {
    requireThat(false, err)
  }
  requireThat(data?.version === 2 && data.role === role && typeof data.publicKey === 'string', err)
  browserPublicKey(data.publicKey)
  return data.publicKey as string
}
export function loadSigning(path: string, role: Purpose) {
  const stat = lstatSync(path)
  requireThat(
    stat.isFile() &&
      stat.nlink === 1 &&
      stat.size < 1024 &&
      (process.platform === 'win32' || (stat.mode & 0o077) === 0),
    err,
  )
  const key = decode(readFileSync(path), role)
  if (process.platform === 'win32') protectManagedKey(path)
  return key
}
export function relayIdentity(dir: string) {
  const file = join(dir, 'identity.key')
  if (!existsSync(file)) provision(file, 'relay')
  const signing = loadSigning(file, 'relay')
  requireThat(signing.publicKey === readAuthority(file + '.pub', 'relay'), err)
  return signing
}
export function bind(socket: TLSSocket) {
  requireThat(socket.getProtocol() === 'TLSv1.3', '需要 TLS 1.3')
  return socket
    .exportKeyingMaterial(32, 'EXPORTER-Channel-Binding', Buffer.alloc(0))
    .toString('base64url')
}
export function present(key: ProofKey, hello: Greeting, channel: string) {
  const nonce = randomUUID()
  return { nonce, signature: key.prove(challengeFor('relay', hello, nonce, channel)) }
}
export function checkConnector(
  authority: string,
  hello: Greeting,
  nonce: string,
  channel: string,
  input: unknown,
) {
  const { signature } = signed.parse(input)
  requireThat(
    hello.role === 'sync' &&
      channel &&
      verify(
        'sha384',
        challengeFor('coordinator', hello, nonce, channel),
        { key: browserPublicKey(authority), dsaEncoding: 'ieee-p1363' },
        Buffer.from(signature, 'base64url'),
      ),
    '连接签名不匹配',
    403,
  )
}
export function profile(options: Relay): RelayProfile {
  browserPublicKey(options.publicKey)
  return { url: origin(options.url), publicKey: options.publicKey }
}
export async function pinRelay(db: Vault, options?: Relay) {
  if (!options) return
  const next = profile(options)
  const current = await fingerprint(next)
  const prior = db.get<string>('pinned-relay:v2')
  if (
    (options.confirm !== undefined || (prior && prior !== current)) &&
    formatPin(options.confirm ?? '') !== current
  ) {
    journal(db)('relay', 'denied')
    requireThat(
      false,
      '中继地址或身份已变化，已停止接入。独立核对地址与中继公钥文件后，用 --confirm-relay 明确确认新绑定指纹 ' +
        current,
    )
  }
  if (prior !== current)
    db.atomic(() => {
      db.put('pinned-relay:v2', current)
      journal(db)('relay', prior ? 'changed' : 'accepted', current)
    })
  return next
}
