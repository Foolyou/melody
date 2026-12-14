import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync, renameSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { classify, git, integration, jobs, pullScope, signingInput, verifyResults } from './policy.mjs'
import {
  canReuse,
  fingerprint,
  lookup,
  matchedPlatforms,
  simulatorVersions,
  matches,
  readEvidence,
  sourceRun,
} from './evidence.mjs'

const repo = 'demo/project',
  home = { full_name: repo },
  fork = { full_name: 'outside/project' }
const sha = 'a'.repeat(40),
  branch = 'codex/change'
const source = {
  number: 3,
  head: { ref: branch, repo: home, sha },
  base: { repo: home, ref: integration },
  merged: true,
  merge_commit_sha: sha,
}
const target = { head: { ref: integration, repo: home, sha }, base: { repo: home, ref: 'main' } }
const catalog = 'ios/Melody/Assets.xcassets/'
const note = catalog + 'MelodyMark.imageset/Note.svg'
const accent = catalog + 'AccentColor.colorset/Contents.json'

test('Xcode Cloud filters cover application folders and Xcode build dependencies', () => {
  const inputs = git('ls-files', '-z', '--', 'ios', 'native').split('\0').filter(Boolean)
  const separate =
    /^ios\/(?:Melody(?:UI|Mac)?Tests\/|Scripts\/(?:(?:screens|report|test_report|release|verify_signing)\.py|verify(?:_common|_mac)?\.sh)$)/
  const unknown = inputs.filter(
    (path) => !signingInput(path) && !separate.test(path) && !path.endsWith('.md'),
  )
  assert.deepEqual(unknown, [], 'Review new Apple inputs and update the Xcode Cloud branch filter')
  const project = readFileSync('ios/Melody.xcodeproj/project.pbxproj', 'utf8')
  const scripts = [
    ...project.matchAll(/(?:\$SRCROOT|\$\(SRCROOT\))\/([\w./-]+\.(?:sh|swift|py))\b/g),
  ].map((match) => 'ios/' + match[1])
  const buildFiles = inputs.filter((p) => p.startsWith('ios/BuildScripts/'))
  assert.ok(buildFiles.length > 0)
  assert.deepEqual([...new Set(scripts)].sort(), buildFiles.sort())
  for (const file of buildFiles) assert.ok(signingInput(file), 'Check the release input ' + file)
  for (const file of [
    note,
    'ios/MelodyMac/MacWorkspace.swift',
    'ios/Melody.xcodeproj/project.pbxproj',
    'ios/ci_scripts/ci_post_clone.sh',
    'native/go.mod',
    '.gitattributes',
  ])
    assert.ok(signingInput(file))
  for (const file of [
    'README.md',
    'ios/MelodyUITests/MobileTests.swift',
    'ios/Scripts/verify.sh',
    'ios/Scripts/test_report.py',
    'ios/MelodyMacTests/MacClientTests.swift',
    'ios/BuildScriptsTest/example.sh',
    'scripts/ci/plan.mjs',
  ])
    assert.ok(!signingInput(file))
})

test('only known, independent paths receive narrow checks', () => {
  for (const [scope, paths] of Object.entries({
    docs: ['docs/intro.md', 'README.md', 'AGENTS.md', '.github/pull_request_template.md'],
    icon: [note],
    theme: [note, accent, catalog + 'NoteBlue.colorset/Contents.json'],
    phone: ['ios/MelodyTests/ClientTests.swift', 'ios/MelodyUITests/MobileTests.swift'],
    mac: ['ios/MelodyMac/MacWorkspace.swift', 'ios/MelodyMacTests/MacClientTests.swift'],
    service: ['tests/history.test.ts', 'tests/cli.test.ts'],
  })) {
    assert.equal(classify([...paths, 'README.md']), scope)
    assert.equal(pullScope(source, repo, paths), scope)
    assert.equal(pullScope(target, repo, paths), 'full')
  }
  for (const files of [
    [],
    [note, 'ios/BuildScripts/Icon.swift'],
    [accent, 'tests/cli.test.ts'],
    ['docs/bad\n.md'],
    ['docs/image.svg'],
    ['.github/workflows/checks.yml'],
    ['ios/Melody/Pairing.swift'],
    ['native/go.sum'],
    ['src/server.ts'],
    ['tests/security.test.ts'],
    ['new/file'],
    ['README.md', 'package-lock.json'],
  ])
    assert.equal(classify(files), 'full')
  for (const pr of [
    undefined,
    { ...source, head: { ...source.head, repo: fork } },
    { ...source, base: { ...source.base, ref: 'codex/unrelated' } },
  ])
    assert.equal(pullScope(pr, repo, [note]), 'full')
})

