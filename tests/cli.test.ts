import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawn, execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { X509Certificate } from 'node:crypto'
import { mkdtempDisposableSync, readFileSync, existsSync, mkdirSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { serverInfo } from '../src/server/local.js'
import { Registry } from '../src/server/registry.js'
import { tlsFiles } from '../src/server/tls.js'
import { Vault } from '../src/storage.js'
import { fingerprint } from '../src/security/admission.js'
import { identity } from '../src/security/identity.js'
import { readAuthority, provision, profile } from '../src/relay/keys.js'
import { Client } from './harness.js'

function boot(state: string) {
  const env = { ...process.env }
  delete env.MELODY_MANAGER_KEY_FILE
  delete env.MELODY_SERVER_KEY_FILE
  const child = spawn(
    process.execPath,
    [
      'dist/src/cli.js',
      'start',
      '--state',
      state,
      '--port',
      '0',
      '--codex',
      join(state, 'missing-runtime'),
    ],
    { env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true },
  )
  let message = ''
  child.stdout.setEncoding('utf8')
  child.stderr.setEncoding('utf8')
  child.stdout.on('data', (part) => (message += part))
  child.stderr.on('data', (part) => (message += part))
  const finished = new Promise<number | null>((resolve) => child.once('close', resolve))
  return {
    async connect() {
      const start = Date.now()
      while (!message.includes('已连接到 Server')) {
        assert.ok(child.exitCode === null && Date.now() - start < 20000, '启动未成功')
        await delay(50)
      }
      assert.ok(!/\d{10}/.test(message), '管道输出不得包含配对码')
      const port = message.match(/HTTPS 端口 (\d+)/)?.[1]
      assert.ok(port && Number(port) > 0)
      const dir = join(state, 'server')
      const db = new Vault(dir)
      try {
        const cert = new X509Certificate(readFileSync(join(dir, 'server.crt')))
        assert.deepEqual(await serverInfo(db), { port: Number(port), fingerprint: cert.fingerprint256 })
        const address = 'https://127.0.0.1:' + port
        const code = new Registry(db).issue('owner').code
        const client = new Client(
          address,
          readFileSync(join(dir, 'server.crt')),
          await fingerprint(identity(db).publicKeys),
        )
        await client.pair(code)
        const v = await client.until((v) => v.space.machines[0]?.online === true)
        assert.equal(v.space.machines.length, 1)
        assert.equal(v.space.machines[0]!.info.runtime, 'missing')
        return { client, node: v.space.machines[0]! }
      } finally {
        db.close()
      }
    },
    async stop() {
      if (child.exitCode === null) child.kill()
      await finished
    },
    async shutdown() {
      const { stdout } = await promisify(execFile)(
        process.execPath,
        ['dist/src/cli.js', 'stop', '--state', state],
        { env, windowsHide: true, timeout: 15000 },
      )
      assert.match(stdout, /本机 Server 已停止/)
      assert.equal(await finished, 0)
    },
    async conflict() {
      assert.equal(await finished, 1)
      assert.match(message, /另一个实例/)
    },
  }
}

test(
  '命令行同机部署不在管道输出凭据，同一目录互斥，重启保留原设备和授权，可从本机正常停止',
  { timeout: 50000 },
  async () => {
    const state = mkdtempDisposableSync(join(tmpdir(), 'melody-cli-'))
    let app = boot(state.path)
    try {
      const original = await app.connect()
      await original.client.action({
        type: 'manage',
        node: original.node.id,
        allowModel: false,
        allowNative: false,
        busy: false,
        tags: [],
      })
      const duplicate = boot(state.path)
      try {
        await duplicate.conflict()
      } finally {
        await duplicate.stop()
      }
      assert.equal((await original.client.view()).space.machines[0]!.online, true)
      await app.stop()
      app = boot(state.path)
      const restored = await app.connect()
      assert.equal(restored.node.id, original.node.id)
      assert.equal(restored.node.approved, true)
      assert.equal(restored.node.allowModel, false)
      assert.equal(restored.node.info.native, false)
      assert.equal(restored.node.info.write, false)
      assert.deepEqual(restored.node.info.projects, ['inbox'])
      await app.shutdown()
      await assert.rejects(restored.client.view())
    } finally {
      await app.stop()
      state.remove()
    }
  },
)

test('命令行拒绝状态、密钥与能力信号藏在项目目录中，拒绝前不生成密钥', async () => {
  using fixture = mkdtempDisposableSync(join(tmpdir(), 'melody-private-'))
  const dir = join(fixture.path, 'project')
  const alias = join(fixture.path, 'link')
  mkdirSync(dir)
  symlinkSync(dir, alias, 'junction')
  for (const type of ['state', 'key', 'signal']) {
    const state = type === 'state' ? join(alias, 'private') : join(fixture.path, 'state')
    const env = { ...process.env }
    delete env.MELODY_MANAGER_KEY_FILE
    delete env.MELODY_SERVER_KEY_FILE
    const extra = type === 'signal' ? ['--capability', '校验=' + join(alias, 'ready')] : []
    if (type === 'key') env.MELODY_MANAGER_KEY_FILE = join(alias, 'key')
    await assert.rejects(
      promisify(execFile)(
        process.execPath,
        [
          'dist/src/cli.js',
          'start',
          '--port',
          '0',
          '--project',
          'lab=' + dir,
          '--state',
          state,
          ...extra,
        ],
        { env, timeout: 8000, windowsHide: true },
      ),
      (error: { code: number; stderr: string }) =>
        error.code === 1 && error.stderr.includes('不可与服务数据'),
    )
    assert.equal(existsSync(state), false)
    assert.equal(existsSync(join(dir, 'key')), false)
  }
})

test('监听地址改变时匹配新证书，切回原入口仍沿用原证书', async () => {
  const state = mkdtempDisposableSync(join(tmpdir(), 'melody-tls-'))
  try {
    const base = await tlsFiles(state.path)
    const domain = 'melody.example.invalid'
    const local = await tlsFiles(state.path, undefined, undefined, domain)
    assert.notEqual(local.fingerprint, base.fingerprint)
    assert.equal(new X509Certificate(local.cert).checkHost(domain), domain)
    assert.equal(
      (await tlsFiles(state.path, undefined, undefined, domain)).fingerprint,
      local.fingerprint,
    )
    assert.equal((await tlsFiles(state.path)).fingerprint, base.fingerprint)
    assert.equal(new X509Certificate(base.cert).checkIP('::1'), '::1')
  } finally {
    state.remove()
  }
})

test('通过本机命令离线核对中继公钥与地址绑定指纹，私钥文件与公开验证文件不可混用', async () => {
  using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-pin-'))
  const file = join(temp.path, 'link.key')
  const relay = join(temp.path, 'identity.key')
  const run = async (...args: string[]) =>
    (
      await promisify(execFile)(process.execPath, ['dist/src/cli.js', ...args], {
        windowsHide: true,
        timeout: 15000,
      })
    ).stdout
  const output = await run('connector', '--relay-key-file', file)
  const connector = readAuthority(file + '.pub', 'connector')
  assert.ok(output.includes(await fingerprint(connector)) && !output.includes(connector))
  const publicKey = provision(relay, 'relay')
  const url = 'https://relay.invalid'
  const show = (address: string, path = relay + '.pub') =>
    run('relay-pin', '--relay', address, '--relay-authority', path)
  const first = await show(url + '/')
  const pin = await fingerprint(profile({ url, publicKey }))
  assert.ok(first.includes(pin) && first.includes(await fingerprint(publicKey)))
  assert.ok(!first.includes(url) && !first.includes(publicKey))
  assert.ok(!(await show('https://other.invalid')).includes(pin))
  await assert.rejects(show(url, file + '.pub'))
  await assert.rejects(show(url, relay))
  await assert.rejects(run('connector', '--relay-key-file', file))
})
