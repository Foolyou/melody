import { resolve } from 'node:path'
import type { Assignment, LogEntry } from '../model.js'
import { requireThat } from '../errors.js'
import { redact } from '../guard.js'
import { array, object, string, type CodexTransport } from './rpc.js'
import type { Report } from './engine.js'

function sameProject(left: string, right: string) {
  const a = resolve(left)
  const b = resolve(right)
  return process.platform === 'win32' ? a.toLowerCase() === b.toLowerCase() : a === b
}

export async function readDesktop(
  rpc: Pick<CodexTransport, 'call'>,
  job: Assignment,
  cwd: string,
  report: Report,
  authorize: () => void,
) {
  authorize()
  const data = await rpc.call('thread/list', {
    currentAccountOnly: true,
    cwd,
    limit: 100,
    useStateDbOnly: true,
    sourceKinds: ['vscode'],
    includedThreadIds: job.external ? [job.external] : undefined,
    sortKey: 'updated_at',
  })
  const selected = array(data.data).filter(
    (t) =>
      t.source === 'vscode' &&
      t.originator === 'Codex Desktop' &&
      t.threadSource !== 'melody' &&
      string(t.cwd) &&
      sameProject(cwd, string(t.cwd)) &&
      !t.ephemeral &&
      string(t.id),
  )
  if (!job.external) {
    const desktop = selected.map((t) => ({
      id: string(t.id),
      title: redact(string(t.name) || string(t.preview) || '桌面会话').slice(0, 140),
      updated: Number(t.updatedAt) * 1000,
      active: object(t.status).type === 'active',
    }))
    report({
      kind: 'done',
      desktop,
      text: desktop.length ? '选取只读历史' : '此目录没有可访问的桌面会话',
    })
    return
  }
  requireThat(
    selected.some((t) => t.id === job.external),
    '原生会话未获授权或已不可用',
  )
  const history: Pick<LogEntry, 'role' | 'text'>[] = []
  let cursor: string | undefined
  let size = 0
  do {
    authorize()
    const page = await rpc.call('thread/turns/list', {
      threadId: job.external,
      cursor,
      limit: 20,
      sortDirection: 'asc',
      itemsView: 'full',
    })
    for (const turn of array(page.data)) {
      for (const item of array(turn.items)) {
        const user = item.type === 'userMessage'
        if (!user && item.type !== 'agentMessage') continue
        const text = user
          ? array(item.content)
              .filter((i) => i.type === 'text')
              .map((i) => string(i.text))
              .join('\n')
          : string(item.text)
        if (!text.trim()) continue
        size += Buffer.byteLength(text)
        requireThat(
          text.length <= 120000 && size < 2_000_000 && history.length < 1000,
          '原生历史过长，请在桌面客户端查看',
        )
        history.push({ role: user ? 'user' : 'assistant', text: redact(text) })
      }
    }
    cursor = string(page.nextCursor)
  } while (cursor)
  report({ kind: 'done', history, text: '原生历史只读，执行状态请回到桌面确认' })
}
