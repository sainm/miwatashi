import { execFileSync, spawn } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { mkdtemp, readFile, readlink, rm, writeFile } from 'node:fs/promises'
import { createServer as createSocket } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { createServer as createVite } from 'vite'

// Always create our own password-protected loopback database. Never use an existing URL.
if (process.platform === 'win32' || process.getuid?.() === 0) {
  console.error('合成回帰は Linux / macOS の開発・検証ホストの一般ユーザーで実行してください。')
  process.exit(2)
}
const args = process.argv.slice(2)
const cisOnly = args.includes('--cis-only')
const codexOnly = args.includes('--real-codex')
if (codexOnly) {
  // Defense in depth: refuse even direct invocations unless only lo is present
  // and this process cannot add an interface or routing capability.
  const devices = process.platform === 'linux' ? (await readFile('/proc/net/dev', 'utf8'))
    .trimEnd().split('\n').slice(2).map(line => line.split(':', 1)[0].trim()) : []
  const parentNetns = process.env.MIWATASHI_VERIFY_PARENT_NETNS ?? ''
  if (devices.length !== 1 || devices[0] !== 'lo' || !/^net:\[\d+\]$/.test(parentNetns)
    || parentNetns === await readlink('/proc/self/ns/net')
    || !/^CapBnd:\s+0+$/m.test(await readFile('/proc/self/status', 'utf8'))) {
    console.error('Codex 検証には npm run verify:codex のネットワーク隔離が必要です。')
    process.exit(2)
  }
}
if (args.length > 1 || (args.length && !['--sql-contracts', '--cis-only', '--real-codex'].includes(args[0]))) {
  console.error('使い方: npm run verify:product [-- --sql-contracts | -- --cis-only]')
  process.exit(2)
}

const root = fileURLToPath(new URL('../', import.meta.url))
const fixture = name => join(root, 'backend', 'tests', 'fixtures', name)
const cargo = ['--locked', '--manifest-path', 'backend/Cargo.toml']
const localEnv = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
  !/^(MIWATASHI_|VITE_|PG|CODEX_|OPENAI_|ANTHROPIC_|AZURE_OPENAI_)/.test(key)))
const children = new Set()
let signal
let directory
let pgdata

function start(command, params, env = localEnv) {
  const child = spawn(command, params, { cwd: root, env, stdio: 'inherit', detached: true })
  children.add(child)
  const done = new Promise((resolve, reject) => {
    child.once('error', error => { children.delete(child); reject(error) })
    child.once('exit', (status, termination) => {
      children.delete(child)
      if (status === 0) resolve()
      else reject(new Error(`${command} が終了しました (${termination ?? status})`))
    })
  })
  // The API's exit may happen before its health probe finishes; keep it observable without an unhandled rejection.
  void done.catch(() => {})
  return { child, done }
}

function signalChild(child, termination = 'SIGTERM') {
  if (!child.pid || !children.has(child)) return
  try { process.kill(-child.pid, termination) } catch (error) { if (error.code !== 'ESRCH') throw error }
}

for (const termination of ['SIGINT', 'SIGTERM']) {
  process.on(termination, () => {
    signal = termination
    for (const child of children) signalChild(child, termination)
  })
}
function ensureRunning() {
  if (signal) throw new Error('検証を中断しました。')
}

async function run(command, params, env) {
  ensureRunning()
  await start(command, params, env).done
}

async function portProbe(port) {
  const listener = createSocket()
  return new Promise((resolve, reject) => {
    listener.once('error', reject)
    listener.listen({ host: '127.0.0.1', port, exclusive: true }, () => {
      const actual = listener.address().port
      listener.close(error => error ? reject(error) : resolve(actual))
    })
  })
}

