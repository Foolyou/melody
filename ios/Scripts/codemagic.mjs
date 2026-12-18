import { execFileSync, spawn } from 'node:child_process'
import { cpSync, existsSync, lstatSync, realpathSync, renameSync } from 'node:fs'
import { availableParallelism } from 'node:os'
import { basename, dirname, join, relative, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { cacheKey } from '../../ci/cache.mjs'

const modes = {
  device: { lane:'ios_device', target:'aarch64-apple-ios', profile:'release' },
  simulator: { lane:'ios', target:'aarch64-apple-ios-sim', profile:'debug' }
}

export function selectedMode(mode, env, head) {
  if (!Object.hasOwn(modes,mode) || env.CM_TRIGGER_SOURCE !== 'api' || env.CM_PULL_REQUEST !== 'false' ||
      env.CM_PULL_REQUEST_NUMBER || env.CM_TAG || !/^(?:main|codex\/[\w./-]+)$/.test(env.CM_BRANCH ?? '') ||
      !/^[a-f0-9]{40}$/.test(head) || env.CM_COMMIT !== head) {
    throw new Error('Expected a manual Codemagic branch build at the selected commit')
  }
  return modes[mode]
}

function cargoBuildScript(file,item) {
  const pair = /^build_script_([a-z0-9_]+)-[a-f0-9]{16}(\.exe)?$/.exec(basename(file))
  if (!pair || item.nlink !== 2) return false
  const alias = 'build-script-' + pair[1].replaceAll('_','-') + (pair[2] ?? '')
  const sibling = lstatSync(join(dirname(file),alias),{throwIfNoEntry:false})
  return sibling?.isFile() && sibling.dev === item.dev && sibling.ino === item.ino
}

export function copyCache(source,destination,{ target, profile }) {
  let bytes = 0
  const parts = ['cloud/cargo/registry/cache']
  for (const root of [join('rust',profile),join('rust',target,profile)]) {
    for (const part of ['.fingerprint','build','deps']) parts.push(join(root,part))
  }
  for (const part of parts) {
    const from = resolve(source,part)
    if (!existsSync(from)) continue
    if (realpathSync(from) !== from || !lstatSync(from).isDirectory()) throw new Error('Unsafe cache directory')
    cpSync(from,join(destination,part),{
      recursive:true, preserveTimestamps:true, force:false, errorOnExist:true,
      filter(file) {
        const item = lstatSync(file)
        const name = basename(file)
        if (item.isSymbolicLink() || /^(?:lib)?melody(?:[_-]|$)|^\.env|^output-|\.(?:app|xcarchive|xcresult|ipa|mobileprovision|p8|p12|pem|key|der|pfx|jks|keystore|log|db|sqlite\d*)(?:$|[-.])/i.test(name)) return false
        if (item.isDirectory()) return true
        if (!item.isFile()) return false
        if (item.nlink !== 1 && basename(part) !== 'deps' && !(basename(part) === 'build' && cargoBuildScript(file,item))) return false
        if (basename(part) === 'cache' && !/^index\.crates\.io-[a-f0-9]+[/\\][\w.+-]+\.crate$/.test(relative(from,file))) return false
        if (basename(part) === 'deps' && !/\.(?:d|rlib|rmeta|dylib)$/.test(name)) return false
        if (name === 'stderr' || name === 'credentials.toml') return false
        bytes += item.size
        return true
      }
    })
  }
  return bytes
}

function prepare(label,env,program,...args) {
  return new Promise((resolve,reject) => {
    const start = performance.now()
    const child = spawn(program,args,{env,stdio:'inherit'})
    child.once('error',reject)
    child.once('close',code => {
      if (code !== 0) return reject(new Error(label + ' failed'))
      console.log(label + ' completed in ' + Math.round((performance.now() - start)/1000) + 's')
      resolve()
    })
  })
}

async function main(mode,step) {
  const cm = process.env
  if (process.platform !== 'darwin' || process.arch !== 'arm64' || !cm.CM_BUILD_DIR ||
      realpathSync(cm.CM_BUILD_DIR) !== realpathSync('.') || cm.CI_XCODE_CLOUD) {
    throw new Error('Expected an Apple Silicon Codemagic checkout')
  }
  const env = Object.fromEntries(['HOME','TMPDIR','PATH','LANG','USER','LOGNAME','DEVELOPER_DIR']
    .filter(name => cm[name]).map(name => [name,cm[name]]))
  const read = (tool,...args) => execFileSync(tool,args,{env,encoding:'utf8',maxBuffer:64*1024*1024}).trimEnd()
  const run = (tool,...args) => execFileSync(tool,args,{env,stdio:'inherit'})
  const head = read('git','rev-parse','HEAD')
  const settings = selectedMode(mode,cm,head)
  function clean() {
    if (read('git','rev-parse','HEAD') !== head || read('git','status','--porcelain')) throw new Error('Checkout changed')
  }
  clean()
  console.log('Verifying',mode,step,head)
  if (step === 'prepare') {
    await Promise.all([
      prepare('Rust toolchain',env,'bash','ios/Scripts/rust.sh',settings.target),
      prepare('Project checks',env,'python3','-B','ios/Scripts/check.py'),
      prepare('Syntax checks',env,'bash','ios/Scripts/portable.sh'),
      prepare('Test harness',env,'bash','ios/Scripts/verify.test.sh')
    ])
    clean()
    return
  }
  if (step !== 'verify') throw new Error('Expected prepare or verify')
  const build = resolve('ios/build')
  const store = join(build,'codemagic-cache')
  const previous = join(build,'previous-cache')
  if (existsSync(store)) {
    if (realpathSync(store) !== store || existsSync(previous)) throw new Error('Unsafe cache location')
    renameSync(store,previous)
  }
  env.CARGO_HOME = join(build,'cloud/cargo')
  env.RUSTUP_HOME = join(build,'cloud/rustup')
  env.PATH = join(env.CARGO_HOME,'bin') + ':' + env.PATH
  env.RUSTUP_TOOLCHAIN = '1.97.0'
  env.MELODY_IOS_JOBS = String(Math.min(6,availableParallelism()))
  console.log('Cargo jobs:',env.MELODY_IOS_JOBS)
  if (!existsSync(join(env.CARGO_HOME,'bin/rustc'))) throw new Error('Missing isolated toolchain')
  const key = cacheKey(settings.lane,read('git','ls-tree','-rz','--full-tree','HEAD'),
    ['codemagic-m2-v2',settings.target,read('rustc','-Vv'),read('xcodebuild','-version')])
  const restored = copyCache(join(previous,key),build,settings)
  console.log('Restored dependency bytes:',restored)
  run('bash','ios/Scripts/verify.sh',mode)
  clean()
  const saved = copyCache(build,join(store,key),settings)
  console.log('Saved dependency bytes:',saved)
  console.log('Verified',mode,head)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main(process.argv[2],process.argv[3])
