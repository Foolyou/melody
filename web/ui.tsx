import {
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type ButtonHTMLAttributes,
  type FormEvent,
} from 'react'
import {
  Activity,
  ArrowRight,
  CircleAlert,
  CircleCheck,
  CircleDashed,
  Clock3,
  LoaderCircle,
  ShieldCheck,
  Square,
  X,
} from 'lucide-react'
import { phaseNames, type Machine, type Phase, type Summary } from '../src/model.js'
import type { Operation } from './client.js'

export type ModalName =
  | { type: 'new'; bot?: string; kind?: 'history' | 'project' | 'direct' }
  | { type: 'bot'; id?: string }
  | { type: 'space'; create?: boolean }
  | { type: 'device'; id: string }
  | { type: 'pair'; target: 'node' | 'client' }
  | { type: 'session' | 'version' | 'settings' }
  | { type: 'confirm'; title: string; detail: string; label: string; perform: () => Promise<boolean> }
export type DialogAction = (value: ModalName | null) => void
export type Context = {
  space: Summary
  owner: boolean
  act: Operation
  open: DialogAction
  go: (id: string) => void
}

export function Brand() {
  return (
    <div className="brand">
      <img src="/mark.svg" alt="" width="34" height="34" />
      <span>Melody</span>
    </div>
  )
}

export function Wave({ compact = false }: { compact?: boolean }) {
  const count = compact ? 26 : 56
  return (
    <svg className={compact ? 'wave small' : 'wave'} viewBox="0 0 720 310" aria-hidden="true">
      {Array.from({ length: count }, (_, i) => {
        const f = i / (count - 1)
        const y = 156 + 55 * f
        const l = 80 + f * 310
        const shape =
          'M -40 ' +
          (100 + f * 200) +
          ' C ' +
          l +
          ' ' +
          (60 + f * 50) +
          ' ' +
          (238 - 165 * f) +
          ' ' +
          (400 - f * 275) +
          ' 355 ' +
          y +
          ' S ' +
          (521 + 102 * f) +
          ' ' +
          (f * 300 - 200) +
          ' 770 ' +
          (235 - f * 122)
        return (
          <path
            key={i}
            d={shape}
            stroke={i < count * 0.54 ? 'currentColor' : 'var(--wave-accent)'}
            fill="none"
            strokeWidth={compact ? 2 : 1.3}
            opacity={0.37 + 0.55 * Math.sin(Math.PI * f)}
          />
        )
      })}
    </svg>
  )
}

export function IconButton({
  label,
  children,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      {...props}
      className={'icon ' + (props.className ?? '')}
    >
      {children}
    </button>
  )
}

export function Avatar({
  name,
  main = false,
  small = false,
}: {
  name: string
  main?: boolean
  small?: boolean
}) {
  const key = Array.from(name).reduce((x, ch) => x + (ch.codePointAt(0) ?? 0), 0)
  return (
    <span
      className={'avatar ' + (small ? 'mini ' : '') + (main ? 'primary-avatar' : 'tone' + (key % 6))}
      aria-hidden="true"
    >
      {main ? <img src="/mark.svg" alt="" /> : Array.from(name.trim())[0]?.toUpperCase() || 'M'}
    </span>
  )
}
export function Status({ phase, short = false }: { phase: Phase; short?: boolean }) {
  const Icons = {
    queued: Clock3,
    delivered: CircleDashed,
    running: Activity,
    input: CircleAlert,
    approval: ShieldCheck,
    completed: CircleCheck,
    failed: CircleAlert,
    blocked: CircleAlert,
    unknown: CircleDashed,
    stopped: Square,
    idle: CircleDashed,
  }
  const Icon = Icons[phase]
  return (
    <span className={'status ' + phase}>
      <Icon size={short ? 13 : 14} />
      {phaseNames[phase]}
    </span>
  )
}
export function nodeStatus(n: Machine) {
  if (n.revoked) return '已撤销'
  if (!n.approved) return '待确认'
  if (!n.online) return '离线'
  if (n.busy) return '占用中'
  return '在线'
}
export function codexStatus(n: Machine) {
  return {
    ready: 'Codex ' + n.info.version,
    missing: '未安装 Codex',
    unknown: 'Codex 状态未知',
    signedOut: 'Codex 需登录',
  }[n.info.runtime]
}

export function time(value: number) {
  const date = new Date(value)
  return date.toDateString() === new Date().toDateString()
    ? date.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false })
    : date.toLocaleDateString('zh-CN', { month: 'numeric', day: 'numeric' })
}

export function Dialog({
  title,
  children,
  onClose,
}: {
  title: string
  children: ReactNode
  onClose: () => void
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return (
    <dialog
      ref={ref}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault()
        onClose()
      }}
      onClick={(event) => {
        if (event.target === ref.current) onClose()
      }}
    >
      <div className="dialog-inner">
        <header>
          <h2>{title}</h2>
          <IconButton label="关闭" onClick={onClose}>
            <X size={20} />
          </IconButton>
        </header>
        {children}
      </div>
    </dialog>
  )
}

export function Form({
  children,
  submit,
  label = '保存',
  disabled = false,
  danger = false,
  close,
}: {
  children: ReactNode
  submit: () => Promise<unknown>
  label?: string
  disabled?: boolean
  danger?: boolean
  close: () => void
}) {
  const [busy, setBusy] = useState(false)
  async function save(event: FormEvent) {
    event.preventDefault()
    if (busy || disabled) return
    setBusy(true)
    try {
      await submit()
    } finally {
      setBusy(false)
    }
  }
  return (
    <form onSubmit={save}>
      <div className="form-body">{children}</div>
      <footer>
        <button type="button" className="plain" onClick={close}>
          取消
        </button>
        <button type="submit" disabled={busy || disabled} className={danger ? 'danger' : 'primary'}>
          {busy && <LoaderCircle className="spin" />}
          {label}
        </button>
      </footer>
    </form>
  )
}
export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="field">
      <span>{label}</span>
      {children}
      {hint && <small>{hint}</small>}
    </label>
  )
}

