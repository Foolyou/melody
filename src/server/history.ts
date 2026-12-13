import type { Conversation, LogEntry, Space } from '../model.js'
import { requireThat } from '../errors.js'
import type { Vault } from '../storage.js'

type Header = Omit<Conversation, 'messages'>
type Tail = Pick<LogEntry, 'id' | 'role' | 'text'>
type Index = { count: number; last?: Tail }
type Snapshot = Omit<Space, 'sessions'> & { sessions: (Header & { index: Index })[] }
type Log = { index: Index; rows?: LogEntry[] }

const transcript = (space: string, session: string) => 'conversation:' + space + ':' + session

function describe(rows: LogEntry[]): Index {
  const last = rows.at(-1)
  return {
    count: rows.length,
    last: last && { id: last.id, role: last.role, text: last.text.slice(0, 140) },
  }
}

export class History {
  private logs = new WeakMap<Conversation, Log>()
  constructor(private readonly db: Vault) {}

  load(sid: string): Space {
    const snap = this.db.get<Snapshot>('index:' + sid)
    if (!snap) {
      const old = this.db.get<Space>('space:' + sid)
      requireThat(old && old.id === sid, '空间不可用或未授权', 403)
      return old
    }
    requireThat(snap.id === sid, '空间索引不匹配')
    const sessions = snap.sessions.map(({ index, ...header }) => {
      const log: Log = { index }
      const session: Conversation = { ...header, messages: [] }
      this.logs.set(session, log)
      Object.defineProperty(session, 'messages', {
        enumerable: false,
        get: () => {
          if (log.rows) return log.rows
          const rows = this.db.get<LogEntry[]>(transcript(sid, session.id))
          requireThat(
            rows && rows.length === index.count && rows.at(-1)?.id === index.last?.id,
            '会话正文与索引不一致，请检查存储或恢复备份',
          )
          log.rows = rows
          return rows
        },
        set: (rows: LogEntry[]) => {
          log.rows = rows
        },
      })
      return session
    })
    return { ...snap, sessions }
  }

  private state(session: Conversation) {
    const log = this.logs.get(session)
    const { messages: _, ...header } = { ...session }
    if (log && !log.rows) return { header, index: log.index, rows: undefined }
    const rows = session.messages
    return { rows, index: describe(rows), header }
  }

  preview(session: Conversation) {
    const { index, header } = this.state(session)
    return { header, last: index.last }
  }

  save(space: Space) {
    this.db.atomic(() => {
      const sessions = space.sessions.map((session) => {
        const { header, index, rows } = this.state(session)
        if (rows) this.db.put(transcript(space.id, session.id), rows)
        return { ...header, index }
      })
      this.db.put('index:' + space.id, { ...space, sessions } satisfies Snapshot)
      this.db.remove('space:' + space.id)
    })
  }
}
