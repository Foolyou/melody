import { chromium, test, expect, type Page, type Locator } from '@playwright/test'
import { tmpdir } from 'node:os'
import { mkdtempDisposableSync, mkdirSync } from 'node:fs'
import { backup, restore } from '../src/backup.js'
import { join } from 'node:path'
import { generateProofKey } from '../src/relay/keys.js'
import { startRelay } from '../src/relay/http.js'
import { createHash, X509Certificate, randomUUID } from 'node:crypto'
import { harness, newBot, newSession, repository, send } from '../tests/harness.js'
import { Controlled } from '../tests/controlled.js'

type TestHub = Awaited<ReturnType<typeof harness>>
const button = (p: Page | Locator, name: string | RegExp) =>
  p.getByRole('button', { name, exact: typeof name === 'string' })
const navigate = (p: Page, name: string) =>
  p.getByRole('navigation').getByRole('button', { name: new RegExp('^' + name) })
const chat = (p: Page) => p.locator('.chat')
const item = (p: Page, name: string) => p.locator('.chat-link').filter({ hasText: name })
const dialog = (p: Page) => p.getByRole('dialog')
function detect(p: Page) {
  const errors: string[] = []
  p.on('pageerror', () => errors.push('浏览器异常'))
  p.on('request', (request) => {
    if (new URL(request.url()).hostname !== '127.0.0.1') errors.push('非本机请求')
  })
  return () => expect(errors).toEqual([])
}

async function pair(p: Page, h: TestHub, member = false, manager?: Page) {
  const invite = member
    ? await h.owner.action({ type: 'pair', target: 'client' })
    : h.server.issue('owner')
  await p.goto(h.url)
  await p.getByLabel('设备名称').fill(member ? '随身端' : '工作端')
  await p.getByLabel('协调端指纹').fill(invite.pin!)
  await p.getByLabel('配对码').fill(invite.code!)
  await button(p, '配对并进入').click()
  if (member) {
    const fingerprint = await p.locator('.device-fingerprint').innerText({ timeout: 6000 })
    const device = (await h.owner.view()).clients.find((c) => c.pending && c.fingerprint === fingerprint)
    if (!device) throw new Error('未匹配到本次测试设备')
    if (manager) {
      await fit(p)
      await navigate(manager, '设备').click()
      const row = manager.locator('.list-row').filter({ hasText: fingerprint })
      await expect(row).toContainText('待确认')
      await fit(manager)
      await button(row, '核对指纹').click()
      await expect(dialog(manager)).toContainText(fingerprint)
      await button(dialog(manager), '指纹一致，允许接入').click()
      await expect(dialog(manager)).toHaveCount(0)
    } else await h.owner.action({ type: 'confirmClient', client: device.id, fingerprint })
  }
  await expect(p.getByText('已连接', { exact: true })).toBeVisible()
}

async function fit(p: Page) {
  const overflow = await p.evaluate(() =>
    [
      document.documentElement,
      ...document.querySelectorAll(
        '.shell, .side, .chat, .messages, .form-body, .manage, .compose-box, .session-list, .decision, .decision pre, .command-record, .command-record pre',
      ),
    ]
      .filter((el) => el.clientWidth && el.scrollWidth > el.clientWidth + 2)
      .map((el) => el.className),
  )
  expect(overflow).toEqual([])
}

test('配对、授权、设置主 Bot、结束会话、切换空间及撤销访问', async ({ page, browser, isMobile }) => {
  const engine = new Controlled()
  engine.initial = () => ({ kind: 'done', text: '已记录 **琥珀**。' })
  const h = await harness(() => engine)
  const peer = await browser.newPage({ ignoreHTTPSErrors: true })
  const clean = detect(page)
  try {
    await h.register('测试设备')
    await pair(page, h)
    await fit(page)
    await navigate(page, '设备').click()
    await button(page, '确认接入').click()
    await dialog(page).getByText('允许调用 Codex', { exact: true }).click()
    await fit(page)
    await button(dialog(page), '确认接入').click()
    await expect(page.getByText('已允许模型调用')).toBeVisible()
    await navigate(page, '会话').click()
    await button(page.locator('.side'), '新建 Bot').click()
    await page.getByLabel('Bot 名称').fill('花园项目')
    await page.getByLabel('已确认的决定').fill('本项目使用琥珀。')
    await button(dialog(page), '创建 Bot').click()
    await expect(dialog(page)).toHaveCount(0)
    await button(page.locator('.bot-row'), /花园项目.*主 Bot/).click()
    await chat(page).getByLabel('工作方式').selectOption('chat')
    await chat(page).getByLabel('消息', { exact: true }).fill('请检查决定。')
    await button(chat(page), '发送').click()
    await expect(chat(page).locator('strong')).toHaveText('琥珀')
    expect(engine.jobs[0]?.memory).toBe('本项目使用琥珀。')
    await fit(page)
    await button(page, '会话设置').click()
    await button(dialog(page), '取消主会话').click()
    await expect(dialog(page)).toHaveCount(0)
    expect((await h.owner.view()).space.bots[0]!.mainSession).toBeUndefined()
    await expect(chat(page).locator('strong')).toHaveText('琥珀')
    await button(page, '会话设置').click()
    await button(dialog(page), '切换为主会话').click()
    await expect(chat(page).locator('.location')).toContainText('主会话')
    expect(engine.jobs.length).toBe(1)
    await button(page, '会话设置').click()
    await button(dialog(page), '结束会话并保留历史').click()
    await expect(chat(page).getByText(/会话已结束/)).toBeVisible()
    if (isMobile) await button(page, '返回会话列表').click()
    await pair(peer, h, true, page)
    await navigate(page, '设置').click()
    await button(page, '新建空间').click()
    await dialog(page).getByLabel('空间名称').fill('夜间测试')
    await button(dialog(page), '保存').click()
    await expect(page.locator('.switcher span')).toHaveText('夜间测试')
    await expect(button(page, /花园项目/)).toHaveCount(0)
    await page.getByLabel('切换空间').selectOption({ label: '工作' })
    await navigate(page, '设备').click()
    await button(page.locator('.list-row').filter({ hasText: '随身端' }), '撤销').click()
    await button(page, '撤销访问').click()
    await expect(button(peer, '配对并进入')).toBeVisible()
    clean()
  } finally {
    await peer.close()
    await h.close()
  }
})

