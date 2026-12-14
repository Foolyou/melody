import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createCipheriv, randomBytes } from 'node:crypto'
import { mkdirSync, mkdtempDisposableSync, readFileSync, existsSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { execFile, spawnSync } from 'node:child_process'
import { promisify } from 'node:util'
import { Vault, readKey, newKey } from '../src/storage.js'
import { Registry } from '../src/server/registry.js'
import { harness, newBot, newSession, send } from './harness.js'
import { Controlled } from './controlled.js'
import { verifyJournal } from '../src/security/audit.js'
import { backup, restore, inspectBackup } from '../src/backup.js'

const cli = (...args: string[]) => {
  const env = { ...process.env }
  delete env.MELODY_SERVER_KEY_FILE
  return promisify(execFile)(process.execPath, ['dist/src/cli.js', ...args], {
    env,
    windowsHide: true,
    timeout: 20000,
  })
}
test('升级旧版加密记录，停机换钥后拒绝旧密钥和未知版本', async () => {
  using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-rekey-'))
  const dir = join(temp.path, 'server')
  mkdirSync(dir)
  const key = randomBytes(32)
  const old = join(dir, 'storage.key')
  writeFileSync(old, key, { mode: 0o600 })
  const path = join(dir, 'melody.sqlite')
  const legacy = new DatabaseSync(path)
  legacy.exec('CREATE TABLE records (id TEXT PRIMARY KEY, payload BLOB NOT NULL) STRICT')
  const iv = randomBytes(12)
  const cipher = createCipheriv('aes-256-gcm', key, iv)
  cipher.setAAD(Buffer.from('earlier'))
  const body = Buffer.concat([cipher.update(JSON.stringify({ day: '合成记录' })), cipher.final()])
  legacy
    .prepare('INSERT INTO records VALUES(?,?)')
    .run('earlier', Buffer.concat([iv, cipher.getAuthTag(), body]))
  legacy.close()
  const db = new Vault(dir, undefined, true)
  const next = join(temp.path, 'next.key')
  try {
    assert.deepEqual(db.get('earlier'), { day: '合成记录' })
    assert.ok(!existsSync(old))
    assert.ok(existsSync(join(temp.path, 'keys', 'server.key')))
    db.put('recent', 'new')
    assert.throws(() => db.rotate(join(dir, 'new.key')), /目录/)
    await assert.rejects(cli('rotate', '--state', temp.path, '--role', 'server', '--new-key-file', next))
    assert.ok(!existsSync(next))
  } finally {
    db.close()
  }
  await cli('rotate', '--state', temp.path, '--role', 'server', '--new-key-file', next)
  assert.throws(() => new Vault(dir), /密文/)
  const updated = new Vault(dir, next, true)
  try {
    assert.deepEqual(updated.get('earlier'), { day: '合成记录' })
    assert.equal(updated.get('recent'), 'new')
    assert.throws(() => updated.rotate(next), /已存在/)
  } finally {
    updated.close()
  }
  const invalid = new DatabaseSync(path)
  invalid.exec('PRAGMA user_version=999')
  invalid.close()
  assert.throws(() => new Vault(dir, next), /未知/)
})

test('离线密文恢复两个空间和完整历史，不复活配对、队列、授权或审批', async () => {
  using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-offline-'))
  const root = join(temp.path, 'origin')
  const destination = join(temp.path, 'restore')
  const archive = join(temp.path, 'backup', 'archive.bin')
  const key = join(temp.path, 'separate', 'offline.key')
  mkdirSync(join(temp.path, 'backup'))
  mkdirSync(join(temp.path, 'separate'))
  const engine = new Controlled()
  const h = await harness(() => engine, { state: root })
  let sid: string, pending: string, work: string, old: string, bot: string
  try {
    const u = h.owner
    sid = u.space
    old = (await u.view()).me.id
    const node = await h.register('记录设备')
    await h.approve(node.id)
    bot = (await u.action({ ...newBot('花园', node.id), memory: '植物分类样本' })).id!
    const session = (await u.action(newSession(node.id, bot))).id!
    const w = (await u.action(send(session, '初始计划样本'))).id!
    await u.until((v) => v.focus?.phase === 'running', session)
    engine.ask(w)
    await u.until((v) => !!v.focus?.ask, session)
    node.close()
    await u.until((v) => !v.space.machines[0]?.online)
    pending = (await u.action(newSession(node.id))).id!
    work = (await u.action(send(pending, '离线待办样本'))).id!
    await u.action({ type: 'newSpace', name: '书单', strict: true })
    await assert.rejects(backup(root, archive, key), /另一个实例/)
  } finally {
    await h.close()
  }
  const args = ['--archive', archive, '--recovery-key-file', key]
  await cli('backup', '--state', root, ...args)
  const ciphertext = readFileSync(archive, 'utf8')
  assert.ok(!ciphertext.includes('初始计划样本') && !ciphertext.includes('植物分类样本'))
  const scan = spawnSync(process.execPath, ['scripts/privacy.mjs', '--stdin'], {
    input: ciphertext,
    encoding: 'utf8',
    windowsHide: true,
  })
  assert.equal(scan.status, 1)
  assert.match(scan.stderr, /密文备份/)
  assert.ok(!scan.stderr.includes(ciphertext.slice(0, 16)))
  assert.equal((await inspectBackup(archive, key)).count, 2)
  assert.match((await cli('inspect', ...args)).stdout, /校验通过/)
  await assert.rejects(backup(root, archive, key))
  await assert.rejects(restore(root, archive, key))
  const wrong = key + '.wrong'
  newKey(wrong, 'recovery').fill(0)
  assert.throws(() => readKey(key), /用途/)
  assert.throws(() => readKey(key, 'relay'), /用途/)
  const relay = key + '.relay'
  newKey(relay, 'relay').fill(0)
  assert.equal(readKey(relay, 'relay').length, 32)
  await assert.rejects(restore(destination, archive, relay), /用途/)
  await assert.rejects(
    cli('relay', '--state', join(temp.path, 'relay'), '--port', '0', '--relay-key-file', key),
    /用途/,
  )
  await assert.rejects(restore(destination, archive, wrong), /校验失败/)
  const fake = archive + '.invalid'
  writeFileSync(fake, ciphertext.slice(0, -12) + '!' + ciphertext.slice(-11))
  await assert.rejects(restore(destination, fake, key), /校验失败/)
  assert.ok(!existsSync(destination))
  await cli('restore', '--state', destination, ...args)
  const db = new Vault(join(destination, 'server'))
  try {
    const events: string[] = []
    verifyJournal(db, undefined, (e) => events.push(e.category + '-' + e.outcome))
    assert.deepEqual(events, ['recovery-completed'])
    const r = new Registry(db)
    const s = r.space(sid)
    assert.equal(r.data().spaces.length, 2)
    assert.deepEqual(r.data().users, [])
    assert.ok(!r.permits(old, sid))
    assert.deepEqual(r.data().keys, [])
    assert.deepEqual(r.data().invites, [])
    assert.equal(s.bots[0]!.memory, '植物分类样本')
    assert.equal(s.bots[0]!.recovered, true)
    assert.deepEqual(s.bots[0]!.nodes, [])
    assert.equal(s.sessions[0]!.messages[0]!.text, '初始计划样本')
    assert.ok(s.sessions.every((c) => c.closed && c.recovered && !c.ask))
    assert.equal(s.work.find((w) => w.id === work)!.delivery, 'cancelled')
  } finally {
    db.close()
  }
  const copy = await harness(() => engine, { state: destination })
  try {
    const restored = async () => {
      const v = await copy.owner.view(pending)
      return {
        sessions: v.space.sessions.filter((c) => c.recovered),
        work: v.space.work.filter((w) =>
          v.space.sessions.some((c) => c.recovered && c.id === w.session),
        ),
      }
    }
    const initial = await restored()
    assert.ok(initial.sessions.every((c) => c.info.includes('仅供查阅')))
    const rejoined = await copy.register('记录设备')
    await copy.approve(rejoined.id)
    assert.equal(engine.jobs.length, 1)
    await assert.rejects(
      copy.owner.action({ type: 'close', session: pending, closed: false }),
      /仅供查阅/,
    )
    await assert.rejects(copy.owner.action({ type: 'recover', run: work }), /仅供查阅/)
    await copy.owner.action({ ...newBot('花园', rejoined.id), bot, memory: '植物分类样本' })
    const fresh = (await copy.owner.action(newSession(rejoined.id, bot))).id!
    await copy.owner.action(send(fresh, '明确新任务'))
    await copy.owner.until((v) => v.focus?.phase === 'running', fresh)
    assert.equal(engine.jobs.at(-1)!.memory, '植物分类样本')
    assert.equal(engine.jobs.length, 2)
    assert.ok(JSON.stringify(await restored()) === JSON.stringify(initial), '重新接入后只读历史发生变动')
  } finally {
    await copy.close()
  }
})
