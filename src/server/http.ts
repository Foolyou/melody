import type { IncomingMessage, ServerResponse } from 'node:http'
import { createServer } from 'node:https'
import { WebSocketServer, WebSocket } from 'ws'
import { z } from 'zod'
import { requireSafe } from '../guard.js'
import { Failure, requireThat } from '../errors.js'
import { certifiedAddress, type Direct } from '../connection.js'
import { relayEnrollment } from './enrollment.js'
import { fingerprint, knock, lockbox, type Destination } from '../security/admission.js'
import { Admission } from './admission.js'
import { tunnelKeys } from '../security/certificate.js'
import { journal } from '../security/audit.js'
import { bind, pinRelay } from '../relay/keys.js'
import { identity, publicPair } from '../security/identity.js'
import { maxFrame } from '../security/stream.js'
import { packet, address as addressSchema, origin } from '../relay/wire.js'
import { bridge, type BridgeOptions } from './bridge.js'
import { Exchange } from './exchange.js'
import { acceptNode } from './nodes.js'
import { devicePublic, pairing } from '../protocol.js'
import { Vault } from '../storage.js'
import { Registry } from './registry.js'
import { Hub } from './hub.js'
import { localControl } from './local.js'
import { tlsPolicy, trackConnections } from '../tls-policy.js'
import { tlsFiles } from './tls.js'

async function read<T>(req: IncomingMessage, schema: z.ZodType<T>) {
  requireThat(
    req.headers['content-type']?.split(';')[0] === 'application/json' && req.headers['x-melody'] === '1',
    '需使用应用入口',
    415,
  )
  let length = 0
  const chunks: Buffer[] = []
  for await (const part of req) {
    length += part.length
    requireThat(length < 210000, '请求内容过长', 413)
    chunks.push(part)
  }
  let data
  try {
    data = JSON.parse(Buffer.concat(chunks).toString())
  } catch {
    throw new Failure('无法解析请求')
  }
  const parsed = schema.safeParse(data)
  requireThat(parsed.success, '请核对填写内容及长度')
  return parsed.data
}

function json(res: ServerResponse, obj: unknown, code = 200) {
  res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8' })
  res.end(JSON.stringify(obj))
}

type Options = {
  dir: string
  port: number
  host: string
  cert?: string
  key?: string
  storageKey?: string
  directOrigin?: string | true
  relay?: BridgeOptions
  requirePQ?: boolean
  onLocalStop?: () => Promise<void>
}

