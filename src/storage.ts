import {
  createCipheriv,
  createDecipheriv,
  createHash,
  hkdfSync,
  randomBytes,
  randomUUID,
} from 'node:crypto'
import { existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, renameSync } from 'node:fs'
import { basename, dirname, isAbsolute, join, parse, relative, resolve, sep } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { Failure, requireThat } from './errors.js'
import { protectManagedKey, writePrivate } from './private-files.js'

export const id = () => randomUUID()
export const ticket = () => randomBytes(32).toString('base64url')
export const hash = (value: string) => createHash('sha256').update(value).digest('hex')

export function ensureDir(path: string) {
  mkdirSync(path, { recursive: true, mode: 0o700 })
  return path
}

type Purpose = 'storage' | 'recovery' | 'relay'
const prefix = (purpose: Purpose) =>
  Buffer.from(purpose === 'storage' ? '' : 'melody-key/v1/' + purpose + '\0')

export function readKey(path: string, purpose: Purpose = 'storage') {
  const header = prefix(purpose)
  const stat = lstatSync(path)
  requireThat(
    stat.isFile() &&
      stat.nlink === 1 &&
      stat.size === header.length + 32 &&
      (process.platform === 'win32' || (stat.mode & 0o077) === 0),
    '请使用仅当前用户可读写、用途相符的独立 256 位密钥文件',
  )
  const raw = readFileSync(path)
  requireThat(
    raw.length === header.length + 32 && raw.subarray(0, header.length).equals(header),
    '密钥用途或格式不正确',
  )
  return raw.subarray(header.length)
}

export function newKey(path: string, purpose: Purpose = 'storage') {
  requireThat(!existsSync(path), '密钥已存在，请使用新的文件')
  const header = prefix(purpose)
  const raw = Buffer.concat([header, randomBytes(32)])
  try {
    writePrivate(path, raw)
    return raw.subarray(header.length)
  } catch (error) {
    raw.fill(0)
    throw error
  }
}

export function keyDirectory(dir: string) {
  const parent = dirname(resolve(dir))
  if (['server', 'manager', 'relay'].includes(basename(dir)) && parse(parent).root !== parent)
    return join(parent, 'keys')
  return join(dir, 'keys')
}

function outside(folder: string, path: string) {
  const delta = relative(realpathSync.native(folder), realpathSync.native(dirname(path)))
  return isAbsolute(delta) || delta === '..' || delta.startsWith('..' + sep)
}

function keyFor(dir: string, explicit: string | undefined, existing: boolean) {
  const old = join(dir, 'storage.key')
  const path = explicit ?? join(ensureDir(keyDirectory(dir)), basename(dir) + '.key')
  if (explicit && ['server', 'manager'].includes(basename(dir)))
    requireThat(outside(dir, explicit), '请将存储密钥移至数据库目录以外，再通过环境变量指定文件')
  if (!explicit && existing && existsSync(old)) {
    requireThat(!existsSync(path), '有两份存储密钥，请先核对配置')
    readKey(old).fill(0)
    renameSync(old, path)
  }
  requireThat(!existing || existsSync(path), '缺少原存储密钥，请先恢复密钥文件')
  const key = existsSync(path) ? readKey(path) : newKey(path)
  return { key, managed: !explicit && existing ? path : undefined }
}

const suite = 'melody/v1/HKDF-SHA384/A256GCM'
const schema = 1
const aad = (name: string) => Buffer.from(suite + '\0' + name)
function encrypt(key: Buffer, context: Buffer, data: Buffer) {
  const iv = randomBytes(12)
  const cipher = createCipheriv('aes-256-gcm', key, iv)
  cipher.setAAD(context)
  const bytes = Buffer.concat([cipher.update(data), cipher.final()])
  return Buffer.concat([iv, cipher.getAuthTag(), bytes])
}

function decrypt(key: Buffer, context: Buffer, raw: Buffer) {
  try {
    const decipher = createDecipheriv('aes-256-gcm', key, raw.subarray(0, 12), { authTagLength: 16 })
    decipher.setAAD(context)
    decipher.setAuthTag(raw.subarray(12, 28))
    return Buffer.concat([decipher.update(raw.subarray(28)), decipher.final()])
  } catch {
    throw new Failure('无法验证存储密钥或密文，请检查配置和备份')
  }
}

function derive(root: Buffer, salt: Buffer) {
  return Buffer.from(hkdfSync('sha384', root, salt, suite, 32))
}

