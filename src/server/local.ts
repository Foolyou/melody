import { setTimeout as delay } from 'node:timers/promises'
import { id, type Vault } from '../storage.js'
import { Failure, requireThat } from '../errors.js'

const instance = 'control:server'
const request = 'control:stop'

export function localControl(db: Vault, stop: () => Promise<void>) {
  const current = id()
  db.atomic(() => {
    db.remove(request)
    db.put(instance, current)
  })
  const timer = setInterval(() => {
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
    })
  }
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
