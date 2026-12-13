import { dirname, join, resolve } from 'node:path'
import { request } from 'node:https'
import { WebSocket } from 'ws'
import { z } from 'zod'
import { Failure, requireThat } from '../errors.js'
import { pairing, toManager, toServer } from '../protocol.js'
import type { ToServer } from '../model.js'
import { keyDirectory, Vault } from '../storage.js'
import { tlsPolicy } from '../tls-policy.js'
import { Codex } from './codex.js'
import { checkPrivatePaths } from './permissions.js'
import { approvedRoots, Worker, type Environment } from './worker.js'
import type { Engine } from './engine.js'

const credentials = z.strictObject({ id: z.string(), space: z.string(), token: z.string().min(32) })
type Credentials = z.infer<typeof credentials>
type Options = Environment & {
  dir: string
  storageKey?: string
  name: string
  url: string
  ca?: Buffer
  localSpace?: string
  protect?: string[]
  enroll?: () => Promise<string>
  engine?: (db: Vault) => Engine
  interval?: number
  status?: (value: string) => void
}

function register(options: Options, code: string) {
  const payload = pairing.safeParse({ name: options.name, code })
  requireThat(payload.success, '请核对设备名称和配对码')
  return new Promise<Credentials>((resolve, reject) => {
    const req = request(
      new URL('/api/register', options.url),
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
    req.end(JSON.stringify(payload.data))
  })
}

export async function startManager(options: Options) {
  const url = new URL(options.url)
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
  let identity = db.get<Credentials & { origin: string }>(key)
  const engine = options.engine?.(db) ?? new Codex(db, options.dir, options.write, options.codex, locked)
  let worker: Worker
  try {
    if (identity && identity.origin !== url.origin) {
      requireThat(
        options.localSpace === identity.space && options.ca,
        '该目录已经配对到另一服务，请使用独立的本地目录',
      )
      identity = { ...identity, origin: url.origin }
      db.put(key, identity)
    }
    worker = new Worker(db, engine, { ...options, roots })
    if (!identity) {
      requireThat(options.enroll, '请先配对设备')
      const result = await register(options, await options.enroll())
      identity = { ...result, origin: url.origin }
      db.put(key, identity)
    }
  } catch (err) {
    engine.close()
    db.close()
    throw err
  }
  const bound = identity
  let socket: WebSocket | undefined
  let reconnect: NodeJS.Timeout | undefined
  let stopped = false
  let checking = false
  let authorized = false
  let delay = 250
  let lastSeen = 0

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
      socket.send(JSON.stringify(message))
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
    const dest = new URL('/node', url)
    dest.protocol = 'wss:'
    const ws = new WebSocket(dest, {
      ca: options.ca,
      headers: { authorization: 'Bearer ' + bound.token },
      ...tlsPolicy(),
      handshakeTimeout: 10000,
      perMessageDeflate: false,
      maxPayload: 4 * 1024 * 1024,
    })
    socket = ws
    authorized = false
    ws.on('open', () => {
      lastSeen = Date.now()
      delay = 250
      options.status?.('已连接到 Server')
      void announce()
    })
    ws.on('ping', () => {
      lastSeen = Date.now()
    })
    ws.on('message', (raw) => {
      if (stopped || ws !== socket) return
      lastSeen = Date.now()
      try {
        const message = toManager.parse(JSON.parse(raw.toString()))
        if (message.type === 'hello' && (message.space !== bound.space || message.node !== bound.id))
          throw new Failure('授权不匹配')
        if (message.type === 'hello') authorized = message.approved
        worker.receive(message)
      } catch {
        options.status?.('未接受不匹配的任务，正在重新连接')
        ws.terminate()
      }
    })
    ws.on('unexpected-response', (_, res) => {
      res.resume()
      if (res.statusCode === 401) revoke()
      else ws.terminate()
    })
    ws.on('error', () => {})
    ws.on('close', (code) => {
      if (stopped || ws !== socket) return
      if (code === 4003) {
        revoke()
        return
      }
      options.status?.('连接中断，正在重连')
      reconnect = setTimeout(connect, delay)
      delay = Math.min(8000, delay * 2)
    })
  }
  const interval = setInterval(() => {
    if (socket?.readyState === WebSocket.OPEN && Date.now() - lastSeen > 40000) socket.terminate()
    else void announce()
  }, options.interval ?? 20000)
  function stop() {
    if (stopped) return
    stopped = true
    clearTimeout(reconnect)
    clearInterval(interval)
    socket?.terminate()
    worker.close()
    db.close()
  }
  connect()
  return { id: bound.id, close: stop, space: bound.space }
}
