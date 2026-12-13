import { homedir, hostname } from 'node:os'
import { Failure } from './errors.js'

const secret =
  /(?:-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)|(?:gh[pousr]_|github_pat_|sk-(?:proj-)?|xox[baprs]-)[\w-]{12,}|\b(?:AKIA|ASIA)[A-Z\d]{16}\b|\beyJ[\w-]+\.[\w-]{8,}\.[\w-]{8,}|(?:bearer|basic)\s+[\w+./=-]{8,}|(?:api[_-]?key|password|passwd|access[_-]?token|token|secret|cookie|authorization)(?:\\?["'])?\s*[:=]\s*(?:\\?["'])?[^\s"';&,\\]{4,}|(?:https?|wss?):\/\/[^\s/]+:[^\s/]+@)/gi
const systemPaths = /(?:[a-z]:[\\/]+users[\\/]+|\/(?:home|Users)\/)[^/\s\\]+/gi
const privateIPv4 = /\b(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b/g
const localMail =
  /[a-z\d._%+-]+@(?![\w.-]+\.invalid\b|(?:[\w.-]+\.)?example\.(?:com|net|org)\b)[\w.-]+\.[a-z]{2,}\b/gi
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
