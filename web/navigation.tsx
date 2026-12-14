import { useState, useEffect } from 'react'
import {
  Archive,
  ArrowLeft,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  CirclePlus,
  ClipboardCheck,
  Cpu,
  Ellipsis,
  Folder,
  Globe,
  Inbox,
  Laptop,
  Layers,
  LogOut,
  MessageCircle,
  MonitorSmartphone,
  Network,
  PanelLeftClose,
  Plus,
  Search,
  Settings2,
  ShieldCheck,
  Sparkles,
  SquarePen,
  Unplug,
  X,
} from 'lucide-react'
import {
  capabilities,
  isReady,
  unconfirmed,
  type Bot,
  type PublicSession,
  type View,
} from '../src/model.js'
import {
  Avatar,
  Brand,
  IconButton,
  Status,
  Wave,
  codexStatus,
  nodeStatus,
  time,
  type Context,
} from './ui.js'
import { RowLink } from './forms.js'

export type Page = 'sessions' | 'pending' | 'devices' | 'settings'
type Nav = Context & {
  view: View
  linked: boolean
  page: Page
  focus: string
  select: (p: Page) => void
  switchSpace: (id: string) => void
  collapse: () => void
  remote: boolean
  canRelay: boolean
  relayConflict: boolean
  offlineShell: string
  switchTransport: () => void
  logout: () => void
}
export const sections = { sessions: '会话', pending: '待处理', devices: '设备', settings: '设置' }
const pages = {
  sessions: MessageCircle,
  pending: ClipboardCheck,
  devices: MonitorSmartphone,
  settings: Settings2,
}
export function pending(space: View['space']) {
  return space.sessions.filter((c) => !c.closed && ['input', 'approval'].includes(c.phase))
}

export function TabBar({
  page,
  select,
  space,
  mobile,
}: {
  page: Page
  select: (p: Page) => void
  space: View['space']
  mobile?: boolean
}) {
  const count = pending(space).length
  return (
    <nav aria-label="工作空间导航" className={'tabs ' + (mobile ? 'mobile-tabs' : 'desktop-tabs')}>
      {(Object.keys(pages) as Page[]).map((k) => {
        const Glyph = pages[k]
        return (
          <button key={k} aria-current={page === k ? 'page' : undefined} onClick={() => select(k)}>
            <Glyph size={19} />
            {sections[k]}
            {k === 'pending' && count > 0 ? <span>{count}</span> : null}
          </button>
        )
      })}
    </nav>
  )
}

function ChatLink({
  session: c,
  focus,
  go,
}: {
  session: PublicSession
  focus: string
  go: (id: string) => void
}) {
  return (
    <button className={'chat-link ' + (focus === c.id ? 'selected' : '')} onClick={() => go(c.id)}>
      <span className="chat-title">
        {c.unread && <i className="unread" />}
        <b>{c.name}</b>
        <time>{time(c.updated)}</time>
      </span>
      <span className="chat-sub">
        <Status phase={c.phase} short />
        <span>
          {c.ask?.title || c.preview.replace(/\*\*|\x60{1,3}/g, '') || (!c.closed ? '新会话' : '已结束')}
        </span>
      </span>
    </button>
  )
}

async function enterBot(ctx: Context, b: Bot) {
  if (b.recovered) {
    if (ctx.owner) ctx.open({ type: 'bot', id: b.id })
    return
  }
  const main = ctx.space.sessions.find((c) => c.id === b.mainSession && !c.closed)
  if (main) return ctx.go(main.id)
  const latest = ctx.space.sessions
    .filter((c) => c.bot === b.id && !c.closed && !c.imported && !c.desktop && !c.parent)
    .sort((a, b) => b.updated - a.updated)[0]
  if (latest) return ctx.go(latest.id)
  const node =
    ctx.space.machines.find((n) => n.id === b.preferred && n.info.projects.includes(b.project))?.id ||
    b.host
  const result = await ctx.act({
    type: 'session',
    bot: b.id,
    project: b.project,
    node,
    name: b.name + ' · 新会话',
    independent: false,
  })
  if (result?.id) ctx.go(result.id)
}

