import { execFileSync } from 'node:child_process'
import { cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'

const git = (...args) => execFileSync('git',args,{encoding:'utf8',windowsHide:true,stdio:['ignore','pipe','pipe']}).trim()
const native = ['windows-crypto/include/openssl','windows-crypto/lib','windows-crypto/source.sha256']
const cargo = ['debug/.fingerprint','debug/deps','debug/build']

export function copyDependencies(source,root) {
  const target = join(root,'target')
  if (existsSync(target)) throw new Error('Expected a new worktree without target')
  const from = join(source,'target')
  for (const part of [...native,...cargo]) {
    const input = join(from,part)
    if (realpathSync(input) !== resolve(input) || lstatSync(input).isSymbolicLink()) {
      throw new Error('Unexpected cache path')
    }
  }
  mkdirSync(target)
  const staging = mkdtempSync(join(target,'seed-'))
  try {
    for (const part of [...native,...cargo]) {
      cpSync(join(from,part),join(staging,part),{
        recursive:true,preserveTimestamps:true,force:false,errorOnExist:true,
        filter(file) {
          const name = basename(file)
          const stat = lstatSync(file)
          if (!(stat.isDirectory() || stat.isFile())) throw new Error('Unexpected cache entry')
          if (/^(?:lib)?melody[_-]/i.test(name)) return false
          if (stat.isDirectory()) return true
          if (part === 'debug/deps') return /\.(?:d|dll|lib|rmeta|rlib)$/i.test(name)
          if (part === 'windows-crypto/lib') return /^(?:libssl|libcrypto)\.lib$/.test(name)
          return !/^(?:\.env|output-)|\.(?:pdb|sqlite|db|log|key|pem|pfx|p8|der|jks|keystore)(?:$|[-.])/i.test(name)
        }
      })
    }
    for (const dir of ['debug','windows-crypto']) renameSync(join(staging,dir),join(target,dir))
  } finally {
    if (realpathSync(staging) === resolve(staging) && dirname(staging) === target) {
      rmSync(staging,{recursive:true,force:true})
    }
  }
}

export function seedWindows(tree) {
  if (process.platform !== 'win32' || process.env.CI || process.env.CARGO_TARGET_DIR) throw new Error('Local Windows default target required')
  const common = git('rev-parse','--path-format=absolute','--git-common-dir')
  const source = realpathSync(dirname(common))
  const root = realpathSync(process.cwd())
  if (basename(common) !== '.git' || root === source || git('-C',source,'rev-parse','HEAD') !== git('rev-parse','origin/main')) {
    throw new Error('Expected a linked worktree with a primary checkout at origin/main')
  }
  const inputs = ['Cargo.lock','Cargo.toml','**/Cargo.toml','rust-toolchain.toml','.cargo','scripts/build-crypto-windows.ps1']
  git('-C',source,'diff','--quiet','HEAD','--',...inputs)
  git('diff','--quiet','origin/main',tree,'--',...inputs)
  copyDependencies(source,root)
}
