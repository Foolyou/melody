import { execFileSync } from 'node:child_process'
import { existsSync, lstatSync, readFileSync } from 'node:fs'
import { homedir, hostname, userInfo } from 'node:os'
import { basename } from 'node:path'

const patterns = [
  ['用户路径', /(?:[a-z]:[\\/]+users[\\/]+|\/(?:home|Users)\/)[\w.\p{L}-]+[\\/]/iu],
  ['私有地址', /\b(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b/],
  ['设备地址', /\b(?:[\da-f]{2}:){5}[\da-f]{2}\b/i],
  [
    '邮箱',
    /(?<![a-z\d._%+-])[a-z\d._%+-]+@(?![\w.-]+\.invalid\b|(?:[\w.-]+\.)?example\.(?:com|org|net)\b)[\w.-]+\.[a-z]{2,}\b/i,
  ],
  ['密钥材料', /-----BEGIN [A-Z ]*(?:PRIVATE KEY|CERTIFICATE)-----/],
  [
    '访问令牌',
    /(?:gh[pousr]_|github_pat_|sk-(?:proj-)?|xox[baprs]-)[\w-]{16,}|\b(?:AKIA|ASIA)[A-Z\d]{16}\b/,
  ],
  ['授权凭据', /\b(?:bearer|basic)\s+[\w+./=-]{12,}/i],
  [
    '凭据字面值',
    /(?:token|password|passwd|secret|api[_-]?key|authorization|cookie)["']?\s*[:=]\s*["'`][^"'\s`]{8,}["'`]/i,
  ],
  [
    'URL 凭据',
    /\b(?:https?|wss?):\/\/[^\s/]+:[^\s/]+@|[?&](?:access_token|token|signature|api_key)=[^\s&"']{6,}/i,
  ],
  ['密文备份', /\beyJ[\w-]{12,}\.\.[\w-]{16}\.[\w-]+\.[\w-]{22}(?![\w-])/],
  ['JWT', /\beyJ[\w-]+\.[\w-]{10,}\.[\w-]{12,}/],
]
const local = [homedir(), hostname(), userInfo().username].filter(
  (s) => s.length >= 5 && !['runner', 'admin', 'administrator', 'users'].includes(s.toLowerCase()),
)
const paths = local.map(
  (v) => new RegExp('(?<![a-z0-9])' + v.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + '(?![a-z0-9])', 'i'),
)
for (const p of paths) patterns.push(['本机标识', p])
const files =
  /(?:^|\/)(?:\.env(?:\..+)?|auth\.json|[^/]+\.(?:p8|pfx|p12|crt|pem|key|key\.pub|checkpoint|wasm(?:\.gz)?|jwe|melody-backup|sqlite[\w-]*|log|mobileprovision))$/i
const git = (...args) =>
  execFileSync('git', args, {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  })
const warning = (name, kind, row = '') => {
  console.error('隐私扫描未通过 · ' + name + (row ? ' 第 ' + row + ' 行' : '') + ' · ' + kind)
  process.exitCode = 1
}
const inspect = (name, source) => {
  const privateName = patterns.some(([, pattern]) => pattern.test(name))
  const display = privateName ? '文件名已隐藏' : name
  if (privateName || files.test(name)) warning(display, '不应提交本地标识或私有文件')
  if (source.includes('\0')) {
    warning(display, '二进制内容需要另行审查')
    return
  }
  const lines = source.split(/\r?\n/)
  for (const [kind, pattern] of patterns) {
    const row = lines.findIndex((line) => pattern.test(line))
    if (row !== -1) warning(display, kind, row + 1)
  }
}
try {
  if (process.argv.includes('--stdin')) {
    inspect('输入内容', readFileSync(0, 'utf8'))
  } else {
    const staged = process.argv.includes('--staged')
    const names = git(
      'ls-files',
      '-z',
      '--cached',
      ...(!staged ? ['--others', '--exclude-standard'] : []),
    )
      .split('\0')
      .filter(Boolean)
    for (const name of names) {
      if (staged) inspect(name, git('show', ':' + name))
      else if (existsSync(name)) {
        if (!lstatSync(name).isFile()) warning(basename(name), '仅支持普通文件')
        else inspect(name, readFileSync(name, 'utf8'))
      }
    }
    if (!process.exitCode) console.log('已扫描 ' + names.length + ' 个文件。')
  }
} catch {
  console.error('隐私扫描未完成，请检查 Git 索引与文件权限。')
  process.exitCode = 1
}