test('电脑发起，另一浏览器补充要求、处理审批和输入，原端收到结果并中止下一轮', async ({
  page,
  browser,
  isMobile,
}) => {
  const engine = new Controlled()
  const h = await harness(() => engine, { write: true })
  const pc = await browser.newPage({ ignoreHTTPSErrors: true, viewport: { width: 1380, height: 830 } })
  const clean = detect(page)
  try {
    const node = await h.register('研发设备')
    await h.approve(node.id)
    await pair(pc, h)
    await button(pc.locator('.side'), '新建会话').click()
    await dialog(pc).getByLabel('会话名称').fill('移动端验收')
    await button(dialog(pc), '进入会话').click()
    await chat(pc).getByLabel('消息', { exact: true }).fill('请验证移动端。')
    await button(chat(pc), '发送').click()
    await expect(chat(pc).getByText('测试任务执行中')).toBeVisible()
    const id = engine.jobs[0]!.id
    await pair(page, h, true)
    await item(page, '移动端验收').click()
    await chat(page).getByLabel('补充要求', { exact: true }).fill('请加入窄屏场景。')
    await button(chat(page), '发送补充要求').click()
    await expect(chat(pc).getByText('请加入窄屏场景。')).toBeVisible()
    if (isMobile) await button(page, '返回会话列表').click()
    await navigate(page, '待处理').click()
    const command = 'git rev-parse --verify ' + 'a'.repeat(160)
    engine.ask(id, false, command)
    await page.locator('.list-row').filter({ hasText: '移动端验收' }).click()
    await expect(button(chat(pc), '批准本次')).toBeVisible()
    await expect(chat(page).locator('.decision pre')).toHaveText(command)
    await expect(chat(page).locator('.command-reason')).toHaveText('仅验证指定版本')
    await fit(page)
    await button(chat(page), '批准本次').click()
    await expect(chat(pc).getByText('已批准本次操作')).toBeVisible()
    await chat(pc).getByText('查看命令').click()
    await expect(chat(pc).locator('.command-record pre')).toHaveText(command)
    await chat(page).getByText('查看命令').click()
    await expect(chat(page).locator('.command-record pre')).toHaveText(command)
    await fit(page)
    await expect(button(chat(pc), '批准本次')).toHaveCount(0)
    const patch = '新增  guide.md\n修改  materials/lines.md'
    engine.live.get(id)!.report({
      kind: 'ask',
      request: {
        kind: 'approval',
        patch: true,
        id: randomUUID(),
        detail: patch,
        title: '允许本次项目修改？',
      },
    })
    await expect(chat(page).locator('.decision pre')).toHaveText(patch)
    await expect(chat(page).getByText(/未展示文件内容/)).toBeVisible()
    await button(chat(page), '拒绝').click()
    await expect(chat(pc).getByText('已拒绝本次操作')).toBeVisible()
    await chat(pc).getByText('查看修改清单').click()
    await expect(chat(pc).locator('.command-record pre').last()).toHaveText(patch)
    engine.ask(id, true)
    await button(chat(page), '手机').click()
    await button(chat(page), '提交回答').click()
    await expect(
      chat(pc)
        .locator('.bubble')
        .filter({ hasText: /^手机$/ }),
    ).toBeVisible()
    engine.complete(
      id,
      '已完成窄屏验证。\n\n' +
        'a'.repeat(140) +
        '\n\n![远程内容](https://example.invalid/ignore)\n[链接](https://example.invalid/ignore)',
    )
    await expect(chat(pc).getByText('已完成窄屏验证。')).toBeVisible()
    await expect(chat(page).locator('.markdown a, .markdown img')).toHaveCount(0)
    expect(engine.controls.map((c) => c.kind)).toEqual(['steer', 'answer', 'answer', 'answer'])
    await fit(page)
    await chat(pc).getByLabel('消息', { exact: true }).fill('再检查一次。')
    await button(chat(pc), '发送').click()
    await expect(button(chat(page), '中止')).toBeVisible()
    await button(chat(page), '中止').click()
    await expect(chat(pc).getByText('已中止', { exact: true })).toBeVisible()
    expect(engine.jobs.length).toBe(2)
    clean()
  } finally {
    await pc.close()
    await h.close()
  }
})

