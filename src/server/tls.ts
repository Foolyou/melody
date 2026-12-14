import { createPrivateKey, X509Certificate } from 'node:crypto'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { isIP } from 'node:net'
import { generate } from 'selfsigned'
import { requireThat } from '../errors.js'
import { ensureDir, hash } from '../storage.js'
import { protectManagedKey, writePrivate } from '../private-files.js'

export async function tlsFiles(
  dir: string,
  customCert?: string,
  customKey?: string,
  host = '127.0.0.1',
) {
  ensureDir(dir)
  requireThat(!!customCert === !!customKey, '证书和私钥文件需同时提供')
  let certFile = customCert ?? join(dir, 'server.crt')
  let keyFile = customKey ?? join(dir, 'server.key')
  const address = host === '0.0.0.0' ? '127.0.0.1' : host === '::' ? '::1' : host
  if (!customCert) {
    const checked = new Set<string>()
    while (existsSync(certFile)) {
      requireThat(!checked.has(certFile), '请核对已保存的证书和系统时间')
      checked.add(certFile)
      const previous = new X509Certificate(readFileSync(certFile))
      const matches = isIP(address) ? previous.checkIP(address) : previous.checkHost(address)
      if (matches && previous.validToDate.getTime() > Date.now()) break
      const name = 'server-' + hash(address + previous.fingerprint256).slice(0, 16)
      certFile = join(dir, name + '.crt')
      keyFile = join(dir, name + '.key')
    }
  }
  const managed = !customCert && !customKey
  const create = managed && !existsSync(certFile) && !existsSync(keyFile)
  if (create) {
    const generated = await generate([{ name: 'commonName', value: 'Melody' }], {
      algorithm: 'sha384',
      keyType: 'ec',
      curve: 'P-384',
      notAfterDate: new Date(Date.now() + 360 * 86400000),
      extensions: [
        { name: 'basicConstraints', cA: false, critical: true },
        { name: 'keyUsage', digitalSignature: true },
        { name: 'extKeyUsage', serverAuth: true },
        {
          name: 'subjectAltName',
          altNames: [
            ...[...new Set(['localhost', '127.0.0.1', '::1', address])].map((value) =>
              isIP(value) ? { type: 7 as const, ip: value } : { type: 2 as const, value },
            ),
          ],
        },
      ],
    })
    writePrivate(keyFile, generated.private)
    writeFileSync(certFile, generated.cert, { mode: 0o644, flag: 'wx' })
  }
  const cert = readFileSync(certFile)
  const key = readFileSync(keyFile)
  const certificate = new X509Certificate(cert)
  requireThat(
    certificate.validFromDate.getTime() <= Date.now() && certificate.validToDate.getTime() > Date.now(),
    '证书不在有效期，请核对证书和系统时间',
  )
  requireThat(certificate.checkPrivateKey(createPrivateKey(key)), '证书和私钥不匹配')
  if (managed && !create) protectManagedKey(keyFile)
  const fingerprint = certificate.fingerprint256
  return { cert, key, fingerprint, certFile }
}