function BotGroup({ ctx, b, items }: { ctx: Nav; b: Bot; items: PublicSession[] }) {
  const [fold, setFold] = useState(false)
  const [starting, setStarting] = useState(false)
  const main = ctx.space.mainBot === b.id
  const host = ctx.space.machines.find((n) => n.id === b.host)
  useEffect(() => {
    if (items.some((c) => c.id === ctx.focus)) setFold(false)
  }, [ctx.focus])
  return (
    <section className={'bot-group ' + (main ? 'main-group' : '')}>
      <div className="bot-row">
        <button
          className="bot-label"
          disabled={starting || (!ctx.owner && b.recovered)}
          onClick={async () => {
            setStarting(true)
            try {
              await enterBot(ctx, b)
            } finally {
              setStarting(false)
            }
          }}
        >
          <Avatar name={b.name} main={main} small />
          <b>{b.name}</b>
          {!host?.online || host.revoked ? (
            <span className="muted">
              {b.recovered ? '待重新授权' : host?.revoked ? '已撤销' : '离线'}
            </span>
          ) : (
            main && <span className="main-role">主 Bot</span>
          )}
        </button>
        {ctx.owner && (
          <IconButton label={'设置 ' + b.name} onClick={() => ctx.open({ type: 'bot', id: b.id })}>
            <Ellipsis size={17} />
          </IconButton>
        )}
        {!b.recovered && (
          <IconButton
            label={'为 ' + b.name + ' 新建会话'}
            onClick={() => ctx.open({ type: 'new', bot: b.id })}
          >
            <Plus size={17} />
          </IconButton>
        )}
        {!!items.length && (
          <IconButton
            label={fold ? '展开会话' : '折叠会话'}
            aria-expanded={!fold}
            onClick={() => setFold(!fold)}
          >
            {fold ? <ChevronRight size={15} /> : <ChevronDown size={15} />}
          </IconButton>
        )}
      </div>
      {!fold && items.map((c) => <ChatLink key={c.id} session={c} focus={ctx.focus} go={ctx.go} />)}
    </section>
  )
}

