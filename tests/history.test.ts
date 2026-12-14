import { clientKeys } from '../src/security/channel.js'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempDisposableSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Vault, id } from '../src/storage.js'
import { Registry } from '../src/server/registry.js'
import { record } from '../src/server/work.js'
import type { Conversation } from '../src/model.js'

class Tracking extends Vault {
  reads: string[] = []
  writes: string[] = []
  override get<T>(key: string) {
    if (key.startsWith('conversation:')) this.reads.push(key)
    return super.get<T>(key)
  }
  override put(key: string, value: unknown) {
    if (key.startsWith('conversation:')) this.writes.push(key)
    super.put(key, value)
  }
}

test('早期整库记录按会话迁移，打开列表不读取正文，更新进度不改写无关历史', async () => {
  using dir = mkdtempDisposableSync(join(tmpdir(), 'melody-log-'))
  const db = new Tracking(dir.path)
  try {
    const registry = new Registry(db)
    const owner = registry.addClient(
      '浏览器',
      registry.issue('owner').code,
      (await clientKeys()).publicKey,
    ).user
    const sid = registry.data().spaces[0]!
    const s = registry.space(sid)
    const samples = ['琥珀', '姜黄'].map((name) => {
      const c: Conversation = {
        id: id(),
        name,
        node: id(),
        bot: '',
        project: 'garden',
        manuallyAssigned: true,
        created: 0,
        updated: 0,
        closed: false,
        phase: 'completed',
        info: '',
        messages: [],
      }
      for (let i = 0; i < 250; i++) record(c, i % 2 ? 'assistant' : 'user', name + i)
      return c
    })
    const [a, b] = [samples[0]!, samples[1]!]
    s.sessions = samples
    db.remove('index:' + sid)
    db.put('space:' + sid, s)
    registry.save(registry.space(sid))
    assert.equal(db.get('space:' + sid), undefined)
    assert.equal(db.writes.length, 2)
    db.writes = []
    const list = registry.view(owner, sid)
    assert.deepEqual(
      list.space.sessions.map((c) => c.preview),
      ['琥珀249', '姜黄249'],
    )
    assert.ok(list.space.sessions.every((c) => c.unread && !('messages' in c)))
    const live = registry.space(sid)
    live.sessions[0]!.info = '正在同步'
    registry.save(live)
    assert.deepEqual(db.reads, [])
    assert.deepEqual(db.writes, [])
    const key = 'conversation:' + sid + ':' + a.id
    const focus = registry.view(owner, sid, a.id).focus!
    assert.deepEqual(focus.messages, JSON.parse(JSON.stringify(a.messages)))
    assert.deepEqual(db.reads, [key])
    record(live.sessions[0]!, 'assistant', '发布检查已完成')
    assert.throws(
      () =>
        db.atomic(() => {
          registry.save(live)
          throw new Error('模拟中断')
        }),
      /模拟中断/,
    )
    assert.equal(registry.view(owner, sid, a.id).focus!.messages.length, 250)
    registry.save(live)
    assert.deepEqual(db.writes, [key, key])
    const reopened = new Registry(db)
    const saved = reopened.view(owner, sid, a.id)
    assert.equal(saved.focus!.messages[0]?.text, '琥珀0')
    assert.equal(saved.focus!.messages.length, 251)
    assert.equal(saved.space.sessions[0]!.preview, '发布检查已完成')
    db.remove(key)
    assert.throws(() => reopened.view(owner, sid, a.id), /正文与索引/)
    assert.deepEqual(
      reopened.view(owner, sid, b.id).focus!.messages,
      JSON.parse(JSON.stringify(b.messages)),
    )
  } finally {
    db.close()
  }
})