test('verdict requires exactly the expected jobs and no cancellation', () => {
  assert.equal(verifyResults('unknown', {}), false)
  for (const [scope, plan] of Object.entries(jobs)) {
    const state = (needed) => (needed ? 'success' : 'skipped')
    const results = {
      plan: 'success',
      verify: state(plan.verify),
      ios: state(plan.ios !== 'skip'),
      macos: state(plan.macos !== 'skip'),
    }
    assert.equal(verifyResults(scope, results), true)
    for (const job of Object.keys(results))
      for (const result of [undefined, 'skipped', 'failure', 'cancelled', 'success']) {
        if (result !== results[job])
          assert.equal(verifyResults(scope, { ...results, [job]: result }), false)
      }
  }
})

test('real Git comparisons handle large diffs, untracked files, renames, deletions and stale merge parents', (t) => {
  const root = mkdtempSync(join(tmpdir(), 'melody-git-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const env = {
    ...process.env,
    GITHUB_ACTIONS: 'false',
    GH_TOKEN: '',
    GITHUB_TOKEN: '',
    GITHUB_RUN_ID: '',
    GIT_CONFIG_GLOBAL: join(root, 'unused'),
    GIT_CONFIG_NOSYSTEM: '1',
    GIT_AUTHOR_NAME: 'Test',
    GIT_AUTHOR_EMAIL: 'test@example.invalid',
    GIT_COMMITTER_NAME: 'Test',
    GIT_COMMITTER_EMAIL: 'test@example.invalid',
  }
  for (const k of Object.keys(env))
    if (/^GIT_(?:DIR|INDEX_FILE|WORK_TREE|COMMON_DIR|OBJECT_DIRECTORY)$/.test(k)) delete env[k]
  const git = (...args) =>
    execFileSync('git', args, {
      cwd: root,
      env,
      encoding: 'utf8',
      stdio: ['pipe', 'pipe', 'pipe'],
    }).trim()
  const plan = (input = {}) =>
    execFileSync(process.execPath, [join(import.meta.dirname, 'plan.mjs')], {
      cwd: root,
      encoding: 'utf8',
      env: { ...env, ...input },
    })
  const save = (file, content = 'x') => writeFileSync(join(root, file), content)
  const commit = () => {
    git('add', '.')
    git('commit', '-qm', 'check')
    return git('rev-parse', 'HEAD')
  }
  git('init', '-q')
  mkdirSync(join(root, 'docs'))
  save('README.md')
  save('service.ts')
  const base = commit()
  for (let i = 0; i < 315; i++) save('docs/' + i + '.md')
  assert.match(plan(), /Melody · docs/)
  save('zzz.ts')
  assert.match(plan(), /Melody · full/)
  rmSync(join(root, 'zzz.ts'))
  const head = commit()
  const merge = git(
    'commit-tree',
    git('rev-parse', 'HEAD^{tree}'),
    '-p',
    base,
    '-p',
    head,
    '-m',
    'merge',
  )
  git('checkout', '-q', '--detach', merge)
  const inputs = {
    GITHUB_ACTIONS: 'true',
    GITHUB_EVENT_PATH: join(root, 'event'),
    GITHUB_OUTPUT: join(root, 'out'),
    GITHUB_STEP_SUMMARY: join(root, 'summary'),
    GITHUB_EVENT_NAME: 'pull_request',
    GITHUB_REPOSITORY: repo,
    GITHUB_SHA: merge,
  }
  save(
    'event',
    JSON.stringify({
      pull_request: {
        ...source,
        head: { ...source.head, sha: head },
        base: { ...source.base, sha: base },
      },
    }),
  )
  assert.match(plan(inputs), /Melody · docs/)
  assert.match(readFileSync(inputs.GITHUB_OUTPUT, 'utf8'), /produce=false/)
  assert.match(plan({ ...inputs, GITHUB_SHA: head }), /Melody · full/)
  assert.match(plan({ ...inputs, GITHUB_EVENT_NAME: 'workflow_dispatch' }), /Melody · full/)
  assert.match(plan({ ...inputs, GITHUB_EVENT_NAME: 'push' }), /Melody · full/)
  renameSync(join(root, 'service.ts'), join(root, 'docs', 'moved.md'))
  assert.match(plan(), /Melody · full/)
  renameSync(join(root, 'docs', 'moved.md'), join(root, 'service.ts'))
  rmSync(join(root, 'README.md'))
  assert.match(plan(), /Melody · full/)
})

const now = Date.UTC(2026, 0, 1),
  workflow = 22,
  id = 31
const run = {
  status: 'completed',
  conclusion: 'success',
  event: 'pull_request',
  path: '.github/workflows/checks.yml',
  workflow_id: workflow,
  repository: home,
  head_repository: home,
  head_sha: sha,
  head_branch: branch,
  id,
  run_attempt: 1,
  created_at: new Date(now - 1000).toISOString(),
}
const ios = fingerprint([sha, 'tree', 'ios', 'image', 'build']),
  macos = fingerprint([sha, 'tree', 'macos', 'image', 'build'])
const artifacts = ['Melody-iOS', 'Melody-macOS', 'full-3-1-' + ios + '-' + macos].map((name) => ({
  name,
  workflow_run: { id, head_sha: sha },
  expired: false,
  expires_at: new Date(now + 1000).toISOString(),
}))

test('only the initial, same-repository integration can match complete native results', () => {
  assert.ok(canReuse(target, repo, '1'))
  assert.ok(!canReuse(target, repo, '2'))
  assert.ok(!canReuse(source, repo, '1'))
  assert.ok(!canReuse({ ...target, head: { ...target.head, repo: fork } }, repo, '1'))
  assert.ok(sourceRun(run, repo, sha, workflow, now))
  for (const invalid of [
    { repository: fork },
    { head_repository: fork },
    { head_sha: 'b'.repeat(40) },
    { head_branch: integration },
    { workflow_id: 23 },
    { path: '.github/workflows/other.yml' },
    { conclusion: 'cancelled' },
    { conclusion: 'failure' },
    { event: 'push' },
    { status: 'in_progress' },
    { created_at: 'missing' },
  ])
    assert.ok(!sourceRun({ ...run, ...invalid }, repo, sha, workflow, now))
  for (const instant of [now - 2000, now + 21600000])
    assert.ok(!sourceRun(run, repo, sha, workflow, instant))
  const api = (path) => {
    if (path.startsWith('actions/runs?'))
      return { workflow_runs: [{ ...run, head_repository: fork }, run] }
    return {
      'actions/runs/41': { ...run, head_branch: integration },
      'actions/runs/31/artifacts': { artifacts },
      'pulls/3': source,
    }[path]
  }
  assert.deepEqual(lookup(api, target, repo, '41', now), { id, ios, macos, until: now + 1000 })
  assert.equal(
    lookup(() => run, target, repo, '41', now),
    undefined,
  )
})

test('missing, stale, duplicate, unrelated and partial evidence fails closed', () => {
  for (const pr of [
    { merged: false },
    { merge_commit_sha: 'b'.repeat(40) },
    { number: 9 },
    { base: { ref: 'main', repo: home } },
    { head: { ...source.head, repo: fork } },
    { head: { ...source.head, ref: 'codex/wrong' } },
  ])
    assert.equal(readEvidence(run, artifacts, { ...source, ...pr }, repo, now), undefined)
  for (const group of [
    [],
    artifacts.slice(1),
    artifacts.slice(0, -1),
    [...artifacts, artifacts[2]],
    artifacts.map((a) => ({ ...a, expired: true })),
    artifacts.map((a) => ({ ...a, workflow_run: { id: 12, head_sha: sha } })),
  ])
    assert.equal(readEvidence(run, group, source, repo, now), undefined)
  assert.equal(readEvidence(run, artifacts, source, repo, now + 2000), undefined)
  assert.equal(readEvidence({ ...run, run_attempt: 2 }, artifacts, source, repo, now), undefined)
  assert.ok(matches(ios, String(id), ios))
  for (const key of [
    macos,
    '',
    fingerprint([]),
    fingerprint([sha, undefined]),
    fingerprint([sha, 'new', 'ios', 'image', 'build']),
    fingerprint([sha, 'tree', 'ios', 'image', 'other']),
  ])
    assert.ok(!matches(key, String(id), ios))
  assert.ok(!matches(ios, '', ios))
  assert.ok(!matches('', String(id), ''))
})

test('iOS runtime evidence requires the build of every available iOS simulator', () => {
  const one = { isAvailable: true, identifier: 'example.iOS-1', buildversion: 'A' }
  const two = { isAvailable: true, identifier: 'example.iOS-2', buildversion: 'B' }
  const other = { isAvailable: true, identifier: 'example.tvOS-2' }
  const missing = { ...two, buildversion: undefined }
  assert.equal(simulatorVersions([two, one, other]), simulatorVersions([one, two]))
  assert.equal(simulatorVersions([one, { ...missing, isAvailable: false }]), 'example.iOS-1@A')
  assert.equal(simulatorVersions([one, missing]), '')
  assert.equal(simulatorVersions([other]), '')
})

test('comparison on a single runner keeps independent keys and expires in the queue', () => {
  const prior = readEvidence(run, artifacts, source, repo, now)
  const current = { ios, macos, at: now }
  const none = { ios: false, macos: false }
  assert.deepEqual(matchedPlatforms(prior, current), { ios: true, macos: true })
  for (const lane of ['ios', 'macos']) {
    const other = lane === 'ios' ? 'macos' : 'ios'
    for (const changed of ['', undefined, fingerprint(['different']), prior[other]]) {
      const actual = { ...current, [lane]: changed }
      assert.deepEqual(matchedPlatforms(prior, actual), { [lane]: false, [other]: true })
    }
  }
  for (const change of [{ at: prior.until }, { at: undefined }, { ios: macos, macos: ios }])
    assert.deepEqual(matchedPlatforms(prior, { ...current, ...change }), none)
  for (const change of [{ id: 0 }, { until: undefined }, { ios: macos }, { macos: '' }])
    assert.deepEqual(matchedPlatforms({ ...prior, ...change }, current), none)
  const later = artifacts.map((a) => ({ ...a, expires_at: new Date(now + 86400000).toISOString() }))
  const full = readEvidence(run, later, source, repo, now)
  assert.equal(full.until, Date.parse(run.created_at) + 21600000)
  assert.deepEqual(matchedPlatforms(full, { ...current, at: full.until }), none)
  assert.deepEqual(matchedPlatforms(full, { ...current, at: full.until - 1 }), {
    ios: true,
    macos: true,
  })
})

test('acceptance recomputes both matches and publishes only fresh full results', (t) => {
  const root = mkdtempSync(join(tmpdir(), 'melody-results-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const results = { plan: 'success', verify: 'success', ios: 'success', macos: 'success' }
  const env = {
    ...process.env,
    RESULTS: JSON.stringify(results),
    SCOPE: 'full',
    PRODUCE: 'true',
    HEAD_COMMIT: sha,
    PRIOR: '',
    COMPARE_RESULT: 'skipped',
    CHECKED: '',
    IOS_KEY: ios,
    MACOS_KEY: macos,
    RUNNER_TEMP: root,
    GITHUB_RUN_ID: String(id),
    GITHUB_STEP_SUMMARY: join(root, 'summary'),
    GITHUB_OUTPUT: join(root, 'outputs'),
  }
  const finish = (overrides) => {
    writeFileSync(env.GITHUB_OUTPUT, '')
    execFileSync(process.execPath, [join(import.meta.dirname, 'finish.mjs')], {
      cwd: root,
      env: { ...env, ...overrides },
      stdio: 'pipe',
    })
    return readFileSync(env.GITHUB_OUTPUT, 'utf8').trim()
  }
  assert.throws(() => finish({ RESULTS: JSON.stringify({ ...results, ios: 'cancelled' }) }))
  for (const override of [{ PRODUCE: 'false' }, { MACOS_KEY: '' }, { MACOS_KEY: ios }])
    assert.equal(finish(override), 'publish=false')
  const prior = { id: 30, ios, macos, until: now + 1000 }
  const checked = { ios, macos, at: now }
  const attempt = (actual, states, extra = {}) =>
    finish({
      PRODUCE: 'false',
      PRIOR: JSON.stringify(prior),
      COMPARE_RESULT: 'success',
      CHECKED: JSON.stringify(actual),
      RESULTS: JSON.stringify({ ...results, ...states }),
      ...extra,
    })
  for (const iosMatch of [false, true])
    for (const macMatch of [false, true]) {
      const actual = { ios: iosMatch ? ios : '', macos: macMatch ? macos : ios, at: now }
      const states = { ios: iosMatch ? 'skipped' : 'success', macos: macMatch ? 'skipped' : 'success' }
      assert.equal(attempt(actual, states), 'publish=false')
      for (const lane of ['ios', 'macos']) {
        const wrong = states[lane] === 'skipped' ? 'success' : 'skipped'
        assert.throws(() => attempt(actual, { ...states, [lane]: wrong }))
      }
    }
  const both = { ios: 'skipped', macos: 'skipped' }
  for (const result of ['failure', 'skipped', 'cancelled', ''])
    assert.throws(() => attempt(checked, both, { COMPARE_RESULT: result }))
  for (const extra of [{ PRODUCE: 'true' }, { SCOPE: 'docs' }, { PRIOR: '' }, { CHECKED: '' }])
    assert.throws(() => attempt(checked, both, extra))
  for (const lane of ['plan', 'ios', 'macos', 'verify'])
    assert.throws(() => attempt(checked, { ...both, [lane]: 'cancelled' }))
  const expired = { ...checked, at: prior.until }
  assert.throws(() => attempt(expired, both))
  assert.equal(attempt(expired, {}), 'publish=false')
  assert.throws(() => finish({ COMPARE_RESULT: 'success' }))
  assert.throws(() => finish({ RESULTS: JSON.stringify({ ...results, ...both }) }))
  assert.equal(finish({}), 'publish=true')
  const saved = JSON.parse(readFileSync(join(root, 'verified.json'), 'utf8'))
  assert.deepEqual(saved, { head: sha, run: String(id), results, ios, macos })
})
