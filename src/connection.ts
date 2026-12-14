import { X509Certificate } from 'node:crypto'
import { isIP } from 'node:net'
import { z } from 'zod'
import { requireThat } from './errors.js'
import { origin } from './relay/wire.js'
import { relayProfile } from './security/admission.js'
import { trustCertificate } from './security/certificate.js'
import { devicePublicKey } from './security/verify.js'

export const strategy = z.enum(['auto', 'direct', 'relay'])
export type Strategy = z.infer<typeof strategy>
const certificate = z
  .string()
  .regex(/^[\w-]+$/)
  .max(16000)
const direct = z.strictObject({ url: z.string(), certificate })
const settings = z.strictObject({
  version: z.literal(1),
  direct: direct.optional(),
  relay: relayProfile,
  relayCertificate: certificate.optional(),
  tunnelCertificate: certificate,
})

export function certifiedAddress(value: string, pem: Buffer | string, local: boolean) {
  const url = origin(value)
  const host = new URL(url).hostname.replace(/^\[|\]$/g, '')
  const cert = new X509Certificate(pem)
  const ipv4 =
    /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)/
  if (local)
    requireThat(
      host === 'localhost' ||
        (isIP(host) === 4 && ipv4.test(host)) ||
        (isIP(host) === 6 && (host === '::1' || /^f[cd]/i.test(host))),
      '直连入口应使用受信的私网 IP 地址',
    )
  requireThat(
    (isIP(host) ? cert.checkIP(host) : cert.checkHost(host)) &&
      cert.validFromDate.getTime() <= Date.now() &&
      cert.validToDate.getTime() > Date.now(),
    '证书未覆盖接入地址或不在有效期',
  )
  return { url, certificate: cert.raw.toString('base64url') }
}

export type Direct = z.infer<typeof direct>
export function managerProfile(raw: unknown) {
  const data = settings.parse(raw)
  trustCertificate(data.tunnelCertificate)
  devicePublicKey(data.relay.publicKey)
  const toPem = (url: string, value: string, local: boolean) => {
    const pem = new X509Certificate(Buffer.from(value, 'base64url')).toString()
    const checked = certifiedAddress(url, pem, local)
    requireThat(checked.url === url && checked.certificate === value, '连接配置不匹配')
    return Buffer.from(pem)
  }
  const url = data.direct?.url
  requireThat(url !== data.relay.url && origin(data.relay.url) === data.relay.url, '接入地址不正确')
  return {
    url,
    ca: data.direct && toPem(data.direct.url, data.direct.certificate, true),
    relay: {
      ...data.relay,
      ca: data.relayCertificate ? toPem(data.relay.url, data.relayCertificate, false) : undefined,
    },
    tunnelCertificate: data.tunnelCertificate,
  }
}
