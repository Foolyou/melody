import { useState, type ReactNode } from 'react'
import { ArrowRight, Check, Clipboard, ShieldAlert } from 'lucide-react'
import { active, isReady, type Bot, type Conversation, type Machine } from '../src/model.js'
import {
  Dialog,
  Field,
  Form,
  Multi,
  Toggle,
  type Context,
  type ModalName,
  nodeStatus,
  codexStatus,
} from './ui.js'

type Section = Context & { close: () => void }
const tags = (v: string) => [
  ...new Set(
    v
      .split(/[，,\n]/)
      .map((v) => v.trim())
      .filter(Boolean),
  ),
]
const option = (m: Machine) => (
  <option value={m.id} key={m.id}>
    {m.name} · {m.info.os} · {nodeStatus(m)}
  </option>
)

function SpaceForm({
  act,
  space,
  close,
  create,
  change,
}: Section & { create?: boolean; change: (id: string) => void }) {
  const [name, setName] = useState(create ? '' : space.name)
  const [strict, setStrict] = useState(create ? false : space.strict)
  return (
    <Form
      close={close}
      disabled={!name.trim()}
      submit={async () => {
        const result = await act({ type: create ? 'newSpace' : 'editSpace', name, strict })
        if (result) {
          close()
          if (result.id) change(result.id)
        }
      }}
    >
      <Field label="空间名称">
        <input
          placeholder="例如，个人项目"
          autoFocus
          maxLength={50}
          required
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
      </Field>
      <p className="hint">每个空间分别管理设备、Bot、会话和权限。跨空间查询和委派会被拒绝。</p>
      <Toggle
        label="要求严格隔离"
        value={strict}
        on={setStrict}
        hint="本版本无法验证系统级隔离。启用后会阻止该空间向设备分配新任务。"
      />
    </Form>
  )
}

