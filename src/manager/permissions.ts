import { existsSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { isAbsolute, join, parse, relative, resolve, sep } from 'node:path'
import { requireThat } from '../errors.js'
import { id } from '../storage.js'
import { object, string, type Json } from './rpc.js'

export function inside(root: string, value: string) {
  const part = relative(root, value)
  return !isAbsolute(part) && part !== '..' && !part.startsWith('..' + sep)
}

export function checkScope(dir: string) {
  requireThat(
    isAbsolute(dir) && parse(dir).root !== dir && !inside(dir, homedir()),
    '不能将磁盘根目录、用户主目录或其上层目录设为项目或沙箱限制目标',
  )
}

export function commandDirectory(root: string, value: unknown) {
  if (typeof value !== 'string' || !isAbsolute(value)) return false
  try {
    return inside(root, realpathSync(value))
  } catch {
    return false
  }
}

export function permissionProfile(dir: string, write: boolean, protectedPaths: string[]) {
  checkScope(dir)
  const name = 'melody-' + id()
  const workspace = {
    '.': write ? 'write' : 'read',
    '.git': 'read',
    '.codex': 'read',
    '.agents': 'read',
    '**/.env': 'deny',
    '**/.env.*': 'deny',
    '**/*.pem': 'deny',
    '**/*.key': 'deny',
    '**/*.p12': 'deny',
  }
  const native = process.platform === 'win32'
  const filesystem: Json = {
    [native ? ':root' : ':minimal']: 'read',
    ':workspace_roots': workspace,
    glob_scan_max_depth: 16,
  }
  if (native) {
    const codexHome = process.env.CODEX_HOME || join(homedir(), '.codex')
    for (const path of [...protectedPaths, join(codexHome, 'auth.json')]) {
      if (!existsSync(path)) continue
      const absolute = realpathSync(path)
      checkScope(absolute)
      requireThat(!inside(absolute, dir), '项目目录不能位于其他受保护目录中')
      filesystem[absolute] = 'deny'
    }
  }
  return { name, profiles: { [name]: { filesystem, network: { enabled: false } } } }
}

export function verifyProfile(
  result: Json,
  profile: string,
  dir: string,
  writable: boolean,
  approval: string,
) {
  const sandbox = object(result.sandbox)
  const roots = result.runtimeWorkspaceRoots
  requireThat(
    object(result.activePermissionProfile).id === profile &&
      Array.isArray(roots) &&
      roots.length === 1 &&
      typeof roots[0] === 'string' &&
      resolve(roots[0]) === dir,
    'Codex 未能确认项目权限范围',
  )
  requireThat(
    sandbox.type === (writable ? 'workspaceWrite' : 'readOnly') && sandbox.networkAccess === false,
    'Codex 无法落实本次沙箱限制',
  )
  requireThat(
    result.approvalPolicy === approval && result.approvalsReviewer === 'user',
    'Codex 无法落实本次审批要求',
  )
  requireThat(string(result.cwd) && resolve(string(result.cwd)) === dir, '执行环境的项目目录不匹配')
}
