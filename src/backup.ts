import { existsSync, lstatSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { CompactEncrypt, compactDecrypt } from 'jose'
import { Failure, requireThat } from './errors.js'
import { prepareState } from './private-files.js'
import type { Space } from './model.js'
import { active } from './model.js'
import { newKey, readKey, Vault } from './storage.js'
import { Registry } from './server/registry.js'
import { journal } from './security/audit.js'
import { inside } from './manager/permissions.js'

const archiveType = 'melody-history-v1'
const limit = 128 * 1024 * 1024

function snapshot(s: Space): Space {
  const copy: Space = {
    ...s,
    machines: s.machines.map((m) => ({
      ...m,
      revoked: true,
      approved: false,
      allowModel: false,
      allowNative: false,
      online: false,
    })),
    bots: s.bots.map((b) => ({
      ...b,
      recovered: true,
      mainSession: undefined,
      preferred: '',
      partners: [],
      nodes: [],
    })),
    sessions: s.sessions.map((c) => ({
      ...c,
      messages: c.messages,
      closed: true,
      recovered: true,
      ask: undefined,
      desktop: undefined,
      imported: undefined,
      phase: active(c.phase) ? 'unknown' : c.phase,
      info: '离线恢复的历史，仅供查阅。执行情况请在原设备核对。',
    })),
    work: s.work.map((w) => ({
      ...w,
      allowed: [],
      confirmedResult: undefined,
      actor: '',
      control: undefined,
      proof: undefined,
      authorizedBy: undefined,
      goal: w.mode === 'history' ? '' : w.goal,
      phase: active(w.phase) ? 'unknown' : w.phase,
      delivery: w.delivery === 'pending' ? 'cancelled' : w.delivery,
      reason: active(w.phase) ? '仅恢复历史，不会重新执行' : w.reason,
    })),
  }
  return copy
}

function paths(root: string, archive: string, keyFile: string) {
  const files = [archive, keyFile].map((f) => resolve(f))
  const paths = files.map((f) => realpathSync.native(dirname(f)))
  requireThat(
    !inside(paths[0]!, paths[1]!) && !inside(paths[1]!, paths[0]!),
    '请把密文和恢复密钥放在两个独立目录中',
  )
  if (existsSync(root))
    requireThat(
      paths.every((d) => !inside(realpathSync.native(root), d)),
      '请在服务数据目录外存放备份和恢复密钥',
    )
}

export async function backup(root: string, archive: string, keyFile: string, storageKey?: string) {
  paths(root, archive, keyFile)
  const dir = join(root, 'server')
  requireThat(existsSync(join(dir, 'melody.sqlite')), '没有可备份的协调端数据')
  requireThat(!existsSync(archive) && !existsSync(keyFile), '请使用新的备份文件和恢复密钥文件')
  const db = new Vault(dir, storageKey, true)
  try {
    const registry = new Registry(db)
    const spaces = registry.data().spaces.map((sid) => snapshot(registry.space(sid)))
    const time = new Date().toISOString()
    const payload = Buffer.from(JSON.stringify({ time, spaces }))
    requireThat(payload.length <= limit, '备份超过本版的单文件上限')
    const key = newKey(keyFile, 'recovery')
    try {
      const encrypted = await new CompactEncrypt(payload)
        .setProtectedHeader({
          alg: 'dir',
          enc: 'A256GCM',
          typ: archiveType,
        })
        .encrypt(key)
      writeFileSync(archive, encrypted, { flag: 'wx', mode: 0o600, flush: true })
    } finally {
      key.fill(0)
      payload.fill(0)
    }
    return { time, count: spaces.length }
  } finally {
    db.close()
  }
}

async function decode(archive: string, keyFile: string) {
  const file = lstatSync(archive)
  requireThat(file.isFile() && file.size < 2 * limit, '备份文件格式或大小不匹配')
  const key = readKey(keyFile, 'recovery')
  try {
    const { plaintext, protectedHeader } = await compactDecrypt(readFileSync(archive, 'utf8'), key, {
      keyManagementAlgorithms: ['dir'],
      contentEncryptionAlgorithms: ['A256GCM'],
    })
    if (protectedHeader.typ !== archiveType || plaintext.length > limit) throw new Error()
    try {
      const { time, spaces } = JSON.parse(Buffer.from(plaintext).toString()) as {
        time: string
        spaces: Space[]
      }
      if (
        new Date(time).toISOString() !== time ||
        !Array.isArray(spaces) ||
        !spaces.length ||
        new Set(spaces.map((s) => s.id)).size !== spaces.length
      )
        throw new Error()
      return { time, spaces: spaces.map(snapshot) }
    } finally {
      plaintext.fill(0)
    }
  } catch {
    throw new Failure('密文或恢复密钥校验失败，未恢复任何内容')
  } finally {
    key.fill(0)
  }
}

export async function inspectBackup(archive: string, keyFile: string) {
  const { time, spaces } = await decode(archive, keyFile)
  return { time, count: spaces.length }
}

export async function restore(root: string, archive: string, keyFile: string, storageKey?: string) {
  paths(root, archive, keyFile)
  requireThat(
    !existsSync(root) && (!storageKey || !existsSync(storageKey)),
    '请恢复到全新的状态目录，另行指定密钥时也须使用新文件',
  )
  const { time, spaces } = await decode(archive, keyFile)
  prepareState(root, 'server')
  const db = new Vault(join(root, 'server'), storageKey, true)
  try {
    db.atomic(() => {
      new Registry(db).restore(spaces)
      journal(db)('recovery', 'completed')
    })
    return { time, count: spaces.length }
  } finally {
    db.close()
  }
}
