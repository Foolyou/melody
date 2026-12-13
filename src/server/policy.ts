import { capabilities, isReady, unconfirmed } from '../model.js'
import type { Bot, Machine, Space, Work, Catalog } from '../model.js'
import { known, requireThat } from '../errors.js'

export const machine = (s: Space, key: string) => known(s.machines, (n) => n.id === key)
export const botById = (s: Space, key: string) => known(s.bots, (b) => b.id === key)
export const sessionById = (s: Space, key: string) => known(s.sessions, (c) => c.id === key)
export const workById = (s: Space, key: string) => known(s.work, (w) => w.id === key)

export function within(bot: Bot | undefined, node: string) {
  return !bot || bot.nodes.includes(node)
}

export function allowedNodes(s: Space, bot?: Bot) {
  return s.machines.filter((n) => isReady(n) && within(bot, n.id)).map((n) => n.id)
}

export function eligible(
  s: Space,
  m: Machine,
  w: Pick<Work, 'mode' | 'capability' | 'project' | 'allowed' | 'bot'>,
  online = true,
  returning = false,
) {
  if (!isReady(m) || !w.allowed.includes(m.id)) return '执行设备未获授权'
  if (w.bot) {
    const bot = s.bots.find((b) => b.id === w.bot)
    if (!bot || !within(bot, m.id) || bot.project !== w.project) return '项目授权已变更'
    const host = machine(s, bot.host)
    if (!isReady(host)) return '承载设备未获授权'
    if (!returning && w.mode !== 'check' && host.id !== m.id && !host.online)
      return 'Bot 承载设备离线，未迁移项目'
  }
  if (!m.info.projects.includes(w.project)) return '设备未提供该项目目录'
  if (s.strict) return '此环境无法证明严格隔离，已停止分配'
  if (w.mode === 'history') {
    if (!m.info.native || !m.allowNative) return '未允许访问原生历史'
  } else if (w.mode !== 'check' && !m.allowModel) return '未授权向模型发送数据'
  if (returning) return ''
  if (online && !m.online) return '设备离线'
  if (m.busy) return '设备暂时占用'
  if (w.mode !== 'check' && m.info.runtime !== 'ready') {
    return { unknown: 'Codex 状态未知', signedOut: 'Codex 需登录', missing: '未安装 Codex' }[
      m.info.runtime
    ]
  }
  const has = new Set(capabilities(m).map((t) => t.toLowerCase()))
  const missing = w.capability.filter((t) => !has.has(t.toLowerCase()))
  const unknown = unconfirmed(m).map((x) => x.toLowerCase())
  const pending = missing.filter((t) => unknown.includes(t.toLowerCase()))
  if (pending.length) return '能力状态未确认 · ' + pending.join('、')
  return missing.length ? '缺少条件 · ' + missing.join('、') : ''
}

export function catalog(s: Space, w: Work): Catalog {
  const bot = botById(s, w.bot)
  const bots = s.bots.filter((b) => b.id === bot.id || bot.partners.includes(b.id))
  const nodes = s.machines.filter(
    (n) =>
      isReady(n) &&
      n.allowModel &&
      w.allowed.includes(n.id) &&
      within(bot, n.id) &&
      (!w.selected || n.id === w.selected),
  )
  const peers = bots.filter((b) =>
    nodes.some((n) => within(b, n.id) && n.info.projects.includes(b.project)),
  )
  return {
    bots: peers.map((b) => ({ id: b.id, name: b.name, project: b.project })),
    nodes: nodes
      .map((n) => ({
        id: n.id,
        name: n.name,
        features: capabilities(n),
        projects: n.info.projects.filter((p) => peers.some((b) => b.project === p && within(b, n.id))),
      }))
      .filter((n) => n.projects.length),
    activity: s.sessions
      .filter(
        (c) =>
          !c.closed &&
          peers.some((b) => b.id === c.bot && within(b, c.node)) &&
          nodes.some((n) => n.id === c.node),
      )
      .slice(-30)
      .map(({ name, phase, bot }) => ({ name, phase, bot })),
  }
}

export function checkGrants(s: Space, w: Work, online = true, returning = false) {
  if (!w.node) return '未选择可用设备'
  const m = machine(s, w.node)
  const scope = w.parent || w.scope
  if (scope) {
    const parent = workById(s, scope)
    const from = parent.bot ? botById(s, parent.bot) : undefined
    if (!parent.allowed.includes(m.id) || !within(from, m.id)) return '超出发起方授权'
    if (from && !isReady(machine(s, from.host))) return '原发起方已被撤销'
    if (parent.selected && parent.selected !== m.id) return '超出指定设备范围'
    if (from && w.bot !== from.id && !from.partners.includes(w.bot)) return '未授权委派给项目 Bot'
  }
  return eligible(s, m, w, online, returning)
}

export function checkBot(s: Space, b: Bot) {
  const host = machine(s, b.host)
  requireThat(isReady(host) && host.info.projects.includes(b.project), '承载设备没有获准的项目目录')
  requireThat(
    b.nodes.includes(b.host) && b.nodes.every((n) => isReady(machine(s, n))),
    '请选择项目获准使用的设备',
  )
  requireThat(
    b.partners.every((value) => value !== b.id && s.bots.some((other) => other.id === value)),
    '协作对象不可用',
  )
  requireThat(!b.preferred || b.nodes.includes(b.preferred), '常用设备不在授权范围内')
  requireThat(!s.bots.some((other) => other.name === b.name && other.id !== b.id), '已有同名 Bot')
}
