import type { Proof, Signer } from './security/intent.js'

export type Phase =
  | 'idle'
  | 'queued'
  | 'delivered'
  | 'running'
  | 'input'
  | 'approval'
  | 'completed'
  | 'failed'
  | 'blocked'
  | 'unknown'
  | 'stopped'
export type RuntimeStatus = 'ready' | 'missing' | 'signedOut' | 'unknown'
export type Mode = 'chat' | 'plan' | 'check' | 'step' | 'history'
export type NodeInfo = {
  os: string
  version: string
  runtime: RuntimeStatus
  tools: string[]
  projects: string[]
  features: string[]
  available: string[]
  native: boolean
  write: boolean
  profile: string
}
export type Machine = {
  fingerprint?: string
  id: string
  name: string
  info: NodeInfo
  lastSeen: number
  online: boolean
  approved: boolean
  revoked: boolean
  allowModel: boolean
  allowNative: boolean
  busy: boolean
  tags: string[]
}
export type Bot = {
  id: string
  name: string
  host: string
  project: string
  persona: string
  memory: string
  preferred: string
  requires: string[]
  nodes: string[]
  partners: string[]
  mainSession?: string
  recovered?: true
}
export type LogEntry = {
  id: string
  time: number
  role: 'user' | 'assistant' | 'system'
  text: string
  run?: string
  source?: string
  approval?: OperationRecord
}
export type Question = { id: string; label: string; options: string[] }
export type OperationRecord = { command: string; folder?: string } | { changes: string }
export type Request = {
  id: string
  kind: 'approval' | 'input' | 'dispatch'
  title: string
  detail: string
  patch?: true
  reason?: string
  folder?: string
  questions?: Question[]
}
export type Reply = { requestId: string; accept: boolean; answers?: Record<string, string> }
export type Step = {
  key: string
  goal: string
  bot: string
  node: string
  requires: string[]
  after: string[]
}
export type Plan = { reply: string; steps: Step[] }
export type Receipt = {
  version: string
  digest: string
  files: number
  checked: number
}
export type DesktopThread = {
  id: string
  session?: string
  title: string
  updated: number
  active: boolean
}
export type Conversation = {
  id: string
  name: string
  bot: string
  project: string
  node: string
  manuallyAssigned: boolean
  created: number
  updated: number
  closed: boolean
  recovered?: true
  phase: Phase
  messages: LogEntry[]
  parent?: string
  current?: string
  imported?: string
  desktop?: DesktopThread[]
  ask?: Request
  info: string
}
export type Work = {
  confirmedResult?: number
  authorizedBy?: string
  proof?: Proof
  id: string
  session: string
  mode: Mode
  actor: string
  node: string
  bot: string
  project: string
  goal: string
  delivery: 'pending' | 'received' | 'cancelled'
  phase: Phase
  created: number
  updated: number
  parent?: string
  version?: string
  capability: string[]
  step?: Step
  selected?: string
  dispatchRequires?: string[]
  scope?: string
  control?: { key: string; actor: string; action: Control; until: number; approval?: OperationRecord }
  allowed: string[]
  plan?: Step[]
  children: string[]
  result?: Receipt
  reason?: string
  n: number
}
export type Space = {
  id: string
  name: string
  strict: boolean
  mainBot: string
  machines: Machine[]
  bots: Bot[]
  sessions: Conversation[]
  work: Work[]
}
export type ClientInfo = {
  id: string
  name: string
  space: string
  owner: boolean
  created: number
  fingerprint?: string
  pending?: boolean
}
export type PublicSession = Omit<Conversation, 'messages'> & { preview: string; unread: boolean }
export type PublicWork = Omit<Work, 'actor' | 'n' | 'allowed' | 'control' | 'proof' | 'authorizedBy'>
export type Summary = Omit<Space, 'sessions' | 'work'> & {
  sessions: PublicSession[]
  work: PublicWork[]
}
export type View = {
  security?: { pin: string; relayPin?: string; relay: import('./relay/wire.js').RelayState }
  revision?: string
  me: ClientInfo
  spaces: { id: string; name: string }[]
  clients: ClientInfo[]
  space: Summary
  focus?: Conversation
}
export type Catalog = {
  bots: Pick<Bot, 'id' | 'name' | 'project'>[]
  nodes: { id: string; name: string; features: string[]; projects: string[] }[]
  activity: { bot: string; phase: Phase; name: string }[]
}
export type Grant = Pick<Bot, 'id' | 'project' | 'partners' | 'requires'>
export type Assignment = {
  goal?: string
  step?: Step
  authorization?: Proof
  id: string
  bot: string
  issuer: string
  target: string
  space: string
  session: string
  node: string
  mode: Mode
  project: string
  prompt: string
  tags: string[]
  persona: string
  memory: string
  catalog?: Catalog
  version?: string
  external?: string
}
export type Update =
  | { kind: 'progress'; text: string }
  | { kind: 'confirmed'; key: string; ok: boolean; error?: string }
  | { kind: 'operation'; patch?: true; outcome: 'completed' | 'declined' | 'failed'; code?: number }
  | { kind: 'ask'; request: Request }
  | { kind: 'resumed'; text: string }
  | {
      kind: 'done'
      text: string
      plan?: Plan
      receipt?: Receipt
      desktop?: DesktopThread[]
      history?: Pick<LogEntry, 'role' | 'text'>[]
    }
  | { kind: 'failed' | 'blocked' | 'stopped' | 'unknown'; text: string; receipt?: Receipt }
