import { homedir, hostname } from 'node:os'
import { Failure } from './errors.js'
import type { Update } from './model.js'

const secret =
  /(?:-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)|(?:gh[pousr]_|github_pat_|sk-(?:proj-)?|xox[baprs]-)[\w-]{12,}|\b(?:AKIA|ASIA)[A-Z\d]{16}\b|\beyJ[\w-]+\.[\w-]{8,}\.[\w-]{8,}|(?:bearer|basic)\s+[\w+./=-]{8,}|(?:api[_-]?key|password|passwd|access[_-]?token|token|secret|cookie|authorization)(?:\\?["'])?\s*[:=]\s*(?:\\?["'])?[^\s"';&,\\]{4,}|(?:https?|wss?):\/\/[^\s/]+:[^\s/]+@)/gi
const systemPaths = /(?:[a-z]:[\\/]+users[\\/]+|\/(?:home|Users)\/)[^/\s\\]+/gi
const privateIPv4 = /\b(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b/g
const localMail =
  /(?<![a-z\d._%+-])[a-z\d._%+-]+@(?![\w.-]+\.invalid\b|(?:[\w.-]+\.)?example\.(?:com|net|org)\b)[\w.-]+\.[a-z]{2,}\b/gi
const hardware = /\b(?:[\da-f]{2}:){5}[\da-f]{2}\b/gi
const machine = hostname()
const namePattern =
  machine.length >= 5 ? new RegExp(machine.replace(/[.*+?^$()|[\]\\]/g, '\\$&'), 'gi') : null

export function redact(input: string) {
  const scrubbed = input
    .replace(secret, '[凭据已隐藏]')
    .replace(systemPaths, '~')
    .replace(privateIPv4, '[内网地址]')
    .replace(localMail, '[邮箱]')
    .replace(hardware, '[设备地址]')
  return (namePattern ? scrubbed.replace(namePattern, '[本机]') : scrubbed).replaceAll(homedir(), '~')
}

export function requireSafe(input: string) {
  if (redact(input) !== input) throw new Failure('内容可能含本机信息或凭据，请先移除或脱敏')
}

export function sanitized(event: Update): Update {
  if (event.kind === 'operation') return event
  if (event.kind === 'confirmed')
    return { ...event, error: event.error ? redact(event.error) : undefined }
  if (event.kind === 'ask') {
    const q = event.request
    if (
      q.kind === 'dispatch' ||
      (q.kind === 'approval' &&
        (!q.detail.trim() ||
          redact(q.detail) !== q.detail ||
          (q.folder && redact(q.folder) !== q.folder)))
    ) {
      return { kind: 'unknown', text: '无法安全展示审批内容，请在执行设备核实' }
    }
    return {
      kind: 'ask',
      request: {
        ...q,
        title: redact(q.title),
        detail: redact(q.detail),
        reason: q.reason ? redact(q.reason) : undefined,
        questions: q.questions?.map((v) => ({
          ...v,
          label: redact(v.label),
          options: v.options.map(redact),
        })),
      },
    }
  }
  if (event.kind === 'done') {
    if (event.plan) {
      const raw = JSON.stringify(event.plan)
      if (redact(raw) !== raw) return { kind: 'failed', text: '调度计划包含敏感信息，已停止' }
    }
    return {
      ...event,
      text: redact(event.text),
      desktop: event.desktop?.map((d) => ({ ...d, title: redact(d.title) })),
      history: event.history?.map((line) => ({ ...line, text: redact(line.text) })),
    }
  }
  return { ...event, text: redact(event.text) }
}
