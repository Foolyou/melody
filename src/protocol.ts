import { z } from 'zod'
import type {
  Assignment,
  Bot,
  Control,
  NodeInfo,
  Request,
  ToManager,
  ToServer,
  Update,
} from './model.js'

const key = z
  .string()
  .min(1)
  .max(100)
  .regex(/^[a-zA-Z0-9_-]+$/)
const opt = z.union([key, z.literal('')])
const label = z
  .string()
  .trim()
  .min(1)
  .max(64)
  .regex(/^[^\p{C}]+$/u)
const text = z.string().trim().min(1).max(16000)
const comments = z.string().trim().max(4000)
const list = z.array(label).max(48)
const ids = z.array(key).max(64)
const goal = z.string().trim().min(1).max(2000)
const version = z.string().regex(/^[a-f0-9]{40}(?:[a-f0-9]{24})?$/)
const bool = z.boolean()
const machineInfo = z.strictObject({
  os: label,
  version: z.string().max(80),
  runtime: z.enum(['ready', 'missing', 'signedOut', 'unknown']),
  tools: z.array(z.enum(['node', 'git'])).max(2),
  features: list,
  available: list,
  projects: z.array(label).max(48),
  native: bool,
  write: bool,
  profile: key,
}) satisfies z.ZodType<NodeInfo>

const botConfig = {
  name: label,
  host: key,
  project: label,
  persona: comments,
  memory: comments,
  preferred: opt,
  requires: list,
  nodes: ids,
  partners: ids,
}
const bot = z.strictObject({
  ...botConfig,
  id: key,
  mainSession: key.optional(),
  recovered: z.literal(true).optional(),
}) satisfies z.ZodType<Bot>

const encoded = z.string().regex(/^[A-Za-z0-9_-]+$/)
export const devicePublic = encoded.max(240)
export const proof = z.strictObject({
  client: key,
  nonce: z.uuid(),
  time: z.int().positive(),
  content: encoded.length(64),
  grants: z.array(encoded.length(64)).max(64),
  signature: encoded.length(128),
})

export const pairing = z.strictObject({ code: z.string().regex(/^\d{10}$/), name: label })
export const action = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('newSpace'), name: label, strict: bool }),
  z.strictObject({ type: z.literal('editSpace'), name: label, strict: bool }),
  z.strictObject({ type: z.literal('pair'), target: z.enum(['client', 'node']) }),
  z.strictObject({ type: z.literal('confirmClient'), client: key, fingerprint: z.string().max(16) }),
  z.strictObject({ type: z.literal('revokeClient'), client: key }),
  z.strictObject({
    type: z.literal('manage'),
    node: key,
    allowModel: bool,
    allowNative: bool,
    busy: bool,
    tags: list,
  }),
  z.strictObject({ type: z.literal('revokeNode'), node: key }),
  z.strictObject({ type: z.literal('saveBot'), bot: opt, ...botConfig }),
  z.strictObject({ type: z.literal('primary'), bot: opt }),
  z.strictObject({
    type: z.literal('session'),
    name: label,
    bot: opt,
    node: key,
    project: label,
    independent: bool,
  }),
  z.strictObject({ type: z.literal('associate'), session: key, bot: opt }),
  z.strictObject({ type: z.literal('main'), session: key, clear: bool.optional() }),
  z.strictObject({ type: z.literal('close'), session: key, closed: bool }),
  z.strictObject({ type: z.literal('rename'), session: key, name: label }),
  z.strictObject({ type: z.literal('seen'), session: key, entry: key }),
  z.strictObject({
    type: z.literal('send'),
    session: key,
    text,
    mode: z.enum(['chat', 'plan']),
    node: opt,
    requires: list,
  }),
  z.strictObject({ type: z.literal('check'), session: key, version, nodes: ids.min(1) }),
  z.strictObject({ type: z.literal('retry'), run: key }),
  z.strictObject({ type: z.literal('recover'), run: key }),
  z.strictObject({ type: z.literal('discover'), draft: z.uuidv4(), node: key, project: label }),
  z.strictObject({ type: z.literal('history'), session: key, external: opt }),
  z.strictObject({
    type: z.literal('answer'),
    run: key,
    requestId: key,
    accept: bool,
    answers: z.record(key, z.string().max(4000)).optional(),
  }),
  z.strictObject({ type: z.literal('steer'), run: key, text }),
  z.strictObject({ type: z.literal('stop'), run: key }),
])
export type Action = z.infer<typeof action>
export const envelope = z.strictObject({ space: key, request: key, action })
export type Envelope = z.infer<typeof envelope>
export type Result = { pin?: string; id?: string; code?: string; expires?: number }

