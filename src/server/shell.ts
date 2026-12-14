import { createHash } from 'node:crypto'
import { join } from 'node:path'
import { readFileSync, readdirSync } from 'node:fs'
import { hash } from '../storage.js'
export function offlineShell(base: string, relay?: string) {
  const paths = [
    '/',
    '/mark.svg',
    ...readdirSync(join(base, 'assets'))
      .filter((p) => /^[\w.-]+\.(js|css|woff2|svg|wasm)$/.test(p))
      .map((p) => '/assets/' + p),
  ]
  const files = paths.map((path) => {
    const bytes = readFileSync(join(base, path === '/' ? 'index.html' : path))
    return { path, integrity: 'sha384-' + createHash('sha384').update(bytes).digest('base64') }
  })
  const code = readFileSync(join(base, 'offline.js'), 'utf8')
  const version = hash(JSON.stringify({ files, relay, code }))
  return 'self.melody=' + JSON.stringify({ version, files }) + ';\n' + code
}
