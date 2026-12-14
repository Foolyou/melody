import { spawnSync } from 'node:child_process'
import { existsSync, lstatSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname, isAbsolute, join, resolve } from 'node:path'
import { requireThat } from './errors.js'

const windowsAccess = `$ErrorActionPreference = 'Stop'
$owner = [Security.Principal.WindowsIdentity]::GetCurrent().User
$allowed = @($owner.Value, 'S-1-5-18', 'S-1-5-32-544')
function Assert-MelodyAccess($acl) {
  if (!$acl.AreAccessRulesProtected -or $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -notin $allowed) { throw 'owner' }
  $self = $false
  foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
    if ($rule.AccessControlType -ne 'Allow') { continue }
    if ($rule.IdentityReference.Value -notin $allowed) { throw 'trustee' }
    if ($rule.IdentityReference.Value -eq $owner.Value) { $self = $true }
  }
  if (!$self) { throw 'owner access' }
}`

function secure(path: string, command: string, input?: Buffer, folders: string[] = []) {
  const root = process.env.SystemRoot
  requireThat(root && isAbsolute(root), '找不到 Windows 系统目录')
  const shell = join(root, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe')
  const result = spawnSync(
    shell,
    ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', windowsAccess + '\n' + command],
    {
      input,
      windowsHide: true,
      timeout: 15000,
      env: {
        SystemRoot: root,
        windir: root,
        MELODY_PRIVATE: resolve(path),
        MELODY_ROLES: folders.join(','),
      },
    },
  )
  requireThat(
    result.status === 0,
    '无法设置或核对 Windows 私有权限。请检查本机 Windows PowerShell 与文件系统访问控制。',
  )
}

export function writePrivate(path: string, data: Buffer | string) {
  if (process.platform !== 'win32') {
    writeFileSync(path, data, { flag: 'wx', mode: 0o600, flush: true })
    return
  }
  const bytes = typeof data === 'string' ? Buffer.from(data) : data
  try {
    secure(
      path,
      `$policy = [Security.AccessControl.FileSecurity]::new()
$policy.SetAccessRuleProtection($true,$false)
$policy.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($owner, 'FullControl', 'Allow'))
$stream = [IO.FileStream]::new($env:MELODY_PRIVATE, [IO.FileMode]::CreateNew, [Security.AccessControl.FileSystemRights]::FullControl, [IO.FileShare]::None, 4096, [IO.FileOptions]::WriteThrough, $policy)
try {
  Assert-MelodyAccess ($stream.GetAccessControl())
  [Console]::OpenStandardInput().CopyTo($stream)
  $stream.Flush($true)
} finally {
  $stream.Dispose()
}`,
      bytes,
    )
    const file = lstatSync(path)
    requireThat(
      file.isFile() && file.size === bytes.byteLength && file.nlink === 1,
      '无法安全写入私有文件',
    )
  } finally {
    if (typeof data === 'string') bytes.fill(0)
  }
}

export function prepareState(root: string, mode: 'start' | 'manager' | 'server' | 'relay' = 'start') {
  if (process.platform !== 'win32') return
  const roles =
    mode === 'start' ? ['server', 'manager', 'keys'] : mode === 'relay' ? ['relay'] : [mode, 'keys']
  const pending = ['.', ...roles].filter((folder) => !existsSync(join(root, folder)))
  if (!pending.length) return
  mkdirSync(dirname(resolve(root)), { recursive: true })
  secure(
    root,
    `$policy = [Security.AccessControl.DirectorySecurity]::new()
$policy.SetAccessRuleProtection($true,$false)
$policy.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($owner, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow'))
foreach ($role in $env:MELODY_ROLES.Split(',')) {
  $path = [IO.Path]::Combine($env:MELODY_PRIVATE,$role)
  $directory = [IO.Directory]::CreateDirectory($path, $policy)
  Assert-MelodyAccess ($directory.GetAccessControl())
}`,
    undefined,
    pending,
  )
}

export function protectManagedKey(path: string) {
  if (process.platform !== 'win32') return
  const file = lstatSync(path)
  requireThat(file.isFile() && file.nlink === 1, '密钥文件必须独立保存')
  secure(
    path,
    `$source = [IO.File]::GetAccessControl($env:MELODY_PRIVATE)
if ($source.GetOwner([Security.Principal.SecurityIdentifier]).Value -notin $allowed) { throw 'owner' }
$acl = [Security.AccessControl.FileSecurity]::new()
$changed = !$source.AreAccessRulesProtected
$hasOwner = $false
$acl.SetAccessRuleProtection($true,$false)
foreach ($rule in $source.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])) {
  if ($rule.AccessControlType -eq 'Deny' -or $rule.IdentityReference.Value -in $allowed) {
    if ($rule.AccessControlType -eq 'Allow' -and $rule.IdentityReference.Value -eq $owner.Value) { $hasOwner = $true }
    $acl.AddAccessRule($rule)
  } else { $changed = $true }
}
if (!$hasOwner) { throw 'owner access' }
if ($changed) { [IO.File]::SetAccessControl($env:MELODY_PRIVATE,$acl) }
Assert-MelodyAccess ([IO.File]::GetAccessControl($env:MELODY_PRIVATE))`,
  )
}
