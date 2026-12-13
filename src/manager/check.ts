import { createHash } from 'node:crypto'
import { execFile } from 'node:child_process'
import { realpathSync } from 'node:fs'
import { promisify } from 'node:util'
import { resolve } from 'node:path'
import { requireThat } from '../errors.js'
import type { Report } from './engine.js'

const run = promisify(execFile)

export async function verifyProject(dir: string, version: string, report: Report, signal: AbortSignal) {
  requireThat(/^[a-f0-9]{40}(?:[a-f0-9]{24})?$/.test(version), '请提供完整提交版本')
  const git = async (...args: string[]) => {
    const result = await run('git', ['--no-optional-locks', '--no-lazy-fetch', ...args], {
      cwd: dir,
      timeout: 45000,
      windowsHide: true,
      maxBuffer: 16 * 1024 * 1024,
      signal,
      env: { ...process.env, GIT_TERMINAL_PROMPT: '0', GIT_NO_REPLACE_OBJECTS: '1' },
    })
    return result.stdout
  }
  report({ kind: 'progress', text: '正在核对设备上的 Git 版本' })
  const root = resolve((await git('rev-parse', '--show-toplevel')).trim())
  requireThat(realpathSync(root) === realpathSync(dir), '版本验证仅支持已登记的仓库根目录')
  const head = (await git('rev-parse', '--verify', 'HEAD^{commit}')).trim()
  if (head !== version) {
    report({
      kind: 'failed',
      text: '当前提交 ' + head.slice(0, 12) + ' 与指定版本 ' + version.slice(0, 12) + ' 不符',
    })
    return
  }
  const manifest = await git('ls-tree', '-rz', '--full-tree', version)
  const files = manifest.split('\0').filter(Boolean).length
  const digest = createHash('sha256').update(manifest).digest('hex')
  report({ kind: 'progress', text: '正在验证提交对象和文件清单' })
  try {
    await git('fsck', '--connectivity-only', '--no-dangling', '--no-reflogs', version)
    await git('diff-tree', '--check', '--root', '--no-ext-diff', '--no-textconv', version)
  } catch (err) {
    if (signal.aborted) throw err
    report({
      kind: 'failed',
      text: 'Git 对象连通性或提交差异检查未通过',
      receipt: { version, digest, files, checked: 0 },
    })
    return
  }
  report({
    kind: 'done',
    text:
      '版本 ' +
      version.slice(0, 12) +
      ' 的 Git 对象连通性和差异检查通过，清单包含 ' +
      files +
      ' 个文件。',
    receipt: { version, digest, files, checked: 2 },
  })
}
