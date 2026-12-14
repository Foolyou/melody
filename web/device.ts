import { clientKeys, importRoot, pack, unpack, type Device } from '../src/security/channel.js'
import type { Call } from '../src/security/intent.js'
import type { ClientInfo, Summary } from '../src/model.js'

export class Problem extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message)
  }
}

function deviceStore<T>(
  access: (store: IDBObjectStore) => IDBRequest<T>,
  mode: IDBTransactionMode,
): Promise<T> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('melody-keys', 1)
    request.onupgradeneeded = () => request.result.createObjectStore('identity')
    request.onerror = () =>
      reject(new Problem('浏览器无法保存设备身份，请允许此站点使用本地存储。', 400))
    request.onsuccess = () => {
      const db = request.result
      const tx = db.transaction('identity', mode)
      const failed = () => {
        db.close()
        reject(new Problem('设备密钥不可用，请重新配对。', 401))
      }
      tx.onabort = failed
      try {
        const result = access(tx.objectStore('identity'))
        tx.oncomplete = () => {
          db.close()
          resolve(result.result)
        }
      } catch {
        failed()
      }
    }
  })
}
export const loadIdentity = () => deviceStore<Device | undefined>((s) => s.get('active'), 'readonly')
export const saveIdentity = (device: Device) => deviceStore((s) => s.put(device, 'active'), 'readwrite')
export async function forgetIdentity(id: string) {
  await deviceStore((s) => {
    const check = s.get('active')
    check.onsuccess = () => {
      if (check.result?.id === id) s.delete('active')
    }
    return check
  }, 'readwrite')
}

async function post<T>(path: string, body: unknown, remote = false): Promise<T> {
  const res = await fetch(path, {
    method: 'POST',
    credentials: remote ? 'omit' : 'same-origin',
    headers: { 'Content-Type': 'application/json', 'X-Melody': '1' },
    body: JSON.stringify(body),
    redirect: 'error',
    cache: 'no-store',
    referrerPolicy: 'no-referrer',
    signal: AbortSignal.timeout(15000),
  })
  if (remote && res.status === 403)
    throw new Problem('无法验证设备权限，已隐藏工作内容。请切回直连核对配对。', 502)
  if (remote && !res.ok) throw new Problem('中继未能送达，请核对连接或在可信网络中切回直连。', 503)
  const data = await res.json()
  if (!res.ok) throw new Problem(data.error || '操作未完成', res.status)
  return data
}

export async function enroll(name: string, code: string) {
  const { publicKey, signing } = await clientKeys()
  const { user, route, seed, relay } = await post<{
    user: ClientInfo
    route: string
    seed: string
    relay?: string
  }>('/api/pair', { name, code, publicKey })
  const device = { id: user.id, signing, route, root: await importRoot(seed), relay }
  await saveIdentity(device)
  return device
}

export function conflictingRelay(device?: Device) {
  const host = (value: string) => new URL(value).hostname.replace(/\.$/, '')
  return !!device?.relay && host(device.relay) === host(location.origin)
}

export async function exchange<T>(
  device: Device,
  call: Call,
  space?: Summary,
  relay = false,
): Promise<T> {
  const { nonce, parcel } = await pack(device, call, space)
  if (relay && (!device.relay || conflictingRelay(device)))
    throw new Problem('中继须使用与可信协调端不同的主机名，请切回直连。', 503)
  const remote = relay
  const result = await post<{ data: string }>(
    remote ? device.relay + '/exchange' : '/api/packet',
    parcel,
    remote,
  )
  const { code, value } = await unpack(device, nonce, result.data)
  if (code === 202) throw new Problem((value as { fingerprint: string }).fingerprint, 202)
  if (code !== 200) throw new Problem((value as { error: string }).error || '操作未完成', code)
  return value as T
}
