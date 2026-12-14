import { dirname, join, resolve } from 'node:path'
import { request } from 'node:https'
import { WebSocket } from 'ws'
import { z } from 'zod'
import { Failure, requireThat } from '../errors.js'
import { pairing, toManager, toServer } from '../protocol.js'
import type { ToServer } from '../model.js'
import { stream, maxFrame } from '../security/stream.js'
import { identity, publicPair, verifyPair, type Pair } from '../security/identity.js'
import { verificationCode } from '../security/verify.js'
import { canonical } from '../security/intent.js'
import { hash, keyDirectory, Vault, ticket } from '../storage.js'
import { origin, type Relay } from '../relay/wire.js'
import { tlsPolicy } from '../tls-policy.js'
import { Codex } from './codex.js'
import { checkPrivatePaths } from './permissions.js'
import { approvedRoots, Worker, type Environment } from './worker.js'
import type { Engine } from './engine.js'

const credentials = z.strictObject({
  id: z.string(),
  space: z.string(),
  token: z.string().length(43),
  seed: z.string().length(43),
  coordinator: publicPair,
})
type Credentials = z.infer<typeof credentials>
type Registration = Credentials & { origin: string }
type Options = Environment & {
  dir: string
  storageKey?: string
  name: string
  url: string
  ca?: Buffer
  relay?: Relay
  localSpace?: string
  protect?: string[]
  enroll?: () => Promise<string>
  engine?: (db: Vault) => Engine
  interval?: number
  status?: (value: string) => void
}

function register(options: Options, keys: Pair, code?: string, token?: string, seed?: string) {
  const form = token
    ? { token, keys, seed }
    : pairing.extend({ keys: publicPair }).parse({ name: options.name, code, keys })
  return new Promise<Credentials>((resolve, reject) => {
    const req = request(
      new URL(token ? '/api/upgrade' : '/api/register', options.url),
      {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-melody': '1' },
        ca: options.ca,
        ...tlsPolicy(),
        timeout: 10000,
      },
      (res) => {
        let body = ''
        res.setEncoding('utf-8')
        res.on('data', (d) => {
          body += d
          if (body.length > 8000) req.destroy()
        })
        res.on('end', () => {
          try {
            if (res.statusCode !== 200) throw new Error()
            resolve(credentials.parse(JSON.parse(body)))
          } catch {
            reject(new Failure('注册失败，请核对配对码和设备名称'))
          }
        })
        res.on('error', () => reject(new Failure('注册失败，请核对服务状态')))
      },
    )
    req.on('error', () => reject(new Failure('无法建立受信任的连接，请检查地址和 Server 证书')))
    req.on('timeout', () => req.destroy())
    req.end(JSON.stringify(form))
  })
}