test('主 Bot 计划由用户确认，子会话可介入并追溯，拒绝操作不会阻断其他步骤', async ({ page }) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  const u = h.owner
  try {
    const node = await h.register('开发设备')
    await h.approve(node.id)
    const a = (await u.action(newBot('日历', node.id))).id!
    const b = (await u.action(newBot('备忘', node.id))).id!
    const main = (await u.action(newBot('工作助理', node.id, [node.id], [a, b]))).id!
    await u.action({ type: 'primary', bot: main })
    engine.plan = {
      reply: '分别检查两个项目。',
      steps: [a, b].map((bot, i) => ({
        key: 'work' + i,
        goal: i ? '检查备忘' : '检查日历',
        bot,
        node: '',
        after: [],
        requires: [],
      })),
    }
    const c = (await u.action(newSession(node.id, main, '项目检查'))).id!
    await u.action(send(c, '检查日历及备忘项目。', 'plan'))
    await pair(page, h, true)
    await item(page, '项目检查').click()
    await button(page, '确认并调度').click()
    await expect(button(page, '进入步骤 检查日历')).toBeVisible()
    await expect.poll(() => engine.live.size).toBe(2)
    const scheduled = engine.jobs.find((v) => v.prompt === '检查日历')!
    const other = engine.jobs.find((v) => v.prompt === '检查备忘')!
    engine.ask(scheduled.id)
    engine.complete(other.id, '备忘项目正常')
    await button(page, '进入步骤 检查日历').click()
    await button(page, '拒绝').click()
    await expect(chat(page).getByText('已拒绝本次操作')).toBeVisible()
    engine.complete(scheduled.id, '日历跳过可选操作')
    await button(page, /返回发起会话/).click()
    await expect(chat(page).locator('.markdown').last()).toContainText('备忘项目正常')
    await expect(chat(page).locator('.markdown').last()).toContainText('日历跳过可选操作')
    await fit(page)
  } finally {
    await h.close()
  }
})

test('Server 不可达时保留草稿，节点离线时可以留待办，重连后只执行一次', async ({ page }) => {
  const engine = new Controlled()
  engine.initial = () => ({ kind: 'done', text: '已确认的旧决定' })
  const h = await harness(() => engine)
  const clean = detect(page)
  try {
    const m = await h.register('离线设备')
    await h.approve(m.id)
    const c = (await h.owner.action(newSession(m.id, '', '离线接力'))).id!
    await h.owner.action(send(c, '记录之前的决定'))
    await h.owner.until((v) => v.focus?.phase === 'completed', c)
    await pair(page, h, true)
    await item(page, '离线接力').click()
    const here = chat(page)
    const input = here.getByLabel('消息', { exact: true })
    await expect(here.getByText('已确认的旧决定')).toBeVisible()
    m.close()
    await expect(here.getByText(/执行设备离线/)).toBeVisible()
    await input.fill('等设备上线再处理')
    await h.restart(async () => {
      await expect(here.getByText(/Server 连接中断/)).toBeVisible()
      await expect(button(here, '发送')).toBeDisabled()
      await expect(input).toHaveValue('等设备上线再处理')
    })
    await expect(button(here, '发送')).toBeEnabled({ timeout: 15000 })
    await button(here, '发送').click()
    await expect(here.getByText(/设备离线，任务已暂存/)).toBeVisible()
    expect(engine.jobs.length).toBe(1)
    await fit(page)
    engine.initial = () => ({ kind: 'done', text: '补办完成' })
    await h.register('离线设备')
    await expect(here.getByText('补办完成')).toBeVisible()
    await expect(here.getByText('已确认的旧决定')).toBeVisible()
    expect(engine.jobs.map((j) => j.prompt)).toEqual(['记录之前的决定', '等设备上线再处理'])
    expect((await h.owner.view(c)).focus!.messages).toHaveLength(4)
    clean()
  } finally {
    await h.close()
  }
})