export type Control =
  { kind: 'stop' } | { kind: 'steer'; text: string } | { kind: 'answer'; reply: Reply }
export type ToManager =
  | { type: 'offer'; job: Assignment }
  | { type: 'start'; id: string }
  | { type: 'recover'; id: string }
  | { type: 'command'; id: string; action: Control; key: string; proof: Proof }
  | { type: 'ack'; id: string; n: number }
  | {
      type: 'hello'
      node: string
      space: string
      approved: boolean
      models: boolean
      native: boolean
      strict: boolean
      busy: boolean
      tags: string[]
      bots: Bot[]
      grants: Grant[]
      signers: Signer[]
      withdrawn: string[]
    }
  | { type: 'revoke' }
export type ToServer =
  | { type: 'hello'; info: NodeInfo }
  | { type: 'received'; id: string }
  | { type: 'rejected'; id: string; reason: string }
  | { type: 'event'; id: string; n: number; event: Update }
  | { type: 'missing'; id: string }

export const phaseNames: Record<Phase, string> = {
  idle: '空闲',
  queued: '已暂存',
  delivered: '已送达',
  running: '执行中',
  input: '等待输入',
  approval: '等待授权',
  completed: '已完成',
  failed: '执行失败',
  blocked: '受阻',
  unknown: '待确认',
  stopped: '已中止',
}
export const terminal = (p: Phase) => ['completed', 'failed', 'blocked', 'stopped'].includes(p)
export const active = (p: Phase) => p !== 'idle' && !terminal(p)
export function canRetryIn(
  c: Pick<Conversation, 'id' | 'current' | 'bot' | 'phase' | 'closed'>,
  parent: PublicWork,
) {
  return (
    !c.closed &&
    c.bot === parent.bot &&
    c.id === parent.session &&
    (c.current === parent.id || (parent.mode === 'check' && terminal(parent.phase) && !active(c.phase)))
  )
}

export const reservedCapability = (text: string) =>
  ['windows', 'linux', 'macos', 'node', 'git', 'codex'].includes(text.toLowerCase())
export function unconfirmed({ info, tags }: Pick<Machine, 'info' | 'tags'>) {
  const available = new Set((info.available ?? []).map((x) => x.toLowerCase()))
  return [...new Set([...tags, ...info.features].filter((t) => !available.has(t.toLowerCase())))]
}
export function capabilities({ info }: Pick<Machine, 'info'>) {
  const declared = (info.available ?? []).filter(
    (x) => info.features.includes(x) && !reservedCapability(x),
  )
  return [
    ...new Set([info.os, ...info.tools, ...declared, ...(info.runtime === 'ready' ? ['codex'] : [])]),
  ]
}
export function matchingBot(bots: Bot[], node: string, project: string) {
  const matches = bots.filter((b) => !b.recovered && b.project === project && b.nodes.includes(node))
  return matches.length === 1 ? matches[0]!.id : ''
}
export const isReady = (m: Machine) => m.approved && !m.revoked