async function ready(api, port) {
  for (let attempt = 0; attempt < 100; attempt++) {
    ensureRunning()
    if (api.child.exitCode !== null || api.child.signalCode !== null || !api.child.pid) await api.done
    const body = await fetch(`http://127.0.0.1:${port}/api/health`, { signal: AbortSignal.timeout(500) })
      .then(response => response.ok ? response.json() : null).catch(() => null)
    if (body?.service === 'miwatashi-api') return
    await delay(100)
  }
  throw new Error(`ポート ${port} の API が起動しませんでした。`)
}

// Run only after all product processes have exited. The caller supplies the
// credentials and loopback port of the disposable cluster created below.
async function verifyBackupRestore(pgport, password) {
  const destination = 'miwatashi_restore_' + randomBytes(6).toString('hex')
  const backup = join(directory, 'product-regression.dump')
  const source = { ...localEnv, PGHOST: '127.0.0.1', PGPORT: String(pgport), PGUSER: 'verify',
    PGPASSWORD: password, PGDATABASE: 'postgres', PGCONNECT_TIMEOUT: '5' }
  const restored = { ...source, PGDATABASE: destination }
  const psql = ['--no-psqlrc', '--set', 'ON_ERROR_STOP=1', '-At', '--command']
  // Table names/order clauses are fixed. Print only counts and hashes, not excerpts or credentials.
  const pinned = [
    ['runs', 'id'], ['run_events', 'run_id, sequence'], ['local_sources', 'id'],
    ['run_contexts', 'run_id'], ['run_executions', 'id'], ['execution_sources', 'execution_id, source_id'],
    ['run_findings', 'id'], ['finding_evidence', 'finding_id, evidence_sequence'],
    ['knowledge_snapshots', 'id'], ['run_external_evidence', 'id'],
    ['run_archives', 'id'], ['run_review_submissions', 'id'], ['run_change_reviews', 'id'],
    ['project_role_revocations', 'id'],
    ['engine_releases', 'id'], ['eval_results', 'id'],
  ]
  const compare = pinned.map(([table, order]) => `SELECT '${table}', count(*),
     encode(sha256(convert_to(coalesce(string_agg(md5(to_jsonb(t)::text), '' ORDER BY ${order}), ''), 'UTF8')), 'hex') FROM ${table} t`)
    .join(' UNION ALL ') + ' ORDER BY 1'
  const read = (env, sql) => execFileSync('psql', [...psql, sql], { cwd: root, env, encoding: 'utf8', timeout: 30000 }).trim()
  const before = read(source, compare)
  if (before.split('\n').length !== pinned.length || before.split('\n').some(row => Number(row.split('|')[1]) === 0)
      || read(source, "SELECT EXISTS (SELECT FROM run_review_submissions WHERE state = 'approved')") !== 't'
      || read(source, "SELECT EXISTS (SELECT FROM local_sources GROUP BY project_id, name HAVING count(*) > 1)") !== 't'
      || read(source, "SELECT EXISTS (SELECT FROM engine_releases WHERE quality_gate_json IS NOT NULL)") !== 't') {
    throw new Error('バックアップ検証に必要な固定版・承認・品質ゲートの合成記録がありません。')
  }
  await run('pg_dump', ['--format=custom', '--file', backup], source)
  await run('psql', [...psql, `CREATE DATABASE ${destination} TEMPLATE template0`], source)
  await run('pg_restore', ['--exit-on-error', '--no-owner', '--no-acl', '--dbname', destination, backup], restored)
  const after = read(restored, compare)
  if (after !== before) {
    const changed = before.split('\n').filter((row, index) => row !== after.split('\n')[index]).map(row => row.split('|')[0])
    throw new Error('復元後の行数・データハッシュが一致しません: ' + changed.join(', '))
  }
  console.log(`バックアップ復元: 別の空 DB へ復元し、Run・固定資料と引用・審査・公開判定を含む ${pinned.length} テーブルの行数・ハッシュが一致。`)
}

