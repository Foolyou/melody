import { lstatSync, realpathSync } from 'node:fs'
import { isAbsolute, join, relative, resolve, sep } from 'node:path'
import { redact } from '../guard.js'
import { inside } from './permissions.js'
import { array, object, string } from './rpc.js'

type Target = { path: string; add: boolean }
export type Changes = { item: string; targets: Target[]; summary: string }

const protectedName =
  /^(?:\.|auth\.json$|credentials(?:\..*)?$|id_(?:rsa|ed25519|ecdsa)(?:\.|$)|(?:con|prn|aux|nul|com\d|lpt\d)(?:\.|$))|\.(?:pem|key|pfx|p12|p8|jks|kdbx|db|sqlite[\w-]*)$|[. ]$/i

function verify(dir: string, target: Target) {
  const parts = target.path.split(sep)
  if (
    !parts.length ||
    parts.some(
      (name) =>
        !name ||
        name !== name.trim() ||
        protectedName.test(name) ||
        /[:\\/\p{C}\p{Zl}\p{Zp}]/u.test(name),
    )
  )
    return false
  let current = dir
  try {
    if (realpathSync.native(dir) !== dir) return false
    for (const [i, name] of parts.entries()) {
      current = join(current, name)
      const entry = lstatSync(current, { throwIfNoEntry: false })
      if (!entry) return target.add
      if (entry.isSymbolicLink() || realpathSync.native(current) !== current) return false
      if (i === parts.length - 1) return !target.add && entry.isFile() && entry.nlink === 1
      if (!entry.isDirectory()) return false
    }
  } catch {}
  return false
}

export function validChanges(dir: string, changes: Changes) {
  return changes.targets.every((target) => verify(dir, target))
}

export function changesFor(dir: string, item: string, input: unknown): Changes | undefined {
  const batch = array(input)
  if (!item || !batch.length || batch.length > 50) return
  const targets: Target[] = []
  for (const entry of batch) {
    const path = string(entry.path)
    const kind = object(entry.kind)
    if (!isAbsolute(path) || !inside(dir, path) || resolve(path) !== path) return
    if (
      (kind.type !== 'add' && kind.type !== 'update') ||
      kind.move_path != null ||
      kind.movePath != null
    )
      return
    targets.push({ path: relative(dir, path), add: kind.type === 'add' })
  }
  const summary = targets.map((target) => (target.add ? '新增  ' : '修改  ') + target.path).join('\n')
  if (summary.length > 7600 || redact(summary) !== summary) return
  const changes = { item, targets, summary }
  return validChanges(dir, changes) ? changes : undefined
}
