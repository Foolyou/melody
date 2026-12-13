import { execFile, spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { Failure } from '../errors.js'

export type Json = Record<string, unknown>
export function object(value: unknown): Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Json) : {}
}
export const string = (v: unknown) => (typeof v === 'string' ? v : '')
export const array = (v: unknown): Json[] => (Array.isArray(v) ? v.map(object) : [])
export type RpcId = string | number
const standardEnvironment =
  /^(?:HOME|USERPROFILE|HOMEDRIVE|HOMEPATH|LOCALAPPDATA|APPDATA|PROGRAMDATA|PROGRAMFILES(?:\(x86\))?|SYSTEMROOT|WINDIR|COMSPEC|PATH|PATHEXT|USERNAME|USER|LOGNAME|TMP|TEMP|TMPDIR|LANG|LANGUAGE|LC_\w+|TZ|SHELL|XDG_(?:CONFIG|DATA|CACHE|RUNTIME)_HOME|XDG_RUNTIME_DIR|CODEX_HOME|SSL_CERT_FILE|SSL_CERT_DIR|NODE_EXTRA_CA_CERTS|HTTPS?_PROXY|ALL_PROXY|NO_PROXY)$/i
export function runtimeEnvironment(source: NodeJS.ProcessEnv = process.env) {
  return Object.fromEntries(Object.entries(source).filter(([k]) => standardEnvironment.test(k)))
}
type Reply = {
  method: string
  ok: (v: Json) => void
  fail: (err: Failure) => void
  timer: NodeJS.Timeout
}

export class CodexTransport {
  private process: ChildProcessWithoutNullStreams
  private next = 0
  private pending = new Map<number, Reply>()
  private ended = false
  readonly ready: Promise<void>
  notify: (method: string, params: Json, request?: RpcId) => void = () => {}
  onEnd: () => void = () => {}

  constructor(cwd: string, command = 'codex', args = ['app-server', '--stdio']) {
    const env = runtimeEnvironment()
    this.process = spawn(command, args, { cwd, env, windowsHide: true, stdio: 'pipe' })
    this.process.stderr.resume()
    this.process.stdin.on('error', () => this.stop())
    this.process.once('error', () => this.stop())
    this.process.once('exit', () => this.stop())
    createInterface({ input: this.process.stdout, crlfDelay: Infinity }).on('line', (line) => {
      try {
        this.parse(object(JSON.parse(line)))
      } catch {
        this.stop()
      }
    })
    this.ready = this.call(
      'initialize',
      {
        clientInfo: { name: 'melody', title: 'Melody', version: '0.1.0' },
        capabilities: { experimentalApi: true },
      },
      25000,
    ).then(() => {
      this.send({ method: 'initialized' })
    })
  }

  private parse(msg: Json) {
    if (this.ended) return
    if (typeof msg.method === 'string') {
      const request = typeof msg.id === 'string' || typeof msg.id === 'number' ? msg.id : undefined
      this.notify(msg.method, object(msg.params), request)
      return
    }
    if (typeof msg.id !== 'number') return
    const item = this.pending.get(msg.id)
    if (!item) return
    this.pending.delete(msg.id)
    clearTimeout(item.timer)
    if (msg.error) {
      const code = object(msg.error).code
      item.fail(new Failure('Codex 未接受请求' + (typeof code === 'number' ? '（' + code + '）' : '')))
    } else item.ok(object(msg.result))
  }

  private send(payload: Json) {
    if (this.ended) throw new Failure('Codex 进程已结束')
    this.process.stdin.write(JSON.stringify(payload) + '\n')
  }

  call(method: string, params: Json, timeout = 30000): Promise<Json> {
    if (this.ended) return Promise.reject(new Failure('Codex 进程已结束'))
    const id = ++this.next
    return new Promise((ok, fail) => {
      const timer = setTimeout(() => {
        this.pending.delete(id)
        fail(new Failure('Codex 响应超时，请核对原任务'))
      }, timeout)
      this.pending.set(id, { method, ok, fail, timer })
      this.send({ id, method, params })
    })
  }

  respond(id: RpcId, result?: Json) {
    if (result) this.send({ id, result })
    else this.send({ id, error: { code: -32601, message: 'Unsupported request' } })
  }

  stop() {
    if (this.ended) return
    this.ended = true
    const initializing = [...this.pending.values()].some(
      (entry) => entry.method === 'thread/start' || entry.method === 'thread/resume',
    )
    for (const entry of this.pending.values()) {
      clearTimeout(entry.timer)
      entry.fail(new Failure('Codex 连接已结束'))
    }
    this.pending.clear()
    const alive = () => this.process.exitCode === null && this.process.signalCode === null
    const finish = () => {
      this.process.stdin.end()
      this.process.stdout.destroy()
      this.process.stderr.destroy()
      if (alive())
        setTimeout(() => {
          if (alive()) this.process.kill()
        }, 3000).unref()
    }
    if (
      process.platform === 'win32' &&
      process.env.SystemRoot &&
      initializing &&
      this.process.pid &&
      alive()
    ) {
      execFile(
        join(process.env.SystemRoot, 'System32', 'taskkill.exe'),
        ['/T', '/F', '/PID', String(this.process.pid)],
        { windowsHide: true, timeout: 8000 },
        finish,
      )
    } else finish()
    this.onEnd()
  }
}
