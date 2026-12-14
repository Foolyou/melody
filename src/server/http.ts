import { existsSync, readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { basename, extname, join } from 'node:path'
import type { IncomingMessage, ServerResponse } from 'node:http'
import { createServer } from 'node:https'
import { WebSocketServer, WebSocket } from 'ws'
import { z } from 'zod'
import { requireSafe } from '../guard.js'
import { Failure, requireThat } from '../errors.js'
import { fingerprint, knock, lockbox } from '../security/admission.js'
import { Admission } from './admission.js'
import { tunnelKeys } from '../security/certificate.js'
import { journal } from '../security/audit.js'
import { pinRelay } from '../relay/keys.js'
import { identity, publicPair } from '../security/identity.js'
import { maxFrame } from '../security/stream.js'
import { origin, packet, address as addressSchema } from '../relay/wire.js'
import { bridge, type BridgeOptions } from './bridge.js'
import { Exchange } from './exchange.js'
import { acceptNode } from './nodes.js'
import { webPublic, pairing } from '../protocol.js'
import { Vault } from '../storage.js'
import { Registry } from './registry.js'
import { Hub } from './hub.js'
import { localControl } from './local.js'
import { tlsPolicy, trackConnections } from '../tls-policy.js'
import { offlineShell } from './shell.js'
import { tlsFiles } from './tls.js'

const cookieName = '__Host-melody'
function session(req: IncomingMessage) {
  return (
    (req.headers.cookie || '')
      .split(';')
      .map((s) => s.trim())
      .find((s) => s.startsWith(cookieName + '='))
      ?.slice(cookieName.length + 1) ?? ''
  )
}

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

const types: Record<string, string> = {
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.html': 'text/html',
  '.png': 'image/png',
  '.wasm': 'application/wasm',
  '.txt': 'text/plain',
}
function staticFile(base: string, path: string, res: ServerResponse, encoding = '') {
  const name = path === '/' ? 'index.html' : basename(path)
  requireThat(
    path === '/' || path === '/mark.svg' || (/^\/assets\/[\w.-]+$/.test(path) && !name.startsWith('.')),
    '未找到',
    404,
  )
  const mime = types[extname(name)]
  requireThat(mime, '未找到', 404)
  let content: Buffer
  try {
    const file = join(base, path.startsWith('/assets/') ? 'assets' : '', name)
    const compressed =
      name === 'session.wasm' &&
      encoding
        .split(',')
        .some((item) =>
          /^gzip\s*(?:;\s*q=(?:1(?:\.0{1,3})?|0\.(?=\d*[1-9])\d{1,3}))?$/i.test(item.trim()),
        ) &&
      existsSync(file + '.gz')
    if (name === 'session.wasm') res.setHeader('Vary', 'Accept-Encoding')
    if (compressed) res.setHeader('Content-Encoding', 'gzip')
    content = readFileSync(compressed ? file + '.gz' : file)
  } catch {
    throw new Failure('客户端尚未构建或资源不可用', 404)
  }
  res.writeHead(200, {
    'Content-Type': mime,
    'Cache-Control':
      path.startsWith('/assets/') &&
      !['go.js', 'pipe.js', 'secure-worker.js', 'session.wasm', 'LICENSE.txt'].includes(name)
        ? 'private,max-age=86400,immutable'
        : 'no-store',
  })
  res.end(content)
}

type Options = {
  dir: string
  web: string
  port: number
  host: string
  cert?: string
  key?: string
  storageKey?: string
  relay?: BridgeOptions
  requirePQ?: boolean
  onLocalStop?: () => Promise<void>
}

export async function startServer(options: Options) {
  const relay = options.relay && origin(options.relay.url)
  const transport = join(options.web, 'assets', 'pipe.js')
  const source =
    relay && existsSync(transport)
      ? " 'sha256-" + createHash('sha256').update(readFileSync(transport)).digest('base64') + "'"
      : ''
  const tls = await tlsFiles(options.dir, options.cert, options.key, options.host)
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
  const watchers = new Map<ServerResponse, { client: string; sid: string }>()
  const failures = new Map<string, number[]>()
  const streams = new WebSocketServer({
    noServer: true,
    maxPayload: maxFrame,
    perMessageDeflate: false,
  })
  const alive = new Set<WebSocket>()
  function refresh(sid?: string) {
    exchange.changed(sid)
    for (const [res, sub] of watchers) {
      if (!registry.permits(sub.client, sub.sid)) {
        res.end('event: revoked\ndata: 1\n\n')
        watchers.delete(res)
      } else if (!sid || sid === sub.sid) {
        if (!res.write('data: changed\n\n')) res.end()
      }
    }
  }
  hub.changed = refresh

  async function route(req: IncomingMessage, res: ServerResponse) {
    res.setHeader('Cache-Control', 'no-store')
    res.setHeader(
      'Content-Security-Policy',
      "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'" +
        source +
        "; worker-src 'self'; frame-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'" +
        (relay ? ' ' + relay.replace(/^https:/, 'wss:') : '') +
        "; img-src 'self' data:; form-action 'self'; base-uri 'none'; frame-ancestors 'none'; object-src 'none'",
    )
    res.setHeader('X-Content-Type-Options', 'nosniff')
    res.setHeader('X-Frame-Options', 'DENY')
    res.setHeader('Referrer-Policy', 'no-referrer')
    res.setHeader('Permissions-Policy', 'camera=(), microphone=(), geolocation=()')
    requireThat(
      !req.headers.origin || req.headers.origin === 'https://' + req.headers.host,
      '来源不匹配',
      403,
    )
    requireThat(
      !req.headers['sec-fetch-site'] ||
        ['none', 'same-origin'].includes(String(req.headers['sec-fetch-site'])) ||
        (req.method === 'GET' &&
          req.url === '/' &&
          req.headers['sec-fetch-mode'] === 'navigate' &&
          req.headers['sec-fetch-dest'] === 'document'),
      '请从本机入口打开',
      403,
    )
    const url = new URL(req.url ?? '/', 'https://localhost')
    const path = url.pathname
    if (req.method === 'GET' && path === '/offline.js') {
      const worker = offlineShell(options.web, relay)
      res.writeHead(200, { 'Content-Type': 'text/javascript; charset=utf-8' })
      res.end(worker)
      return
    }
    if (req.method === 'GET' && !path.startsWith('/api/'))
      return staticFile(options.web, path, res, req.headers['accept-encoding'])
    if (req.method === 'POST' && path === '/api/packet') {
      const parcel = await read(req, packet)
      const user = registry.resolve(session(req))
      requireThat(registry.device(parcel.route).user.id === user.id, '设备身份已变更', 401)
      return json(res, { data: await exchange.answer(parcel) })
    }
    if (
      req.method === 'POST' &&
      ['/api/identity', '/api/pair', '/api/register', '/api/upgrade'].includes(path)
    ) {
      const source = req.socket.remoteAddress || 'local'
      const recent = (failures.get(source) ?? []).filter((t) => t > Date.now() - 60000)
      requireThat(recent.length < 8, '配对尝试过多，请稍后重试', 429)
      failures.set(source, [...recent, Date.now()])
      try {
        if (path === '/api/identity') {
          const result = await admission.identify(await read(req, knock))
          return json(res, result)
        }
        const purpose =
          path === '/api/upgrade' ? 'upgrade' : path === '/api/register' ? 'register' : 'pair'
        const request = await admission.unlock(purpose, await read(req, lockbox))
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
          failures.delete(source)
          audit('pair', 'accepted', result.id)
          refresh(result.space)
          return json(res, await request.respond({ ...result, coordinator: signing.publicKeys }))
        }
        const input = pairing.extend({ publicKey: webPublic }).parse(request.body)
        requireSafe(input.name)
        const { user, token, seed, route } = registry.addClient(input.name, input.code, input.publicKey)
        failures.delete(source)
        audit('pair', 'accepted', user.id)
        res.setHeader(
          'Set-Cookie',
          cookieName + '=' + token + '; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=2592000',
        )
        if (user.owner) hub.refreshSigners()
        refresh()
        return json(res, await request.respond({ user, seed, route }))
      } catch (error) {
        audit('pair', 'denied')
        if (error instanceof z.ZodError) throw new Failure('配对内容不匹配')
        throw error
      }
    }
    const me = registry.resolve(session(req))
    const sid = url.searchParams.get('space') || undefined
    if (req.method === 'GET' && path === '/api/events') {
      requireThat(sid && registry.permits(me.id, sid), '需要指定空间', 403)
      res.writeHead(200, { 'Content-Type': 'text/event-stream', 'X-Accel-Buffering': 'no' })
      watchers.set(res, { client: me.id, sid })
      res.on('close', () => watchers.delete(res))
      res.write('retry: 2500\ndata: ready\n\n')
      return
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
    for (const [res, v] of watchers) {
      if (!registry.permits(v.client, v.sid)) res.end('event: revoked\ndata: 1\n\n')
      else res.write(': keepalive\n\n')
    }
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
    )
  const releaseControl = options.onLocalStop
    ? localControl(db, options.onLocalStop, { port: address.port, fingerprint: tls.fingerprint })
    : undefined
  return {
    pin,
    relayPin,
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
      for (const res of watchers.keys()) res.end()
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
