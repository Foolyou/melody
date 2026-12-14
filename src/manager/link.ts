import { enrollmentChannel } from './enrollment.js'
import { strategy, type Strategy } from '../connection.js'
import { verify } from 'node:crypto'
import { fingerprint, formatPin, introduce } from '../security/admission.js'
import { journal } from '../security/audit.js'
import { pinRelay, profile } from '../relay/keys.js'
import { mismatch } from '../relay/proof.js'
import { dial } from '../relay/dial.js'
import { tunnel, type Tunnel } from '../security/tunnel.js'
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
import { deliver, origin, type Relay } from '../relay/wire.js'
import { trustCertificate } from '../security/certificate.js'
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
type Registration = Credentials & { origin: string; certificate?: string }
type Options = Environment & {
  dir: string
  storageKey?: string
  name: string
  pin?: string
  url?: string
  route?: Strategy
  tunnelCertificate?: string
  probeInterval?: number
  ca?: Buffer
  relay?: Relay
  localSpace?: string
  protect?: string[]
  enroll?: () => Promise<string>
  engine?: (db: Vault) => Engine
  interval?: number
  status?: (value: string) => void
}

class Offline extends Failure {}
function offline(error: Error) {
  return [
    'ECONNREFUSED',
    'ECONNRESET',
    'ENETUNREACH',
    'EHOSTUNREACH',
    'ENETDOWN',
    'EAI_AGAIN',
    'ENOTFOUND',
    'ETIMEDOUT',
    'EHOSTDOWN',
    'EADDRNOTAVAIL',
  ].includes((error as NodeJS.ErrnoException).code ?? '')
}
function requestAdmission(options: Options, path: string, body: unknown) {
  requireThat(options.url, '未配置直连地址')
  return new Promise<unknown>((resolve, reject) => {
    const req = request(
      new URL(path, options.url),
      {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-melody': '1' },
        ca: options.ca,
        rejectUnauthorized: true,
        ...tlsPolicy(),
      },
      (res) => {
        let data = ''
        res.setEncoding('utf-8')
        res.on('data', (chunk) => {
          data += chunk
          if (data.length > 32000) req.destroy()
        })
        res.on('end', () => {
          try {
            requireThat(res.statusCode === 200, '注册失败，请核对协调端身份和配对信息')
            resolve(JSON.parse(data))
          } catch {
            reject(new Failure('注册失败，请核对协调端身份和配对信息'))
          }
        })
        res.on('error', () => reject(new Failure('注册失败，请核对服务状态')))
      },
    )
    req.on('error', (err) =>
      reject(
        offline(err)
          ? new Offline('直连网络不可达')
          : new Failure('无法建立受信任的连接，请检查地址和 Server 证书'),
      ),
    )
    const limit = options.relay && path === '/api/identity' ? 3000 : 10000
    const deadline = setTimeout(() => {
      reject(new Offline('直连超时'))
      req.destroy()
    }, limit)
    req.once('close', () => clearTimeout(deadline))
    req.end(JSON.stringify(body))
  })
}

async function register(options: Options, keys: Pair, db: Vault, prior?: Registration) {
  const pin = options.pin
  requireThat(pin, '首次连接或升级需要通过 --coordinator-pin 提供可信终端显示的协调端指纹')
  const direct = (path: string, body: unknown) => requestAdmission(options, path, body)
  const authenticate = (request: typeof direct, channel?: string) =>
    introduce(
      prior ? 'upgrade' : 'register',
      pin,
      request,
      (peer, data, sig) => {
        requireThat(
          verify(null, data, verifyPair(peer).pq, Buffer.from(sig, 'base64url')),
          '协调端签名无效',
        )
        if (prior?.coordinator)
          requireThat(
            canonical(prior.coordinator) === canonical(peer),
            '原协调端身份已变化，拒绝自动更换',
          )
      },
      channel,
    )
  let enrollment: Awaited<ReturnType<typeof enrollmentChannel>> | undefined
  async function viaRelay() {
    requireThat(!prior, '旧版升级需要直连原协调端')
    requireThat(
      options.relay && options.tunnelCertificate,
      '中继首次登记需要来自可信协调端的连接配置 --profile',
    )
    enrollment = await enrollmentChannel(options.relay, options.tunnelCertificate)
    const intro = await authenticate(enrollment.request, enrollment.binding)
    requireThat(intro.profile.certificate === options.tunnelCertificate, '内部通道证书不匹配')
    return intro
  }
  try {
    const intro =
      !options.url || options.route === 'relay'
        ? await viaRelay()
        : await authenticate(direct).catch((error: unknown) => {
            if (error instanceof Offline && options.relay && options.route !== 'direct' && !prior)
              return viaRelay()
            throw error
          })
    if (options.relay)
      requireThat(
        intro.profile.relay && canonical(intro.profile.relay) === canonical(profile(options.relay)),
        '指定的中继与协调端认可的身份不同，未提交配对码',
      )
    if (options.relay) await pinRelay(db, options.relay)
    else if (intro.profile.relay && !db.get('pinned-relay:v2')) await pinRelay(db, intro.profile.relay)
    const form = prior
      ? { token: prior.token, keys, seed: prior.seed }
      : pairing
          .extend({ keys: publicPair })
          .parse({ name: options.name, code: await options.enroll!(), keys })
    const result = credentials.parse(await intro.finish(form))
    const { coordinator, certificate } = intro.profile
    requireThat(canonical(result.coordinator) === canonical(coordinator), '注册响应的身份已变化')
    trustCertificate(certificate)
    return { ...result, certificate }
  } finally {
    enrollment?.close()
  }
}

