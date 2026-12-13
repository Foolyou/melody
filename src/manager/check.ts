import { createHash } from 'node:crypto'
import { execFile } from 'node:child_process'
import { realpathSync } from 'node:fs'
import { promisify } from 'node:util'
import { resolve } from 'node:path'
import { runtimeEnvironment } from './rpc.js'
import { requireThat } from '../errors.js'
import type { Report } from './engine.js'

const run = promisify(execFile)
const devNull = '/dev/null'

export async function verifyProject(dir: string, version: string, report: Report, signal: AbortSignal) {
  requireThat(/^[a-f0-9]{40}(?:[a-f0-9]{24})?$/.test(version), '请提供完整提交版本')
  const git = async (...args: string[]) => {
    const result = await run(
      'git',
      [
        '--no-optional-locks',
        '--no-lazy-fetch',
        '-c',
        'core.fsmonitor=false',
        '-c',
        'core.hooksPath=' + devNull,
        ...args,
      ],
      {
        cwd: dir,
        timeout: 45000,
        windowsHide: true,
        maxBuffer: 16 * 1024 * 1024,
        signal,
        encoding: 'buffer',
        env: {
          ...runtimeEnvironment(),
          GIT_TERMINAL_PROMPT: '0',
          GIT_NO_REPLACE_OBJECTS: '1',
          GIT_CONFIG_NOSYSTEM: '1',
          GIT_CONFIG_GLOBAL: devNull,
          GIT_ALLOW_PROTOCOL: '',
        },
      },
    )
    return result.stdout
  }
  report({ kind: 'progress', text: '正在核对设备上的 Git 版本' })
  const root = resolve((await git('rev-parse', '--show-toplevel')).toString().trim())
  requireThat(realpathSync.native(root) === realpathSync.native(dir), '版本验证仅支持已登记的仓库根目录')
  const head = (await git('rev-parse', '--verify', 'HEAD^{commit}')).toString().trim()
  if (head !== version) {
    report({
      kind: 'failed',
      text: '当前提交 ' + head.slice(0, 12) + ' 与指定版本 ' + version.slice(0, 12) + ' 不符',
    })
    return
  }
  const manifest = await git('ls-tree', '-rz', '--full-tree', version)
  const files = manifest.reduce((sum, byte) => sum + Number(byte === 0), 0)
  const digest = createHash('sha256').update(manifest).digest('hex')
  report({ kind: 'progress', text: '正在验证提交对象和文件清单' })
  let checked = 0
  try {
    await git('fsck', '--connectivity-only', '--no-dangling', '--no-reflogs', version)
    checked++
    await git('diff-tree', '--check', '--root', '--no-ext-diff', '--no-textconv', version)
  } catch (err) {
    if (signal.aborted) throw err
    report({
      kind: 'failed',
      text: 'Git 对象连通性或提交差异检查未通过',
      receipt: { version, digest, files, checked },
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