export const step = z.strictObject({
  key,
  goal,
  bot: opt,
  node: opt,
  requires: list,
  after: ids,
})
export const plan = z.strictObject({ reply: z.string().max(6000), steps: z.array(step).max(10) })
const request = z.strictObject({
  id: key,
  kind: z.enum(['approval', 'input', 'dispatch']),
  title: z.string().max(200),
  detail: z.string().max(8000),
  patch: z.literal(true).optional(),
  reason: z.string().max(7800).optional(),
  folder: z.string().max(500).optional(),
  questions: z
    .array(
      z.strictObject({
        id: key,
        label: z.string().max(2000),
        options: z.array(z.string().max(500)).max(20),
      }),
    )
    .max(10)
    .optional(),
}) satisfies z.ZodType<Request>

const receipt = z.strictObject({
  version,
  digest: z.string().regex(/^[0-9a-f]{64}$/),
  files: z.number().int().nonnegative(),
  checked: z.number().int().nonnegative(),
})
const resultText = z.string().max(120000)
const update = z.discriminatedUnion('kind', [
  z.strictObject({ kind: z.literal('progress'), text: comments }),
  z.strictObject({ kind: z.literal('confirmed'), key, ok: bool, error: comments.optional() }),
  z.strictObject({
    kind: z.literal('operation'),
    patch: z.literal(true).optional(),
    outcome: z.enum(['completed', 'declined', 'failed']),
    code: z.number().int().optional(),
  }),
  z.strictObject({ kind: z.literal('ask'), request }),
  z.strictObject({ kind: z.literal('resumed'), text: comments }),
  z.strictObject({
    kind: z.literal('done'),
    text: resultText,
    plan: plan.optional(),
    receipt: receipt.optional(),
    desktop: z
      .array(z.strictObject({ id: key, title: z.string().max(140), updated: z.number(), active: bool }))
      .max(100)
      .optional(),
    history: z
      .array(z.strictObject({ role: z.enum(['user', 'assistant', 'system']), text: resultText }))
      .max(1000)
      .optional(),
  }),
  z.strictObject({
    kind: z.enum(['failed', 'blocked', 'stopped', 'unknown']),
    text: comments,
    receipt: receipt.optional(),
  }),
]) satisfies z.ZodType<Update>

export const toServer = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('hello'), info: machineInfo }),
  z.strictObject({ type: z.literal('received'), id: key }),
  z.strictObject({ type: z.literal('rejected'), id: key, reason: comments }),
  z.strictObject({ type: z.literal('event'), id: key, n: z.number().int().positive(), event: update }),
  z.strictObject({ type: z.literal('missing'), id: key }),
]) satisfies z.ZodType<ToServer>

const assignment = z.strictObject({
  goal: z.string().max(16000).optional(),
  step: step.optional(),
  authorization: proof,
  id: key,
  space: key,
  session: key,
  node: key,
  bot: opt,
  issuer: opt,
  target: opt,
  project: label,
  mode: z.enum(['chat', 'plan', 'step', 'check', 'history']),
  prompt: z.string().max(40000),
  tags: list,
  persona: comments,
  memory: comments,
  version: version.optional(),
  external: opt.optional(),
  catalog: z
    .strictObject({
      bots: z.array(bot.pick({ id: true, name: true, project: true })),
      nodes: z.array(z.strictObject({ id: key, name: label, features: z.array(label), projects: list })),
      activity: z.array(
        z.strictObject({
          bot: key,
          name: label,
          phase: z.enum([
            'idle',
            'queued',
            'delivered',
            'running',
            'input',
            'approval',
            'completed',
            'failed',
            'blocked',
            'unknown',
            'stopped',
          ]),
        }),
      ),
    })
    .optional(),
}) satisfies z.ZodType<Assignment>

const control = z.discriminatedUnion('kind', [
  z.strictObject({ kind: z.literal('stop') }),
  z.strictObject({ kind: z.literal('steer'), text }),
  z.strictObject({
    kind: z.literal('answer'),
    reply: z.strictObject({
      requestId: key,
      accept: bool,
      answers: z.record(key, z.string().max(4000)).optional(),
    }),
  }),
]) satisfies z.ZodType<Control>

export const toManager = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('offer'), job: assignment }),
  z.strictObject({ type: z.literal('start'), id: key }),
  z.strictObject({ type: z.literal('recover'), id: key }),
  z.strictObject({ type: z.literal('ack'), id: key, n: z.number().int().positive() }),
  z.strictObject({ type: z.literal('command'), id: key, key, action: control, proof }),
  z.strictObject({
    type: z.literal('hello'),
    node: key,
    space: key,
    approved: bool,
    models: bool,
    native: bool,
    strict: bool,
    busy: bool,
    tags: list,
    bots: z.array(bot),
    signers: z.array(z.strictObject({ id: key, publicKey: devicePublic, expires: z.int().positive() })),
    withdrawn: z.array(key),
    grants: z.array(bot.pick({ id: true, project: true, partners: true, requires: true })),
  }),
  z.strictObject({ type: z.literal('revoke') }),
]) satisfies z.ZodType<ToManager>