async function productSuite(label, binary, environment, scripts) {
  ensureRunning()
  await portProbe(4319)
  await portProbe(4320)
  console.log(`\n=== ${label} ===`)
  const api = start(binary, [], environment)
  let frontend
  try {
    await ready(api, 4320)
    // Do not load .env files or local API overrides in the verification browser.
    frontend = await createVite({
      configFile: false, envDir: false, root: join(root, 'frontend'), mode: 'app',
      define: { 'import.meta.env.VITE_MIWATASHI_MODE': '"product"', 'import.meta.env.VITE_MIWATASHI_API_BASE_URL': '""' },
      server: {
        host: '127.0.0.1', port: 4319, strictPort: true,
        proxy: { '/api': { target: 'http://127.0.0.1:4320' } },
      },
    })
    await frontend.listen()
    for (const script of scripts) await run(process.execPath, [`scripts/${script}.mjs`], environment)
  } finally {
    try { await frontend?.close() } finally {
      signalChild(api.child)
      // Cancel any remaining background handler if graceful shutdown takes too long.
      await Promise.race([api.done.catch(() => {}), delay(2000, undefined, { ref: false })])
      signalChild(api.child, 'SIGKILL')
      await api.done.catch(() => {})
    }
  }
}

try {
  for (const port of (cisOnly || codexOnly ? [4319, 4320] : [4180, 4319, 4320])) await portProbe(port)
  directory = await mkdtemp(join(tmpdir(), 'miwatashi-verify-'))
  pgdata = join(directory, 'db')
  const passwordFile = join(directory, 'password')
  const password = randomBytes(24).toString('hex')
  await writeFile(passwordFile, password + '\n', { mode: 0o600 })
  let pgport
  do { pgport = await portProbe(0) } while ([4180, 4319, 4320].includes(pgport))
  await run('initdb', ['-D', pgdata, '--username=verify', '--auth=scram-sha-256', '--pwfile=' + passwordFile, '--encoding=UTF8', '--no-locale'])
  await rm(passwordFile)
  await run('pg_ctl', ['-D', pgdata, '-l', join(directory, 'postgres.log'),
    '-o', `-p ${pgport} -h 127.0.0.1 -c unix_socket_directories=''`, '-w', 'start'])
  const db = `postgresql://verify:${password}@127.0.0.1:${pgport}/postgres`
  const env = { ...localEnv, MIWATASHI_DATABASE_URL: db, MIWATASHI_TEST_DATABASE_URL: db }
  await run('python3', ['docs/verify_contracts.py', '--openapi-only'])
  if (args.includes('--sql-contracts')) {
    await run('python3', ['docs/verify_contracts.py'], { ...env, MIWATASHI_VERIFY_DATABASE_URL: db })
  }
  if (!cisOnly && !codexOnly) {
    await run('cargo', ['test', ...cargo], env)
    await run('cargo', ['test', ...cargo, 'seed_readonly_mcp_browser_fixture', '--', '--ignored'], env)
  }
  await run('cargo', ['build', ...cargo], env)
  const target = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version=1', '--manifest-path', 'backend/Cargo.toml'], {
    cwd: root, env, encoding: 'utf8',
  })).target_directory
  const binary = join(target, 'debug', 'miwatashi-api')
  if (!cisOnly && !codexOnly) {
    const demoEnv = { ...localEnv, VITE_MIWATASHI_MODE: 'demo', VITE_MIWATASHI_API_BASE_URL: '' }
    await run('npm', ['run', 'build'], demoEnv)
    await run('npm', ['test'], demoEnv)
    await productSuite('製品モード（固定応答）', binary, { ...env, MIWATASHI_EXECUTION_ADAPTER: 'fixture' },
      ['verify-eval-source-pin', 'verify-run-workflow', 'verify-report-execution-scope', 'verify-local-source-diff', 'verify-run-design-diff', 'verify-change-review', 'verify-role-revocation'])
    await productSuite('製品モード（固定 App Server：順位付け・補足・JSP）', binary, {
      ...env, MIWATASHI_EXECUTION_ADAPTER: 'codex', MIWATASHI_CODEX_BIN: fixture('replan-app-server.py'),
    }, ['verify-dynamic-plan', 'verify-replan-progress', 'verify-local-task-search', 'verify-release-quality-gate'])
  }
  if (codexOnly) {
    const { startCodexResponsesFixture } = await import('./codex-responses-fixture.mjs')
    const fixtureServer = await startCodexResponsesFixture(directory)
    try {
      await productSuite('製品モード（Codex 実プロセス／ループバック推論応答）', binary, {
        // Deliberately do not inherit the caller's HOME, credentials, config, or proxy.
        PATH: localEnv.PATH, LD_LIBRARY_PATH: localEnv.LD_LIBRARY_PATH, CHROMIUM_PATH: localEnv.CHROMIUM_PATH,
        ...fixtureServer.env, MIWATASHI_DATABASE_URL: db,
        MIWATASHI_EXECUTION_ADAPTER: 'codex', MIWATASHI_CODEX_BIN: process.env.MIWATASHI_VERIFY_CODEX_BIN || 'codex',
        MIWATASHI_CODEX_TIMEOUT_SECS: '20', MIWATASHI_VERIFY_ISOLATED_CODEX: '1',
        MIWATASHI_KNOWLEDGE_MCP_BINDINGS: JSON.stringify([
          { projectId: 'cis', refKey: 'synthetic-readonly', command: fixture('knowledge-mcp.py') },
        ]),
      }, ['verify-real-codex'])
      fixtureServer.assertRequests()
    } finally {
      await fixtureServer.close()
    }
  } else await productSuite('製品モード（固定 App Server：ナレッジ・Agent・MCP）', binary, {
    ...env, MIWATASHI_EXECUTION_ADAPTER: 'codex', MIWATASHI_CODEX_BIN: fixture('external-citations-app-server.py'),
    MIWATASHI_KNOWLEDGE_MCP_BINDINGS: JSON.stringify([{ projectId: 'cis', refKey: 'synthetic-readonly', command: fixture('knowledge-mcp.py') }]),
    MIWATASHI_RUN_MCP_BINDINGS: JSON.stringify([{
      projectId: 'cis', assetReleaseId: 77101, tool: 'check_metadata', command: fixture('run-readonly-mcp.py'), readOnly: true, sendObjective: true,
    }]),
    MIWATASHI_VERIFY_EXTERNAL_EXECUTION: '1',
  }, cisOnly ? ['verify-cis-simulation', 'verify-knowledge-gaps', 'verify-snapshot-comparison'] : ['verify-knowledge-mcp', 'verify-cis-simulation', 'verify-knowledge-gaps', 'verify-snapshot-comparison', 'verify-agent-profile', 'verify-run-readonly-mcp', 'verify-studio-combination', 'verify-market-copilot'])
  if (args.includes('--sql-contracts')) await verifyBackupRestore(pgport, password)
  console.log('\n合成データによる製品受入が完了しました。実モデル・企業環境への接続はしていません。')
} catch (error) {
  console.error(error.message)
  process.exitCode = signal === 'SIGINT' ? 130 : 1
} finally {
  if (pgdata) {
    try { execFileSync('pg_ctl', ['-D', pgdata, '-m', 'fast', '-w', 'stop'], { env: localEnv, stdio: 'ignore', timeout: 15000 }) }
    catch (error) {
      // Exit status 3 from pg_ctl status means it is already stopped. Do not remove a live data directory.
      let stopped = false
      try { execFileSync('pg_ctl', ['-D', pgdata, 'status'], { env: localEnv, stdio: 'ignore', timeout: 3000 }) }
      catch (status) { stopped = status.status === 3 || status.status === 4 }
      if (!stopped) {
        console.error('一時 PostgreSQL の停止を確認できませんでした。データを保全しました: ' + directory)
        directory = undefined
        process.exitCode = 1
      }
    }
  }
  if (directory) await rm(directory, { recursive: true, force: true })
}
