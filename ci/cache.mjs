import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

const android = { android_x86:'x86_64-linux-android', android_arm:'aarch64-linux-android' }
const apple = { ios:process.env.RUNNER_ARCH === 'X64' ? 'x86_64-apple-ios' : 'aarch64-apple-ios-sim', ios_device:'aarch64-apple-ios' }

function cargoProfiles(lane) {
  if (lane === 'core' || lane === 'windows') return ['target/debug']
  if (lane === 'windows_package') return ['target/release']
  if (android[lane]) {
    return ['describe','runner',android[lane] + '/runner'].map(path => 'target/nsh-build/' + path)
  }
  if (apple[lane]) {
    const profile = lane === 'ios' ? 'debug' : 'release'
    return ['ios/build/rust/' + profile,'ios/build/rust/' + apple[lane] + '/' + profile]
  }
  throw new Error('Unknown build lane')
}

export function cachePaths(lane) {
  if (lane.endsWith('_crypto')) {
    const platform = lane.slice(0,-7)
    if (platform !== 'windows' && !android[platform]) throw new Error('Unknown native target')
    const root = platform === 'windows' ? 'target/windows-crypto' : 'target/android-crypto/' + android[platform]
    return ['include/openssl','lib','source.sha256'].map(item => root + '/' + item)
  }
  return [
    '~/.cargo/registry/cache/index.crates.io-*/*.crate',
    '~/.cargo/registry/index/index.crates.io-*/.cache',
    ...cargoProfiles(lane).flatMap(root => [root + '/.fingerprint',root + '/build',root + '/deps/*.*']),
    '!**/deps/*.exe','!**/deps/*.pdb','!**/.fingerprint/*/output-*','!**/openssl-build/build',
    '!**/*.pem','!**/*.key','!**/*.log','!**/*.db','!**/*.sqlite*'
  ]
}

export function cacheKey(lane, tree, environment) {
  const files = tree.split('\0').filter(row => {
    const file = row.split('\t')[1] ?? ''
    if (/(?:^|\/)Cargo\.toml$|^(?:Cargo\.lock|rust-toolchain\.toml|\.cargo\/|ci\/cache\.mjs|\.github\/actions\/build-cache\/)/.test(file)) return true
    if (lane.startsWith('android')) {
      if (/^(?:packaging\/android\/runner\.lock$|scripts\/(?:build-crypto|install-ndk)-android\.|\.github\/actions\/android\/)/.test(file)) return true
      return !lane.endsWith('_crypto') && (file.startsWith('packaging/android/') || file === 'scripts/package-android.ps1')
    }
    if (lane.startsWith('windows')) {
      if (file === 'scripts/build-crypto-windows.ps1' || file.startsWith('.github/actions/windows-dependencies/')) return true
      if (lane === 'windows') return file === 'scripts/test-windows.ps1'
      return lane === 'windows_package' && file === 'scripts/package-windows.ps1'
    }
    if (apple[lane]) return /^(?:ios\/BuildScripts\/client\.sh|ios\/Melody\.xcodeproj\/project\.pbxproj)$/.test(file)
    return false
  })
  const digest = createHash('sha256').update(JSON.stringify([lane,environment,files])).digest('hex')
  return 'melody-v1-' + lane + '-' + digest
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const lane = process.argv[2]
  const paths = cachePaths(lane)
  const run = (program,args) => execFileSync(program,args,{encoding:'utf8'}).trim()
  const environment = [process.env.RUNNER_OS,process.env.RUNNER_ARCH,process.env.ImageOS,process.env.ImageVersion,
    run('rustc',['-Vv']),process.env.RUSTFLAGS,process.env.CARGO_ENCODED_RUSTFLAGS,apple[lane] ? run('xcodebuild',['-version']) : '']
  const key = cacheKey(lane,run('git',['ls-tree','-rz','--full-tree','HEAD']),environment)
  appendFileSync(process.env.GITHUB_OUTPUT,'key=' + key + '\npaths<<FILES\n' + paths.join('\n') + '\nFILES\n')
}
