import { useCallback, useEffect, useReducer, useRef, useState } from 'react'
import { exchange } from './device.js'
import type { Device } from '../src/security/channel.js'

const pending = new Map<string, Set<string>>()
const active = new Set<string>()
function entries(key: string) {
  let known = pending.get(key)
  if (!known) {
    known = new Set<string>()
    try {
      const saved = JSON.parse(sessionStorage.getItem(key) ?? '[]')
      if (Array.isArray(saved))
        for (const id of saved) if (typeof id === 'string' && /^[0-9a-f-]{36}$/.test(id)) known.add(id)
    } catch {}
    pending.set(key, known)
  }
  return known
}
function save(key: string) {
  const values = entries(key)
  try {
    if (values.size) sessionStorage.setItem(key, JSON.stringify([...values]))
    else sessionStorage.removeItem(key)
  } catch {}
}

const prefix = (device: string) => 'melody-pending/' + device + '/'
export function clearReceipts(id: string) {
  const start = prefix(id)
  for (const [key, items] of pending)
    if (key.startsWith(start)) {
      for (const request of items) active.delete(request)
      pending.delete(key)
    }
  try {
    for (const key of Object.keys(sessionStorage))
      if (key.startsWith(start)) sessionStorage.removeItem(key)
  } catch {}
}

export function useReceipts(
  device: Device | undefined,
  space: string,
  remote: boolean,
  refresh: () => Promise<void>,
  onError: (e: unknown) => void,
) {
  const scope = device && space ? prefix(device.id) + space : ''
  const current = useRef(scope)
  const [, update] = useReducer((n) => n + 1, 0)
  const [result, setResult] = useState<{ scope: string; request: string; recorded: boolean }>()
  const [checking, setChecking] = useState(false)
  useEffect(() => {
    current.current = scope
    setResult(undefined)
    setChecking(false)
  }, [scope])
  const missing = scope ? [...entries(scope)].find((id) => !active.has(id)) : undefined
  const track = useCallback(
    (request: string, phase: 'sending' | 'known' | 'unknown') => {
      if (!scope) return
      if (phase === 'sending') {
        active.add(request)
        entries(scope).add(request)
      } else {
        active.delete(request)
        if (phase === 'known') entries(scope).delete(request)
        if (phase === 'unknown' && current.current === scope) setResult(undefined)
      }
      save(scope)
      update()
    },
    [scope],
  )
  const review = async () => {
    if (!device || !missing || checking || !entries(scope).has(missing)) return
    setChecking(true)
    try {
      const { recorded } = await exchange<{ recorded: boolean }>(
        device,
        { type: 'receipt', space, request: missing },
        undefined,
        remote,
      )
      if (recorded) track(missing, 'known')
      if (current.current !== scope) return
      setResult({ scope, request: missing, recorded })
      await refresh()
    } catch (error) {
      if (current.current === scope) onError(error)
    } finally {
      if (current.current === scope) setChecking(false)
    }
  }
  const dismiss = () => {
    if (result?.scope === scope && !result.recorded && result.request === missing)
      track(result.request, 'known')
    setResult(undefined)
  }
  const manual = result?.scope === scope && !result.recorded && result.request === missing
  const note = manual
    ? '暂未查到接收记录。请求仍可能送达，请勿重复提交。'
    : result?.scope === scope && result.recorded
      ? '协调端已接收。执行结果请查看原会话中的设备回执。'
      : ''
  return { track, missing, review, note, manual, checking, dismiss }
}
