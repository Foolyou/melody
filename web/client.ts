import { useCallback, useEffect, useRef, useState } from 'react'
import type { ClientInfo, View } from '../src/model.js'
import type { Action, Result } from '../src/protocol.js'

class Problem extends Error {
  status: number
  constructor(message: string, status: number) {
    super(message)
    this.status = status
  }
}

async function get<T>(path: string, body?: unknown): Promise<T> {
  const res = await fetch('/api/' + path, {
    method: body ? 'POST' : 'GET',
    credentials: 'same-origin',
    headers: body ? { 'Content-Type': 'application/json', 'X-Melody': '1' } : {},
    body: body ? JSON.stringify(body) : undefined,
    cache: 'no-store',
    signal: AbortSignal.timeout(15000),
  })
  const data = await res.json()
  if (!res.ok) throw new Problem(data.error || '操作未完成', res.status)
  return data
}

export type Operation = (a: Action) => Promise<Result | undefined>
export function useMelody() {
  const [view, setView] = useState<View | null>()
  const [problem, setProblem] = useState('')
  const [linked, setLinked] = useState(false)
  const [loading, setLoading] = useState(true)
  const [focus, setFocus] = useState('')
  const [space, setSpace] = useState('')
  const displayed = useRef({ space: '', focus: '' })
  const target = useRef(displayed.current)
  const stream = useRef('')
  const tick = useRef(0)
  const account = useRef('')
  const pending = useRef(new Map<string, string>())
  const forget = useCallback(() => {
    tick.current++
    account.current = ''
    displayed.current = { space: '', focus: '' }
    target.current = displayed.current
    stream.current = ''
    setProblem('')
    setView(null)
    setLoading(false)
    setFocus('')
    setSpace('')
    setLinked(false)
    pending.current.clear()
  }, [])
  const onError = useCallback(
    (err: unknown) => {
      if (err instanceof Problem) {
        if (err.status === 401) forget()
        else setProblem(err.message)
      } else {
        setLinked(false)
        setProblem('无法连接 Server，请检查网络。操作结果尚未确认。')
      }
    },
    [forget],
  )
  const refresh = useCallback(async () => {
    const here = target.current
    const n = ++tick.current
    try {
      const data = await get<View>(
        'state?' + new URLSearchParams({ space: here.space, session: here.focus }),
      )
      if (tick.current !== n) return
      if (account.current && account.current !== data.me.id) {
        forget()
        setProblem('浏览器的配对身份已变化，请重新打开页面。')
        return
      }
      account.current = data.me.id
      displayed.current = { space: data.space.id, focus: here.focus }
      target.current = displayed.current
      setLinked(stream.current === data.space.id)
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
  }, [forget, onError])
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
  }, [space, refresh, forget])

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
      try {
        const data = await get<Result>('action', { space: sid, request: key, action: a })
        pending.current.delete(content)
        if (current() && a.type !== 'seen') await refresh()
        if (current()) return data
      } catch (err) {
        if (err instanceof Problem) pending.current.delete(content)
        if (current()) onError(err)
      }
    },
    [space, identity, refresh, onError],
  )
  const pair = async (name: string, code: string) => {
    try {
      await get<ClientInfo>('pair', { name, code })
      setProblem('')
      setLoading(true)
      await refresh()
    } catch (err) {
      onError(err)
    }
  }
  const logout = async () => {
    try {
      await get('logout', {})
      forget()
    } catch (err) {
      onError(err)
    }
  }
  return { view, loading, problem, setProblem, linked, focus, navigate, refresh, action, pair, logout }
}
