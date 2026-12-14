import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import {
  chmodSync,
  statSync,
  linkSync,
  mkdtempDisposableSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { randomBytes } from 'node:crypto'
import { prepareState, protectManagedKey, writePrivate } from '../src/private-files.js'
import { newKey, readKey, Vault } from '../src/storage.js'
import { tlsFiles } from '../src/server/tls.js'

if (process.platform === 'win32') {
  const inspect = (path: string, command: string) => {
    const sys = process.env.SystemRoot!
    return execFileSync(
      join(sys, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe'),
      [
        '-NoProfile',
        '-NonInteractive',
        '-Command',
        `$ErrorActionPreference='Stop'
   $item=Get-Item -LiteralPath $env:FIXTURE
   $policy=$item.GetAccessControl()
   $user=[Security.Principal.WindowsIdentity]::GetCurrent().User
   $sample=[Security.Principal.SecurityIdentifier]::new('S-1-0-0')
   ` + command,
      ],
      {
        encoding: 'utf8',
        windowsHide: true,
        env: { windir: sys, SystemRoot: sys, FIXTURE: path },
        timeout: 14000,
      },
    ).trim()
  }
  const acl = (path: string) => inspect(path, '$policy.Sddl')
  const check = (path: string) =>
    assert.equal(
      inspect(
        path,
        `
  $rules=$policy.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])
  $other=@($rules | Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -notin @($user.Value,'S-1-5-18','S-1-5-32-544') })
  $self=@($rules | Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -eq $user.Value })
  $policy.AreAccessRulesProtected -and $other.Count -eq 0 -and $self.Count -gt 0
 `,
      ),
      'True',
    )

  test('Windows 首次写入就限制状态和密钥的访问，不修改上级权限或覆盖文件', async () => {
    using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-private-'))
    const root = join(temp.path, '样本 [state]')
    const original = acl(temp.path)
    prepareState(root)
    for (const role of ['.', 'server', 'manager', 'keys']) check(join(root, role))
    const dir = join(root, 'server')
    await tlsFiles(dir)
    check(join(dir, 'server.key'))
    const destination = join(temp.path, '独立 [key].bin')
    const expected = newKey(destination, 'recovery')
    check(destination)
    assert.throws(() => writePrivate(destination, randomBytes(32)), /私有权限/)
    assert.ok(readKey(destination, 'recovery').equals(expected))
    const existing = join(temp.path, 'server')
    mkdirSync(existing)
    const prior = acl(existing)
    prepareState(temp.path, 'server')
    check(join(temp.path, 'keys'))
    assert.ok(acl(existing) === prior, '已存在的目录权限发生了变化')
    assert.ok(acl(temp.path) === original, '上级目录的权限发生了变化')
  })

  test('Windows 核对应用数据之后才收紧对应的旧密钥权限', async () => {
    using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-existing-'))
    const dir = join(temp.path, 'server')
    const managed = join(temp.path, 'keys', 'server.key')
    const external = join(temp.path, 'external')
    const db = new Vault(dir, external)
    db.close()
    mkdirSync(join(temp.path, 'keys'))
    writeFileSync(managed, randomBytes(32))
    const original = acl(managed)
    assert.throws(() => new Vault(dir), /密钥或密文/)
    assert.ok(acl(managed) === original, '未匹配存储密钥的权限发生了变化')
    writeFileSync(managed, readFileSync(external))
    new Vault(dir).close()
    check(managed)
    const a = await tlsFiles(join(temp.path, 'first'))
    const b = await tlsFiles(join(temp.path, 'second'))
    const tls = join(dir, 'server.key')
    writeFileSync(join(dir, 'server.crt'), a.cert)
    writeFileSync(tls, b.key)
    const before = acl(tls)
    await assert.rejects(tlsFiles(dir), /不匹配/)
    assert.ok(acl(tls) === before, '未匹配证书的密钥权限发生了变化')
    writeFileSync(tls, a.key)
    await tlsFiles(dir)
    check(tls)
  })

  test('Windows 收紧既有密钥允许项时保留拒绝项，硬链接不作修改', () => {
    using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-inheritance-'))
    const root = join(temp.path, 'directory')
    mkdirSync(root)
    const legacy = join(root, 'legacy.bin')
    writeFileSync(legacy, 'sample')
    inspect(
      legacy,
      `
   $policy.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sample,'Read','Allow'))
   $policy.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sample,'WriteData','Deny'))
   $item.SetAccessControl($policy)
  `,
    )
    const denied = (file: string) =>
      inspect(
        file,
        `
   $policy.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier]) |
    Where-Object { $_.AccessControlType -eq 'Deny' } |
    ForEach-Object { $_.IdentityReference.Value+' '+[int]$_.FileSystemRights } | Sort-Object
  `,
      )
    const before = denied(legacy)
    assert.ok(before.includes('S-1-0-0'))
    protectManagedKey(legacy)
    check(legacy)
    assert.ok(before === denied(legacy), '密钥拒绝规则不一致')
    assert.equal(readFileSync(legacy, 'utf8'), 'sample')
    linkSync(legacy, join(temp.path, 'alias.bin'))
    assert.throws(() => protectManagedKey(legacy), /独立保存/)
  })
} else {
  test('独立密钥与 TLS 私钥仅允许所有者使用，拒绝已开放组访问的存储密钥', async () => {
    using temp = mkdtempDisposableSync(join(tmpdir(), 'melody-private-'))
    const path = join(temp.path, 'private.bin')
    const expected = newKey(path)
    await tlsFiles(join(temp.path, 'server'))
    for (const file of [path, join(temp.path, 'server', 'server.key')])
      assert.equal(statSync(file).mode & 0o077, 0)
    assert.ok(readKey(path).equals(expected))
    chmodSync(path, 0o640)
    assert.throws(() => readKey(path), /仅当前用户/)
  })
}
