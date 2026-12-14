import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { gzipSync } from 'node:zlib'
import { join, resolve } from 'node:path'

const dest = resolve('dist/web/assets')
const env = { ...process.env, GOOS: 'js', GOARCH: 'wasm', CGO_ENABLED: '0', GOWORK: 'off', GOFLAGS: '' }
const run = (...args) =>
  execFileSync('go', args, { cwd: 'secureweb', env, windowsHide: true, encoding: 'utf8' })
const root = run('env', 'GOROOT').trim()
const version = run('env', 'GOVERSION').trim()
console.log('Browser TLS · ' + version)
if (process.argv.includes('--check')) {
  const check = execFileSync(
    join(root, 'bin', process.platform === 'win32' ? 'gofmt.exe' : 'gofmt'),
    ['-l', '.'],
    { cwd: 'secureweb', windowsHide: true, encoding: 'utf8' },
  )
  if (check.trim()) throw Error('请用 gofmt 格式化 secureweb')
  run('vet', '-mod=readonly', './...')
  process.exit(0)
}
mkdirSync(dest, { recursive: true })
run(
  'build',
  '-mod=readonly',
  '-trimpath',
  '-buildvcs=false',
  '-ldflags=-s -w -buildid=',
  '-o',
  join(dest, 'session.wasm'),
  '.',
)
const wasm = join(dest, 'session.wasm')
writeFileSync(wasm + '.gz', gzipSync(readFileSync(wasm), { level: 9 }))
copyFileSync(join(root, 'lib', 'wasm', 'wasm_exec.js'), join(dest, 'go.js'))
copyFileSync(join(root, 'LICENSE'), join(dest, 'LICENSE.txt'))
for (const script of ['pipe', 'secure-worker'])
  writeFileSync(
    join(dest, script + '.js'),
    readFileSync('secureweb/' + script + '.js', 'utf8').replaceAll('\r\n', '\n'),
  )