function DeviceForm({ m, act, close, open, space }: Section & { m: Machine }) {
  const [models, setModels] = useState(m.allowModel)
  const [native, setNative] = useState(m.allowNative)
  const [busy, setBusy] = useState(m.busy)
  const [caps, setCaps] = useState(m.tags.join('，'))
  return (
    <Form
      label={m.approved ? '保存权限' : '确认接入'}
      disabled={!m.approved && !m.online}
      close={close}
      submit={async () => {
        if (
          await act({
            type: 'manage',
            node: m.id,
            allowModel: models,
            allowNative: native,
            busy,
            tags: tags(caps),
          })
        )
          close()
      }}
    >
      <div className="info-box">
        <b>
          {m.name} · {nodeStatus(m)}
        </b>
        <p>
          {m.info.os} · {codexStatus(m)} · {m.info.write ? '工作目录可写' : '只读沙箱'}
        </p>
        {m.fingerprint && (
          <p>
            设备指纹　<code>{m.fingerprint}</code>
          </p>
        )}
        <p>项目目录代号　{m.info.projects.join('、') || '待确认'}</p>
        <p>本机能力　{[...m.info.tools, ...m.info.features].join('、') || '待确认'}</p>
      </div>
      {!m.approved && (
        <div className="hint">
          请与 Manager 终端核对指纹和登记信息。确认后，「{space.name}
          」内已配对的客户端可以使用获准的项目和能力。
        </div>
      )}
      <Toggle
        label="允许调用 Codex"
        value={models}
        on={setModels}
        hint="允许向模型发送本次任务内容、会话上下文、项目背景、已确认决定和执行所需的上下文。请只接入受信任的工作目录。"
      />
      <Toggle
        label="允许查看原生历史"
        value={native}
        on={setNative}
        disabled={!m.info.native}
        hint={
          m.info.native
            ? '允许管理端导入本机指定项目的对话。同步后的内容对本空间授权设备可见。'
            : 'Manager 启动时未开放原生历史。'
        }
      />
      <Toggle label="标记为占用" value={busy} on={setBusy} hint="暂停分配新任务，已有工作单独核实。" />
      <Field
        label="补充能力"
        hint="用逗号分隔。自定义能力需要 Manager 在本机核实可用，才能用于分配工作。"
      >
        <input
          placeholder="例如，台架，构建工具"
          value={caps}
          onChange={(e) => setCaps(e.target.value)}
        />
      </Field>
      <button
        className="link danger-link"
        type="button"
        onClick={() =>
          open({
            type: 'confirm',
            title: '撤销 ' + m.name + ' 的访问？',
            label: '撤销设备',
            detail:
              '后续调用将被拒绝。已经开始的任务需要在执行设备上核实是否停止。再次接入需要重新配对。',
            perform: async () => !!(await act({ type: 'revokeNode', node: m.id })),
          })
        }
      >
        撤销设备访问
      </button>
    </Form>
  )
}
function BotForm({ space, act, close, existing }: Section & { existing?: Bot }) {
  const list = space.machines.filter(
    (n) => isReady(n) && (!existing?.recovered || n.info.projects.includes(existing.project)),
  )
  const [name, setName] = useState(existing?.name ?? '')
  const [host, setHost] = useState(existing?.recovered ? '' : (existing?.host ?? list[0]?.id ?? ''))
  const m = list.find((n) => n.id === host)
  const [project, setProject] = useState(existing?.project ?? m?.info.projects[0] ?? '')
  const [persona, setPersona] = useState(existing?.persona ?? '')
  const [memory, setMemory] = useState(existing?.memory ?? '')
  const [primary, setPrimary] = useState(existing ? space.mainBot === existing.id : !space.mainBot)
  const [allowed, setAllowed] = useState(
    existing?.nodes.filter((k) => list.some((n) => n.id === k)) ?? [host],
  )
  const [preferred, setPreferred] = useState(existing?.preferred ?? '')
  const [partners, setPartners] = useState(existing?.partners ?? [])
  const [requires, setRequires] = useState(existing?.requires.join('，') ?? '')
  const peers = space.bots.filter((b) => !b.recovered && b.id !== existing?.id)
  if (!list.length)
    return (
      <div className="form-body">
        <p>
          {existing?.recovered
            ? '请先确认提供原项目代号「' + existing.project + '」的工作设备。'
            : '请先在设备页确认一台工作设备。'}
        </p>
      </div>
    )
  const chosen = list.filter((n) => n.id === host || allowed.includes(n.id))
  return (
    <Form
      close={close}
      label={existing ? '保存' : '创建 Bot'}
      disabled={!name.trim() || !host || !project}
      submit={async () => {
        const result = await act({
          type: 'saveBot',
          bot: existing?.id ?? '',
          name,
          host,
          project,
          persona,
          memory,
          preferred: chosen.some((n) => n.id === preferred) ? preferred : '',
          nodes: chosen.map((m) => m.id),
          partners,
          requires: tags(requires),
        })
        if (!result?.id) return
        if (primary && space.mainBot !== result.id) await act({ type: 'primary', bot: result.id })
        if (!primary && space.mainBot === result.id) await act({ type: 'primary', bot: '' })
        close()
      }}
    >
      {existing?.recovered && (
        <p className="hint">已恢复背景和决定。请重新选择承载设备及授权范围，旧会话保留为只读。</p>
      )}
      <Field label="Bot 名称">
        <input
          required
          autoFocus
          maxLength={48}
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="例如，产品研发"
        />
      </Field>
      <div className="form-row">
        <Field label="承载设备">
          <select
            disabled={!!existing && !existing.recovered}
            value={host}
            onChange={(e) => {
              setHost(e.target.value)
              if (!existing?.recovered)
                setProject(list.find((n) => n.id === e.target.value)?.info.projects[0] ?? '')
              setAllowed([e.target.value])
            }}
          >
            {existing?.recovered && (
              <option value="" disabled>
                选择承载设备
              </option>
            )}
            {list.map(option)}
          </select>
        </Field>
        <Field label="项目目录代号">
          <select disabled={!!existing} value={project} onChange={(e) => setProject(e.target.value)}>
            {m?.info.projects.map((p) => (
              <option key={p}>{p}</option>
            ))}
          </select>
        </Field>
      </div>
      <Toggle
        label="设为空间主 Bot"
        value={primary}
        on={setPrimary}
        hint={
          space.mainBot && space.mainBot !== existing?.id
            ? '设为主 Bot 将替换当前主入口，保留原项目和权限。'
            : '协调多个项目，不额外获得权限。'
        }
      />
      <Field label="项目背景与偏好">
        <textarea
          placeholder="描述这个 Bot 负责的工作和偏好"
          maxLength={4000}
          value={persona}
          onChange={(e) => setPersona(e.target.value)}
          rows={3}
        />
      </Field>
      <Field label="已确认的决定" hint="这些内容会随本项目后续任务提供给 Codex。">
        <textarea
          value={memory}
          onChange={(e) => setMemory(e.target.value)}
          maxLength={4000}
          rows={3}
          placeholder="记录需要跨会话保留的决定"
        />
      </Field>
      {!!peers.length && <Multi label="允许委派给" items={peers} values={partners} on={setPartners} />}
      {list.length > 1 && (
        <Multi
          label="除承载设备外，还允许使用"
          items={list.filter((n) => n.id !== host)}
          values={allowed}
          on={setAllowed}
        />
      )}
      {chosen.length > 1 && (
        <Field label="常用执行设备">
          <select value={preferred} onChange={(e) => setPreferred(e.target.value)}>
            <option value="">优先承载设备</option>
            {chosen.filter((n) => n.info.projects.includes(project)).map(option)}
          </select>
        </Field>
      )}
      <Field label="必要能力" hint="同一设备必须同时具备所列条件。">
        <input
          value={requires}
          onChange={(e) => setRequires(e.target.value)}
          placeholder="用逗号分隔，可选"
        />
      </Field>
    </Form>
  )
}