test('两个项目同时等待输入和审批，处理一项后另一项仍在原会话', async ({ page, isMobile }) => {
  const e = new Controlled()
  const h = await harness(() => e)
  const clean = detect(page)
  try {
    const n = await h.register('工作节点')
    await h.approve(n.id)
    const waiting = async (name: string, input: boolean) => {
      const bot = (await h.owner.action(newBot(name, n.id))).id!
      const c = (await h.owner.action(newSession(n.id, bot, name + '待办'))).id!
      const w = (await h.owner.action(send(c, '进入等待状态'))).id!
      await h.owner.until((v) => v.focus?.phase === 'running', c)
      e.ask(w, input)
      const v = await h.owner.until((v) => v.focus?.ask !== undefined, c)
      return { c, w, request: v.focus!.ask!.id }
    }
    const a = await waiting('花园', false)
    const b = await waiting('书单', true)
    await pair(page, h, true)
    await navigate(page, '待处理').click()
    const rows = page.locator('.manage .list-row')
    await expect(rows).toHaveCount(2)
    await expect(rows.filter({ hasText: '花园待办' })).toContainText('等待授权')
    await expect(rows.filter({ hasText: '书单待办' })).toContainText('等待输入')
    await rows.filter({ hasText: '花园待办' }).click()
    await button(chat(page), '拒绝').click()
    await expect(chat(page).getByText('已拒绝本次操作')).toBeVisible()
    await expect(
      h.owner.action({ type: 'answer', run: a.w, requestId: a.request, accept: true }),
    ).rejects.toThrow(/409/)
    if (isMobile) await button(page, '返回会话列表').click()
    await navigate(page, '待处理').click()
    await expect(rows).toHaveCount(1)
    expect((await h.owner.view(b.c)).focus!.ask!.id).toBe(b.request)
    await rows.filter({ hasText: '书单待办' }).click()
    await button(chat(page), '桌面').click()
    await button(chat(page), '提交回答').click()
    await expect(
      chat(page)
        .locator('.bubble')
        .filter({ hasText: /^桌面$/ }),
    ).toBeVisible()
    expect(e.controls).toHaveLength(2)
    await fit(page)
    clean()
  } finally {
    await h.close()
  }
})

test('切换空间读取失败后，配对权限始终绑定屏幕所示的空间', async ({ page }) => {
  const h = await harness(() => new Controlled())
  const clean = detect(page)
  try {
    const other = (await h.owner.action({ type: 'newSpace', name: '个人', strict: false })).id!
    await pair(page, h)
    await page.route('**/api/packet', async (route) => {
      expect(route.request().postData()?.includes(other)).toBe(false)
      if (route.request().method() === 'POST') {
        await route.fulfill({ status: 503, json: { error: '目标空间暂不可用' } })
      } else await route.continue()
    })
    await page.getByLabel('切换空间').selectOption({ label: '个人' })
    await expect(page.getByText('目标空间暂不可用')).toBeVisible()
    await expect(page.locator('.switcher span')).toHaveText('工作')
    await page.unroute('**/api/packet')
    await navigate(page, '设备').click()
    await button(page, '配对浏览器').click()
    await expect(dialog(page)).toContainText('「工作」')
    const request = page.waitForRequest('**/api/packet')
    await button(dialog(page), '生成配对码').click()
    const actual = await request
    expect(actual.postData()?.includes(h.owner.space)).toBe(false)
    await expect(dialog(page).locator('.code-slip')).toBeVisible()
    const invite = await dialog(page).locator('.code-slip strong').innerText()
    const peer = await h.browser().pair(invite.replaceAll(' ', ''))
    expect((await peer.view()).space.name).toBe('工作')
    clean()
  } finally {
    await h.close()
  }
})

test('承载设备离线时其他设备验证版本，恢复后从原记录只补缺失项', async ({ page }) => {
  const engine = new Controlled()
  engine.initial = () => ({ kind: 'done', text: '保留后续讨论' })
  const h = await harness(() => engine)
  const clean = detect(page)
  try {
    const { path, version } = repository(h.root, '合成版本')
    const roots = { garden: path }
    const a = await h.register('主机', { roots })
    const b = await h.register('测试机', { roots })
    await h.approve(a.id)
    await h.approve(b.id)
    const bot = (await h.owner.action(newBot('构建项目', a.id, [a.id, b.id]))).id!
    const c = (await h.owner.action(newSession(b.id, bot, '核对目标版本'))).id!
    a.close()
    await h.owner.until((v) => v.space.machines.some((m) => m.id === a.id && !m.online))
    await pair(page, h)
    await item(page, '核对目标版本').click()
    await button(page, '跨设备版本验证').click()
    await dialog(page).getByLabel('Git 提交版本').fill(version)
    await fit(page)
    await button(dialog(page), '开始验证').click()
    await expect(chat(page).locator('.receipt')).toHaveCount(1)
    await expect(chat(page).locator('.steps')).toContainText('离线')
    await chat(page).locator('.receipt summary').click()
    await expect(chat(page).locator('.receipt dd').first()).toHaveText(version)
    await fit(page)
    await h.register('主机', { roots })
    await expect(chat(page).locator('.steps')).not.toContainText('主机 · 离线')
    await chat(page).getByLabel('消息', { exact: true }).fill('再说一句')
    await button(chat(page), '发送').click()
    await expect(chat(page).getByText('保留后续讨论')).toBeVisible()
    await button(chat(page), '补做此步骤').click()
    await expect(chat(page).locator('.receipt')).toHaveCount(2)
    await expect(chat(page).locator('.steps')).toHaveCount(1)
    await expect(button(chat(page), '补做此步骤')).toHaveCount(0)
    await expect(chat(page).getByText('保留后续讨论')).toBeVisible()
    const runs = (await h.owner.view(c)).space.work
    expect(runs.filter((w) => w.result?.version === version)).toHaveLength(2)
    expect(engine.jobs).toHaveLength(1)
    await fit(page)
    clean()
  } finally {
    await h.close()
  }
})

