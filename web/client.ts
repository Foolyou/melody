import { useCallback, useEffect, useRef, useState } from 'react'
import type { View } from '../src/model.js'
import type { Action, Result } from '../src/protocol.js'

import { action as normalize } from '../src/protocol.js'
import { enroll, loadIdentity, forgetIdentity, exchange, Problem, conflictingRelay } from './device.js'
import { clearReceipts, useReceipts } from './receipts.js'
import type { Device } from '../src/security/channel.js'

export type Operation = (a: Action) => Promise<Result | undefined>
import { fingerprint } from '../src/security/admission.js'
import { Failure } from '../src/errors.js'
import { leave } from './remote.js'
export function useMelody() {
  const active = useRef<Device | undefined>(undefined)
  const [offlineShell, setOfflineShell] = useState('')
  const [confirmation, setConfirmation] = useState('')
  const [remote, setRemote] = useState(() => localStorage.getItem('melody-transport') === 'relay')
  const [view, setView] = useState<View | null>()
  const [problem, setProblem] = useState('')
  const [relayChanged, setRelayChanged] = useState(false)
  const [connectionIssue, setConnectionIssue] = useState('')
  const [linked, setLinked] = useState(false)
  const [loading, setLoading] = useState(true)
  const [focus, setFocus] = useState('')
  const [space, setSpace] = useState('')
  const displayed = useRef({ space: '', focus: '' })
  const target = useRef(displayed.current)
  const stream = useRef('')
  const revision = useRef('')
  const tick = useRef(0)
  const account = useRef('')
  const viewAvailable = useRef(false)
  const pending = useRef(new Map<string, string>())
  const forget = useCallback(() => {
    leave()
    tick.current++
    const id = active.current?.id
    if (id) {
      clearReceipts(id)
      void forgetIdentity(id).catch(() => {})
    }
    active.current = undefined
    setConfirmation('')
    localStorage.removeItem('melody-transport')
    setRemote(false)
    account.current = ''
    revision.current = ''
    displayed.current = { space: '', focus: '' }
    target.current = displayed.current
    stream.current = ''
    setProblem('')
    viewAvailable.current = false
    setView(null)
    setConnectionIssue('')
    setRelayChanged(false)
    setLoading(false)
    setFocus('')
    setSpace('')
    setLinked(false)
    pending.current.clear()
  }, [])
  const onError = useCallback(
    (err: unknown) => {
      if (err instanceof Failure) {
        setProblem(err.message)
        return
      }
      if (err instanceof Problem) {
        if (err.status === 202) {
          setConfirmation(err.message)
          setProblem('')
          return
        }
        if (err.status >= 500) {
          setLinked(false)
          setConnectionIssue(err.message)
        }
        if (err.status === 502 && remote) {
          viewAvailable.current = false
          setView(undefined)
        }
        if (err.status === 401) forget()
        else setProblem(err.message)
      } else {
        setLinked(false)
        setProblem('无法连接 Server，请检查网络。操作结果尚未确认。')
      }
    },
    [forget, remote],
  )
  const refresh = useCallback(async () => {
    const here = target.current
    const n = ++tick.current
    try {
      const device = await loadIdentity()
      if (!device) throw new Problem('请先配对', 401)
      if (account.current && account.current !== device.id) throw new Problem('设备身份变化', 401)
      active.current = device
      const data = await exchange<View>(
        device,
        { type: 'state', space: here.space, session: here.focus },
        undefined,
        remote,
      )
      if (tick.current !== n) return
      if (account.current && account.current !== data.me.id) {
        forget()
        setProblem('浏览器的配对身份已变化，请重新打开页面。')
        return
      }
      if (data.security?.pin !== (await fingerprint(device.profile.coordinator)))
        throw new Problem('协调端身份发生变化，请在可信终端核对并重新配对。', 503)
      if (tick.current !== n) return
      const expected = device.profile.relay ? await fingerprint(device.profile.relay) : undefined
      if (tick.current !== n) return
      const changed = data.security?.relayPin !== expected
      if (changed && remote) throw new Problem('中继身份配置已变化，请切回可信直连核对并重新配对。', 503)
      setRelayChanged(changed)
      setConnectionIssue('')
      account.current = data.me.id
      revision.current = data.revision ?? ''
      displayed.current = { space: data.space.id, focus: here.focus }
      target.current = displayed.current
      setLinked(remote || stream.current === data.space.id)
      if (!viewAvailable.current) setProblem('')
      viewAvailable.current = true
      setConfirmation('')
      setView(data)
      setSpace(data.space.id)
      setFocus(here.focus)
    } catch (err) {
      if (n !== tick.current) return
      if (err instanceof Problem && err.status === 403 && here.focus) {
        target.current = { space: here.space, focus: '' }
        setFocus('')
        void refresh()
      } else if (
        err instanceof Problem &&
        err.status === 403 &&
        here.space === displayed.current.space
      ) {
        forget()
      } else {
        target.current = displayed.current
        setFocus(displayed.current.focus)
        onError(err)
      }
    } finally {
      if (n === tick.current) setLoading(false)
    }
  }, [forget, onError, remote])
  useEffect(() => {
    if (!confirmation) return
    const timer = window.setInterval(() => void refresh(), 2000)
    return () => window.clearInterval(timer)
  }, [confirmation, refresh])
  const navigate = useCallback(
    (session: string, sid = target.current.space) => {
      target.current = { space: sid, focus: session }
      setFocus(session)
      if (sid !== space) setLoading(true)
      void refresh()
    },
    [refresh, space],
  )

  useEffect(() => {
    void refresh()
  }, [refresh])
  useEffect(() => {
    if (!space) return
    if (remote) {
      let closed = false
      let timer: number | undefined
      let running = false
      const listen = async () => {
        if (closed || document.hidden || running) return
        running = true
        const device = active.current
        const since = revision.current
        let delay = 90
        try {
          if (!device || !since) {
            await refresh()
            delay = 2500
          } else {
            const response = await exchange<{ changed: boolean }>(
              device,
              { type: 'watch', space, revision: since },
              undefined,
              true,
            )
            if (closed || document.hidden) return
            if (response.changed && revision.current === since) {
              await refresh()
              if (revision.current === since) delay = 2500
            } else setLinked(true)
          }
        } catch (err) {
          if (closed) return
          onError(err)
          revision.current = ''
          delay = 2500
        } finally {
          running = false
          if (!closed && !document.hidden) {
            clearTimeout(timer)
            timer = window.setTimeout(listen, delay)
          }
        }
      }
      const wake = () => {
        if (document.hidden) return
        clearTimeout(timer)
        void refresh().then(listen)
      }
      void listen()
      window.addEventListener('online', wake)
      document.addEventListener('visibilitychange', wake)
      return () => {
        closed = true
        clearTimeout(timer)
        window.removeEventListener('online', wake)
        document.removeEventListener('visibilitychange', wake)
      }
    }
    const events = new EventSource('/api/events?space=' + encodeURIComponent(space))
    let debounce: number | undefined
    let running = false
    let queued = false
    let closed = false
    const schedule = () => {
      if (closed || debounce !== undefined) return
      if (running) {
        queued = true
        return
      }
      debounce = window.setTimeout(() => {
        debounce = undefined
        running = true
        void refresh().finally(() => {
          running = false
          if (queued) {
            queued = false
            schedule()
          }
        })
      }, 90)
    }
    events.onmessage = () => {
      stream.current = space
      setLinked(true)
      schedule()
    }
    events.onerror = () => {
      stream.current = ''
      setLinked(false)
      schedule()
    }
    events.addEventListener('revoked', forget)
    const wake = () => {
      if (!document.hidden) schedule()
    }
    const periodic = window.setInterval(wake, 25000)
    window.addEventListener('online', wake)
    document.addEventListener('visibilitychange', wake)
    return () => {
      closed = true
      stream.current = ''
      events.close()
      clearTimeout(debounce)
      clearInterval(periodic)
      document.removeEventListener('visibilitychange', wake)
      window.removeEventListener('online', wake)
    }
  }, [space, refresh, forget, remote, onError])

  const receipts = useReceipts(active.current, space, remote, refresh, onError)
  const track = receipts.track
  const identity = view?.me.id
  const action: Operation = useCallback(
    async (a: Action) => {
      const sid = space
      const current = () =>
        !!sid && !!identity && identity === account.current && sid === target.current.space
      if (!current()) return
      const content = JSON.stringify({ space: sid, action: a })
      const key = pending.current.get(content) ?? crypto.randomUUID()
      pending.current.set(content, key)
      const reviewable = a.type !== 'seen' && a.type !== 'pair'
      try {
        const device = active.current
        if (!device || device.id !== identity) throw new Problem('设备授权已失效', 401)
        const parsed = normalize.safeParse(a)
        if (!parsed.success) throw new Problem('请核对填写内容与长度', 400)
        if (reviewable) track(key, 'sending')
        const data = await exchange<Result>(
          device,
          { type: 'action', input: { space: sid, request: key, action: parsed.data } },
          view?.space,
          remote,
        )
        if (reviewable) track(key, 'known')
        pending.current.delete(content)
        if (current() && a.type !== 'seen') await refresh()
        if (current()) return data
      } catch (err) {
        if (reviewable) track(key, err instanceof Problem && err.status < 500 ? 'known' : 'unknown')
        if (err instanceof Problem && err.status < 500) pending.current.delete(content)
        if (current()) {
          onError(err)
          if (err instanceof Problem && err.status === 409) void refresh()
        }
      }
    },
    [space, identity, refresh, onError, remote, view?.space, track],
  )
  const pair = async (name: string, code: string, pin: string) => {
    try {
      active.current = await enroll(name, code, pin)
      setProblem('')
      setLoading(true)
      await refresh()
    } catch (err) {
      onError(err)
    }
  }
  const logout = async () => {
    try {
      if (active.current) await exchange(active.current, { type: 'logout' }, undefined, remote)
      forget()
    } catch (err) {
      onError(err)
    }
  }
  useEffect(() => {
    if (!remote || !active.current?.profile?.relay || conflictingRelay(active.current) || !identity)
      return
    let closed = false
    const prepare = async () => {
      try {
        const existing = await navigator.serviceWorker.getRegistration('/')
        if (!existing?.active)
          await navigator.serviceWorker.register('/offline.js', { updateViaCache: 'none' })
        await Promise.race([
          navigator.serviceWorker.ready,
          new Promise((_, reject) => window.setTimeout(reject, 8000)),
        ])
        const entries = await Promise.all(
          [
            '/',
            '/assets/session.wasm',
            '/assets/secure-worker.js',
            '/assets/pipe.js',
            '/assets/go.js',
          ].map((path) => caches.match(path)),
        )
        if (!entries.every((entry) => entry?.ok)) throw new Error('未缓存界面')
        if (!closed) setOfflineShell('已缓存应用界面。可从原地址重新打开，不缓存聊天内容。')
      } catch {
        if (!closed) setOfflineShell('此浏览器未缓存界面。离开直连网络前，请保留当前标签页。')
      }
    }
    void prepare()
    return () => {
      closed = true
    }
  }, [remote, identity])
  const switchTransport = () => {
    if (remote) leave()
    setConnectionIssue('')
    tick.current++
    if (remote) localStorage.removeItem('melody-transport')
    else localStorage.setItem('melody-transport', 'relay')
    setOfflineShell('')
    setRemote(!remote)
    setLinked(false)
    setProblem('')
  }
  return {
    view,
    loading,
    problem,
    setProblem,
    linked,
    focus,
    navigate,
    refresh,
    action,
    pair,
    logout,
    confirmation,
    remote,
    receipts,
    connectionIssue,
    relayChanged,
    canRelay:
      remote || (!relayChanged && !!active.current?.profile?.relay && !conflictingRelay(active.current)),
    relayConflict: conflictingRelay(active.current),
    offlineShell,
    switchTransport,
  }
}
