import { introduce, type Destination } from '../src/security/admission.js'
import type { BridgeOptions } from '../src/server/bridge.js'
import type { Relay } from '../src/relay/wire.js'
import { request } from 'node:https'
import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdtempDisposableSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { startServer } from '../src/server/http.js'
import { startManager } from '../src/manager/link.js'
import { clientKeys, pack, unpack, importRoot, type Device } from '../src/security/channel.js'
import type { Call } from '../src/security/intent.js'
import { action as parseAction } from '../src/protocol.js'
import type { Action, Result } from '../src/protocol.js'
import type { View } from '../src/model.js'
import type { Engine } from '../src/manager/engine.js'
import type { Vault } from '../src/storage.js'

export class Client {
  private base: string
  private cert: Buffer
  private credential = ''
  space = ''
  device?: Device
  constructor(
    url: string,
    cert: Buffer,
    readonly pin = '',
    private approve?: (user: View['me']) => Promise<void>,
  ) {
    this.base = url
    this.cert = cert
  }
  fetch(
    path: string,
    body?: unknown,
    headers: Record<string, string> = {},
  ): Promise<{ code: number; data: unknown }> {
    return new Promise((resolve, reject) => {
      let phase = 'connect'
      const req = request(
        this.base + path,
        {
          method: body ? 'POST' : 'GET',
          ca: this.cert,
          agent: false,
          headers: {
            'content-type': 'application/json',
            'x-melody': '1',
            ...(this.credential && path === '/v3/packet' ? { 'x-melody-session': this.credential } : {}),
            ...headers,
          },
        },
        (res) => {
          phase = 'receiving'
          if (res.headers['set-cookie']) reject(new Error('Unexpected browser credential'))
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
      req.on('socket', (socket) =>
        socket.once('secureConnect', () => {
          phase = 'TLS ready'
        }),
      )
      req.on('finish', () => {
        phase = 'awaiting response'
      })
      req.setTimeout(5000, () => {
        const route = [
          '/v3/pair',
          '/api/identity',
          '/v3/identity',
          '/api/register',
          '/api/upgrade',
          '/v3/packet',
        ].includes(path)
          ? path
          : 'other'
        req.destroy(new Error('HTTPS timeout · ' + route + ' · ' + phase))
      })
      req.on('error', reject)
      req.end(body ? JSON.stringify(body) : undefined)
    })
  }
  async enroll(purpose: Destination, body: unknown, pin = this.pin) {
    const hello = await introduce(purpose, pin, async (path, input) => {
      const res = await this.fetch(path, input)
      if (res.code !== 200) throw new Error('Admission failed: ' + res.code)
      return res.data
    })
    return { data: await hello.finish(body), profile: hello.profile }
  }
  async pair(code: string, name = '客户端', confirm = true) {
    const keys = await clientKeys()
    const result = await this.enroll('pair', { code, name, publicKey: keys.publicKey })
    const enrollment = result.data as { user: View['me']; token: string; seed: string; route: string }
    const { user, seed, route } = enrollment
    this.credential = enrollment.token
    this.device = {
      id: user.id,
      signing: keys.signing,
      root: await importRoot(seed),
      route,
      profile: result.profile,
    }
    this.space = user.space
    if (user.pending) {
      if (!confirm) return this
      if (!this.approve) throw new Error('No management client')
      await this.approve(user)
    }
    this.space = (await this.view()).space.id
    return this
  }
  async submit(call: Call, scope?: View['space']) {
    if (!this.device) throw new Error('No device identity')
    const { parcel, nonce } = await pack(this.device, call, scope)
    const res = await this.fetch('/v3/packet', parcel)
    if (res.code !== 200) return res
    const envelope = await unpack(this.device, nonce, (res.data as { data: string }).data)
    return { code: envelope.code, data: envelope.value }
  }
  async view(session = ''): Promise<View> {
    const result = await this.submit({ type: 'state', space: this.space, session })
    if (result.code !== 200) throw new Error('State unavailable: ' + result.code)
    return result.data as View
  }
  async action(action: Action, key: string = randomUUID()): Promise<Result> {
    const a = parseAction.safeParse(action)
    const input = { space: this.space, request: key, action: a.success ? a.data : action }
    const scope = (await this.view()).space
    const r = await this.submit({ type: 'action', input }, scope)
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
    relay?: BridgeOptions
    directOrigin?: string | true
    requirePQ?: boolean
  } = {},
) {
  const temporary = options.state ? undefined : mkdtempDisposableSync(join(tmpdir(), 'melody-fixture-'))
  const root = options.state || temporary!.path
  const project = options.project || join(root, 'project')
  mkdirSync(project, { recursive: true })
  const config = {
    host: options.listen || '127.0.0.1',
    port: options.port || 0,
    dir: join(root, 'server'),
    relay: options.relay,
    directOrigin: options.directOrigin,
    requirePQ: options.requirePQ,
  }
  let server = await startServer(config)
  const url = 'https://' + config.host + ':' + server.port
  const client = () =>
    new Client(url, server.cert, server.pin, async (user) => {
      const scope = owner.space
      owner.space = user.space
      try {
        await owner.action({ type: 'confirmClient', client: user.id, fingerprint: user.fingerprint! })
      } finally {
        owner.space = scope
      }
    })
  const owner: Client = await client().pair(server.issue('owner').code, '管理端')
  const managers = new Set<ReturnType<typeof startManager> extends Promise<infer T> ? T : never>()
  const register = async (
    name: string,
    extra: {
      dir?: string
      roots?: Record<string, string>
      tags?: string[]
      probes?: Record<string, string>
      client?: Client
      relay?: Relay
      status?: (value: string) => void
      customEngine?: (db: Vault) => Engine
    } = {},
  ) => {
    const client = extra.client ?? owner
    const dir = extra.dir ?? join(root, name)
    const manager = await startManager({
      name,
      url,
      ca: server.cert,
      pin: server.pin,
      engine: extra.customEngine ?? engine,
      dir,
      roots: extra.roots ?? { garden: project },
      tags: extra.tags ?? [],
      probes: extra.probes,
      native: !!options.native,
      write: !!options.write,
      relay: extra.relay,
      route: extra.relay ? 'relay' : undefined,
      tunnelCertificate: extra.relay ? server.tunnelCertificate : undefined,
      status: extra.status,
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
    client,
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
