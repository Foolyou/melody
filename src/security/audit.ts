import { createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto'
import { z } from 'zod'
import { hash, type Vault } from '../storage.js'
import { requireThat } from '../errors.js'
import { canonical } from './intent.js'
import { browserPublicKey } from './verify.js'

const category = z.enum([
  'pair',
  'relay',
  'identity',
  'permission',
  'job',
  'approval',
  'command',
  'connection',
  'result',
  'packet',
  'recovery',
  'policy',
])
const outcome = z.enum([
  'accepted',
  'denied',
  'changed',
  'offline',
  'verified',
  'started',
  'confirmed',
  'completed',
  'failed',
  'stopped',
  'uncertain',
  'revoked',
  'blocked',
  'refused',
])
type Category = z.infer<typeof category>
type Outcome = z.infer<typeof outcome>
const digest = z.string().regex(/^[a-f0-9]{64}$/)
const tag = z.string().regex(/^[a-f0-9]{32}$/)
export const checkpoint = z.strictObject({
  version: z.literal(1),
  issuer: digest,
  count: z.int().nonnegative(),
  head: digest,
})
const record = z.strictObject({
  count: z.int().positive(),
  time: z.int().positive(),
  previous: digest,
  category,
  outcome,
  subject: tag.optional(),
  operation: tag.optional(),
  decision: tag.optional(),
  signature: z.string().regex(/^[\w-]{128}$/),
})
type Checkpoint = z.infer<typeof checkpoint>
type RecordEntry = z.infer<typeof record>
type Issuer = { privateKey: string; publicKey: string }
const prefix = 'audit:event:'
const marker = 'audit:head'
const identity = 'audit:signing'
const failure = '安全审计校验失败，请停止操作并核对独立检查点'
const message = (issuer: string, value: Omit<RecordEntry, 'signature'>) =>
  Buffer.from(canonical(['melody-audit-v1', issuer, value]))
const pseudonym = (id?: string) => (id ? hash('melody-audit-ref:' + id).slice(0, 32) : undefined)
const genesis = (key: string): Checkpoint => ({
  version: 1,
  issuer: hash(key),
  count: 0,
  head: hash('melody-audit-v1/' + key),
})

export function verifyJournal(
  db: Vault,
  anchor?: Checkpoint,
  show?: (entry: Omit<RecordEntry, 'previous' | 'signature'>) => void,
) {
  return db.atomic(() => {
    const issuer = db.get<Issuer>(identity)
    requireThat(issuer, failure)
    const key = browserPublicKey(issuer.publicKey)
    let cursor = genesis(issuer.publicKey)
    const expected = checkpoint.parse(db.get(marker))
    const entries = db.list(prefix)
    requireThat(expected.issuer === cursor.issuer && expected.count === entries.length, failure)
    if (anchor)
      requireThat(
        anchor.issuer === cursor.issuer &&
          anchor.count <= entries.length &&
          (anchor.count !== 0 || anchor.head === cursor.head),
        failure,
      )
    const output: Omit<RecordEntry, 'previous' | 'signature'>[] = []
    for (const name of entries) {
      const entry = record.parse(db.get(name))
      const { signature, ...body } = entry
      requireThat(
        name === prefix + entry.count &&
          entry.count === cursor.count + 1 &&
          entry.previous === cursor.head &&
          verify(
            'sha384',
            message(cursor.issuer, body),
            { key, dsaEncoding: 'ieee-p1363' },
            Buffer.from(signature, 'base64url'),
          ),
        failure,
      )
      cursor = { ...cursor, count: entry.count, head: hash(canonical(entry)) }
      if (anchor?.count === cursor.count) requireThat(anchor.head === cursor.head, failure)
      if (show) {
        const { previous: _, ...rest } = body
        output.push(rest)
      }
    }
    requireThat(cursor.head === expected.head, failure)
    if (show) for (const value of output) show(value)
    return cursor
  })
}

function open(db: Vault) {
  const issuer = db.atomic(() => {
    let value = db.get<Issuer>(identity)
    if (!value) {
      requireThat(!db.get(marker) && !db.list(prefix).length && !db.get('audit:required'), failure)
      const key = generateKeyPairSync('ec', { namedCurve: 'P-384' })
      value = {
        publicKey: key.publicKey.export({ type: 'spki', format: 'der' }).toString('base64url'),
        privateKey: key.privateKey.export({ type: 'pkcs8', format: 'der' }).toString('base64url'),
      }
      db.put(identity, value)
      db.put(marker, genesis(value.publicKey))
      db.put('audit:required', true)
    }
    return value
  })
  const key = createPrivateKey({
    key: Buffer.from(issuer.privateKey, 'base64url'),
    format: 'der',
    type: 'pkcs8',
  })
  requireThat(
    createPublicKey(key).export({ type: 'spki', format: 'der' }).toString('base64url') ===
      issuer.publicKey,
    failure,
  )
  const origin = verifyJournal(db)
  const throttles = new Map<string, number>()
  return (
    category: Category,
    outcome: Outcome,
    subject?: string,
    operation?: string,
    decision?: string,
  ) => {
    const time = Date.now()
    if (
      !subject &&
      !operation &&
      (outcome === 'offline' || outcome === 'denied' || outcome === 'uncertain')
    ) {
      const k = category + '-' + outcome
      if (time - (throttles.get(k) ?? 0) < 1000) return
      throttles.set(k, time)
    }
    db.atomic(() => {
      const prior = checkpoint.parse(db.get(marker))
      requireThat(prior.issuer === origin.issuer && !db.get(prefix + (prior.count + 1)), failure)
      const body = {
        count: prior.count + 1,
        time,
        previous: prior.head,
        category,
        outcome,
        subject: pseudonym(subject),
        operation: pseudonym(operation),
        decision: pseudonym(decision),
      }
      const signature = sign('sha384', message(prior.issuer, body), {
        key,
        dsaEncoding: 'ieee-p1363',
      }).toString('base64url')
      const row = { ...body, signature }
      db.put(prefix + row.count, row)
      db.put(marker, { ...prior, count: row.count, head: hash(canonical(row)) })
    })
  }
}
const sessions = new WeakMap<Vault, ReturnType<typeof open>>()
export function journal(db: Vault) {
  let write = sessions.get(db)
  if (!write) {
    write = open(db)
    sessions.set(db, write)
  }
  return write
}
