import type { Anchor } from './admission.js'
import { base64url, CompactEncrypt, compactDecrypt } from 'jose'
import { callSpace, canonical, grantsFor, statement, type Call, type Proof } from './intent.js'
import type { Summary, Space } from '../model.js'

type CryptoKey = Awaited<ReturnType<typeof importRoot>>
const utf8 = new TextEncoder()
const bytes = (data: string) => new Uint8Array(base64url.decode(data))
const version = 'melody-v1'
export type Channel =
  'enroll-response' | 'client-v3-request' | 'client-v3-response' | 'node-request' | 'node-response'
export type Parcel = { route: string; data: string }
export type Device = { id: string; signing: CryptoKey; route: string; root: CryptoKey; profile: Anchor }

export async function importRoot(value: string) {
  const material = bytes(value)
  if (material.length !== 32) throw new Error('无效的设备密钥')
  try {
    return await crypto.subtle.importKey('raw', material, 'HKDF', false, ['deriveKey'])
  } finally {
    material.fill(0)
  }
}
async function derive(root: CryptoKey, channel: Channel, salt: Uint8Array<ArrayBuffer>) {
  return crypto.subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-384', info: utf8.encode(version + '/' + channel), salt },
    root,
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt', 'decrypt'],
  )
}
export async function seal(root: CryptoKey, channel: Channel, value: unknown) {
  const salt = crypto.getRandomValues(new Uint8Array(32))
  const key = await derive(root, channel, salt)
  return new CompactEncrypt(utf8.encode(JSON.stringify(value)))
    .setProtectedHeader({
      alg: 'dir',
      enc: 'A256GCM',
      typ: version,
      kid: base64url.encode(salt),
    })
    .encrypt(key)
}
export async function open(root: CryptoKey, channel: Channel, data: string): Promise<unknown> {
  const { plaintext } = await compactDecrypt(
    data,
    async (header) => {
      if (
        header.typ !== version ||
        typeof header.kid !== 'string' ||
        !/^[\w-]{43}$/.test(header.kid) ||
        Object.keys(header).length !== 4
      )
        throw new Error('密文版本不匹配')
      return derive(root, channel, bytes(header.kid))
    },
    { keyManagementAlgorithms: ['dir'], contentEncryptionAlgorithms: ['A256GCM'] },
  )
  try {
    return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(plaintext))
  } finally {
    plaintext.fill(0)
  }
}

export async function clientKeys() {
  const pair = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-384' }, false, [
    'sign',
    'verify',
  ])
  const publicKey = base64url.encode(
    new Uint8Array(await crypto.subtle.exportKey('spki', pair.publicKey)),
  )
  return { publicKey, signing: pair.privateKey }
}

const digest = async (value: unknown) =>
  base64url.encode(new Uint8Array(await crypto.subtle.digest('SHA-384', utf8.encode(canonical(value)))))
export async function authorize(
  device: Pick<Device, 'id' | 'signing'>,
  call: Call,
  s?: Space | Summary,
  time = Date.now(),
): Promise<Proof> {
  const body = {
    client: device.id,
    nonce: crypto.randomUUID(),
    time,
    content: await digest(call),
    grants: call.type === 'action' ? await Promise.all(grantsFor(call.input.action, s).map(digest)) : [],
  }
  const signature = await crypto.subtle.sign(
    { name: 'ECDSA', hash: 'SHA-384' },
    device.signing,
    utf8.encode(statement(callSpace(call), body)),
  )
  return { ...body, signature: base64url.encode(new Uint8Array(signature)) }
}

export async function pack(device: Device, call: Call, s?: Summary | Space) {
  const proof = await authorize(device, call, s)
  const parcel: Parcel = {
    route: device.route,
    data: await seal(device.root, 'client-v3-request', { call, proof }),
  }
  return { parcel, nonce: proof.nonce }
}

export type ResponsePacket = { nonce: string; code: number; value: unknown }
export async function unpack(device: Device, nonce: string, data: string) {
  const result = (await open(device.root, 'client-v3-response', data)) as ResponsePacket
  if (result.nonce !== nonce || !Number.isInteger(result.code)) throw new Error('回复与原请求不符')
  return result
}
