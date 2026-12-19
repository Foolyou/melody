const utf = new TextEncoder()
export const encode = bytes => btoa(String.fromCharCode(...bytes)).replaceAll('+','-').replaceAll('/','_').replace(/=+$/,'')
const decode = s => Uint8Array.from(atob(s.replaceAll('-','+').replaceAll('_','/')), c => c.charCodeAt(0))
export const newSecret = () => encode(crypto.getRandomValues(new Uint8Array(32)))

export async function pair(secret) {
  if (!/^[\w-]{43}$/.test(secret) || encode(decode(secret)) !== secret) throw Error('配对码应为 43 位')
  const master = await crypto.subtle.importKey('raw', decode(secret), 'HKDF', false, ['deriveKey','deriveBits'])
  const params = name => ({ name:'HKDF', hash:'SHA-256', salt:utf.encode('melody-pocket-v1'), info:utf.encode(name) })
  const key = name => crypto.subtle.deriveKey(params(name), master, {name:'AES-GCM', length:256}, false, ['encrypt','decrypt'])
  const id = new Uint8Array(await crypto.subtle.deriveBits(params('room'),master,256))
  return { room:Array.from(id,x=>x.toString(16).padStart(2,'0')).join(''), bot:await key('bot'), user:await key('user'), cache:await key('cache') }
}

export async function seal(key, payload) {
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const body = await crypto.subtle.encrypt({name:'AES-GCM',iv},key,utf.encode(JSON.stringify(payload)))
  return encode(iv) + encode(new Uint8Array(body))
}

export async function open(key, frame) {
  if (typeof frame !== 'string' || frame.length > 65536) throw Error('Frame')
  const data = await crypto.subtle.decrypt({name:'AES-GCM',iv:decode(frame.slice(0,16))},key,decode(frame.slice(16)))
  return JSON.parse(new TextDecoder().decode(data))
}
