import { createCipheriv, createDecipheriv, createHash, randomBytes, randomUUID } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { Failure, requireThat } from './errors.js'

export const id = () => randomUUID()
export const ticket = () => randomBytes(32).toString('base64url')
export const hash = (value: string) => createHash('sha256').update(value).digest('hex')

export function ensureDir(path: string) {
  mkdirSync(path, { recursive: true, mode: 0o700 })
  return path
}

export function loadKey(path: string) {
  if (!existsSync(path)) writeFileSync(path, randomBytes(32), { flag: 'wx', mode: 0o600 })
  const stat = statSync(path)
  requireThat(
    stat.isFile() && (process.platform === 'win32' || (stat.mode & 0o077) === 0),
    '请使用仅当前用户可读写的存储密钥文件',
  )
  const key = readFileSync(path)
  requireThat(key.length === 32, '存储密钥长度不正确')
  return key
}

export class Vault {
  private readonly db: DatabaseSync
  private readonly key: Buffer

  private readonly lock?: DatabaseSync

  constructor(dir: string, keyFile?: string, exclusive = false) {
    ensureDir(dir)
    const key = keyFile ?? join(dir, 'storage.key')
    const file = join(dir, 'melody.sqlite')
    requireThat(!existsSync(file) || existsSync(key), '缺少原存储密钥，请先恢复密钥文件')
    this.key = loadKey(key)
    if (exclusive) {
      this.lock = new DatabaseSync(join(dir, 'instance.sqlite'))
      try {
        this.lock.exec('PRAGMA busy_timeout=0; BEGIN EXCLUSIVE')
      } catch {
        this.lock.close()
        throw new Failure('此数据目录已被另一个实例使用，请先停止原进程或更换目录')
      }
    }
    try {
      this.db = new DatabaseSync(file)
      this.db.exec(`
      PRAGMA journal_mode=WAL;
      PRAGMA synchronous=FULL;
      PRAGMA busy_timeout=5000;
      CREATE TABLE IF NOT EXISTS records (id TEXT PRIMARY KEY, payload BLOB NOT NULL) STRICT;
    `)
    } catch (error) {
      this.lock?.close()
      throw error
    }
  }

  get<T>(name: string): T | undefined {
    const row = this.db.prepare('SELECT payload FROM records WHERE id=?').get(name)
    if (!row) return
    const raw = Buffer.from(row.payload as Uint8Array)
    const decipher = createDecipheriv('aes-256-gcm', this.key, raw.subarray(0, 12))
    decipher.setAAD(Buffer.from(name))
    decipher.setAuthTag(raw.subarray(12, 28))
    return JSON.parse(Buffer.concat([decipher.update(raw.subarray(28)), decipher.final()]).toString())
  }

  put(name: string, value: unknown) {
    const iv = randomBytes(12)
    const cipher = createCipheriv('aes-256-gcm', this.key, iv)
    cipher.setAAD(Buffer.from(name))
    const bytes = Buffer.concat([cipher.update(JSON.stringify(value)), cipher.final()])
    this.db
      .prepare('INSERT OR REPLACE INTO records VALUES (?,?)')
      .run(name, Buffer.concat([iv, cipher.getAuthTag(), bytes]))
  }

  list(prefix: string) {
    return this.db
      .prepare('SELECT id FROM records WHERE substr(id,1,length(?))=? ORDER BY rowid')
      .all(prefix, prefix)
      .map((r) => String(r.id))
  }

  remove(name: string) {
    this.db.prepare('DELETE FROM records WHERE id=?').run(name)
  }

  atomic<T>(fn: () => T): T {
    if (this.db.isTransaction) return fn()
    this.db.exec('BEGIN IMMEDIATE')
    try {
      const result = fn()
      this.db.exec('COMMIT')
      return result
    } catch (error) {
      this.db.exec('ROLLBACK')
      throw error
    }
  }

  close() {
    this.db.close()
    this.lock?.close()
  }
}
