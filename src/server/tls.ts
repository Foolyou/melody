import { X509Certificate } from 'node:crypto'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { isIP } from 'node:net'
import { generate } from 'selfsigned'
import { ensureDir } from '../storage.js'

export async function tlsFiles(
  dir: string,
  customCert?: string,
  customKey?: string,
  host = '127.0.0.1',
) {
  ensureDir(dir)
  const certFile = customCert ?? join(dir, 'server.crt')
  const keyFile = customKey ?? join(dir, 'server.key')
  if (!customCert && !customKey && !existsSync(certFile) && !existsSync(keyFile)) {
    const hosts = host === '0.0.0.0' || host === '::' ? [] : [host]
    const generated = await generate([{ name: 'commonName', value: 'Melody' }], {
      algorithm: 'sha256',
      keySize: 2048,
      notAfterDate: new Date(Date.now() + 360 * 86400000),
      extensions: [
        { name: 'basicConstraints', cA: false, critical: true },
        { name: 'keyUsage', digitalSignature: true, keyEncipherment: true },
        { name: 'extKeyUsage', serverAuth: true },
        {
          name: 'subjectAltName',
          altNames: [
            ...[...new Set(['localhost', '127.0.0.1', ...hosts])].map((value) =>
              isIP(value) ? { type: 7 as const, ip: value } : { type: 2 as const, value },
            ),
          ],
        },
      ],
    })
    writeFileSync(keyFile, generated.private, { mode: 0o600, flag: 'wx' })
    writeFileSync(certFile, generated.cert, { mode: 0o644, flag: 'wx' })
  }
  const cert = readFileSync(certFile)
  const key = readFileSync(keyFile)
  const fingerprint = new X509Certificate(cert).fingerprint256
  return { cert, key, fingerprint, certFile }
}