function NewSession({
  space,
  act,
  close,
  go,
  initial,
  choice,
  owner,
}: Section & { initial?: string; choice?: 'history' | 'direct' | 'project' }) {
  const all = space.machines.filter(isReady)
  const availableBots = space.bots.filter((b) => !b.recovered)
  const [draft] = useState(() => crypto.randomUUID())
  const [kind, setKind] = useState(choice ?? (initial || availableBots.length ? 'project' : 'direct'))
  const [bot, setBot] = useState(
    initial || availableBots.find((b) => b.id === space.mainBot)?.id || availableBots[0]?.id || '',
  )
  const b = kind === 'project' ? availableBots.find((v) => v.id === bot) : undefined
  const [selected, setSelected] = useState('')
  const [folder, setFolder] = useState('')
  const [name, setName] = useState('')
  const [auto, setAuto] = useState(false)
  const available = all.filter((n) =>
    kind === 'history'
      ? n.info.native && n.allowNative
      : b
        ? b.nodes.includes(n.id) && n.info.projects.includes(b.project)
        : true,
  )
  const n =
    available.find((n) => n.id === selected) ||
    available.find((n) => n.id === b?.preferred) ||
    available.find((n) => n.id === b?.host) ||
    available[0]
  const project = b?.project || (n?.info.projects.includes(folder) ? folder : n?.info.projects[0]) || ''
  const disabled = !n || !project || (kind === 'project' && !b)
  const history = kind === 'history'
  return (
    <Form
      close={close}
      disabled={disabled}
      label={history ? '查看可用历史' : '进入会话'}
      submit={async () => {
        if (!n) return
        const candidate =
          history &&
          space.sessions.find((c) => c.desktop && c.node === n.id && c.project === project && !c.closed)
        if (candidate) {
          if (
            !active(candidate.phase) &&
            !(await act({ type: 'history', session: candidate.id, external: '' }))
          )
            return
          close()
          go(candidate.id)
          return
        }
        const result = history
          ? await act({ type: 'discover', draft, node: n.id, project })
          : await act({
              type: 'session',
              name: name.trim() || (b ? b.name + ' · 新会话' : '独立会话'),
              bot: b?.id ?? '',
              node: n.id,
              project,
              independent: kind === 'direct' && !auto,
            })
        if (!result?.id) return
        close()
        go(result.id)
      }}
    >
      <div className="segments">
        <button
          className={kind === 'project' ? 'current' : ''}
          type="button"
          disabled={!availableBots.length}
          onClick={() => setKind('project')}
        >
          项目 Bot
        </button>
        <button
          className={kind === 'direct' ? 'current' : ''}
          type="button"
          onClick={() => setKind('direct')}
        >
          独立会话
        </button>
        {owner && (
          <button type="button" className={history ? 'current' : ''} onClick={() => setKind('history')}>
            原生历史
          </button>
        )}
      </div>
      {kind === 'project' && (
        <Field label="项目 Bot">
          <select
            value={bot}
            onChange={(e) => {
              setBot(e.target.value)
              setSelected('')
            }}
          >
            {availableBots.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name}
              </option>
            ))}
          </select>
        </Field>
      )}
      {n ? (
        <>
          <Field label="执行设备">
            <select value={n.id} onChange={(e) => setSelected(e.target.value)}>
              {available.map(option)}
            </select>
          </Field>
          <Field label="项目目录代号">
            <select value={project} disabled={!!b} onChange={(e) => setFolder(e.target.value)}>
              {n.info.projects.map((p) => (
                <option key={p}>{p}</option>
              ))}
            </select>
          </Field>
          {!history && (
            <Field label="会话名称">
              <input
                maxLength={64}
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder={b ? b.name + ' · 新会话' : '独立会话'}
              />
            </Field>
          )}
          {kind === 'direct' && (
            <Toggle
              label="根据目录自动匹配 Bot"
              hint="只有一个获准的项目匹配时才会关联。"
              value={auto}
              on={setAuto}
            />
          )}
          {history ? (
            <div className="hint">
              只查阅当前项目的桌面历史，自动匹配唯一的项目 Bot。实时操作请返回 Codex 桌面客户端。
            </div>
          ) : (
            <p className="hint">
              {codexStatus(n)} · {n.allowModel ? '已授权调用模型' : '尚未授权调用模型'} ·{' '}
              {n.info.write ? '项目可写' : '只读沙箱'}
            </p>
          )}
        </>
      ) : (
        <p className="hint">
          {history
            ? '需在 Manager 启动时指定 --native，并在设备页允许查看原生历史。'
            : '请先在设备页确认工作设备及项目目录。'}
        </p>
      )}
    </Form>
  )
}

