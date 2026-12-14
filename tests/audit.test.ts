import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import { mkdtempDisposableSync, readFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { hash, id, Vault } from '../src/storage.js'
import { journal, verifyJournal } from '../src/security/audit.js'
import { harness, newSession, send } from './harness.js'
import { Controlled } from './controlled.js'

test('审计签名和顺序可验证，独立检查点能发现整段回退，轮换存储密钥后仍可核对', () => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-log-'))
  const key = join(tmp.path, 'next.key')
  const dir = join(tmp.path, 'manager')
  const db = new Vault(dir, undefined, true)
  const audit = journal(db)
  const rid = id()
  audit('pair', 'accepted', id())
  const first = verifyJournal(db)
  audit('job', 'accepted', undefined, rid)
  const second = verifyJournal(db, first)
  const row = db.get<object>('audit:event:2')!
  try {
    db.put('audit:event:2', { ...row, outcome: 'confirmed' })
    assert.throws(() => verifyJournal(db), /校验失败/)
    db.put('audit:event:2', row)
    db.remove('audit:event:2')
    assert.throws(() => verifyJournal(db))
    db.put('audit:head', first)
    assert.equal(verifyJournal(db).count, 1)
    assert.throws(() => verifyJournal(db, second), /校验失败/)
    db.put('audit:event:2', row)
    db.put('audit:head', second)
    assert.deepEqual(verifyJournal(db, second), second)
    db.rotate(key)
  } finally {
    db.close()
  }
  const reopened = new Vault(dir, key, true)
  try {
    journal(reopened)('result', 'completed', undefined, rid)
    assert.equal(verifyJournal(reopened, second).count, 3)
  } finally {
    reopened.close()
  }
})

test('协调和执行端审计相互独立，接入、拒绝、批准、完成、撤销及复查不包含工作正文或原始标识', async (t) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  t.after(() => h.close())
  const u = h.owner
  const node = 'MAGNOLIA-551'
  const m = await h.register(node)
  await h.approve(m.id)
  const s = (await u.action(newSession(m.id))).id!
  const markers = [
    node,
    'SEEDLING-449',
    'CYPRESS-882',
    'TULIP-000',
    s,
    m.id,
    u.space,
    u.device!.id,
    u.device!.route,
  ]
  const options = { env: { ...process.env }, windowsHide: true, encoding: 'utf8' as const }
  delete options.env.MELODY_SERVER_KEY_FILE
  delete options.env.MELODY_MANAGER_KEY_FILE
  const point = join(h.root, 'sample.checkpoint')
  const cli = (...args: string[]) =>
    execFileSync(
      process.execPath,
      ['dist/src/cli.js', 'audit', '--state', h.root, '--role', 'server', ...args],
      options,
    )
  assert.match(cli('--save-checkpoint', point), /审计链已验证/)
  for (const accept of [false, true]) {
    const job = (await u.action(send(s, markers[1]!))).id!
    markers.push(job)
    await u.until((v) => v.focus?.phase === 'running', s)
    engine.ask(job, false, markers[2])
    const state = await u.until((v) => v.focus?.phase === 'approval', s)
    await u.action({ type: 'answer', run: job, requestId: state.focus!.ask!.id, accept })
    await u.until((v) => v.focus?.phase === 'running', s)
    engine.complete(job, markers[3])
    await u.until((v) => v.focus?.phase === 'completed', s)
  }
  assert.equal(engine.controls.length, 2)
  await u.action({ type: 'revokeNode', node: m.id })
  const entries = (role: string) => {
    const db = new Vault(join(h.root, role))
    try {
      const values: string[] = []
      const result = verifyJournal(db, undefined, (item) => values.push(JSON.stringify(item)))
      return { issuer: result.issuer, text: values.join('\n') }
    } finally {
      db.close()
    }
  }
  const server = entries('server'),
    agent = entries(node)
  const decisions = (text: string) =>
    text
      .split('\n')
      .map((line) => JSON.parse(line))
      .filter((row) => row.decision)
      .map((row) => row.decision)
  const references = decisions(server.text)
  assert.deepEqual(references, decisions(agent.text))
  assert.equal(references.length, 4)
  assert.equal(new Set(references).size, 2)
  assert.equal(references[0], references[1])
  assert.equal(references[2], references[3])
  assert.notEqual(server.issuer, agent.issuer)
  for (const text of [server.text, agent.text]) {
    for (const word of ['pair', 'accepted', 'refused', 'completed', 'approval', 'confirmed'])
      assert.ok(text.includes(word), word)
    assert.ok(text.includes(hash('melody-audit-ref:' + markers.at(-1)).slice(0, 32)))
  }
  assert.ok(server.text.includes('revoked'))
  const log = cli('--events', '--check-against', point)
  assert.match(log, /已核对独立检查点/)
  const checkpoint = readFileSync(point, 'utf8')
  for (const name of markers)
    assert.ok(![server.text, agent.text, log, checkpoint].some((v) => v.includes(name)))
})
