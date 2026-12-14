import { execFileSync } from 'node:child_process'
import { lstatSync } from 'node:fs'

const assets = 'ios/Melody/Assets.xcassets/'
const colors = ['AccentColor', 'NoteBlue', 'NoteInk'].map(
  (name) => assets + name + '.colorset/Contents.json',
)
const appleFolders = [
  'ios/Melody',
  'ios/MelodyMac',
  'ios/Melody.xcodeproj',
  'ios/ci_scripts',
  'native',
  'ios/BuildScripts',
]

export function signingInput(file) {
  return (
    appleFolders.some((dir) => file.startsWith(dir + '/')) || file.split('/').at(-1) === '.gitattributes'
  )
}

export const integration = 'codex/melody-mvp'
export const git = (...args) =>
  execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true })

export function changes(base, local = false) {
  const commit = git('rev-parse', '--verify', '--end-of-options', base + '^{commit}').trim()
  const fields = git(
    'diff',
    '--raw',
    '--no-abbrev',
    '--no-renames',
    '--no-ext-diff',
    '--ignore-submodules=none',
    '-z',
    commit,
    ...(local ? [] : ['HEAD']),
    '--',
  ).split('\0')
  const paths = []
  for (let i = 0; i < fields.length - 1; i += 2) {
    if (!/^:(?:100644|000000) 100644 [a-f0-9]+ [a-f0-9]+ [AM]$/.test(fields[i]) || !fields[i + 1])
      paths.push('')
    paths.push(fields[i + 1])
  }
  if (local) {
    for (const file of git('ls-files', '--others', '--exclude-standard', '-z')
      .split('\0')
      .filter(Boolean)) {
      if (!lstatSync(file).isFile()) return []
      paths.push(file)
    }
  }
  return paths
}

function document(path) {
  return (
    ['README.md', 'AGENTS.md', '.github/pull_request_template.md'].includes(path) ||
    /^docs\/[^\0\r\n]+\.md$/.test(path)
  )
}

export function classify(paths) {
  if (!paths.length) return 'full'
  const active = paths.filter((p) => !document(p))
  if (!active.length) return 'docs'
  const icon = assets + 'MelodyMark.imageset/Note.svg'
  if (active.every((p) => p === icon)) return 'icon'
  if (active.every((p) => p === icon || colors.includes(p))) return 'theme'
  if (active.every((p) => /^tests\/(?:cli|codex|history|dispatch|service)\.test\.ts$/.test(p)))
    return 'service'
  if (
    active.every(
      (p) => p === 'ios/MelodyMac/MacWorkspace.swift' || p === 'ios/MelodyMacTests/MacClientTests.swift',
    )
  )
    return 'mac'
  if (
    active.every(
      (p) => p === 'ios/MelodyTests/ClientTests.swift' || p === 'ios/MelodyUITests/MobileTests.swift',
    )
  )
    return 'phone'
  return 'full'
}

export const jobs = {
  docs: { verify: false, ios: 'skip', macos: 'skip' },
  icon: { verify: false, ios: 'skip', macos: 'icon' },
  theme: { verify: false, ios: 'smoke', macos: 'smoke' },
  service: { verify: true, ios: 'skip', macos: 'skip' },
  mac: { verify: false, ios: 'skip', macos: 'full' },
  phone: { verify: false, ios: 'full', macos: 'skip' },
  full: { verify: true, ios: 'full', macos: 'full' },
}

export function pullScope(pr, source, paths) {
  if (
    !pr ||
    pr.base.repo.full_name !== source ||
    pr.head.repo?.full_name !== source ||
    !['main', integration].includes(pr.base.ref) ||
    pr.head.ref === integration
  )
    return 'full'
  return classify(paths)
}

export function verifyResults(scope, results, matched = {}) {
  if (!Object.hasOwn(jobs, scope) || !results) return false
  if (scope !== 'full' && (matched.ios || matched.macos)) return false
  const { verify, ios, macos } = jobs[scope]
  const expected = {
    plan: true,
    verify,
    ios: ios !== 'skip' && !matched.ios,
    macos: macos !== 'skip' && !matched.macos,
  }
  return Object.entries(expected).every(
    ([name, required]) => results[name] === (required ? 'success' : 'skipped'),
  )
}
