import { readFileSync } from 'node:fs'
import { basename, extname, join } from 'node:path'
import type { IncomingMessage, ServerResponse } from 'node:http'
import { createServer } from 'node:https'
import { WebSocketServer, WebSocket } from 'ws'
import { z } from 'zod'
import { requireSafe } from '../guard.js'
import { Failure, requireThat } from '../errors.js'
import { envelope, pairing, toServer } from '../protocol.js'
import { Vault } from '../storage.js'
import { Registry } from './registry.js'
import { Hub } from './hub.js'
import { localControl } from './local.js'
import { tlsPolicy } from '../tls-policy.js'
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
    requireThat(length < 131072, '请求内容过长', 413)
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
}
function staticFile(base: string, path: string, res: ServerResponse) {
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
    content = readFileSync(join(base, path.startsWith('/assets/') ? 'assets' : '', name))
  } catch {
    throw new Failure('客户端尚未构建或资源不可用', 404)
  }
  res.writeHead(200, {
    'Content-Type': mime,
    'Cache-Control': path.startsWith('/assets/') ? 'private,max-age=86400,immutable' : 'no-store',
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
  requirePQ?: boolean
  onLocalStop?: () => Promise<void>
}

export async function startServer(options: Options) {
  const tls = await tlsFiles(options.dir, options.cert, options.key, options.host)
  const db = new Vault(options.dir, options.storageKey, true)
  const registry = new Registry(db)
  const hub = new Hub(registry)
  const watchers = new Map<ServerResponse, { client: string; sid: string }>()
  const failures = new Map<string, number[]>()
  const streams = new WebSocketServer({
    noServer: true,
    maxPayload: 4 * 1024 * 1024,
    perMessageDeflate: false,
  })
  const alive = new Set<WebSocket>()
  function refresh(sid?: string) {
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
      "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; form-action 'self'; base-uri 'none'; frame-ancestors 'none'; object-src 'none'",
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
    if (req.method === 'GET' && !path.startsWith('/api/')) return staticFile(options.web, path, res)
    if (req.method === 'POST' && (path === '/api/pair' || path === '/api/register')) {
      const source = req.socket.remoteAddress || 'local'
      const recent = (failures.get(source) ?? []).filter((t) => t > Date.now() - 60000)
      requireThat(recent.length < 8, '配对尝试过多，请稍后重试', 429)
      failures.set(source, [...recent, Date.now()])
      const input = await read(req, pairing)
      requireSafe(input.name)
      if (path === '/api/register') {
        const result = registry.addNode(input.name, input.code)
        failures.delete(source)
        refresh(result.space)
        return json(res, result)
      }
      const { user, token } = registry.addClient(input.name, input.code)
      failures.delete(source)
      res.setHeader(
        'Set-Cookie',
        cookieName + '=' + token + '; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=2592000',
      )
      refresh()
      return json(res, user)
    }
    const me = registry.resolve(session(req))
    const sid = url.searchParams.get('space') || undefined
    if (req.method === 'GET' && path === '/api/state') {
      return json(res, registry.view(me, sid, url.searchParams.get('session') || undefined))
    }
    if (req.method === 'GET' && path === '/api/events') {
      requireThat(sid && registry.permits(me.id, sid), '需要指定空间', 403)
      res.writeHead(200, { 'Content-Type': 'text/event-stream', 'X-Accel-Buffering': 'no' })
      watchers.set(res, { client: me.id, sid })
      res.on('close', () => watchers.delete(res))
      res.write('retry: 2500\ndata: ready\n\n')
      return
    }
    if (req.method === 'POST' && path === '/api/action') {
      const input = await read(req, envelope)
      return json(res, hub.action(me, input))
    }
    if (req.method === 'POST' && path === '/api/logout') {
      await read(req, z.strictObject({}))
      hub.logout(me)
      res.setHeader('Set-Cookie', cookieName + '=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0')
      refresh()
      return json(res, {})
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

  server.on('upgrade', (req, socket, head) => {
    const auth = req.headers.authorization
    if (req.url !== '/node' || req.headers.origin || !auth?.startsWith('Bearer '))
      return socket.destroy()
    const token = auth.slice(7)
    try {
      registry.resolveNode(token)
    } catch {
      socket.end('HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n')
      return
    }
    streams.handleUpgrade(req, socket, head, (ws) => {
      const link = hub.connect(token, {
        send: (obj) => {
          if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(obj))
        },
        end: () => ws.close(4003, 'revoked'),
      })
      alive.add(ws)
      ws.on('pong', () => alive.add(ws))
      ws.on('message', (raw) => {
        try {
          link.receive(toServer.parse(JSON.parse(raw.toString())))
        } catch {
          ws.close(4000, 'invalid message')
        }
      })
      ws.on('close', () => {
        alive.delete(ws)
        link.close()
      })
      ws.on('error', () => ws.terminate())
    })
  })
  const timer = setInterval(() => {
    for (const ws of streams.clients) {
      if (!alive.delete(ws)) ws.terminate()
      else if (ws.readyState === WebSocket.OPEN) ws.ping()
    }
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
  const releaseControl = options.onLocalStop
    ? localControl(db, options.onLocalStop, { port: address.port, fingerprint: tls.fingerprint })
    : undefined
  return {
    port: address.port,
    cert: tls.cert,
    fingerprint: tls.fingerprint,
    certFile: tls.certFile,
    issue: (type: 'owner' | 'node', space?: string) => registry.issue(type, space),
    initial: () => registry.data().spaces[0]!,
    async close() {
      clearInterval(timer)
      for (const res of watchers.keys()) res.end()
      const stopped = new Promise<void>((resolve) => streams.close(() => resolve()))
      for (const ws of streams.clients) ws.terminate()
      const done = new Promise<void>((resolve) => server.close(() => resolve()))
      server.closeAllConnections()
      await Promise.all([stopped, done])
      releaseControl?.()
      db.close()
    },
  }
}
