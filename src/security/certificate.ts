import { X509Certificate, createPrivateKey } from 'node:crypto'
import { generate } from 'selfsigned'
import type { Vault } from '../storage.js'
import { requireThat } from '../errors.js'

export const tunnelName = 'tunnel.melody.invalid'
export async function tunnelKeys(db: Vault) {
  const label = 'transport:tls:v2'
  let config = db.get<{ cert: string; key: string }>(label)
  if (!config) {
    const pair = await generate([{ name: 'commonName', value: tunnelName }], {
      keyType: 'ec',
      curve: 'P-384',
      algorithm: 'sha384',
      notAfterDate: new Date(Date.now() + 5 * 365 * 86400_000),
      extensions: [
        { name: 'basicConstraints', cA: false, critical: true },
        { name: 'keyUsage', digitalSignature: true },
        { name: 'extKeyUsage', serverAuth: true },
        { name: 'subjectAltName', altNames: [{ type: 2, value: tunnelName }] },
      ],
    })
    config = { cert: pair.cert, key: pair.private }
    db.put(label, config)
  }
  const cert = new X509Certificate(config.cert)
  requireThat(
    cert.checkHost(tunnelName) &&
      cert.checkPrivateKey(createPrivateKey(config.key)) &&
      cert.validToDate.getTime() > Date.now() &&
      cert.validFromDate.getTime() <= Date.now(),
    '内部通道证书已到期或无效，请核对时间与存储',
  )
  return { ...config, certificate: cert.raw.toString('base64url') }
}
export function trustCertificate(encoded: string) {
  const cert = new X509Certificate(Buffer.from(encoded, 'base64url'))
  requireThat(
    cert.raw.toString('base64url') === encoded && cert.checkHost(tunnelName),
    '内部通道证书不匹配',
  )
  return cert
}