function PairDevice({ act, target, space }: Section & { target: 'node' | 'client' }) {
  const [value, setValue] = useState('')
  const [pin, setPin] = useState('')
  const [expires, setExpires] = useState(0)
  const [copied, setCopied] = useState(false)
  return (
    <div className="form-body">
      <p>
        {target === 'client'
          ? '在新浏览器打开同一服务地址，输入下方指纹和配对码，确认设备身份后可访问「' +
            space.name +
            '」中的项目和会话。'
          : '在设备上运行 Manager，核对 Server 证书后按提示输入配对码。登记后需在设备页确认权限。'}
      </p>
      {value && (
        <>
          <div className="pair-pin">
            <span>协调端指纹</span>
            <code>{pin}</code>
            {target === 'node' && <small>通过 --coordinator-pin 指定此指纹。</small>}
          </div>
          <div className="code-slip">
            <strong>
              {value.slice(0, 5)} {value.slice(5)}
            </strong>
            <button
              className="icon"
              title="复制配对码"
              onClick={async () => {
                try {
                  await navigator.clipboard.writeText(value)
                  setCopied(true)
                } catch {
                  setCopied(false)
                }
              }}
            >
              {copied ? <Check /> : <Clipboard />}
            </button>
          </div>
          <p className="hint">
            有效至 {new Date(expires).toLocaleTimeString('zh-CN')}，仅限一次。请勿在公开渠道分享。
          </p>
        </>
      )}
      <button
        className="primary"
        onClick={async () => {
          const r = await act({ type: 'pair', target })
          if (r?.code && r.expires) {
            setPin(r.pin ?? '')
            setValue(r.code)
            setExpires(r.expires)
            setCopied(false)
          }
        }}
      >
        {value ? '重新生成' : '生成配对码'}
      </button>
    </div>
  )
}

