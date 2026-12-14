import { base64url } from 'jose'
import { checkRelay, mismatch, type Greeting } from '../src/relay/proof.js'
import type { Device, Parcel } from '../src/security/channel.js'

const unavailable = '中继连接中断，操作结果尚未确认。请切回直连核对原任务。'
const untrusted = '无法核验通道或回复，操作结果尚未确认。请从可信网络核实原任务。'
const connectionLife = 10 * 60_000
type Reply = { data: string }
type Waiting = { resolve: (value: Reply) => void; reject: (e: Error) => void; timer: number }
class Link {
  private worker?: Worker
  private port?: MessagePort
  private frame?: HTMLIFrameElement
  private closed = false
  private timer: number
  private calls = new Map<string, Waiting>()
  private handshake: Promise<void>
  private failure?: (error: Error) => void
  readonly id: string
  readonly expires = Date.now() + connectionLife
  constructor(device: Device) {
    this.id = device.id
    this.timer = window.setTimeout(() => this.close(), 18000)
    this.handshake = new Promise<void>((resolve, reject) => {
      this.failure = reject
      void this.connect(device, resolve).catch(() => this.close(untrusted))
    })
  }
  get ended() {
    return this.closed
  }
  close(message = unavailable) {
    if (this.closed) return
    this.closed = true
    clearTimeout(this.timer)
    this.worker?.terminate()
    this.port?.postMessage(null)
    this.port?.close()
    this.frame?.remove()
    const error = new Error(message)
    this.failure?.(error)
    for (const item of this.calls.values()) {
      clearTimeout(item.timer)
      item.reject(error)
    }
    this.calls.clear()
  }
  private async connect(device: Device, ready: () => void) {
    const relay = device.profile.relay!
    const target = new URL('/v2/link', relay.url)
    if (target.protocol !== 'https:' || target.username || target.password) throw Error()
    target.protocol = 'wss:'
    const response = await fetch('/assets/pipe.js', {
      redirect: 'error',
      credentials: 'omit',
      signal: AbortSignal.timeout(8000),
    })
    if (!response.ok) throw Error()
    const script = await response.text()
    if (this.closed) return
    const frame = (this.frame = document.createElement('iframe'))
    frame.hidden = true
    frame.setAttribute('aria-hidden', 'true')
    frame.setAttribute('sandbox', 'allow-scripts')
    frame.referrerPolicy = 'no-referrer'
    const ports = new MessageChannel()
    const port = (this.port = ports.port1)
    const hello: Greeting = { version: 2, role: 'browser', random: crypto.randomUUID() }
    let stage: 'new' | 'opening' | 'proof' | 'tls' | 'ready' = 'new'
    const receive = async (event: MessageEvent) => {
      if (this.closed) return
      const message = event.data
      if (message.type === 'disconnect') {
        this.close()
        return
      }
      if (message.type === 'open' && stage === 'new') {
        stage = 'opening'
        port.postMessage(JSON.stringify(hello))
      } else if (message.type === 'proof' && stage === 'opening') {
        stage = 'proof'
        await checkRelay(hello, JSON.parse(message.data), relay.publicKey, '')
        if (this.closed) return
        stage = 'tls'
        port.postMessage(JSON.stringify({ ready: true }))
        const worker = (this.worker = new Worker('/assets/secure-worker.js'))
        worker.onerror = () => this.close(untrusted)
        worker.onmessage = ({ data }) => {
          try {
            if (this.closed) return
            if (data.type === 'bytes') {
              const buffer = data.bytes.buffer
              return port.postMessage(buffer, [buffer])
            }
            if (data.type === 'ready' && data.group === 'X25519MLKEM768' && stage === 'tls') {
              stage = 'ready'
              clearTimeout(this.timer)
              this.timer = window.setTimeout(() => this.close(), connectionLife + 20000)
              ready()
              return
            }
            if (data.type !== 'message' || stage !== 'ready') throw Error()
            const value = JSON.parse(data.text)
            const item = this.calls.get(value.id)
            if (!item || typeof value.data !== 'string') throw Error()
            clearTimeout(item.timer)
            this.calls.delete(value.id)
            item.resolve({ data: value.data })
          } catch {
            this.close(untrusted)
          }
        }
        worker.postMessage({
          type: 'start',
          cert: new Uint8Array(base64url.decode(device.profile.certificate)),
        })
      } else if (message.type === 'bytes' && (stage === 'tls' || stage === 'ready')) {
        this.worker!.postMessage({ type: 'bytes', bytes: new Uint8Array(message.data) }, [message.data])
      } else throw Error()
    }
    port.onmessage = (event) => void receive(event).catch(() => this.close(mismatch))
    frame.onload = () => {
      if (!this.closed) frame.contentWindow!.postMessage(target.href, '*', [ports.port2])
    }
    frame.srcdoc = '<!doctype html><meta charset="utf-8"><script>' + script + '</script>'
    document.body.appendChild(frame)
  }
  async send(packet: Parcel) {
    await this.handshake
    if (this.closed || !this.worker || this.calls.size >= 16) throw Error(unavailable)
    const id = crypto.randomUUID()
    return new Promise<Reply>((resolve, reject) => {
      const timer = window.setTimeout(() => this.close(), 15000)
      this.calls.set(id, { resolve, reject, timer })
      this.worker!.postMessage({ type: 'send', text: JSON.stringify({ id, packet }) })
    })
  }
}

let current: Link | undefined
export function leave() {
  current?.close()
  current = undefined
}
export function through(device: Device, packet: Parcel) {
  if (!current || current.id !== device.id || current.ended || Date.now() >= current.expires) {
    if (current && current.id !== device.id) current.close()
    current = new Link(device)
  }
  return current.send(packet)
}