export async function startManager(options: Options) {
  const mode = strategy.parse(options.route ?? 'auto')
  const direct = options.url ? origin(options.url) : ''
  const relay = options.relay && origin(options.relay.url)
  requireThat((direct || relay) && relay !== direct, '中继和可信协调端需使用独立地址')
  requireThat(mode !== 'relay' || relay, '缺少中继入口')
  requireThat(mode !== 'direct' || direct, '缺少直连入口')
  if (options.tunnelCertificate) trustCertificate(options.tunnelCertificate)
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
    if (options.tunnelCertificate && registration?.certificate)
      requireThat(
        registration.certificate === options.tunnelCertificate,
        '内部通道证书变更，拒绝自动更新',
      )
    if (registration?.coordinator && options.pin)
      requireThat(
        (await fingerprint(registration.coordinator)) === formatPin(options.pin),
        '协调端身份已变化，请先在原管理端撤权并重新配对',
      )
    if (registration && registration.origin !== direct) {
      requireThat(
        options.localSpace === registration.space && options.ca,
        '该目录已经配对到另一服务，请使用独立的本地目录',
      )
      registration = { ...registration, origin: direct }
      db.put(key, registration)
    }
    worker = new Worker(db, engine, { ...options, roots })
    if (!registration?.coordinator || !registration.certificate) {
      if (!registration) requireThat(options.enroll, '请先配对设备')
      if (registration && !registration.seed) {
        registration = { ...registration, seed: ticket() }
        db.put(key, registration)
      }
      const result = await register(options, signing.publicKeys, db, registration)
      requireThat(
        !registration ||
          (registration.id === result.id &&
            registration.space === result.space &&
            registration.token === result.token &&
            registration.seed === result.seed),
        '旧设备登记与当前协调端不符',
      )
      verifyPair(result.coordinator)
      registration = { ...result, origin: direct }
      db.put(key, registration)
      journal(db)('pair', 'accepted', registration.id)
    } else await pinRelay(db, options.relay)
  } catch (err) {
    try {
      journal(db)('identity', 'denied')
    } finally {
      engine.close()
      db.close()
    }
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
  let relaySelected = mode === 'relay' || !direct
  let currentRoute: 'direct' | 'relay' | undefined
  let probing = false
  let lastWarning = ''
  function warn(message: string) {
    if (stopped || message === lastWarning) return
    lastWarning = message
    journal(db)('identity', 'denied')
    options.status?.(message)
  }
  async function probe() {
    const active = socket
    if (stopped || mode !== 'auto' || !direct || currentRoute !== 'relay' || probing || !active) return
    probing = true
    try {
      const pin = await fingerprint(bound.coordinator)
      const result = await introduce(
        'register',
        pin,
        (path, body) => requestAdmission(options, path, body),
        (peer, data, sig) => {
          requireThat(
            canonical(peer) === canonical(bound.coordinator) &&
              verify(null, data, verifyPair(peer).pq, Buffer.from(sig, 'base64url')),
            '直连身份不符',
          )
        },
      )
      requireThat(
        result.profile.certificate === bound.certificate &&
          result.profile.relay &&
          options.relay &&
          canonical(result.profile.relay) === canonical(profile(options.relay)),
        '直连配置已变更',
      )
      if (!stopped && active === socket && currentRoute === 'relay') {
        relaySelected = false
        options.status?.('直连身份已核验，正在切回')
        active.terminate()
      }
    } catch (error) {
      if (!(error instanceof Offline) && active === socket && !stopped)
        warn('直连身份核验失败，保留已核验的中继连接')
    } finally {
      probing = false
    }
  }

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
    const useRelay = relaySelected
    const dest = new URL('/node', direct || relay)
    dest.protocol = 'wss:'
    let networkFailure = false
    let denied = false
    let inner: Tunnel | undefined
    let ready = false
    const blocked = () => {
      if (stopped) return
      denied = true
      warn(useRelay ? mismatch : '直连身份核验失败，未发送工作信息。请核对已登记身份。')
    }
    const ws: WebSocket = useRelay
      ? dial(
          options.relay!,
          (peer) => {
            if (stopped || peer !== socket) return peer.terminate()
            inner = tunnel(
              {
                write: (bytes) => {
                  if (!deliver(peer, bytes)) peer.terminate()
                },
                close: () => peer.terminate(),
              },
              bound.certificate!,
              (write) => {
                if (stopped || peer !== socket) return
                write(JSON.stringify({ node: hash(bound.token) }))
                startChannel(write)
              },
              (raw) => {
                if (!stopped && peer === socket) channel?.read(raw)
              },
              blocked,
            )
          },
          blocked,
        )
      : new WebSocket(dest, {
          ca: options.ca,
          headers: { 'x-melody-route': hash(bound.token) },
          ...tlsPolicy(),
          handshakeTimeout: mode === 'auto' && relay ? 3000 : 10000,
          perMessageDeflate: false,
          maxPayload: maxFrame,
          rejectUnauthorized: true,
        })
    socket = ws
    ws.once('close', () => inner?.close())
    channel = undefined
    identified = false
    authorized = false
    if (!useRelay) ws.on('open', () => startChannel((raw) => ws.send(raw)))
    function startChannel(write: (data: string) => void) {
      if (stopped || ws !== socket) return ws.terminate()
      ready = true
      channel = stream(
        'node',
        signing,
        bound.coordinator,
        bound.seed,
        {
          write: (raw) => {
            if (ws.readyState === WebSocket.OPEN) {
              if (ws.bufferedAmount > 3 * maxFrame) ws.terminate()
              else write(raw)
            }
          },
          end: (code) => {
            if (!stopped && ws === socket && code === 4000) {
              journal(db)('connection', 'uncertain', bound.id)
              options.status?.('设备通道超时或校验失败，操作结果待核对')
            }
            ws.terminate()
          },
        },
        (raw) => {
          if (stopped || ws !== socket) return
          const message = toManager.parse(raw)
          if (message.type === 'hello') {
            requireThat(message.space === bound.space && message.node === bound.id, '授权不匹配')
            if (!identified) {
              journal(db)('connection', 'verified', bound.id)
              currentRoute = useRelay ? 'relay' : 'direct'
              lastWarning = ''
              options.status?.('已连接到 Server · 双签名已验证 · ' + (useRelay ? '中继' : '直连'))
              delay = 250
            }
            identified = true
            authorized = message.approved
          }
          worker.receive(message)
        },
        () => void announce(),
      )
    }
    ws.on('message', (raw, binary) => {
      if (stopped || ws !== socket) return
      if (useRelay) {
        if (!binary) {
          if (!ready && !inner) return
          return ws.terminate()
        }
        if (!inner || !Buffer.isBuffer(raw)) return ws.terminate()
        inner.read(raw)
      } else channel?.read(raw.toString())
    })
    ws.on('unexpected-response', (_, res) => {
      res.resume()
      if (!useRelay && res.statusCode === 401) revoke()
      else {
        blocked()
        ws.terminate()
      }
    })
    ws.on('error', (error) => {
      if (stopped || ws !== socket || useRelay) return
      if (offline(error) || error.message === 'Opening handshake has timed out') networkFailure = true
      else if (!ready) blocked()
    })
    ws.on('close', () => {
      if (stopped || ws !== socket) return
      inner?.close()
      channel?.close()
      currentRoute = undefined
      journal(db)('connection', 'offline')
      if (mode === 'auto' && !denied) {
        if (!useRelay && networkFailure && relay) relaySelected = true
        if (useRelay && direct) relaySelected = false
      }
      if (!denied)
        options.status?.(
          useRelay !== relaySelected
            ? '正在切换到' + (relaySelected ? '中继' : '直连')
            : '连接中断，正在重连',
        )
      reconnect = setTimeout(connect, useRelay !== relaySelected && delay < 1000 ? 100 : delay)
      delay = Math.min(8000, delay * 2)
    })
  }
  const interval = setInterval(() => void announce(), options.interval ?? 20000)
  const check =
    mode === 'auto' && relay && direct
      ? setInterval(() => void probe(), options.probeInterval ?? 15000)
      : undefined
  function stop() {
    if (stopped) return
    stopped = true
    clearTimeout(reconnect)
    clearInterval(interval)
    clearInterval(check)
    channel?.close()
    socket?.terminate()
    worker.close()
    db.close()
  }
  connect()
  return { id: bound.id, close: stop, space: bound.space, route: () => currentRoute }
}
