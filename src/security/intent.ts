import canonicalize from 'canonicalize'
import { matchingBot } from '../model.js'
import type { Action, Envelope } from '../protocol.js'
import type { Assignment, Control, Request, Space, Summary, Step } from '../model.js'

export type Proof = {
  client: string
  nonce: string
  time: number
  content: string
  grants: string[]
  signature: string
}

export type Signer = { id: string; publicKey: string; expires: number }
export type ReadRequest =
  | { type: 'state'; space: string; session: string }
  | { type: 'watch'; space: string; revision: string }
  | { type: 'receipt'; space: string; request: string }
  | { type: 'logout' }
export type Call = ReadRequest | { type: 'action'; input: Envelope }

export function canonical(value: unknown) {
  const text = canonicalize(value)
  if (text === undefined) throw new TypeError('无效的待签名内容')
  return text
}

export function statement(space: string, proof: Omit<Proof, 'signature'>) {
  return canonical([
    'melody-device-v1/ES384',
    space,
    proof.client,
    proof.nonce,
    proof.time,
    proof.content,
    proof.grants,
  ])
}

type Location = { node: string; project: string; bot: string }
const target = (c: Location, session: string) => [session, c.node, c.project, c.bot]

export const submitGrant = (c: Location, session: string, mode: string, goal: string) => [
  'submit',
  ...target(c, session),
  mode,
  goal,
]
export const checkGrant = (node: string, project: string, bot: string, version: string) => [
  'check',
  node,
  project,
  bot,
  version,
]
export const stepGrant = (step: Step, issuer: string, project: string) => ['step', step, issuer, project]
export const controlGrant = (
  c: Location,
  session: string,
  run: string,
  control: Control,
  ask?: Request,
) => ['control', ...target(c, session), run, control, control.kind === 'answer' ? ask : null]

export function toControl(a: Extract<Action, { type: 'stop' | 'answer' | 'steer' }>): Control {
  if (a.type === 'answer')
    return { kind: 'answer', reply: { requestId: a.requestId, accept: a.accept, answers: a.answers } }
  if (a.type === 'steer') return { kind: 'steer', text: a.text }
  return { kind: 'stop' }
}

export function grantsFor(a: Action, s?: Space | Summary): unknown[] {
  if (!s) return []
  if (a.type === 'discover') {
    const bot = matchingBot(s.bots, a.node, a.project)
    return [submitGrant({ node: a.node, project: a.project, bot }, a.draft, 'history', '')]
  }
  if (a.type === 'send' || a.type === 'history' || a.type === 'check') {
    const c = s.sessions.find((c) => c.id === a.session)
    if (!c) return []
    if (a.type === 'check') return a.nodes.map((n) => checkGrant(n, c.project, c.bot, a.version))
    if (a.type === 'history') return [submitGrant(c, c.id, 'history', a.external)]
    return [submitGrant(c, c.id, a.mode, a.text)]
  }
  if ('run' in a) {
    const w = s.work.find((w) => w.id === a.run)
    if (!w) return []
    if (a.type === 'retry') {
      if (w.version) return [checkGrant(w.node, w.project, w.bot, w.version)]
      const parent = s.work.find((item) => item.id === w.parent)
      return w.step && parent ? [stepGrant(w.step, parent.bot, w.project)] : []
    }
    if (a.type === 'recover') return []
    const c = s.sessions.find((c) => c.id === w.session)
    const grants: unknown[] = [controlGrant(w, w.session, w.id, toControl(a), c?.ask)]
    if (a.type === 'answer' && a.accept && w.plan)
      for (const step of w.plan)
        grants.push(stepGrant(step, w.bot, s.bots.find((b) => b.id === step.bot)?.project ?? ''))
    return grants
  }
  if (a.type === 'manage') {
    const m = s.machines.find((n) => n.id === a.node)
    return m
      ? [['device', m.id, m.info.profile, m.info.projects, m.info.native, m.info.write, m.fingerprint]]
      : []
  }
  return []
}

export function grantForJob(job: Assignment) {
  if (job.mode === 'check') return checkGrant(job.node, job.project, job.bot, job.version!)
  if (job.mode === 'step') return stepGrant(job.step!, job.issuer, job.project)
  return submitGrant(job, job.session, job.mode, job.goal!)
}

export const callSpace = (call: Call) =>
  call.type === 'action' ? call.input.space : call.type === 'logout' ? '' : call.space