export function Toggle({
  value,
  on,
  label,
  hint,
  disabled,
}: {
  value: boolean
  on: (value: boolean) => void
  label: string
  hint?: string
  disabled?: boolean
}) {
  return (
    <label className="toggle">
      <span>
        <span>{label}</span>
        {hint && <small>{hint}</small>}
      </span>
      <input
        type="checkbox"
        checked={value}
        onChange={(e) => on(e.target.checked)}
        disabled={disabled}
      />
      <span className="track" />
    </label>
  )
}

export function Multi({
  values,
  on,
  items,
  label,
}: {
  values: string[]
  on: (list: string[]) => void
  items: { id: string; name: string }[]
  label: string
}) {
  return (
    <fieldset className="multi">
      <legend>{label}</legend>
      {items.map((m) => (
        <label key={m.id}>
          <input
            type="checkbox"
            checked={values.includes(m.id)}
            onChange={(e) => on(e.target.checked ? [...values, m.id] : values.filter((k) => k !== m.id))}
          />
          {m.name}
        </label>
      ))}
    </fieldset>
  )
}

function pinDisplay(text: string) {
  const value = text.toUpperCase().replace(/[\s-]/g, '')
  if (!/^[A-F0-9]{0,32}$/.test(value)) return text
  const groups = value.match(/.{1,4}/g) ?? []
  return [groups.slice(0, 4), groups.slice(4)]
    .map((row) => row.join('-'))
    .filter(Boolean)
    .join('\n')
}

export function Pairing({
  pair,
  problem,
  fingerprint,
  cancel,
}: {
  fingerprint?: string
  cancel?: () => Promise<void>
  pair: (name: string, code: string, pin: string) => Promise<void>
  problem: string
}) {
  const [name, setName] = useState(
    matchMedia('(max-width: 760px)').matches ? '手机浏览器' : '电脑浏览器',
  )
  const [pin, setPin] = useState('')
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  return (
    <main className="pair-screen">
      <section className="pair-visual">
        <Brand />
        <Wave />
        <p>在不同设备上，继续同一段对话。</p>
      </section>
      <section className="pair-entry">
        {fingerprint ? (
          <div className="pair-form">
            <Brand />
            <h1>核对设备指纹</h1>
            <p>在管理端打开「设备」，核对下方指纹并确认此浏览器。确认后会自动进入工作空间。</p>
            <output className="device-fingerprint">{fingerprint}</output>
            <p className="hint">请在 10 分钟内确认。两端指纹不一致时，请取消配对。</p>
            {problem && (
              <p className="problem" role="alert">
                {problem}
              </p>
            )}
            <button className="outline" onClick={() => void cancel?.()}>
              取消配对
            </button>
          </div>
        ) : (
          <form
            className="pair-form"
            onSubmit={async (e) => {
              e.preventDefault()
              if (busy) return
              setBusy(true)
              try {
                await pair(name, code, pin)
              } finally {
                setBusy(false)
              }
            }}
          >
            <Brand />
            <h1>连接到 Melody</h1>
            <p>从可信终端或已配对的管理端获取指纹和一次性配对码。</p>
            <Field label="设备名称">
              <input value={name} onChange={(e) => setName(e.target.value)} maxLength={48} required />
            </Field>
            <Field label="协调端指纹">
              <textarea
                className="coordinator-pin"
                rows={2}
                value={pin}
                onChange={(e) => setPin(pinDisplay(e.target.value))}
                autoComplete="off"
                spellCheck={false}
                autoCapitalize="characters"
                autoCorrect="off"
                placeholder="粘贴或输入 8 组指纹"
                maxLength={80}
                required
              />
              {pin && !/^[A-F0-9\s-]+$/.test(pin) && <small>指纹只含数字和 A 到 F。</small>}
              {pin.replace(/[\s-]/g, '').length > 32 && <small>请只输入协调端的 8 组指纹。</small>}
            </Field>
            <Field label="配对码">
              <input
                className="code-input"
                value={code}
                onChange={(e) => setCode(e.target.value.replace(/\D/g, '').slice(0, 10))}
                inputMode="numeric"
                autoComplete="one-time-code"
                placeholder="10 位数字"
                pattern="[0-9]{10}"
                required
              />
            </Field>
            {problem && (
              <div className="problem" role="alert">
                {problem}
              </div>
            )}
            <button
              className="primary"
              disabled={
                busy ||
                code.length !== 10 ||
                !name.trim() ||
                !/^[A-F0-9]{32}$/.test(pin.replace(/[\s-]/g, ''))
              }
            >
              {busy ? '正在连接' : '配对并进入'} <ArrowRight size={17} />
            </button>
            <details>
              <summary>如何获取配对码？</summary>
              <p>
                第一次使用，请在 Server 所在电脑的项目目录运行 <code>npm run pair</code>
                。使用自定义存储目录时，附上相同的 <code>-- --state</code> 参数。
              </p>
              <p>
                已有管理端时，进入「设备」，选择「配对浏览器」。请先核对服务器证书，输入管理端提供的指纹和配对码。
              </p>
            </details>
          </form>
        )}
      </section>
    </main>
  )
}
