import { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { LoaderCircle, PanelLeftOpen, X } from 'lucide-react'
import { useMelody } from './client.js'
import { Brand, IconButton, Pairing, type Context, type ModalName } from './ui.js'
import { Management, Sidebar, Start, TabBar, type Page } from './navigation.js'
import { Forms } from './forms.js'
import { Chat } from './chat.js'
import './style.css'

function App() {
  const {
    view,
    focus,
    navigate,
    linked,
    loading,
    pair,
    refresh,
    logout,
    problem,
    setProblem,
    action,
    confirmation,
    remote,
    canRelay,
    relayConflict,
    receipts,
    connectionIssue,
    relayChanged,
    offlineShell,
    switchTransport,
  } = useMelody()
  const [page, setPage] = useState<Page>('sessions')
  const [modal, setModal] = useState<ModalName | null>(null)
  const [collapsed, setCollapsed] = useState(false)
  useEffect(() => {
    const vp = window.visualViewport
    if (!vp) return
    const resize = () => {
      const root = document.documentElement
      if (vp.scale > 1.01 || window.innerHeight - vp.height < 90) {
        root.style.removeProperty('--available')
        root.style.removeProperty('--offset')
        return
      }
      root.style.setProperty('--available', vp.height + 'px')
      root.style.setProperty('--offset', vp.offsetTop + 'px')
    }
    resize()
    vp.addEventListener('resize', resize)
    vp.addEventListener('scroll', resize)
    return () => {
      vp.removeEventListener('resize', resize)
      vp.removeEventListener('scroll', resize)
    }
  }, [])
  const drafts = useRef(new Map<string, string>())
  useEffect(() => {
    if (!view) {
      drafts.current.clear()
      setPage('sessions')
      setModal(null)
    }
  }, [view?.me.id])
  useEffect(() => {
    if (!problem || !view || modal) return
    const timer = setTimeout(() => setProblem(''), 6500)
    return () => clearTimeout(timer)
  }, [problem, !!view, modal, setProblem])
  useEffect(() => {
    const pop = () => {
      setModal(null)
      setPage('sessions')
      if (view) navigate('')
    }
    window.addEventListener('popstate', pop)
    return () => window.removeEventListener('popstate', pop)
  }, [!!view, navigate])
  if (confirmation)
    return <Pairing pair={pair} problem={problem} fingerprint={confirmation} cancel={logout} />
  if (view === null) return <Pairing pair={pair} problem={problem} />
  if (loading || !view)
    return (
      <div className="splash">
        <Brand />
        {problem ? (
          <>
            <p className="problem" role="alert">
              {problem}
            </p>
            {(remote || canRelay) && (
              <button className="link" onClick={switchTransport}>
                {remote ? '切回本机直连' : '使用中继'}
              </button>
            )}
            <button className="outline" onClick={() => void refresh()}>
              重试
            </button>
          </>
        ) : (
          <LoaderCircle className="spin" />
        )}
      </div>
    )
  const space = view.space
  const open = (value: ModalName | null) => {
    setProblem('')
    setModal(value)
  }
  const mobile = () => matchMedia('(max-width:760px)').matches
  const go = (session: string) => {
    if (!focus && mobile() && !history.state?.inside) history.pushState({ inside: true }, '')
    setPage('sessions')
    open(null)
    navigate(session)
  }
  const select = (next: Page) => {
    open(null)
    setPage(next)
    if (focus) navigate('')
    if (next !== 'sessions' && mobile() && !history.state?.inside)
      history.pushState({ inside: true }, '')
  }
  const switchSpace = (sid: string) => {
    if (sid === '+') return open({ type: 'space', create: true })
    open(null)
    setPage('sessions')
    navigate('', sid)
  }
  const ctx: Context = { space, owner: view.me.owner, act: action, open, go }
  const nav = {
    ...ctx,
    view,
    linked,
    remote,
    canRelay,
    relayConflict,
    offlineShell,
    switchTransport,
    page,
    focus,
    select,
    switchSpace,
    logout,
    collapse: () => setCollapsed(true),
  }
  const current = view.focus?.id === focus ? view.focus : undefined
  const expand = () => setCollapsed(false)
  const back = () => {
    if (mobile() && history.state?.inside) history.back()
    else select('sessions')
  }
  const remoteState = view.security?.relay
  const warning =
    connectionIssue ||
    (relayChanged
      ? '中继配置已变更。核对新的绑定指纹后，请通过可信直连重新配对。'
      : remoteState === 'identity'
        ? '协调端发现中继身份异常，已阻止接入。'
        : remoteState === 'uncertain'
          ? '检测到通道校验异常，请核对原设备的执行记录。'
          : remoteState === 'offline'
            ? '中继不可用，远程执行情况待确认。仍可使用本机直连。'
            : '')
  return (
    <div className="workspace">
      {(warning || receipts.missing || receipts.note) && (
        <section className="security-note" role="alert">
          <div className="grow">
            {warning && <div>{warning}</div>}
            {receipts.missing && <div>有操作未收到回执。核对前请勿重复提交。</div>}
            {receipts.note && <div>{receipts.note}</div>}
          </div>
          <div className="note-controls">
            {warning && remote && (
              <button className="link" onClick={switchTransport}>
                切回本机直连
              </button>
            )}
            {receipts.missing && (
              <button
                disabled={receipts.checking}
                className="link"
                onClick={() => void receipts.review()}
              >
                核对原操作
              </button>
            )}
            {receipts.note && (
              <button className="link" onClick={receipts.dismiss}>
                {receipts.manual ? '已在原设备核对' : '已核对'}
              </button>
            )}
          </div>
        </section>
      )}
      <div
        className={'shell ' + (collapsed ? 'collapsed ' : '') + (focus ? 'chat-open' : '')}
        key={space.id}
      >
        <Sidebar {...nav} />
        <main className={'content ' + (page === 'sessions' && !focus ? 'desktop-only' : '')}>
          {collapsed && !focus && (
            <div className="top collapsed-head">
              <IconButton label="展开侧栏" onClick={expand}>
                <PanelLeftOpen size={19} />
              </IconButton>
              <Brand />
            </div>
          )}
          {page !== 'sessions' ? (
            <Management {...nav} />
          ) : focus ? (
            current ? (
              <Chat
                {...ctx}
                key={current.id}
                c={current}
                linked={linked}
                back={back}
                collapsed={collapsed}
                expand={expand}
                drafts={drafts.current}
              />
            ) : (
              <div className="splash">
                <LoaderCircle className="spin" />
              </div>
            )
          ) : (
            <Start {...nav} />
          )}
        </main>
        {!focus && <TabBar page={page} select={select} space={space} mobile />}
        {modal && (
          <Forms {...ctx} modal={modal} change={switchSpace} current={current} error={problem} />
        )}
        {problem && problem !== warning && !modal && (
          <div className="toast" role="alert">
            <span>{problem}</span>
            <IconButton label="关闭提示" onClick={() => setProblem('')}>
              <X size={16} />
            </IconButton>
          </div>
        )}
      </div>
    </div>
  )
}
createRoot(document.getElementById('root')!).render(<App />)
