import { mkdtempDisposableSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { mock } from 'node:test'
import { setTimeout as wait } from 'node:timers/promises'
import { Exchange } from '../src/server/exchange.js'
import { generateProofKey } from '../src/relay/keys.js'
import { startRelay } from '../src/relay/http.js'
import { Controlled } from './controlled.js'
import { harness, newBot, newSession, send } from './harness.js'

async function run() {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-mobile-'))
  const connector = generateProofKey('connector')
  const host = '127.0.0.1'
  const options = {
    authority: connector.publicKey,
    host,
    port: 0,
    dir: join(tmp.path, 'relay'),
    requirePQ: true,
  }
  let gateway = await startRelay(options)
  const { certFile, port, fingerprint } = gateway
  const replace = async (impostor: boolean) => {
    await gateway.close()
    const alternate = impostor
      ? { dir: join(tmp.path, 'alternate'), cert: certFile, key: join(options.dir, 'server.key') }
      : {}
    gateway = await startRelay({ ...options, ...alternate, port })
    if (gateway.fingerprint !== fingerprint) throw new Error()
    if (!impostor) {
      const until = Date.now() + 15_000
      while (!gateway.connected()) {
        if (Date.now() > until) throw new Error()
        await wait(40)
      }
    }
  }
  const relay = {
    connector,
    url: 'https://' + host + ':' + gateway.port,
    ca: gateway.cert,
    publicKey: gateway.publicKey,
  }
  const engine = new Controlled()
  const h = await harness(() => engine, { relay, requirePQ: true, directOrigin: 'listen' })
  try {
    const u = h.owner
    await u.until(() => gateway.connected())
    const node = (await h.register('工作站')).id
    const fixture = process.env.MELODY_SIMULATOR_FIXTURE
    if (fixture) {
      await h.approve(node)
      const create = async (botName: string, name: string, task: string, message?: string) => {
        const bot = (await u.action(newBot(botName, node))).id!
        const session = (await u.action(newSession(node, bot, name))).id!
        const run = (await u.action(send(session, task))).id!
        await u.until((v) => v.focus?.phase === 'running', session)
        if (message) {
          engine.complete(run, message)
          await u.until((v) => v.focus?.phase === 'completed', session)
        }
        return { bot, session, run }
      }
      const lead = await create(
        '小满',
        '今日项目进展',
        '汇总今天的发布进度',
        '三个项目已同步。地图搜索等你确认，另外两项已完成。',
      )
      await u.action({ type: 'primary', bot: lead.bot })
      await create(
        '云笺',
        '离线笔记同步',
        '核对离线编辑后的冲突策略',
        '离线改动已合并，重复同步没有新增记录。',
      )
      await create('潮汐', '周报导出', '检查导出的报表', '已验证 12 份示例，日期与金额格式一致。')
      const pending = await create('山野', '地图搜索体验', '检查搜索页的加载速度，修改前先确认。')
      engine.ask(pending.run, false, 'npm run test:search')
      await u.until((v) => v.focus?.phase === 'approval', pending.session)
    } else {
      await u.submit({ type: 'logout' })
    }
    const invite = h.server.issue('owner')
    const boot = JSON.stringify({
      server: fixture ? relay.url : h.url,
      code: invite.code,
      pin: invite.pin,
      name: '随行设备',
    })
    if (fixture) {
      writeFileSync(fixture, boot, { mode: 0o600, flag: 'wx' })
      await new Promise<void>((resolve) => {
        process.once('SIGTERM', resolve)
        process.once('SIGINT', resolve)
      })
      return
    }
    if (process.stdout.isTTY) throw new Error()
    process.stdout.write(boot + '\n')
    let reconnecting: Promise<void> | undefined
    for await (const line of createInterface({ input: process.stdin })) {
      const { cmd, run } = JSON.parse(line)
      if (cmd === 'end') break
      if (cmd === 'gateway') {
        process.stdout.write(JSON.stringify({ server: relay.url }) + '\n')
        continue
      }
      if (cmd === 'impostor' || cmd === 'restore') await replace(cmd === 'impostor')
      if (cmd === 'reconnected') {
        if (!reconnecting) throw new Error()
        await reconnecting
      }
      if (cmd === 'loseResponse') {
        const answer = Exchange.prototype.answer
        mock.method(
          Exchange.prototype,
          'answer',
          async function (this: Exchange, request: Parameters<typeof answer>[0]) {
            const reply = await answer.call(this, request)
            reconnecting = replace(false)
            await reconnecting
            return reply
          },
          { times: 1 },
        )
      }
      if (cmd === 'approve') engine.ask(run, false, 'npm run check')
      if (cmd === 'input') engine.ask(run, true)
      if (cmd === 'plan')
        engine.plan = {
          reply: '先执行检查，再汇总结果',
          steps: [
            { key: 'verify', goal: '核对项目', node: '', bot: run, requires: [], after: [] },
            { key: 'summary', goal: '汇总结果', node: '', bot: '', requires: [], after: ['verify'] },
          ],
        }
      if (cmd === 'finish') engine.complete(run)
      if (cmd === 'restart') await h.restart()
      const result = { calls: engine.jobs.length, controls: engine.controls.length }
      process.stdout.write(JSON.stringify(result) + '\n')
    }
  } finally {
    mock.restoreAll()
    await h.close()
    await gateway.close()
  }
}
void run().catch(() => {
  console.error('隔离的移动端验收环境未能完成')
  process.exit(1)
})
