import { request } from 'node:https'
import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdtempDisposableSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { startServer } from '../src/server/http.js'
import { startManager } from '../src/manager/link.js'
import type { Action, Result } from '../src/protocol.js'
import type { View } from '../src/model.js'
import type { Engine } from '../src/manager/engine.js'
import type { Vault } from '../src/storage.js'

export class Client {
  private base: string
  private cert: Buffer
  private cookie = ''
  space = ''
  constructor(url: string, cert: Buffer) {
    this.base = url
    this.cert = cert
  }
  fetch(
    path: string,
    body?: unknown,
    headers: Record<string, string> = {},
  ): Promise<{ code: number; data: unknown }> {
    return new Promise((resolve, reject) => {
      const req = request(
        this.base + path,
        {
          method: body ? 'POST' : 'GET',
          ca: this.cert,
          agent: false,
          headers: {
            'content-type': 'application/json',
            'x-melody': '1',
            cookie: this.cookie,
            ...headers,
          },
        },
        (res) => {
          const set = res.headers['set-cookie']?.[0]
          if (set) this.cookie = set.split(';')[0]!
          let data = ''
          res.on('data', (part) => {
            data += String(part)
          })
          res.on('end', () => {
            try {
              resolve({ code: res.statusCode!, data: JSON.parse(data) })
            } catch {
              reject(new Error('Expected a JSON response'))
            }
          })
        },
      )
      req.setTimeout(5000, () => req.destroy(new Error('HTTPS timeout')))
      req.on('error', reject)
      req.end(body ? JSON.stringify(body) : undefined)
    })
  }
  async pair(code: string, name = '浏览器') {
    const result = await this.fetch('/api/pair', { code, name })
    if (result.code !== 200) throw new Error('Pair failed: ' + result.code)
    this.space = (await this.view()).space.id
    return this
  }
  async view(session = ''): Promise<View> {
    const result = await this.fetch('/api/state?space=' + this.space + '&session=' + session)
    if (result.code !== 200) throw new Error('State unavailable: ' + result.code)
    return result.data as View
  }
  async action(action: Action, key: string = randomUUID()): Promise<Result> {
    const r = await this.fetch('/api/action', { space: this.space, request: key, action })
    if (r.code !== 200)
      throw new Error(action.type + ' ' + r.code + ' ' + (r.data as { error: string }).error)
    return r.data as Result
  }
  async until(check: (s: View) => boolean, session = '', limit = 8000) {
    const end = Date.now() + limit
    let v = await this.view(session)
    while (!check(v)) {
      if (Date.now() > end)
        throw new Error(
          'Expected state unavailable: ' + (v.focus?.phase ?? 'unknown') + ' ' + (v.focus?.info ?? ''),
        )
      await delay(35)
      v = await this.view(session)
    }
    return v
  }
}

export async function harness(
  engine?: (db: Vault) => Engine,
  options: {
    state?: string
    project?: string
    port?: number
    listen?: string
    write?: boolean
    native?: boolean
  } = {},
) {
  const temporary = options.state ? undefined : mkdtempDisposableSync(join(tmpdir(), 'melody-fixture-'))
  const root = options.state || temporary!.path
  const project = options.project || join(root, 'project')
  mkdirSync(project, { recursive: true })
  const config = {
    host: options.listen || '127.0.0.1',
    port: options.port || 0,
    web: join(process.cwd(), 'dist/web'),
    dir: join(root, 'server'),
  }
  let server = await startServer(config)
  const url = 'https://' + config.host + ':' + server.port
  const browser = () => new Client(url, server.cert)
  const owner = await browser().pair(server.issue('owner').code, '管理端')
  const managers = new Set<ReturnType<typeof startManager> extends Promise<infer T> ? T : never>()
  const register = async (
    name: string,
    extra: {
      dir?: string
      roots?: Record<string, string>
      tags?: string[]
      probes?: Record<string, string>
      client?: Client
      customEngine?: (db: Vault) => Engine
    } = {},
  ) => {
    const client = extra.client ?? owner
    const dir = extra.dir ?? join(root, name)
    const manager = await startManager({
      name,
      url,
      ca: server.cert,
      engine: extra.customEngine ?? engine,
      dir,
      roots: extra.roots ?? { garden: project },
      tags: extra.tags ?? [],
      probes: extra.probes,
      native: !!options.native,
      write: !!options.write,
      enroll: async () => (await client.action({ type: 'pair', target: 'node' })).code!,
    })
    managers.add(manager)
    await client.until((v) => v.space.machines.some((m) => m.id === manager.id && m.online), '', 35000)
    return manager
  }
  const approve = async (node: string, allowModel = true, allowNative = false, tags: string[] = []) =>
    owner.action({ type: 'manage', node, allowModel, allowNative, busy: false, tags })
  return {
    root,
    project,
    config,
    url,
    owner,
    browser,
    register,
    approve,
    get server() {
      return server
    },
    async restart(offline?: () => Promise<void>) {
      const port = server.port
      await server.close()
      try {
        await offline?.()
      } finally {
        server = await startServer({ ...config, port })
      }
    },
    async close() {
      for (const manager of managers) manager.close()
      await delay(30)
      await server.close()
      temporary?.remove()
    },
  }
}

export function repository(root: string, text: string) {
  const path = mkdtempSync(join(root, 'repository-'))
  const git = (...args: string[]) =>
    execFileSync('git', args, { cwd: path, encoding: 'utf8', windowsHide: true })
  git('init', '-q')
  git('config', 'core.autocrlf', 'false')
  git('config', 'core.hooksPath', '/dev/null')
  writeFileSync(join(path, 'test.md'), text + '\n')
  git('add', 'test.md')
  git(
    '-c',
    'user.name=Fixture',
    '-c',
    'user.email=fixture@example.invalid',
    '-c',
    'commit.gpgSign=false',
    'commit',
    '-qm',
    'Fixture',
  )
  return { path, version: git('rev-parse', 'HEAD').trim() }
}

export const newBot = (
  name: string,
  host: string,
  nodes: string[] = [host],
  partners: string[] = [],
) => ({
  type: 'saveBot' as const,
  bot: '',
  name,
  host,
  project: 'garden',
  nodes,
  partners,
  persona: '',
  memory: '',
  requires: [],
  preferred: '',
})
export const newSession = (node: string, bot = '', name = '试验会话', independent = !bot) => ({
  type: 'session' as const,
  node,
  bot,
  name,
  independent,
  project: 'garden',
})
export const send = (session: string, text: string, mode: 'chat' | 'plan' = 'chat') => ({
  type: 'send' as const,
  session,
  text,
  mode,
  node: '',
  requires: [],
})
