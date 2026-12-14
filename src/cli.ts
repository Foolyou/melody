import { backup, restore, inspectBackup } from './backup.js'
import { parseArgs } from 'node:util'
import { createInterface } from 'node:readline/promises'
import { Writable } from 'node:stream'
import { homedir, hostname } from 'node:os'
import { existsSync, readFileSync } from 'node:fs'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { startRelay } from './relay/http.js'
import { ensureDir, keyDirectory, Vault, readKey, newKey } from './storage.js'
import { messageOf, requireThat } from './errors.js'
import { prepareState } from './private-files.js'
import { requireSafe } from './guard.js'
import { startServer } from './server/http.js'
import { serverInfo, stopServer } from './server/local.js'
import { Registry } from './server/registry.js'
import { startManager } from './manager/link.js'
import { checkPrivatePaths } from './manager/permissions.js'

function options() {
  try {
    return parseArgs({
      allowPositionals: true,
      options: {
        state: { type: 'string' },
        archive: { type: 'string' },
        'recovery-key-file': { type: 'string' },
        'new-key-file': { type: 'string' },
        role: { type: 'string' },
        listen: { type: 'string', default: '127.0.0.1' },
        port: { type: 'string', default: '7443' },
        codex: { type: 'string' },
        cert: { type: 'string' },
        key: { type: 'string' },
        trust: { type: 'string' },
        relay: { type: 'string' },
        'relay-trust': { type: 'string' },
        'relay-key-file': { type: 'string' },
        url: { type: 'string' },
        project: { type: 'string', multiple: true },
        capability: { type: 'string', multiple: true },
        name: { type: 'string', default: '本机' },
        'require-pq': { type: 'boolean' },
        native: { type: 'boolean' },
        write: { type: 'boolean' },
        help: { type: 'boolean', short: 'h' },
      },
    })
  } catch {
    console.error('启动参数无效，请使用 --help 查看支持的选项。')
    process.exit(1)
  }
}
const { positionals, values } = options()
const action = positionals[0] ?? 'start'
const root = resolve(values.state || join(homedir(), '.melody'))
const serverDir = join(root, 'server')
const agentDir = join(root, 'manager')
const web = fileURLToPath(new URL('../web/', import.meta.url))
const showCode = (code: string) => {
  if (process.stdout.isTTY)
    process.stdout.write('管理端配对码（十分钟内有效，仅限一次）  ' + code + '\n')
  else console.log('请在本机交互终端运行 npm run pair，使用相同的 --state 目录。')
}
const tasks: (() => void | Promise<void>)[] = []
async function stop() {
  for (const close of tasks.splice(0).reverse()) await close()
}
async function joinCode() {
  if (!process.stdin.isTTY) {
    let code = ''
    for await (const part of process.stdin) {
      code += String(part)
      if (code.length > 40) break
    }
    return code.trim()
  }
  const quiet = new Writable({
    write(_chunk, _encoding, done) {
      done()
    },
  })
  process.stdout.write('输入管理端生成的设备配对码（输入不回显）  ')
  const terminal = createInterface({ input: process.stdin, output: quiet, terminal: true })
  try {
    return (await terminal.question('')).trim()
  } finally {
    terminal.close()
    quiet.end()
    process.stdout.write('\n')
  }
}
function managerConfig() {
  const roots: Record<string, string> = {}
  for (const value of values.project ?? []) {
    const split = value.indexOf('=')
    const name = value.slice(0, split)
    requireThat(split > 0 && value.slice(split + 1) && !(name in roots), '需要唯一代号和本机目录')
    roots[name] = resolve(value.slice(split + 1))
  }
  if (!Object.keys(roots).length) roots.inbox = join(root, 'inbox')
  const tags: string[] = []
  const probes: Record<string, string> = {}
  for (const value of values.capability ?? []) {
    const split = value.indexOf('=')
    const tag = (split === -1 ? value : value.slice(0, split)).trim()
    requireSafe(tag)
    requireThat(tag && !tags.includes(tag) && !(tag in probes), '请提供唯一的能力名称')
    tags.push(tag)
    if (split !== -1) {
      const filename = value.slice(split + 1)
      requireThat(filename.trim(), '请指定能力状态文件')
      probes[tag] = resolve(filename)
    }
  }

  const protect = [values.key, values['relay-key-file'], process.env.MELODY_SERVER_KEY_FILE]
    .filter((item): item is string => !!item)
    .map((p) => resolve(p))
  const storageKey = process.env.MELODY_MANAGER_KEY_FILE
  checkPrivatePaths(roots, [
    agentDir,
    serverDir,
    keyDirectory(agentDir),
    ...protect,
    ...Object.values(probes),
    ...(storageKey ? [storageKey] : []),
  ])
  return { roots, tags, probes, protect, storageKey }
}
async function main() {
  if (
    values.help ||
    ![
      'start',
      'server',
      'manager',
      'pair',
      'stop',
      'backup',
      'restore',
      'inspect',
      'rotate',
      'relay',
    ].includes(action)
  ) {
    console.log('melody start | server | manager | pair | stop | relay')
    console.log(
      '  --relay <HTTPS 中继地址> --relay-trust <中继证书> --relay-key-file <中继接入密钥文件>',
    )
    console.log(
      'melody backup | inspect | restore --archive <密文文件> --recovery-key-file <独立密钥文件>',
    )
    console.log('melody rotate --role server|manager --new-key-file <新密钥文件>')
    console.log(
      '  --state <目录>  --listen <地址>  --port <端口>  --cert <证书>  --key <私钥文件>  --require-pq',
    )
    console.log('  --url <HTTPS 地址>  --trust <证书>  --name <设备别名>')
    console.log(
      '  --project <代号=本机目录>  --capability <名称[=本机状态文件]>  --codex <可执行文件>  --write  --native',
    )
    return
  }
  requireThat(positionals.length <= 1, '不要在命令行提供配对码')
  if (['backup', 'inspect', 'restore'].includes(action)) {
    const archive = values.archive,
      key = values['recovery-key-file']
    requireThat(archive && key, '请指定密文和恢复密钥的独立文件')
    requireThat(action !== 'restore' || values.state, '恢复时请通过 --state 指定新目录')
    const result =
      action === 'inspect'
        ? await inspectBackup(archive, key)
        : await (action === 'backup' ? backup : restore)(
            root,
            archive,
            key,
            process.env.MELODY_SERVER_KEY_FILE,
          )
    console.log(
      (
        {
          backup: '已备份，请离线保管恢复密钥',
          inspect: '校验通过，请核对备份时间',
          restore: '已恢复只读历史，请重新配对并授权设备',
        } as Record<string, string>
      )[action] +
        ' · ' +
        result.count +
        ' 个空间 · ' +
        result.time,
    )
    return
  }
  if (action === 'rotate') {
    const next = values['new-key-file']
    requireThat(
      next && (values.role === 'server' || values.role === 'manager'),
      '请指定角色和新密钥文件',
    )
    const dir = join(root, values.role)
    requireThat(existsSync(join(dir, 'melody.sqlite')), '未找到待轮换的存储')
    const variable = values.role === 'server' ? 'MELODY_SERVER_KEY_FILE' : 'MELODY_MANAGER_KEY_FILE'
    const db = new Vault(dir, process.env[variable], true)
    try {
      db.rotate(next)
    } finally {
      db.close()
    }
    console.log('已更换存储密钥。下次启动前，请将 ' + variable + ' 指向新文件。')
    return
  }
  if (action === 'pair' || action === 'stop') {
    if (action === 'pair') requireThat(process.stdout.isTTY, '请在本机交互终端生成管理端配对码')
    requireThat(existsSync(join(serverDir, 'melody.sqlite')), '请先在同一数据目录启动 Server')
    const db = new Vault(serverDir, process.env.MELODY_SERVER_KEY_FILE)
    try {
      if (action === 'stop') {
        await stopServer(db)
        console.log('本机 Server 已停止')
      } else {
        const server = await serverInfo(db)
        console.log('HTTPS 端口 ' + server.port)
        console.log('证书 SHA-256  ' + server.fingerprint)
        const registry = new Registry(db)
        showCode(registry.issue('owner').code)
      }
    } finally {
      db.close()
    }
    return
  }
  requireThat(!values.url || action === 'manager', '远端地址只适用于独立 Manager')
  requireThat(!values.trust || action === 'manager', '仅独立 Manager 需要指定信任证书')
  requireThat(action !== 'manager' || !!values.url, '请通过 --url 指定 Server 的 HTTPS 地址')
  const port = Number(values.port)
  requireThat(Number.isInteger(port) && port >= 0 && port < 65536, '端口无效')
  const host = values.listen
  requireThat(Boolean(values.cert) === Boolean(values.key), '证书和私钥文件需同时提供')
  const file = values['relay-key-file']
  if (action === 'relay') {
    requireThat(
      values.state &&
        file &&
        !values.relay &&
        !values.project &&
        !values.codex &&
        !values.native &&
        !values.write,
      '中继需独立的 --state 和 --relay-key-file，不接受项目、模型或执行配置',
    )
    requireThat(!existsSync(serverDir) && !existsSync(agentDir), '不能复用协调端或执行端的数据目录')
    prepareState(root, 'relay')
    const access = existsSync(file) ? readKey(file, 'relay') : newKey(file, 'relay')
    const relay = await startRelay({
      access,
      dir: join(root, 'relay'),
      port,
      host,
      key: values.key,
      cert: values.cert,
      requirePQ: values['require-pq'],
    })
    access.fill(0)
    tasks.push(() => relay.close())
    console.log('密文中继已启动 · HTTPS 端口 ' + relay.port)
    if (!values.cert) console.log('中继证书文件  ' + basename(relay.certFile))
    console.log('证书 SHA-256  ' + relay.fingerprint)
    return
  }
  requireThat(!existsSync(join(root, 'relay')), '不能复用中继的数据目录')
  requireThat(
    !values.relay || (action === 'manager' ? !file : !!file),
    '仅协调端使用 --relay-key-file 连接中继',
  )
  requireThat(values.relay || (!file && !values['relay-trust']), '请先指定 --relay')
  const relay = values.relay
    ? { url: values.relay, ca: values['relay-trust'] ? readFileSync(values['relay-trust']) : undefined }
    : undefined
  requireSafe(values.name)
  requireThat(values.name.toLowerCase() !== hostname().toLowerCase(), '请使用设备别名')
  const managerOptions = action === 'server' ? undefined : managerConfig()
  prepareState(root, action === 'manager' ? 'manager' : action === 'server' ? 'server' : 'start')
  if (managerOptions && !values.project?.length) ensureDir(managerOptions.roots.inbox!)
  let server
  if (action !== 'manager') {
    server = await startServer({
      dir: serverDir,
      web,
      host,
      port,
      cert: values.cert,
      key: values.key,
      storageKey: process.env.MELODY_SERVER_KEY_FILE,
      relay:
        relay && file
          ? { ...relay, access: readKey(file, 'relay'), status: (message) => console.log(message) }
          : undefined,
      requirePQ: values['require-pq'],
      onLocalStop: stop,
    })
    tasks.push(() => server!.close())
    console.log(
      values['require-pq'] ? 'TLS 1.3 · 强制混合密钥协商' : 'TLS 1.3 · 优先混合密钥协商，兼容传统浏览器',
    )
    console.log('Melody 已启动 · HTTPS 端口 ' + server.port)
    if (!values.cert) console.log('Server 证书文件  ' + basename(server.certFile))
    console.log('证书 SHA-256  ' + server.fingerprint)
    if (process.stdout.isTTY) showCode(server.issue('owner').code)
    else showCode('')
  }
  if (managerOptions) {
    const local = server
    const localHost = host === '0.0.0.0' ? '127.0.0.1' : host === '::' ? '::1' : host
    const manager = await startManager({
      dir: agentDir,
      ...managerOptions,
      name: values.name,
      codex: values.codex ? resolve(values.codex) : undefined,
      write: !!values.write,
      native: !!values.native,
      url:
        values.url ||
        'https://' +
          (localHost.includes(':') ? '[' + localHost + ']' : localHost) +
          ':' +
          (local?.port ?? port),
      relay: local ? undefined : relay,
      localSpace: local?.initial(),
      ca: values.trust ? readFileSync(values.trust) : local?.cert,
      enroll: local ? async () => local.issue('node', local.initial()).code : joinCode,
      status: (state) => console.log('Manager · ' + state),
    })
    tasks.push(manager.close)
  }
}
process.once('SIGINT', () => void stop())
process.once('SIGTERM', () => void stop())
main().catch(async (err) => {
  console.error(messageOf(err, '启动失败，请核对目录、端口和证书设置'))
  await stop()
  process.exitCode = 1
})
