import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import Markdown from 'react-markdown'
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  ArrowUpRight,
  Check,
  ChevronDown,
  ChevronRight,
  GitBranch,
  GitCommitHorizontal,
  History,
  LoaderCircle,
  MessageCircle,
  Monitor,
  PanelLeftOpen,
  RefreshCcw,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Workflow,
  X,
} from 'lucide-react'
import {
  active,
  canRetryIn,
  isReady,
  type Bot,
  type Conversation,
  type LogEntry,
  type PublicWork,
  type Question,
  type Request,
} from '../src/model.js'
import { Avatar, Field, IconButton, Status, Wave, nodeStatus, time, type Context } from './ui.js'

type ChatContext = Context & {
  c: Conversation
  linked: boolean
  back: () => void
  expand: () => void
  collapsed: boolean
  drafts: Map<string, string>
}
type TaskContext = Context & { w: PublicWork }
const sender = (b?: Bot) => b?.name || 'Codex'

function Message({ entry, b, main }: { entry: LogEntry; b?: Bot; main: boolean }) {
  if (entry.role === 'system')
    return (
      <div className="event-line">
        <span>{entry.text}</span>
      </div>
    )
  return (
    <article className={'message ' + entry.role}>
      {entry.role === 'assistant' && <Avatar name={sender(b)} main={main} small />}
      <div className="message-body">
        {entry.role === 'assistant' && (
          <div className="author">
            <b>{sender(b)}</b>
            <time>{time(entry.time)}</time>
          </div>
        )}
        {entry.role === 'assistant' ? (
          <div className="markdown">
            <Markdown skipHtml disallowedElements={['img', 'a']} unwrapDisallowed>
              {entry.text}
            </Markdown>
          </div>
        ) : (
          <div className="bubble">{entry.text}</div>
        )}
        {entry.approval && (
          <details className="command-record">
            <summary>{'changes' in entry.approval ? '查看修改清单' : '查看命令'}</summary>
            {'folder' in entry.approval && entry.approval.folder && (
              <small>{entry.approval.folder === '.' ? '项目根目录' : entry.approval.folder}</small>
            )}
            <pre dir="ltr">
              {'changes' in entry.approval ? entry.approval.changes : entry.approval.command}
            </pre>
          </details>
        )}
        {entry.role === 'user' && <time>{time(entry.time)}</time>}
      </div>
    </article>
  )
}

function Result({ w }: { w: PublicWork }) {
  if (!w.result) return null
  const { version, digest, files, checked } = w.result
  return (
    <details className="receipt">
      <summary>
        <GitCommitHorizontal size={16} />
        验证记录 · {version.slice(0, 12)}
      </summary>
      <dl>
        <dt>提交</dt>
        <dd>{version}</dd>
        <dt>清单 SHA-256</dt>
        <dd>{digest}</dd>
        <dt>文件数量</dt>
        <dd>{files}</dd>
        <dt>通过检查</dt>
        <dd>{checked} / 2</dd>
        <dt>记录时间</dt>
        <dd>{new Date(w.updated).toLocaleString('zh-CN')}</dd>
      </dl>
    </details>
  )
}

function Children({ space, go, act, w }: TaskContext) {
  const entries = w.children.map((id) => space.work.find((x) => x.id === id)!).filter(Boolean)
  const [retrying, setRetrying] = useState('')
  const current = space.sessions.find((c) => c.id === w.session)
  return (
    <section className="steps">
      <h3>
        <Workflow size={17} />
        {w.version ? '版本验证' : '调度进度'}
        <span>
          {entries.filter((e) => e.phase === 'completed').length} / {entries.length}
        </span>
      </h3>
      {entries.map((e) => {
        const node = space.machines.find((n) => n.id === e.node)
        const b = space.bots.find((b) => b.id === e.bot)
        return (
          <div className="step" key={e.id}>
            <button onClick={() => go(e.session)} aria-label={'进入步骤 ' + e.goal}>
              <span className="grow">
                <b>{e.goal}</b>
                <small>
                  {b && b.name + ' · '}
                  {node?.name}
                  {node && !node.online ? ' · 离线' : ''}
                </small>
                {e.reason && e.phase !== 'completed' && <small>{e.reason}</small>}
              </span>
              <Status phase={e.phase} />
              <ChevronRight size={16} />
            </button>
            <Result w={e} />
            {current &&
              canRetryIn(current, w) &&
              e.phase === 'blocked' &&
              e.delivery === 'cancelled' && (
                <button
                  className="link"
                  disabled={!!retrying}
                  onClick={async () => {
                    setRetrying(e.id)
                    try {
                      await act({ type: 'retry', run: e.id })
                    } finally {
                      setRetrying('')
                    }
                  }}
                >
                  <RefreshCcw size={14} />
                  补做此步骤
                </button>
              )}
          </div>
        )
      })}
    </section>
  )
}