test('中继只接收密文，关闭直连 API 后仍能发起任务和审批', async ({
  page: fixture,
  browserName,
  isMobile,
}) => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-web-relay-'))
  const connector = generateProofKey('connector')
  const relay = await startRelay({
    dir: tmp.path,
    authority: connector.publicKey,
    port: 0,
    host: '127.0.0.1',
  })
  const config = {
    connector,
    publicKey: relay.publicKey,
    url: 'https://localhost:' + relay.port,
    ca: relay.cert,
  }
  const engine = new Controlled()
  const h = await harness(() => engine, { relay: config })
  const pins = [h.server.cert, relay.cert].map((cert) =>
    createHash('sha256')
      .update(new X509Certificate(cert).publicKey.export({ format: 'der', type: 'spki' }))
      .digest('base64'),
  )
  const pinned =
    browserName === 'chromium'
      ? await chromium.launch({ args: ['--ignore-certificate-errors-spki-list=' + pins.join(',')] })
      : undefined
  try {
    const page = pinned
      ? await pinned.newPage({
          viewport: fixture.viewportSize(),
          isMobile,
          hasTouch: isMobile,
          locale: 'zh-CN',
        })
      : fixture
    const m = await h.register('园艺设备', { relay: config })
    await h.approve(m.id)
    const session = (await h.owner.action(newSession(m.id, '', '兰花记录'))).id!
    const visible: string[] = []
    page.on('websocket', (ws) => {
      if (ws.url() !== config.url.replace(/^https:/, 'wss:') + '/v2/link') visible.push('unexpected')
      const record = ({ payload }: { payload: string | Buffer }) => {
        visible.push(typeof payload === 'string' ? payload : payload.toString('latin1'))
      }
      ws.on('framesent', record)
      ws.on('framereceived', record)
    })
    page.on('request', (request) => {
      if (request.url().startsWith(config.url + '/')) {
        visible.push('unexpected')
      }
    })
    await pair(page, h, true)
    await navigate(page, '设置').click()
    await button(page, '使用中继').click()
    await expect(button(page, '切回直连')).toBeVisible()
    await expect(page.getByText('密文中继 · 已连接')).toBeVisible()
    await fit(page)
    await page.route(h.url + '/api/**', (route) => route.abort())
    if (browserName === 'chromium') {
      await expect(page.getByText(/已缓存应用界面/)).toBeVisible({ timeout: 10000 })
      await page.route(h.url + '/', (route) => route.abort())
      await page.reload()
      await expect(page.getByText('已连接', { exact: true })).toBeVisible()
      const cached = await page.evaluate(async () => {
        const keys = await caches.keys()
        const store = await caches.open(keys.find((n) => n.startsWith('melody-shell-'))!)
        return (await store.keys()).map((r) => new URL(r.url).pathname)
      })
      expect(cached).toEqual(
        expect.arrayContaining([
          '/',
          '/assets/session.wasm',
          '/assets/secure-worker.js',
          '/assets/go.js',
          '/assets/pipe.js',
        ]),
      )
      expect(cached.some((p) => p.startsWith('/api/'))).toBe(false)
    } else await navigate(page, '会话').click()
    await item(page, '兰花记录').click()
    await chat(page).getByLabel('消息', { exact: true }).fill('LANTERN-390')
    await button(chat(page), '发送').click()
    await expect(chat(page).getByText('测试任务执行中')).toBeVisible()
    const run = engine.jobs[0]!.id
    engine.ask(run, false, 'LILAC-120')
    await expect(chat(page).locator('.decision pre')).toHaveText('LILAC-120')
    await button(chat(page), '批准本次').click()
    await expect(chat(page).getByText('已批准本次操作')).toBeVisible()
    engine.complete(run, 'ROSE-809')
    await expect(chat(page).getByText('ROSE-809')).toBeVisible()
    expect((await h.owner.view(session)).focus!.messages.at(-1)!.text).toBe('ROSE-809')
    expect(visible.length).toBeGreaterThan(4)
    expect(
      visible.some((v) =>
        ['unexpected', session, run, 'LANTERN-390', 'LILAC-120', 'ROSE-809'].some((t) => v.includes(t)),
      ),
    ).toBe(false)
    expect(engine.controls).toHaveLength(1)
    const phone = (await h.owner.view()).clients.find((c) => c.name === '随身端')!
    await h.owner.action({ type: 'revokeClient', client: phone.id })
    await expect(page.getByText(/已隐藏工作内容/)).toBeVisible()
    await expect(chat(page)).toHaveCount(0)
    await page.unroute(h.url + '/api/**')
    await button(page, '切回本机直连').click()
    await expect(page.getByLabel('配对码')).toBeVisible()
  } finally {
    await pinned?.close()
    await h.close()
    await relay.close()
  }
})