function EditSession({ space, act, close, current }: Section & { current: Conversation }) {
  const [name, setName] = useState(current.name)
  const [bot, setBot] = useState(current.bot)
  const main = space.bots.find((b) => b.id === current.bot)?.mainSession === current.id
  const node = space.machines.find((m) => m.id === current.node)
  return (
    <Form
      close={close}
      submit={async () => {
        if (name !== current.name && !(await act({ type: 'rename', name, session: current.id }))) return
        if (bot !== current.bot && !(await act({ type: 'associate', bot, session: current.id }))) return
        close()
      }}
    >
      <p className="hint">
        {node?.name || '设备不可用'} · {current.project}
        {main ? ' · 主会话' : ''}
      </p>
      <Field label="会话名称">
        <input value={name} onChange={(e) => setName(e.target.value)} maxLength={64} required />
      </Field>
      {!current.parent && (
        <Field label="归属 Bot" hint="保留原历史，不自动替换主会话。执行中的会话需等工作完成后再调整。">
          <select value={bot} onChange={(e) => setBot(e.target.value)}>
            <option value="">独立会话</option>
            {space.bots
              .filter((b) => b.nodes.includes(current.node) && b.project === current.project)
              .map((b) => (
                <option key={b.id} value={b.id}>
                  {b.name}
                </option>
              ))}
          </select>
        </Field>
      )}
      {current.bot &&
        !current.parent &&
        !current.imported &&
        !current.desktop &&
        !current.closed &&
        bot === current.bot && (
          <button
            type="button"
            className="outline"
            onClick={async () => {
              if (await act({ type: 'main', session: current.id, clear: main })) close()
            }}
          >
            {main ? '取消主会话' : '切换为主会话'}
          </button>
        )}
      <button
        type="button"
        className="outline"
        onClick={async () => {
          if (await act({ type: 'close', session: current.id, closed: !current.closed })) close()
        }}
      >
        {current.closed ? '重新打开会话' : '结束会话并保留历史'}
      </button>
    </Form>
  )
}
function VersionForm({ space, act, current, close }: Section & { current: Conversation }) {
  const [version, setVersion] = useState('')
  const b = space.bots.find((b) => b.id === current.bot)
  const choices = space.machines.filter(
    (n) => isReady(n) && n.info.projects.includes(current.project) && (!b || b.nodes.includes(n.id)),
  )
  const [nodes, setNodes] = useState(choices.map((n) => n.id))
  return (
    <Form
      close={close}
      label="开始验证"
      disabled={!nodes.length || !/^[a-f0-9]{40}([a-f0-9]{24})?$/.test(version)}
      submit={async () => {
        if (await act({ type: 'check', version, nodes, session: current.id })) close()
      }}
    >
      <Field label="Git 提交版本" hint="输入 git rev-parse HEAD 返回的完整提交哈希。">
        <input
          autoComplete="off"
          spellCheck={false}
          value={version}
          onChange={(e) => setVersion(e.target.value.trim().toLowerCase())}
          placeholder="完整提交哈希"
        />
      </Field>
      <Multi
        label={'在以下设备核对 ' + current.project}
        items={choices.map((n) => ({ id: n.id, name: n.name + ' · ' + nodeStatus(n) }))}
        values={nodes}
        on={setNodes}
      />
      <p className="hint">
        各设备使用已有项目副本，分别核对 HEAD、Git
        对象连通性和提交差异。仅返回文件清单摘要和验证记录，不切换分支。
      </p>
    </Form>
  )
}

export function Forms({
  modal,
  change,
  current,
  error,
  ...ctx
}: Context & { error: string; modal: ModalName; change: (id: string) => void; current?: Conversation }) {
  const close = () => ctx.open(null)
  const p = { ...ctx, close }
  let title = ''
  let child: ReactNode
  switch (modal.type) {
    case 'space':
      title = modal.create ? '新建空间' : '空间设置'
      child = <SpaceForm {...p} change={change} create={modal.create} />
      break
    case 'pair':
      title = modal.target === 'node' ? '接入工作设备' : '配对浏览器'
      child = <PairDevice {...p} target={modal.target} />
      break
    case 'device': {
      const m = ctx.space.machines.find((n) => n.id === modal.id)
      if (!m) return null
      title = m.approved ? '设备与权限' : '确认设备'
      child = <DeviceForm {...p} m={m} />
      break
    }
    case 'bot':
      title = modal.id ? 'Bot 设置' : '新建 Bot'
      child = <BotForm {...p} existing={ctx.space.bots.find((b) => b.id === modal.id)} />
      break
    case 'new':
      title = '新建会话'
      child = <NewSession {...p} choice={modal.kind} initial={modal.bot} />
      break
    case 'session':
      if (!current) return null
      title = '会话设置'
      child = <EditSession {...p} current={current} />
      break
    case 'version':
      if (!current) return null
      title = '跨设备版本验证'
      child = <VersionForm {...p} current={current} />
      break
    case 'confirm':
      title = modal.title
      child = (
        <Form
          close={close}
          danger
          label={modal.label}
          submit={async () => {
            if (await modal.perform()) close()
          }}
        >
          <p className="warning">
            <ShieldAlert size={19} />
            {modal.detail}
          </p>
        </Form>
      )
      break
  }
  if (!child) return null
  return (
    <Dialog key={modal.type} title={title} onClose={close}>
      {error && (
        <div className="problem" role="alert">
          {error}
        </div>
      )}
      {child}
    </Dialog>
  )
}

export function RowLink({ children, onClick }: { children: ReactNode; onClick: () => void }) {
  return (
    <button type="button" className="row-link" onClick={onClick}>
      {children}
      <ArrowRight size={17} />
    </button>
  )
}
