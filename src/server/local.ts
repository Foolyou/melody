import { setTimeout as delay } from 'node:timers/promises'
import { id, type Vault } from '../storage.js'
import { Failure, requireThat } from '../errors.js'

const instance = 'control:server'
const request = 'control:stop'
const status = 'control:status'
type Endpoint = { port: number; fingerprint: string }
type Probe = { id: string; endpoint?: Endpoint }

export function localControl(db: Vault, stop: () => Promise<void>, endpoint: Endpoint) {
  const current = id()
  db.atomic(() => {
    db.remove(request)
    db.remove(status)
    db.put(instance, current)
  })
  const timer = setInterval(() => {
    const probe = db.get<Probe>(status)
    if (probe && !probe.endpoint) db.put(status, { ...probe, endpoint })
    if (db.get<string>(request) !== current) return
    clearInterval(timer)
    void stop()
  }, 500)
  timer.unref()
  return () => {
    clearInterval(timer)
    db.atomic(() => {
      db.remove(request)
      db.remove(instance)
      db.remove(status)
    })
  }
}

export async function serverInfo(db: Vault) {
  requireThat(db.get<string>(instance), '请先启动本机 Server')
  const nonce = id()
  db.put(status, { id: nonce })
  for (let attempts = 0; attempts < 32; attempts++) {
    await delay(125)
    const response = db.get<Probe>(status)
    if (response?.id === nonce && response.endpoint) return response.endpoint
  }
  throw new Failure('未收到本机 Server 响应，请核实启动状态')
}

export async function stopServer(db: Vault) {
  const target = db.atomic(() => {
    const active = db.get<string>(instance)
    requireThat(active, '未在此目录找到运行中的 Server')
    db.put(request, active)
    return active
  })
  for (let attempts = 0; attempts < 60; attempts++) {
    await delay(125)
    if (db.get<string>(instance) !== target) return
  }
  throw new Failure('未收到 Server 的停止确认，请在本机核实运行状态')
}