test('与协调端同主机的其他端口不能作为浏览器中继', async ({ page }) => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-same-host-'))
  const connector = generateProofKey('connector')
  const relay = await startRelay({
    dir: tmp.path,
    authority: connector.publicKey,
    port: 0,
    host: '127.0.0.1',
  })
  const config = {
    connector,
    publicKey: relay.publicKey,
    url: 'https://127.0.0.1:' + relay.port,
    ca: relay.cert,
  }
  const h = await harness(() => new Controlled(), { relay: config })
  try {
    let requests = 0
    page.on('request', (request) => {
      if (request.url().startsWith(config.url + '/')) requests++
    })
    page.on('websocket', () => requests++)
    await pair(page, h)
    await navigate(page, '设置').click()
    await expect(page.getByText(/仅更换端口无法隔离/)).toBeVisible()
    await expect(button(page, '使用中继')).toHaveCount(0)
    await test.step('刷新后拒绝保存的同主机中继地址', async () => {
      await page.evaluate(() => localStorage.setItem('melody-transport', 'relay'))
      await page.reload()
      await expect(page.getByText(/中继须使用与可信协调端不同的主机名/)).toBeVisible()
    })
    await test.step('恢复直连且未向同一主机的中继发送请求', async () => {
      await button(page, '切回本机直连').click()
      await expect(page.getByText('已连接', { exact: true })).toBeVisible()
      expect(requests).toBe(0)
    })
  } finally {
    await test.step('停止协调端', () => h.close())
    await test.step('停止中继', () => relay.close())
  }
})

test('恢复后保留只读历史，重新授权 Bot 才能在新设备继续', async ({ page, isMobile }) => {
  using tmp = mkdtempDisposableSync(join(tmpdir(), 'melody-web-restore-'))
  const state = join(tmp.path, 'original')
  const copy = join(tmp.path, 'restored')
  const archive = join(tmp.path, 'backup', 'history.jwe')
  const key = join(tmp.path, 'keys', 'recovery.key')
  mkdirSync(join(tmp.path, 'backup'))
  mkdirSync(join(tmp.path, 'keys'))
  const old = new Controlled()
  const origin = await harness(() => old, { state })
  try {
    const m = await origin.register('原设备')
    await origin.approve(m.id)
    const u = origin.owner
    const bot = (await u.action({ ...newBot('花园项目', m.id), memory: '保留金盏菊' })).id!
    await u.action({ type: 'primary', bot })
    const c = (await u.action(newSession(m.id, bot, '早期工作'))).id!
    const work = (await u.action(send(c, '早期的要求'))).id!
    await u.until((v) => v.focus?.phase === 'running', c)
    old.ask(work, false, '合成的待批操作')
    await u.until((v) => !!v.focus?.ask, c)
  } finally {
    await origin.close()
  }
  await backup(state, archive, key)
  await restore(copy, archive, key)
  const engine = new Controlled()
  engine.initial = () => ({ kind: 'done', text: '新的工作已完成' })
  const h = await harness(() => engine, { state: copy })
  try {
    const m = await h.register('新设备')
    await h.approve(m.id)
    await pair(page, h)
    const side = page.locator('.side')
    await expect(button(side, /为 花园项目 新建会话/)).toHaveCount(0)
    await button(side, '已结束会话').click()
    await item(page, '早期工作').click()
    await expect(chat(page).getByText('早期的要求')).toBeVisible()
    await expect(chat(page).getByText(/离线恢复的历史，仅供查阅/)).toBeVisible()
    await expect(button(chat(page), /批准本次|中止|恢复会话|更新历史|核对原记录/)).toHaveCount(0)
    await expect(chat(page).getByLabel('消息', { exact: true })).toHaveCount(0)
    await fit(page)
    if (isMobile) await button(page, '返回会话列表').click()
    await button(side, '返回活跃会话').click()
    await button(side, /花园项目.*待重新授权/).click()
    await expect(dialog(page).getByLabel('已确认的决定')).toHaveValue('保留金盏菊')
    await expect(button(dialog(page), '保存')).toBeDisabled()
    await dialog(page)
      .getByRole('combobox', { name: '承载设备', exact: true })
      .selectOption({ value: m.id })
    await button(dialog(page), '保存').click()
    await expect(dialog(page)).toHaveCount(0)
    expect(engine.jobs).toHaveLength(0)
    await button(side, /花园项目.*主 Bot/).click()
    await chat(page).getByLabel('工作方式').selectOption('chat')
    await chat(page).getByLabel('消息', { exact: true }).fill('只处理新要求')
    await button(chat(page), '发送').click()
    await expect(chat(page).getByText('新的工作已完成')).toBeVisible()
    expect(engine.jobs).toHaveLength(1)
    expect(engine.jobs[0]?.memory).toBe('保留金盏菊')
    expect(engine.jobs[0]?.prompt).toBe('只处理新要求')
    expect(old.controls).toHaveLength(0)
  } finally {
    await h.close()
  }
})