export class Vault {
  private readonly db: DatabaseSync
  private key: Buffer
  private readonly folder: string
  private readonly lock?: DatabaseSync
  constructor(dir: string, keyFile?: string, exclusive = false) {
    this.folder = resolve(dir)
    ensureDir(dir)
    const file = join(dir, 'melody.sqlite')
    if (exclusive) {
      this.lock = new DatabaseSync(join(dir, 'instance.sqlite'))
      try {
        this.lock.exec('PRAGMA busy_timeout=0; BEGIN EXCLUSIVE')
      } catch {
        this.lock.close()
        throw new Failure('此数据目录已被另一个实例使用，请先停止原进程或更换目录')
      }
    }
    let db: DatabaseSync | undefined
    let root: Buffer | undefined
    try {
      const source = keyFor(dir, keyFile, existsSync(file))
      root = source.key
      this.db = db = new DatabaseSync(file)
      this.db.exec(`
      PRAGMA journal_mode=WAL;
      PRAGMA synchronous=FULL;
      PRAGMA busy_timeout=5000;
      CREATE TABLE IF NOT EXISTS records (id TEXT PRIMARY KEY, payload BLOB NOT NULL) STRICT;
    `)
      this.key = this.open(root)
      if (source.managed) protectManagedKey(source.managed)
    } catch (error) {
      db?.close()
      this.lock?.close()
      throw error
    } finally {
      root?.fill(0)
    }
  }

  private open(root: Buffer) {
    const version = this.db.prepare('PRAGMA user_version').get()!.user_version
    if (version === 0) {
      requireThat(
        !this.db.prepare("SELECT name FROM sqlite_schema WHERE name='protection'").get(),
        '存储版本与密钥信息不一致',
      )
      return this.rekey(root, root, true)
    }
    requireThat(version === schema, '未知的存储版本，请先核对应用版本')
    const header = this.db.prepare('SELECT suite,salt,proof FROM protection WHERE id=1').get()
    requireThat(
      header?.suite === suite &&
        header.salt instanceof Uint8Array &&
        header.salt.length === 32 &&
        header.proof instanceof Uint8Array,
      '存储加密方案不匹配',
    )
    const key = derive(root, Buffer.from(header.salt))
    decrypt(key, Buffer.from(suite), Buffer.from(header.proof))
    return key
  }

  private rekey(prior: Buffer, root: Buffer, legacy: boolean) {
    const salt = randomBytes(32)
    const next = derive(root, salt)
    return this.atomic(() => {
      if (legacy)
        this.db.exec(
          'CREATE TABLE protection (id INTEGER PRIMARY KEY CHECK(id=1),suite TEXT NOT NULL,salt BLOB NOT NULL,proof BLOB NOT NULL) STRICT',
        )
      this.db
        .prepare('INSERT OR REPLACE INTO protection VALUES (1,?,?,?)')
        .run(suite, salt, encrypt(next, Buffer.from(suite), Buffer.alloc(0)))
      const update = this.db.prepare('UPDATE records SET payload=? WHERE id=?')
      const read = this.db.prepare('SELECT payload FROM records WHERE id=?')
      for (const name of this.list('')) {
        const raw = Buffer.from(read.get(name)!.payload as Uint8Array)
        const plaintext = decrypt(prior, legacy ? Buffer.from(name) : aad(name), raw)
        try {
          update.run(encrypt(next, aad(name), plaintext), name)
        } finally {
          plaintext.fill(0)
        }
      }
      this.db.exec('PRAGMA user_version=' + schema)
      return next
    })
  }

  rotate(destination: string) {
    requireThat(this.lock && !this.db.isTransaction, '需在停机后独占数据库轮换密钥')
    requireThat(outside(this.folder, destination), '密钥不能保存在数据库目录内')
    const root = newKey(destination)
    try {
      const next = this.rekey(this.key, root, false)
      this.key.fill(0)
      this.key = next
    } finally {
      root.fill(0)
    }
  }

  get<T>(name: string): T | undefined {
    const row = this.db.prepare('SELECT payload FROM records WHERE id=?').get(name)
    if (!row) return
    return JSON.parse(decrypt(this.key, aad(name), Buffer.from(row.payload as Uint8Array)).toString())
  }

  put(name: string, value: unknown) {
    const payload = encrypt(this.key, aad(name), Buffer.from(JSON.stringify(value)))
    this.db.prepare('INSERT OR REPLACE INTO records VALUES (?,?)').run(name, payload)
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
    this.key.fill(0)
    this.db.close()
    this.lock?.close()
  }
}