export function Sidebar(ctx: Nav) {
  const { view, space, owner, open, linked, focus, go } = ctx
  const [find, setFind] = useState(false)
  const [query, setQuery] = useState('')
  const [archive, setArchive] = useState(false)
  const nodes = space.machines.filter(isReady)
  const approved = nodes.length > 0
  const all = [...space.sessions]
    .filter((c) => c.closed === archive)
    .sort((a, b) => b.updated - a.updated)
  const bots = [...space.bots].sort(
    (a, b) => Number(b.id === space.mainBot) - Number(a.id === space.mainBot),
  )
  const matches = (c: PublicSession) =>
    [c.name, c.preview, bots.find((b) => b.id === c.bot)?.name, c.project]
      .join(' ')
      .toLowerCase()
      .includes(query.toLowerCase())
  const direct = all.filter((c) => !c.bot)
  return (
    <aside className={'side ' + (ctx.page === 'sessions' && !focus ? 'mobile-visible' : '')}>
      <header className="sidebar-head">
        <Brand />
        <IconButton label="收起侧栏" className="collapse" onClick={ctx.collapse}>
          <PanelLeftClose size={18} />
        </IconButton>
        <label className="switcher">
          <Layers size={16} />
          <span>{space.name}</span>
          <ChevronsUpDown size={14} />
          <select
            aria-label="切换空间"
            value={space.id}
            onChange={(e) => ctx.switchSpace(e.target.value)}
          >
            {view.spaces.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
            {owner && <option value="+">＋ 新建空间</option>}
          </select>
        </label>
      </header>
      <TabBar page={ctx.page} select={ctx.select} space={space} />
      <div className="session-tools">
        {find ? (
          <div className="search-box">
            <Search size={17} />
            <input
              placeholder="搜索会话、Bot 或项目"
              aria-label="搜索会话"
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <IconButton
              label="关闭搜索"
              onClick={() => {
                setQuery('')
                setFind(false)
              }}
            >
              <X size={16} />
            </IconButton>
          </div>
        ) : (
          <>
            <button
              className="new-chat"
              onClick={() => (approved ? open({ type: 'new' }) : ctx.select('devices'))}
            >
              <SquarePen size={17} />
              {approved ? '新建会话' : '查看设备'}
            </button>
            <IconButton label="搜索" onClick={() => setFind(true)}>
              <Search size={18} />
            </IconButton>
            <IconButton
              className={archive ? 'on' : ''}
              label={archive ? '返回活跃会话' : '已结束会话'}
              onClick={() => setArchive(!archive)}
            >
              <Archive size={18} />
            </IconButton>
          </>
        )}
      </div>
      <div className="session-list">
        {find || archive ? (
          <>
            <div className="group-caption">{archive ? '已结束会话' : '搜索结果'}</div>
            {!all.some(matches) && <p className="hint quiet">没有匹配的会话</p>}
            {all.filter(matches).map((c) => (
              <ChatLink key={c.id} session={c} focus={focus} go={go} />
            ))}
          </>
        ) : (
          <>
            {(bots.length > 0 || approved) && (
              <div className="group-caption">
                项目 Bot
                {owner && approved && (
                  <IconButton label="新建 Bot" onClick={() => open({ type: 'bot' })}>
                    <CirclePlus size={17} />
                  </IconButton>
                )}
              </div>
            )}
            {bots.map((b) => (
              <BotGroup key={b.id} b={b} ctx={ctx} items={all.filter((c) => c.bot === b.id)} />
            ))}
            {!bots.length && (
              <div className="side-blank mobile-only">
                <Wave compact />
                <b>{approved ? '开始第一个项目' : '连接你的工作设备'}</b>
                <p>{approved ? '用 Bot 保存项目背景和决定。' : '确认一台设备，开始跨端工作。'}</p>
                {owner && (
                  <button
                    className="outline"
                    onClick={() => (approved ? open({ type: 'bot' }) : ctx.select('devices'))}
                  >
                    {approved ? '创建 Bot' : '管理设备'}
                    <ArrowRightIcon />
                  </button>
                )}
              </div>
            )}
            {!!direct.length && (
              <section>
                <div className="group-caption">独立会话</div>
                {direct.map((c) => (
                  <ChatLink key={c.id} session={c} focus={focus} go={go} />
                ))}
              </section>
            )}
          </>
        )}
      </div>
      <footer className="side-footer">
        <span className={linked ? 'online dot' : 'dot'} />
        <span>{linked ? '已连接' : '连接中断'}</span>
        <span className="grow" />
        <button onClick={() => ctx.select('devices')}>
          <Cpu size={15} />
          {nodes.filter((n) => n.online).length} 台在线
        </button>
      </footer>
    </aside>
  )
}
function ArrowRightIcon() {
  return <ChevronRight size={16} />
}

export function Start(ctx: Nav) {
  const { space, owner, open, select } = ctx
  const ready = space.machines.filter(isReady)
  const invites = space.machines.filter((m) => !m.revoked && !m.approved)
  const main = space.bots.find((b) => b.id === space.mainBot)
  const todo = pending(space)
  const recent = [...space.sessions]
    .filter((c) => !c.closed)
    .sort((a, b) => b.updated - a.updated)
    .slice(0, 4)
  return (
    <div className="start-scroll">
      <div className="start">
        <Wave compact />
        <h1>{!ready.length ? '连接工作设备' : main ? '回到' + space.name : '开始一段对话'}</h1>
        <p>
          {!ready.length
            ? invites.length
              ? '有设备正在等待你确认接入。'
              : '为当前空间添加一台运行 Manager 的电脑。'
            : main?.recovered
              ? owner
                ? '请先重新授权主 Bot，原有历史仅供查阅。'
                : '请联系管理端重新授权主 Bot。'
              : main
                ? '通过主 Bot 协调多个项目，或直接进入会话。'
                : '选择项目 Bot，或直接使用已配置的 Codex。'}
        </p>
        <div className="start-actions">
          {!ready.length ? (
            <button className="primary" onClick={() => select('devices')}>
              <Laptop />
              {invites.length ? '查看待确认设备' : '设备管理'}
            </button>
          ) : (
            <>
              {main && (!main.recovered || owner) ? (
                <button className="primary" onClick={() => void enterBot(ctx, main)}>
                  <Sparkles />
                  {main.recovered ? '重新授权' : '打开'} {main.name}
                </button>
              ) : (
                owner && (
                  <button className="primary" onClick={() => open({ type: 'bot' })}>
                    <Plus />
                    新建 Bot
                  </button>
                )
              )}
              <button className="outline" onClick={() => open({ type: 'new', kind: 'direct' })}>
                <SquarePen />
                独立会话
              </button>
            </>
          )}
        </div>
        {!!todo.length && (
          <RowLink onClick={() => select('pending')}>
            <ClipboardCheck />有 {todo.length} 项工作需要你处理
          </RowLink>
        )}
        {!!recent.length && (
          <div className="recents">
            <h3>最近会话</h3>
            {recent.map((c) => (
              <button key={c.id} onClick={() => ctx.go(c.id)}>
                <MessageCircle size={17} />
                <b>{c.name}</b>
                <Status phase={c.phase} short />
                <ChevronRight size={15} />
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}

export function Management(ctx: Nav) {
  const { select, space, view, open, page, owner, go, linked } = ctx
  const todo = pending(space)
  const problems = space.sessions.filter(
    (c) => !c.closed && ['failed', 'blocked', 'unknown'].includes(c.phase),
  )
  const nodes = space.machines
    .filter((m) => !m.revoked)
    .sort((a, b) => Number(a.approved) - Number(b.approved))
  return (
    <>
      <div className="top mobile-only">
        <IconButton label="返回会话" onClick={() => select('sessions')}>
          <ArrowLeft />
        </IconButton>
        <span>{space.name}</span>
      </div>
      <div className="manage-scroll">
        <div className="manage">
          <h1>{sections[page]}</h1>
          {page === 'pending' && (
            <>
              {todo.length || problems.length ? (
                [
                  { list: todo, title: '需要你处理' },
                  { list: problems, title: '需要关注' },
                ].map(
                  (section) =>
                    section.list.length > 0 && (
                      <section key={section.title}>
                        <h3>{section.title}</h3>
                        {section.list.map((c) => {
                          const member = space.bots.find((b) => b.id === c.bot)
                          return (
                            <button key={c.id} className="list-row" onClick={() => go(c.id)}>
                              <Avatar
                                name={member?.name || 'Codex'}
                                main={!!member && member.id === space.mainBot}
                              />
                              <span className="grow">
                                <b>{c.name}</b>
                                <small>
                                  {member?.name || '独立会话'} · {c.info}
                                </small>
                              </span>
                              <Status phase={c.phase} />
                              <ChevronRight />
                            </button>
                          )
                        })}
                      </section>
                    ),
                )
              ) : (
                <div className="empty">
                  <Inbox size={32} />
                  <h2>目前没有待处理事项</h2>
                  <p>需要你输入或审批的工作会出现在这里。</p>
                </div>
              )}
            </>
          )}
          {page === 'devices' && (
            <>
              <p className="caption">
                {linked ? 'Server 已连接' : 'Server 连接中断，正在重新连接'} · 仅显示「{space.name}
                」获准查看的设备
              </p>
              <section>
                <h3>
                  工作设备
                  {owner && (
                    <button className="outline" onClick={() => open({ type: 'pair', target: 'node' })}>
                      <Plus />
                      接入设备
                    </button>
                  )}
                </h3>
                {!nodes.length && (
                  <div className="empty">
                    <Laptop size={32} />
                    <p>还没有接入的工作设备</p>
                  </div>
                )}
                {nodes.map((m) => (
                  <article key={m.id} className="node-card">
                    <div className="identity">
                      <span className="tile">
                        <Laptop />
                      </span>
                      <div className="grow">
                        <h4>{m.name}</h4>
                        <p>
                          {m.info.os} · {codexStatus(m)}
                        </p>
                      </div>
                      <span className={'presence ' + (m.online ? 'yes' : '')}>
                        <i className="dot" />
                        {nodeStatus(m)}
                      </span>
                    </div>
                    <div className="tags">
                      {capabilities(m)
                        .filter((x) => x !== m.info.os && x !== 'codex')
                        .map((c) => (
                          <span key={c}>{c}</span>
                        ))}
                      {unconfirmed(m).map((c) => (
                        <span key={'pending-' + c}>{c} · 待确认</span>
                      ))}
                    </div>
                    <p className="card-meta">
                      <Folder size={15} />
                      {m.info.projects.join('、') || '等候目录信息'}
                    </p>
                    <footer>
                      {m.approved ? (
                        <span>
                          <ShieldCheck size={15} />
                          {m.allowModel ? '已允许模型调用' : '未允许模型调用'}
                        </span>
                      ) : (
                        <span>核对本机信息后再批准</span>
                      )}
                      {owner && (
                        <button
                          className={m.approved ? 'outline' : 'primary'}
                          onClick={() => open({ type: 'device', id: m.id })}
                        >
                          {m.approved ? '管理权限' : '确认接入'}
                        </button>
                      )}
                    </footer>
                  </article>
                ))}
              </section>
              <section>
                <h3>
                  浏览器
                  {owner && (
                    <button className="outline" onClick={() => open({ type: 'pair', target: 'client' })}>
                      <Plus />
                      配对浏览器
                    </button>
                  )}
                </h3>
                {view.clients.map((c) => (
                  <div key={c.id} className="list-row">
                    <Globe />
                    <span className="grow">
                      <b>
                        {c.name}
                        {c.id === view.me.id ? '（当前）' : ''}
                      </b>
                      <small>
                        {c.owner ? '管理端 · 全部空间' : space.name}　
                        {c.pending
                          ? '待确认'
                          : new Date(c.created).toLocaleDateString('zh-CN') + ' 配对'}
                        {c.fingerprint && <span className="key-code">{c.fingerprint}</span>}
                      </small>
                    </span>
                    {owner && c.pending && c.fingerprint && (
                      <button
                        className="link"
                        onClick={() =>
                          open({
                            type: 'confirm',
                            title: '确认浏览器身份？',
                            detail:
                              '请与新设备核对指纹 ' +
                              c.fingerprint +
                              '。确认后，该浏览器能读取「' +
                              space.name +
                              '」的历史、发起任务和处理审批。',
                            label: '指纹一致，允许接入',
                            perform: async () =>
                              !!(await ctx.act({
                                type: 'confirmClient',
                                client: c.id,
                                fingerprint: c.fingerprint!,
                              })),
                          })
                        }
                      >
                        核对指纹
                      </button>
                    )}
                    {owner && c.id !== view.me.id && (
                      <button
                        className="danger-link link"
                        onClick={() =>
                          open({
                            type: 'confirm',
                            title: '撤销此浏览器？',
                            detail: '浏览器将无法继续查看记录和发出指令。已经开始的工作需单独核实。',
                            label: '撤销访问',
                            perform: async () =>
                              !!(await ctx.act({ type: 'revokeClient', client: c.id })),
                          })
                        }
                      >
                        撤销
                      </button>
                    )}
                  </div>
                ))}
              </section>
            </>
          )}
          {page === 'settings' && (
            <>
              <p className="caption">
                {view.me.name} · {owner ? '管理端' : '已配对浏览器'}
              </p>
              <section>
                <h3>
                  工作空间
                  {owner && (
                    <button className="outline" onClick={() => open({ type: 'space', create: true })}>
                      <Plus />
                      新建空间
                    </button>
                  )}
                </h3>
                {view.spaces.map((s) => (
                  <button key={s.id} className="list-row" onClick={() => ctx.switchSpace(s.id)}>
                    <Layers />
                    <span className="grow">
                      <b>{s.name}</b>
                      <small>{space.id === s.id ? '当前空间' : '切换空间'}</small>
                    </span>
                    <ChevronRight />
                  </button>
                ))}
                {owner && (
                  <RowLink onClick={() => open({ type: 'space' })}>
                    <Settings2 />
                    空间名称与隔离要求
                  </RowLink>
                )}
                <div className="list-row">
                  <ShieldCheck />
                  <span className="grow">
                    <b>完整同步 · C 档</b>
                    <small>可信协调端保存已授权的加密历史。执行设备保管原始记录。</small>
                  </span>
                </div>
                <div className="list-row">
                  <Globe />
                  <span className="grow">
                    <b>
                      {ctx.remote ? '密文中继' : '本机直连'} · {linked ? '已连接' : '正在重连'}
                    </b>
                    <small>此浏览器与可信协调端之间端到端加密。每次操作由本设备签名。</small>
                    {view.security && (
                      <div className="trust-details">
                        <details>
                          <summary>核对连接身份</summary>
                          <span>协调端指纹</span>
                          <code>{view.security.pin}</code>
                          {view.security.relayPin && (
                            <>
                              <span>中继绑定指纹</span>
                              <code>{view.security.relayPin}</code>
                            </>
                          )}
                          <small>变更中继需先在本机确认，再从可信直连重新配对。</small>
                        </details>
                      </div>
                    )}
                    {ctx.relayConflict && (
                      <small>请为中继使用独立的主机名，仅更换端口无法隔离 Cookie。</small>
                    )}
                    {ctx.remote && (
                      <small>{ctx.offlineShell || '正在准备离线打开所需的应用界面…'}</small>
                    )}
                    {view.me.fingerprint && (
                      <span className="key-code">本机指纹　{view.me.fingerprint}</span>
                    )}
                  </span>
                  {ctx.canRelay && (
                    <button className="link" onClick={ctx.switchTransport}>
                      {ctx.remote ? '切回直连' : '使用中继'}
                    </button>
                  )}
                </div>
                <div className="list-row">
                  <Network />
                  <span className="grow">
                    <b>{space.strict ? '严格隔离 · 暂停分配' : '按空间授权'}</b>
                    <small>请仅接入受信任的执行环境。当前版本无法确认系统级隔离。</small>
                  </span>
                </div>
              </section>
              <section>
                <h3>
                  Bot 设置
                  {owner && space.machines.some(isReady) && (
                    <button className="outline" onClick={() => open({ type: 'bot' })}>
                      <Plus />
                      新建 Bot
                    </button>
                  )}
                </h3>
                {space.bots.map((b) => (
                  <button
                    key={b.id}
                    className="list-row"
                    disabled={b.recovered && !owner}
                    onClick={() => (owner ? open({ type: 'bot', id: b.id }) : void enterBot(ctx, b))}
                  >
                    <Avatar name={b.name} main={space.mainBot === b.id} />
                    <span className="grow">
                      <b>{b.name}</b>
                      <small>
                        {space.mainBot === b.id ? '主 Bot' : '项目 Bot'} · {b.project}
                      </small>
                    </span>
                    <ChevronRight />
                  </button>
                ))}
                {!space.bots.length && <p className="caption">还没有项目 Bot。</p>}
              </section>
              <section>
                <button
                  className="outline"
                  onClick={() =>
                    open({
                      type: 'confirm',
                      title: '断开当前浏览器？',
                      detail: '此浏览器将退出，重新登录需要新的配对码。',
                      label: '断开配对',
                      perform: async () => {
                        await ctx.logout()
                        return true
                      },
                    })
                  }
                >
                  <LogOut />
                  断开当前浏览器
                </button>
              </section>
            </>
          )}
          {!linked && (
            <p className="warning">
              <Unplug />
              当前状态可能已过期
            </p>
          )}
        </div>
      </div>
    </>
  )
}