test('设备签名只读导入与更新同一桌面历史，撤权后不再发起读取', async ({ page }) => {
  const external = randomUUID()
  const history = [{ role: 'assistant' as const, text: '早期样本已归档' }]
  const runtime = new Controlled()
  runtime.initial = (job) =>
    job.external
      ? { kind: 'done', text: '已更新', history }
      : {
          kind: 'done',
          text: '请选择',
          desktop: [{ id: external, title: '本机样本', updated: 1, active: false }],
        }
  const h = await harness(() => runtime, { native: true })
  try {
    const m = await h.register('样本终端')
    await h.approve(m.id, false, true)
    await pair(page, h)
    await button(page.locator('.side'), '新建会话').click()
    await button(dialog(page), '原生历史').click()
    await button(dialog(page), '查看可用历史').click()
    await button(chat(page), /本机样本/).click()
    await expect(chat(page).getByText('早期样本已归档')).toBeVisible()
    await expect(chat(page).getByText(/原生历史只读/)).toBeVisible()
    await expect(chat(page).getByLabel('消息', { exact: true })).toHaveCount(0)
    const entry = (await h.owner.view()).space.sessions.find((c) => c.imported)!
    history.push({ role: 'assistant', text: '新增的样本决定' })
    await button(chat(page), '更新历史').click()
    await expect(chat(page).getByText('新增的样本决定')).toBeVisible()
    await expect(chat(page).getByText('早期样本已归档')).toHaveCount(1)
    await fit(page)
    await h.approve(m.id, false, false)
    await expect(button(chat(page), '更新历史')).toHaveCount(0)
    expect(runtime.jobs.map((job) => job.mode)).toEqual(['history', 'history', 'history'])
    expect(runtime.jobs.every((job) => job.session === entry.id)).toBe(true)
    const done = await h.owner.view(entry.id)
    expect(done.focus?.imported).toBe('readonly')
    expect(JSON.stringify(done).includes(external)).toBe(false)
  } finally {
    await h.close()
  }
})
test('核对独立指纹后才发送配对材料，首次输错可安全更正', async ({ page }) => {
  const h = await harness(() => new Controlled())
  const clean = detect(page)
  try {
    const invite = h.server.issue('owner')
    let submitted = 0
    let visible = false
    page.on('request', (r) => {
      if (r.url() === h.url + '/api/pair') submitted++
      if (r.url().startsWith(h.url + '/api/')) visible ||= (r.postData() ?? '').includes(invite.code)
    })
    await page.goto(h.url)
    const field = page.getByLabel('协调端指纹')
    await field.fill((invite.pin[0] === 'B' ? 'C' : 'B') + invite.pin.slice(1))
    await page.getByLabel('设备名称').fill('样例浏览器')
    await page.getByLabel('配对码').fill(invite.code)
    await button(page, '配对并进入').click()
    await expect(page.getByText(/协调端身份不匹配/)).toBeVisible()
    await fit(page)
    expect(submitted).toBe(0)
    await field.fill(invite.pin.toLowerCase().replaceAll('-', ''))
    expect(
      await field.evaluate(
        (el) => el.scrollHeight <= el.clientHeight + 1 && el.scrollWidth <= el.clientWidth + 1,
      ),
    ).toBe(true)
    await button(page, '配对并进入').click()
    await expect(page.getByText('已连接', { exact: true })).toBeVisible()
    expect(submitted).toBe(1)
    expect(visible).toBe(false)
    await navigate(page, '设置').click()
    await page.getByText('核对连接身份').click()
    expect((await page.locator('.trust-details code').first().textContent()) === invite.pin).toBe(true)
    await fit(page)
    clean()
  } finally {
    await h.close()
  }
})