export async function startManager(options: Options) {
  const url = new URL(options.url)
  const relay = options.relay && origin(options.relay.url)
  requireThat(relay !== url.origin, '中继和可信协调端需使用独立地址')
  requireThat(
    url.protocol === 'https:' &&
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash &&
      url.pathname === '/',
    '请使用不含凭据的 HTTPS 服务地址',
  )
  const roots = approvedRoots(options.roots)
  const locked = [
    join(dirname(options.dir), 'server'),
    keyDirectory(options.dir),
    ...(options.protect ?? []),
    ...Object.values(options.probes ?? {}).map((p) => resolve(p)),
  ]
  if (options.storageKey) locked.push(options.storageKey)
  checkPrivatePaths(roots, [options.dir, ...locked])
  locked.push(...Object.values(roots))
  const db = new Vault(options.dir, options.storageKey, true)
  const key = 'registration'
  let registration = db.get<Registration>(key)
  const signing = identity(db)
  const engine = options.engine?.(db) ?? new Codex(db, options.dir, options.write, options.codex, locked)
  let worker: Worker
  try {
    if (registration && registration.origin !== url.origin) {
      requireThat(
        options.localSpace === registration.space && options.ca,
        '该目录已经配对到另一服务，请使用独立的本地目录',
      )
      registration = { ...registration, origin: url.origin }
      db.put(key, registration)
    }
    worker = new Worker(db, engine, { ...options, roots })
    if (!registration?.coordinator) {
      if (!registration) requireThat(options.enroll, '请先配对设备')
      if (registration && !registration.seed) {
        registration = { ...registration, seed: ticket() }
        db.put(key, registration)
      }
      const result = await register(
        options,
        signing.publicKeys,
        registration ? undefined : await options.enroll!(),
        registration?.token,
        registration?.seed,
      )
      requireThat(
        !registration ||
          (registration.id === result.id &&
            registration.space === result.space &&
            registration.token === result.token &&
            registration.seed === result.seed),
        '旧设备登记与当前协调端不符',
      )
      verifyPair(result.coordinator)
      registration = { ...result, origin: url.origin }
      db.put(key, registration)
    }
  } catch (err) {
    engine.close()
    db.close()
    throw err
  }
  const bound = registration
  let channel: ReturnType<typeof stream> | undefined
  let identified = false
  options.status?.('本机身份指纹 ' + verificationCode(canonical(signing.publicKeys)))
  let socket: WebSocket | undefined
  let reconnect: NodeJS.Timeout | undefined
  let stopped = false
  let checking = false
  let authorized = false
  let delay = 250

  function revoke() {
    if (stopped) return
    db.remove(key)
    options.status?.('设备已撤销，请重新配对')
    stop()
  }

  worker.onRevoke = revoke
  worker.send = (message: ToServer) => {
    if (socket?.readyState === WebSocket.OPEN && (message.type === 'hello' || authorized)) {
      const parsed = toServer.safeParse(message)
      if (!parsed.success) {
        options.status?.('设备事件格式异常，等待人工核对')
        return
      }
      channel?.send(message)
    }
  }

  async function announce() {
    if (checking || stopped || socket?.readyState !== WebSocket.OPEN) return
    checking = true
    try {
      const info = await worker.inventory()
      if (!stopped) worker.send({ type: 'hello', info })
    } catch {
      options.status?.('本机资源发现失败')
    } finally {
      checking = false
    }
  }

  function connect() {
    if (stopped) return
    const dest = new URL('/node', relay || url)
    dest.protocol = 'wss:'
    const ws = new WebSocket(dest, {
      ca: options.relay ? options.relay.ca : options.ca,
      headers: { 'x-melody-route': hash(bound.token) },
      ...tlsPolicy(),
      handshakeTimeout: 10000,
      perMessageDeflate: false,
      maxPayload: maxFrame,
    })
    socket = ws
    channel = undefined
    identified = false
    authorized = false
    ws.on('open', () => {
      channel = stream(
        'node',
        signing,
        bound.coordinator,
        bound.seed,
        {
          write: (raw) => {
            if (ws.readyState === WebSocket.OPEN) {
              if (ws.bufferedAmount > 3 * maxFrame) ws.terminate()
              else ws.send(raw)
            }
          },
          end: () => ws.terminate(),
        },
        (raw) => {
          if (stopped || ws !== socket) return
          const message = toManager.parse(raw)
          if (message.type === 'hello') {
            requireThat(message.space === bound.space && message.node === bound.id, '授权不匹配')
            if (!identified) {
              options.status?.('已连接到 Server · 双签名已验证')
              delay = 250
            }
            identified = true
            authorized = message.approved
          }
          worker.receive(message)
        },
        () => void announce(),
      )
    })
    ws.on('message', (raw) => {
      if (stopped || ws !== socket) return
      channel?.read(raw.toString())
    })
    ws.on('unexpected-response', (_, res) => {
      res.resume()
      if (!relay && res.statusCode === 401) revoke()
      else ws.terminate()
    })
    ws.on('error', () => {})
    ws.on('close', () => {
      if (stopped || ws !== socket) return
      channel?.close()
      options.status?.('连接中断，正在重连')
      reconnect = setTimeout(connect, delay)
      delay = Math.min(8000, delay * 2)
    })
  }
  const interval = setInterval(() => void announce(), options.interval ?? 20000)
  function stop() {
    if (stopped) return
    stopped = true
    clearTimeout(reconnect)
    clearInterval(interval)
    channel?.close()
    socket?.terminate()
    worker.close()
    db.close()
  }
  connect()
  return { id: bound.id, close: stop, space: bound.space }
}
