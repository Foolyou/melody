import { execFileSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'

const deployment = [
  /\b(?!127\.0\.0\.1\b)(?:\d{1,3}\.){3}\d{1,3}\b/,
  /\b[\w-]+\.workers\.dev\b/i
]
const patterns = [
  /(?:[a-z]:[\\/]+users[\\/]+[^\\/\s]+|\/(?:home|Users)\/[a-z0-9_.-]+\/|\/mnt\/[a-z]\/users\/)/i,
  /-{5}BEGIN (?:EC |RSA |OPENSSH |ENCRYPTED )?PRIVATE KEY-{5}/,
  /\b(?:gh[pousr]_|github_pat_|sk-(?:proj-)?|xox[baprs]-)[\w-]{20,}/i,
  /\b(?:AKIA|ASIA)[A-Z0-9]{16}\b/,
  /(?:https?|wss?|ssh):\/\/[^\s/@]+:[^\s/@]+@/i,
  /[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}/i,
  /\b(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b(?!\.\d+)/,
  /\bM[1-9]\d*\s+\S{1,260}\s+[A-Za-z0-9_-]{80,}/,
  /\bMR1-(?:[0-9A-F]-*){64}/i,
  /\b(?:authorization|proxy-authorization)(?:\s*:\s*|\s+)(?:bearer|basic)\s+\S{8,}/i,
  /(?:authorization|cookie|api[_-]?key|password)\s*[:=]\s*["'](?:bearer\s+)?[a-z0-9_.+=/-]{20,}["']/i
]

export function risky(value) {
  return [...deployment,...patterns].some(pattern => pattern.test(value))
}

const git = args => execFileSync('git', args, { maxBuffer: 32 * 1024 * 1024, encoding: 'utf8' })
function check(base, staged) {
  if (!/^[a-f0-9]{40}$/.test(base)) throw new Error('Invalid base')
  const patches = git(['log', '--no-ext-diff', '--no-textconv', '--full-index', '--format=%B', '-p', base + '..HEAD'])
  const revision = staged ? git(['write-tree']).trim() : 'HEAD'
  const listing = git(['ls-tree', '--full-tree', '-r', '-z', revision]).split('\0').filter(Boolean)
  const additions=patches.split('\n').filter(line=>!line.startsWith('-')).join('\n')
  if (patterns.some(pattern=>pattern.test(patches)) || risky(additions)) throw new Error('Remove sensitive commit text before publishing.')
  const objects = []
  for (const row of listing) {
    const [, mode, oid, file] = row.match(/^(\d+) blob ([a-f0-9]+)\t(.+)$/) ?? []
    if (!file || !['100644','100755'].includes(mode) || risky(file) ||
        /(^|\/)(?:\.env(?:\..*)?|[^/]*\.(?:db|key|keystore|sqlite(?:3)?(?:-wal|-shm|-journal)?|der|p12|pfx|jks|pem|mrc|apk|exe|log))$/i.test(file)) {
      throw new Error('Unrecognized or private file detected.')
    }
    objects.push({ oid, file })
  }
  const stream = execFileSync('git', ['cat-file','--batch'], {
    input: objects.map(item => item.oid + '\n').join(''), maxBuffer: 128 * 1024 * 1024
  })
  let offset = 0
  for (const { oid, file } of objects) {
    const end = stream.indexOf(10,offset)
    const [actual, type, length] = stream.toString('ascii',offset,end).split(' ')
    const size = Number(length)
    if (end < 0 || actual !== oid || type !== 'blob' || !Number.isSafeInteger(size) ||
        size < 0 || stream[end+size+1] !== 10) throw new Error('Incomplete privacy scan')
    const body = stream.toString('utf8',end+1,end+1+size)
    offset = end+size+2
    if (risky(body) || (body.includes('\0') && !/\.(png|ico)$/i.test(file))) {
      throw new Error('Review checked-in data. The offending value was withheld.')
    }
  }
  if (stream.length !== offset) throw new Error('Unexpected privacy input')
  console.log('Privacy and file check passed for ' + listing.length + ' files')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) check(process.argv[2],process.argv[3] === '--staged')