test('网页丢失任务回执并重新打开后能核对原操作，不重发且区分执行端结果', async ({ page }) => {
  const engine = new Controlled()
  const h = await harness(() => engine)
  try {
    const m = await h.register('桔梗')
    await h.approve(m.id)
    const sid = (await h.owner.action(newSession(m.id, '', '收据测试'))).id!
    await pair(page, h, true)
    await item(page, '收据测试').click()
    await chat(page).getByLabel('消息', { exact: true }).fill('ORIGINAL-419')
    let lost = false
    await page.route('**/api/packet', async (route) => {
      const response = await route.fetch()
      if (!lost && response.ok()) {
        lost = true
        return route.abort('failed')
      }
      return route.fulfill({ response })
    })
    await button(chat(page), '发送').click()
    await expect(button(page, '核对原操作')).toBeVisible()
    await h.owner.until((v) => v.focus?.phase === 'running', sid)
    await page.unroute('**/api/packet')
    await page.evaluate(() => {
      const key = Object.keys(sessionStorage).find((name) => name.startsWith('melody-pending/'))!
      const known = JSON.parse(sessionStorage.getItem(key)!)
      sessionStorage.setItem(key, JSON.stringify([...known, crypto.randomUUID()]))
    })
    await page.reload()
    await expect(button(page, '核对原操作')).toBeVisible()
    await fit(page)
    expect(await page.evaluate(() => JSON.stringify(sessionStorage).includes('ORIGINAL-419'))).toBe(
      false,
    )
    await button(page, '核对原操作').click()
    await expect(page.getByText('协调端已接收。执行结果请查看原会话中的设备回执。')).toBeVisible()
    await button(page, '已核对').click()
    await button(page, '核对原操作').click()
    await expect(page.getByText(/暂未查到接收记录/)).toBeVisible()
    await expect(button(page, '已核对')).toHaveCount(0)
    await button(page, '已在原设备核对').click()
    await expect(button(page, '核对原操作')).toHaveCount(0)
    await item(page, '收据测试').click()
    await expect(chat(page).getByText('执行端已接收，等待最终回执')).toBeVisible()
    engine.complete(engine.jobs[0]!.id, '完成一次')
    await expect(chat(page).getByText('执行端回执已核验')).toBeVisible()
    await expect(chat(page).getByText('完成一次')).toBeVisible()
    expect(engine.jobs).toHaveLength(1)
    expect(lost).toBe(true)
  } finally {
    await h.close()
  }
})

test('同地址同 HTTPS 证书下替换中继身份，浏览器在发出通道数据前告警且能切回直连', async ({
  page: fixture,
  browserName,
  isMobile,
}) => {
  using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-rotate-'))
  const connector = generateProofKey('connector')
  const base = { host: '127.0.0.1', authority: connector.publicKey }
  const relay = await startRelay({ ...base, dir: temp.path, port: 0 })
  const config = {
    connector,
    publicKey: relay.publicKey,
    url: 'https://localhost:' + relay.port,
    ca: relay.cert,
  }
  const engine = new Controlled()
  const h = await harness(() => engine, { relay: config })
  const pins = [h.server.cert, relay.cert].map((cert) =>
    createHash('sha256')
      .update(new X509Certificate(cert).publicKey.export({ format: 'der', type: 'spki' }))
      .digest('base64'),
  )
  const pinned =
    browserName === 'chromium'
      ? await chromium.launch({ args: ['--ignore-certificate-errors-spki-list=' + pins.join(',')] })
      : undefined
  let current: typeof relay | undefined = relay
  try {
    const page = pinned
      ? await pinned.newPage({
          viewport: fixture.viewportSize(),
          isMobile,
          hasTouch: isMobile,
          locale: 'zh-CN',
        })
      : fixture
    await pair(page, h, true)
    await navigate(page, '设置').click()
    await h.owner.until((v) => v.security?.relay === 'verified')
    await relay.close()
    current = undefined
    current = await startRelay({
      ...base,
      port: relay.port,
      dir: join(temp.path, 'other'),
      cert: relay.certFile,
      key: join(temp.path, 'server.key'),
    })
    expect(current.fingerprint === relay.fingerprint && current.publicKey !== relay.publicKey).toBe(true)
    await expect(page.locator('.security-note')).toContainText('协调端发现中继身份异常', {
      timeout: 15000,
    })
    let attempts = 0
    let invalid = false
    page.on('websocket', (ws) => {
      if (ws.url() !== config.url.replace('https:', 'wss:') + '/v2/link') invalid = true
      ws.on('framesent', ({ payload }) => {
        if (typeof payload !== 'string') {
          invalid = true
          return
        }
        const hello = JSON.parse(payload)
        if (
          hello.role !== 'browser' ||
          hello.version !== 2 ||
          Object.keys(hello).sort().join(',') !== 'random,role,version'
        )
          invalid = true
        attempts++
      })
    })
    await button(page, '使用中继').click()
    await expect(page.locator('.security-note')).toContainText('中继身份核验失败', { timeout: 12000 })
    await fit(page)
    await button(page, '切回本机直连').click()
    await expect(page.getByText('本机直连 · 已连接')).toBeVisible()
    await expect(page.locator('.security-note')).toContainText('协调端发现中继身份异常')
    expect(current.connected()).toBe(false)
    expect(attempts).toBeGreaterThan(0)
    expect(invalid).toBe(false)
    expect(engine.jobs).toHaveLength(0)
  } finally {
    await pinned?.close()
    await h.close()
    await current?.close()
  }
})