export async function startServer(options: Options) {
  const tls = await tlsFiles(options.dir, options.cert, options.key, options.host)
  let direct: Direct | undefined
  if (options.directOrigin !== undefined) {
    const hostname = options.host.includes(':') ? '[' + options.host + ']' : options.host
    const url =
      options.directOrigin === true ? 'https://' + hostname + ':' + options.port : options.directOrigin
    direct = certifiedAddress(url, tls.cert, true)
    requireThat(!options.relay || direct.url !== origin(options.relay.url), '直连和中继需要不同的入口')
  }
  const db = new Vault(options.dir, options.storageKey, true)
  const security = await (async () => {
    try {
      const audit = journal(db)
      const relay = await pinRelay(db, options.relay)
      const keys = await tunnelKeys(db)
      const signing = identity(db)
      const pin = await fingerprint(signing.publicKeys)
      const relayPin = relay ? await fingerprint(relay) : undefined
      const admission = new Admission(signing, {
        coordinator: signing.publicKeys,
        certificate: keys.certificate,
        relay,
      })
      return { audit, keys, signing, pin, relayPin, admission }
    } catch (e) {
      db.close()
      throw e
    }
  })()
  const { audit, keys, signing, pin, relayPin, admission } = security
  const registry = new Registry(db)
  db.atomic(() => {
    if (registry.beginVerifiedPairing()) audit('identity', 'changed')
  })
  const hub = new Hub(registry)
  const exchange = new Exchange(registry, hub, pin, relayPin)
  const failures = new Map<string, number[]>()
  const streams = new WebSocketServer({
    noServer: true,
    maxPayload: maxFrame,
    perMessageDeflate: false,
  })
  const alive = new Set<WebSocket>()
  function refresh(sid?: string) {
    exchange.changed(sid)
  }
  hub.changed = refresh

  async function finish(purpose: Destination, box: z.infer<typeof lockbox>, channel?: string) {
    const request = await admission.unlock(purpose, box, channel)
    if (purpose !== 'pair') {
      const result = (() => {
        if (purpose === 'upgrade') {
          const input = z
            .strictObject({
              token: z.string().length(43),
              keys: publicPair,
              seed: z.string().regex(/^[\w-]{43}$/),
            })
            .parse(request.body)
          return registry.upgrade(input.token, input.keys, input.seed)
        }
        const input = pairing.extend({ keys: publicPair }).parse(request.body)
        requireSafe(input.name)
        return registry.addNode(input.name, input.code, input.keys)
      })()

      audit('pair', 'accepted', result.id)
      refresh(result.space)
      return request.respond({ ...result, coordinator: signing.publicKeys })
    }
    const input = pairing.extend({ publicKey: devicePublic }).parse(request.body)
    requireSafe(input.name)
    const { user, token, seed, route } = registry.addClient(input.name, input.code, input.publicKey)

    audit('pair', 'accepted', user.id)
    if (user.owner) hub.refreshSigners()
    refresh()
    return request.respond({ user, seed, route, token, ...(channel && direct ? { direct } : {}) })
  }

  async function route(req: IncomingMessage, res: ServerResponse) {
    res.setHeader('Cache-Control', 'no-store')
    res.setHeader('Content-Security-Policy', "default-src 'none'; frame-ancestors 'none'")
    res.setHeader('X-Content-Type-Options', 'nosniff')
    res.setHeader('X-Frame-Options', 'DENY')
    res.setHeader('Referrer-Policy', 'no-referrer')
    res.setHeader('Permissions-Policy', 'camera=(), microphone=(), geolocation=()')
    requireThat(
      req.headers.origin === undefined &&
        req.headers.cookie === undefined &&
        !Object.keys(req.headers).some((k) => k.startsWith('sec-fetch-')),
      '仅支持原生设备协议',
      403,
    )
    const path = req.url ?? ''
    requireThat(req.method === 'POST', '未找到', 404)
    if (path === '/v3/packet') {
      const parcel = await read(req, packet)
      const credential = req.headers['x-melody-session']
      requireThat(
        typeof credential === 'string' && packet.shape.route.safeParse(credential).success,
        '需要重新配对',
        401,
      )
      const user = registry.resolve(credential)
      requireThat(registry.device(parcel.route).user.id === user.id, '设备身份已变更', 401)
      return json(res, { data: await exchange.answer(parcel) })
    }
    if (['/v3/identity', '/v3/pair', '/api/identity', '/api/register', '/api/upgrade'].includes(path)) {
      const source = req.socket.remoteAddress || 'local'
      const recent = (failures.get(source) ?? []).filter((t) => t > Date.now() - 60000)
      requireThat(recent.length < 8, '配对尝试过多，请稍后重试', 429)
      failures.set(source, [...recent, Date.now()])
      try {
        if (path === '/api/identity' || path === '/v3/identity') {
          const hello = await read(req, knock)
          const native = path === '/v3/identity'
          requireThat(native === (hello.purpose === 'pair'), '客户端版本不匹配', 400)
          const result = await admission.identify(
            hello,
            native ? bind(req.socket as import('node:tls').TLSSocket) : undefined,
          )
          return json(res, result)
        }
        const purpose =
          path === '/api/upgrade' ? 'upgrade' : path === '/api/register' ? 'register' : 'pair'
        const value = await finish(purpose, await read(req, lockbox))
        failures.delete(source)
        return json(res, value)
      } catch (error) {
        audit('pair', 'denied')
        if (error instanceof z.ZodError) throw new Failure('配对内容不匹配')
        throw error
      }
    }
    throw new Failure('未找到', 404)
  }

  const server = createServer(
    {
      key: tls.key,
      cert: tls.cert,
      ...tlsPolicy(!!options.requirePQ),
      requestTimeout: 30000,
      headersTimeout: 10000,
    },
    (req, res) => {
      void route(req, res).catch((error) => {
        if (res.headersSent) return res.end()
        if (error instanceof Failure) return json(res, { error: error.message }, error.status)
        json(res, { error: '服务器未能处理请求' }, 500)
      })
    },
  )

  const disconnect = trackConnections(server)
  server.on('upgrade', (req, socket, head) => {
    const token = req.headers['x-melody-route']
    if (
      req.url !== '/node' ||
      req.headers.origin ||
      typeof token !== 'string' ||
      !addressSchema.safeParse(token).success
    )
      return socket.destroy()
    try {
      registry.nodeByRoute(token)
    } catch {
      socket.end('HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n')
      return
    }
    streams.handleUpgrade(req, socket, head, (ws) => {
      ws.on('error', () => ws.terminate())
      const link = acceptNode(
        token,
        {
          write: (raw) => {
            if (ws.readyState === WebSocket.OPEN) {
              if (ws.bufferedAmount > 3 * maxFrame) ws.terminate()
              else ws.send(raw)
            }
          },
          end: (code) => ws.close(code),
        },
        registry,
        hub,
        signing,
      )
      alive.add(ws)
      ws.on('pong', () => alive.add(ws))
      ws.on('message', (raw) => link.read(raw.toString()))
      ws.on('close', () => {
        alive.delete(ws)
        link.close()
      })
    })
  })
  const timer = setInterval(() => {
    for (const ws of streams.clients) {
      if (!alive.delete(ws)) ws.terminate()
      else if (ws.readyState === WebSocket.OPEN) ws.ping()
    }
    admission.expire()
    for (const [addr, attempts] of failures)
      if (attempts.at(-1)! < Date.now() - 60000) failures.delete(addr)
  }, 12000)
  timer.unref()
  try {
    await new Promise<void>((resolve, reject) => {
      server.once('error', reject)
      server.listen(options.port, options.host, () => {
        server.off('error', reject)
        resolve()
      })
    })
  } catch (err) {
    clearInterval(timer)
    streams.close()
    db.close()
    throw err
  }
  const address = server.address()
  requireThat(address && typeof address !== 'string', '无法启动服务')
  if (options.directOrigin === true && direct) {
    const url = new URL(direct.url)
    url.port = String(address.port)
    direct.url = url.origin
  }
  const shutdownBridge =
    options.relay &&
    bridge(
      options.relay,
      keys,
      exchange,
      (address, wire) => acceptNode(address, wire, registry, hub, signing),
      audit,
      (state) => {
        exchange.setRelay(state)
        refresh()
      },
      relayEnrollment(admission, finish, () => audit('pair', 'denied')),
    )
  const releaseControl = options.onLocalStop
    ? localControl(db, options.onLocalStop, { port: address.port, fingerprint: tls.fingerprint })
    : undefined
  return {
    pin,
    relayPin,
    direct,
    tunnelCertificate: keys.certificate,
    port: address.port,
    cert: tls.cert,
    fingerprint: tls.fingerprint,
    certFile: tls.certFile,
    issue: (type: 'owner' | 'node', space?: string) => ({ ...registry.issue(type, space), pin }),
    initial: () => registry.data().spaces[0]!,
    async close() {
      exchange.close()
      shutdownBridge?.()
      clearInterval(timer)
      const stopped = new Promise<void>((resolve) => streams.close(() => resolve()))
      for (const ws of streams.clients) ws.terminate()
      const done = new Promise<void>((resolve) => server.close(() => resolve()))
      disconnect()
      await Promise.all([stopped, done])
      releaseControl?.()
      db.close()
    },
  }
}
