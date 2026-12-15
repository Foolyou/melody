import { execFileSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'

const patterns = [
  /(?:[a-z]:[\\/]+users[\\/]+[^\\/\s]+|\/(?:home|Users)\/[a-z0-9_.-]+\/|\/mnt\/[a-z]\/users\/)/i,
  /-{5}BEGIN (?:EC |RSA |OPENSSH |ENCRYPTED )?PRIVATE KEY-{5}/,
  /\b(?:gh[pousr]_|github_pat_|sk-(?:proj-)?|xox[baprs]-)[\w-]{20,}/i,
  /\b(?:AKIA|ASIA)[A-Z0-9]{16}\b/,
  /(?:https?|wss?|ssh):\/\/[^\s/@]+:[^\s/@]+@/i,
  /[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}/i,
  /\b(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b(?!\.\d+)/,
  /\bM1\s+[\w-]{16,}\s+[A-Za-z0-9_-]{80,}/,
  /\bMR1(?:-[0-9A-F]{8}){8}\b/i,
  /(?:authorization|cookie|api[_-]?key|password)\s*[:=]\s*["'](?:bearer\s+)?[a-z0-9_.+=/-]{20,}["']/i
]

export function risky(value) {
  return patterns.some(pattern => pattern.test(value))
}

const git = args => execFileSync('git', args, { maxBuffer: 32 * 1024 * 1024, encoding: 'utf8' })
function check(base) {
  if (!/^[a-f0-9]{40}$/.test(base)) throw new Error('Invalid base')
  const range = base + '..HEAD'
  const patches = git(['log', '--no-ext-diff', '--no-textconv', '--full-index', '--format=%B', '-p', range])
  const listing = git(['ls-tree', '--full-tree', '-r', '-z', 'HEAD']).split('\0').filter(Boolean)
  if (risky(patches)) throw new Error('Remove sensitive commit text before publishing.')
  for (const row of listing) {
    const [, mode, oid, file] = row.match(/^(\d+) blob ([a-f0-9]+)\t(.+)$/) ?? []
    if (!file || !['100644','100755'].includes(mode) || risky(file) ||
        /(^|\/)(?:\.env(?:\..*)?|[^/]*\.(?:db|key|keystore|sqlite|p12|pfx|jks|pem|mrc|apk|exe|log))$/i.test(file)) {
      throw new Error('Unrecognized or private file detected.')
    }
    const body = git(['cat-file', 'blob', oid])
    if (risky(body) || (body.includes('\0') && !/\.(png|ico)$/i.test(file))) {
      throw new Error('Review checked-in data. The offending value was withheld.')
    }
  }
  console.log('Privacy and file check passed for ' + listing.length + ' files')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) check(process.argv[2])