function AnswerField({
  q,
  value,
  onChange,
}: {
  q: Question
  value: string
  onChange: (v: string) => void
}) {
  return (
    <div className="question">
      <Field label={q.label}>
        <textarea
          required
          rows={2}
          value={value}
          maxLength={4000}
          onChange={(e) => onChange(e.target.value)}
        />
      </Field>
      {!!q.options.length && (
        <div className="options">
          {q.options.map((o) => (
            <button
              key={o}
              type="button"
              className={value === o ? 'on' : ''}
              onClick={() => onChange(o)}
            >
              {o}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

function Decision({
  request,
  space,
  act,
  w,
  disabled,
}: TaskContext & { request: Request; disabled: boolean }) {
  const [answers, setAnswers] = useState<Record<string, string>>({})
  const [busy, setBusy] = useState(false)
  const input = request.kind === 'input'
  const plan = request.kind === 'dispatch'
  async function respond(accept: boolean) {
    if (busy || disabled) return
    setBusy(true)
    try {
      await act({
        type: 'answer',
        run: w.id,
        requestId: request.id,
        accept,
        answers: input ? answers : undefined,
      })
    } finally {
      setBusy(false)
    }
  }
  return (
    <form
      className="decision"
      aria-label={request.title}
      onSubmit={(event) => {
        event.preventDefault()
        void respond(true)
      }}
    >
      <h3>
        <ShieldCheck size={18} />
        {request.title}
      </h3>
      {request.kind === 'approval' && (
        <>
          <p className="hint">
            {space.machines.find((m) => m.id === w.node)?.name} · {w.project}
            {request.folder && request.folder !== '.' && ' / ' + request.folder}
          </p>
          {request.reason && <p className="command-reason">{request.reason}</p>}
        </>
      )}
      {!plan && request.detail && <pre dir="ltr">{request.detail}</pre>}
      {request.kind === 'approval' && (
        <p className="hint">
          {request.patch
            ? '以上为项目内的修改清单，未展示文件内容。批准后会写入这些位置，无法确认时请拒绝。'
            : '请核对完整命令。批准后可能在沙箱外运行，只批准你信任的操作。'}
        </p>
      )}
      {plan && (
        <ol>
          {w.plan?.map((step) => {
            const bot = space.bots.find((b) => b.id === step.bot)
            const node = space.machines.find((n) => n.id === (w.selected || step.node))
            return (
              <li key={step.key}>
                <b>{step.goal}</b>
                <small>
                  {bot?.name} · {node?.name || '按能力匹配设备'}
                  {step.requires.length ? ' · ' + step.requires.join('、') : ''}
                </small>
                {!!step.after.length && (
                  <small>
                    等待步骤{' '}
                    {step.after
                      .map((id) => 1 + (w.plan?.findIndex((e) => e.key === id) ?? -1))
                      .join('、')}
                  </small>
                )}
              </li>
            )
          })}
        </ol>
      )}
      {input &&
        request.questions?.map((q) => (
          <AnswerField
            key={q.id}
            q={q}
            value={answers[q.id] || ''}
            onChange={(v) => setAnswers({ ...answers, [q.id]: v })}
          />
        ))}
      <footer>
        {!input && (
          <button
            className="outline"
            type="button"
            disabled={busy || disabled}
            onClick={() => void respond(false)}
          >
            <X />
            {plan ? '取消计划' : '拒绝'}
          </button>
        )}
        <button className="primary" type="submit" disabled={busy || disabled}>
          <Check />
          {plan ? '确认并调度' : input ? '提交回答' : '批准本次'}
        </button>
      </footer>
    </form>
  )
}

function DesktopHistory({ c, act, go, owner, linked }: ChatContext) {
  const busy = active(c.phase)
  if (!owner) return <p className="hint">仅管理端可选择要同步的桌面历史。</p>
  return (
    <section className="steps">
      <h3>
        <History size={17} />
        可查阅的桌面会话
      </h3>
      <p className="hint">只导入所选对话的历史。原始执行状态请在桌面端确认。</p>
      {c.desktop?.map((d) => (
        <div className="step" key={d.id}>
          <button
            disabled={busy || !owner || !linked}
            onClick={() =>
              d.session ? go(d.session) : void act({ type: 'history', session: c.id, external: d.id })
            }
          >
            <span className="grow">
              <b>{d.title}</b>
              <small>
                {time(d.updated)}
                {d.session ? ' · 打开已导入会话' : d.active ? ' · 可能仍在执行' : ''}
              </small>
            </span>
            <ChevronRight />
          </button>
        </div>
      ))}
      {!c.desktop?.length && (
        <p className="hint">
          {busy || c.phase !== 'completed' ? c.info : '此目录没有可查阅的原生对话。'}
        </p>
      )}
      {owner && (
        <button
          className="link"
          disabled={busy || !linked}
          onClick={() => void act({ type: 'history', session: c.id, external: '' })}
        >
          <RefreshCcw size={15} />
          刷新历史
        </button>
      )}
    </section>
  )
}

function Composer(ctx: ChatContext & { w?: PublicWork; b?: Bot }) {
  const { c, w, b, drafts, act, open, space, linked } = ctx
  const [text, setText] = useState(drafts.get(c.id) ?? '')
  const [busy, setBusy] = useState(false)
  const [options, setOptions] = useState(false)
  const [mode, modeChange] = useState<'chat' | 'plan'>(
    b?.id === space.mainBot && !c.parent ? 'plan' : 'chat',
  )
  const [selected, setSelected] = useState('')
  const [tags, setTags] = useState('')
  const ref = useRef<HTMLTextAreaElement>(null)
  const live = active(c.phase)
  const planning = !!b && !c.parent && mode === 'plan'
  const node = space.machines.find((n) => n.id === c.node)
  const choices = space.machines.filter((n) => isReady(n) && b?.nodes.includes(n.id))
  const steer =
    w && c.phase === 'running' && !c.ask && !w.children.length && !['history', 'check'].includes(w.mode)
  const enabled = linked && (!live || steer) && !busy
  const stop = w && live && !w.children.length && w.phase !== 'unknown' && !w.plan
  useLayoutEffect(() => {
    const area = ref.current
    if (!area) return
    area.style.height = 'auto'
    area.style.height = Math.min(area.scrollHeight, 156) + 'px'
  }, [text, live])
  function change(value: string) {
    if (value) drafts.set(c.id, value)
    else drafts.delete(c.id)
    setText(value)
  }
  async function send(e: FormEvent) {
    e.preventDefault()
    if (!enabled || !text.trim()) return
    setBusy(true)
    try {
      const result = await act(
        live && w
          ? { type: 'steer', run: w.id, text }
          : {
              type: 'send',
              mode: planning ? 'plan' : 'chat',
              session: c.id,
              text,
              node: planning ? selected : c.node,
              requires: tags
                .split(/[,，]/)
                .map((x) => x.trim())
                .filter(Boolean),
            },
      )
      if (result) {
        change('')
        setOptions(false)
      }
    } finally {
      setBusy(false)
    }
  }
  if (c.recovered)
    return (
      <div className="composer">
        <p className="hint">{c.info}</p>
      </div>
    )
  if (c.closed || c.imported || c.desktop)
    return (
      <div className="locked">
        <span role="status">
          {c.closed
            ? '会话已结束，历史已保留'
            : c.imported && c.phase !== 'completed'
              ? c.info
              : '原生历史只读 · 实时操作请返回 Codex 桌面端'}
        </span>
        {!c.closed && ctx.owner && c.imported === 'refreshable' && (
          <button
            className="link"
            disabled={!linked || live || !node?.online}
            onClick={() => void act({ type: 'history', session: c.id, external: '' })}
          >
            <RefreshCcw size={15} />
            更新历史
          </button>
        )}
        {c.closed && (
          <button
            className="link"
            onClick={() => void act({ type: 'close', session: c.id, closed: false })}
          >
            重新打开
          </button>
        )}
      </div>
    )
  return (
    <footer className="composer">
      {(!linked || !node?.online || live || c.phase === 'blocked' || c.phase === 'failed') && (
        <div className="working" role="status">
          {live && <Status phase={c.phase} />}
          <span className="grow">
            {!linked
              ? 'Server 连接中断，当前为上次核验记录。操作结果待确认。'
              : live || c.phase === 'blocked' || c.phase === 'failed'
                ? c.info
                : '执行设备离线，发送后将暂存任务'}
          </span>
          {c.phase === 'unknown' && w && !w.children.length && (
            <button
              className="link"
              disabled={!linked || !node?.online || busy}
              onClick={async () => {
                setBusy(true)
                try {
                  await act({ type: 'recover', run: w.id })
                } finally {
                  setBusy(false)
                }
              }}
            >
              <RefreshCcw size={14} />
              核对原记录
            </button>
          )}
          {stop && (
            <button
              type="button"
              className="stop link"
              disabled={!linked || busy}
              onClick={async () => {
                setBusy(true)
                try {
                  await act({ type: 'stop', run: w.id })
                } finally {
                  setBusy(false)
                }
              }}
            >
              <Square size={13} />
              {w.delivery === 'pending' ? '取消暂存' : '中止'}
            </button>
          )}
        </div>
      )}
      {(!live || steer) && (
        <form className="compose-box" onSubmit={send}>
          {options && !live && (
            <div className="routing">
              {planning && (
                <Field label="指定步骤执行设备">
                  <select value={selected} onChange={(e) => setSelected(e.target.value)}>
                    <option value="">按能力匹配</option>
                    {choices.map((n) => (
                      <option key={n.id} value={n.id}>
                        {n.name} · {nodeStatus(n)}
                      </option>
                    ))}
                  </select>
                </Field>
              )}
              <Field label="需要同时具备的能力">
                <input
                  placeholder="用逗号分隔，可留空"
                  value={tags}
                  onChange={(e) => setTags(e.target.value)}
                />
              </Field>
            </div>
          )}
          <textarea
            rows={1}
            aria-label={steer ? '补充要求' : '消息'}
            placeholder={
              steer
                ? '补充正在执行的要求…'
                : planning
                  ? '描述目标，让 ' + sender(b) + ' 拟定计划…'
                  : '发消息给 ' + sender(b) + '…'
            }
            value={text}
            onChange={(e) => change(e.target.value)}
            ref={ref}
            maxLength={16000}
            readOnly={busy}
            onKeyDown={(e) => {
              if (
                e.key === 'Enter' &&
                !e.shiftKey &&
                !e.nativeEvent.isComposing &&
                e.keyCode !== 229 &&
                matchMedia('(pointer:fine)').matches
              ) {
                e.preventDefault()
                e.currentTarget.form?.requestSubmit()
              }
            }}
          />
          <div className="compose-actions">
            {!live && b && !c.parent ? (
              <label className={'mode ' + (planning ? 'on' : '')}>
                {planning ? <Workflow size={17} /> : <MessageCircle size={16} />}
                {planning ? '自主调度' : '直接对话'}
                <ChevronDown size={14} />
                <select
                  value={mode}
                  aria-label="工作方式"
                  onChange={(e) => modeChange(e.target.value === 'plan' ? 'plan' : 'chat')}
                >
                  <option value="chat">直接对话</option>
                  <option value="plan">自主调度</option>
                </select>
              </label>
            ) : (
              <span className="muted">{steer ? '追加指令' : 'Codex'}</span>
            )}
            {!live && (
              <IconButton
                label="执行条件"
                className={options || tags || (planning && selected) ? 'on' : ''}
                onClick={() => setOptions(!options)}
              >
                <SlidersHorizontal size={17} />
              </IconButton>
            )}
            {!live && !c.parent && (
              <IconButton label="跨设备版本验证" onClick={() => open({ type: 'version' })}>
                <GitBranch size={17} />
              </IconButton>
            )}
            <span className="grow" />
            <button
              aria-label={steer ? '发送补充要求' : '发送'}
              className="send"
              type="submit"
              disabled={!enabled || !text.trim()}
            >
              {busy ? <LoaderCircle className="spin" /> : <ArrowUp size={21} />}
            </button>
          </div>
        </form>
      )}
    </footer>
  )
}

export function Chat(ctx: ChatContext) {
  const { c, space, owner, go, open, act } = ctx
  const b = space.bots.find((b) => b.id === c.bot)
  const node = space.machines.find((n) => n.id === c.node)
  const main = b?.id === space.mainBot
  const w = space.work.find((w) => w.id === c.current)
  const parent = space.work.find((x) => x.id === c.parent)
  const work = new Map(space.work.filter((x) => x.session === c.id).map((x) => [x.id, x]))
  const scroller = useRef<HTMLDivElement>(null)
  const body = useRef<HTMLDivElement>(null)
  const pinned = useRef(true)
  const [down, setDown] = useState(false)
  const [limit, setLimit] = useState(80)
  const last = c.messages.at(-1)
  const unread = space.sessions.find((x) => x.id === c.id)?.unread
  const see = () => {
    const el = scroller.current
    if (el) el.scrollTop = el.scrollHeight
    pinned.current = true
    setDown(false)
  }
  useLayoutEffect(() => {
    const observer = new ResizeObserver(() => {
      if (pinned.current) see()
    })
    observer.observe(body.current!)
    observer.observe(scroller.current!)
    see()
    return () => observer.disconnect()
  }, [])
  useEffect(() => {
    if (!last || !unread || down) return
    const mark = () => {
      if (!document.hidden && pinned.current) void act({ type: 'seen', session: c.id, entry: last.id })
    }
    const timer = setTimeout(mark, 350)
    document.addEventListener('visibilitychange', mark)
    return () => {
      clearTimeout(timer)
      document.removeEventListener('visibilitychange', mark)
    }
  }, [last?.id, unread, c.id, act, down])
  const visible = c.messages.slice(-limit)
  const lastForRun = new Map(visible.map((entry) => [entry.run, entry.id]))
  return (
    <section className="chat" aria-label={c.name}>
      <header className="top">
        <IconButton label="返回会话列表" className="mobile-only" onClick={ctx.back}>
          <ArrowLeft size={20} />
        </IconButton>
        {ctx.collapsed && (
          <IconButton label="展开侧栏" className="collapse" onClick={ctx.expand}>
            <PanelLeftOpen size={20} />
          </IconButton>
        )}
        <Avatar name={sender(b)} main={main} />
        <div className="grow current-session">
          <h2>{c.name}</h2>
          <div className="location">
            <span>
              {sender(b)}
              {b?.mainSession === c.id ? ' · 主会话' : ''}
            </span>
            <i />
            <span>
              {node?.name || '设备不可用'}
              <span className={b ? 'desktop-only' : undefined}> · {c.project}</span>
            </span>
          </div>
        </div>
        <Status phase={c.phase} />
        {!c.recovered && (
          <IconButton label="会话设置" onClick={() => open({ type: 'session' })}>
            <Settings2 size={19} />
          </IconButton>
        )}
      </header>
      {parent && (
        <button className="trail" onClick={() => go(parent.session)}>
          <ArrowUpRight size={15} />
          返回发起会话 · {space.sessions.find((c) => c.id === parent.session)?.name}
        </button>
      )}
      <div
        className="messages"
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget
          pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 90
          setDown(!pinned.current)
        }}
      >
        <div className="log" ref={body}>
          {visible.length < c.messages.length && (
            <button
              className="link older"
              onClick={() => {
                const top = scroller.current!.scrollHeight
                setLimit(limit + 80)
                requestAnimationFrame(() => {
                  if (scroller.current) scroller.current.scrollTop += scroller.current.scrollHeight - top
                })
              }}
            >
              查看更早的消息
            </button>
          )}
          {!visible.length && c.imported && <p className="hint">此会话还没有可读取的文本消息。</p>}
          {!visible.length && !c.recovered && !c.desktop && !c.imported && !active(c.phase) && (
            <div className="intro">
              <Wave compact />
              <h1>{b ? '与 ' + b.name + ' 对话' : '独立会话'}</h1>
              <p>
                <Monitor size={15} />
                {node?.name} · {c.project} · Codex
              </p>
              {b && <p>{b.persona || '项目决定会保留在 Bot 设置中。'}</p>}
              {owner && b && (
                <button className="link" onClick={() => open({ type: 'bot', id: b.id })}>
                  查看项目背景和决定
                  <ChevronRight size={15} />
                </button>
              )}
            </div>
          )}
          {visible.map((item) => {
            const run = item.run && lastForRun.get(item.run) === item.id ? work.get(item.run) : null
            return (
              <div key={item.id}>
                <Message entry={item} b={b} main={main} />
                {run?.children.length ? (
                  <Children {...ctx} w={run} />
                ) : run?.result ? (
                  <Result w={run} />
                ) : null}
              </div>
            )
          })}
          {w && !c.recovered && (
            <div className="execution-evidence" role="status">
              {w.confirmedResult
                ? '执行端回执已核验'
                : c.phase === 'unknown'
                  ? '执行结果待核对，请勿再次发起'
                  : w.delivery === 'received' && active(w.phase) && !w.plan
                    ? '执行端已接收，等待最终回执'
                    : w.delivery === 'pending' && active(w.phase)
                      ? '协调端已接收，等待执行设备确认'
                      : ''}
            </div>
          )}
          {c.desktop && <DesktopHistory {...ctx} />}
          {w && c.ask && (
            <Decision
              {...ctx}
              request={c.ask}
              w={w}
              key={c.ask.id}
              disabled={!ctx.linked || c.phase === 'unknown'}
            />
          )}
          {c.phase === 'running' && !w?.children.length && (
            <div className="responding" aria-hidden="true">
              <i />
              <i />
              <i />
            </div>
          )}
        </div>
      </div>
      {down && (
        <div className="jump">
          <IconButton label="跳到最新消息" onClick={see}>
            <ArrowDown size={17} />
          </IconButton>
        </div>
      )}
      <Composer {...ctx} w={w} b={b} />
    </section>
  )
}
