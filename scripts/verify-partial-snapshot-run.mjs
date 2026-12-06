import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// The production Run is the only caller of the external read in this test.
assert.equal(process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION, '1', '合成 App Server / ナレッジ MCP 構成が必要です。')
const base = 'http://127.0.0.1:4319'
const projectId = 'cis'
const scoped = `?projectId=${projectId}`
const objective = 'XXX4110G の入力チェックはどこで行われ、どの処理に影響しますか。'
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: base })
  const project = `/api/projects/${projectId}`
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.ok([status].flat().includes(response.status()), await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  const projects = await api('GET', '/api/projects')
  if (!projects.some(item => item.id === projectId)) {
    await post('/api/projects', { projectId, requestId: randomUUID(), displayName: 'CIS 合成受入' })
  }
  const conn = await post(`${project}/knowledge/connections`, {
    requestId: 'verify-mcp-connection', kind: 'external_kb', refKey: 'synthetic-readonly', displayName: '合成資料 MCP',
  }, [200, 201])
  const snapshots = {}
  for (const key of ['synthetic-run-db-unavailable', 'synthetic-run-db-empty']) {
    snapshots[key] = await post(`${project}/knowledge/connections/${conn.id}/snapshots`, {
      requestId: key, snapshotKey: key,
    }, [200, 201])
  }
  const engine = await post(`${project}/engines`, {
    requestId: randomUUID(), name: `固定版の部分取得 ${randomUUID()}`,
    draft: { objective, layers: '画面、Java、DB', relations: 'depends_on', steps: 8, depth: 2,
      viewpoints: ['入力チェック'], evidence: '固定した引用', completion: '未確認は保留', replan: true, },
  })
  await post(`${project}/engines/${engine.id}/validations`, { revision: 1 }, 200)
  const release = await post(`${project}/engines/${engine.id}/releases`, { requestId: randomUUID(), revision: 1 })

  async function events(runPath, executionId) {
    const control = new AbortController()
    const timer = setTimeout(() => control.abort(), 8000)
    const batch = []
    try {
      const response = await fetch(base + runPath, { signal: control.signal })
      assert.equal(response.status, 200)
      let buffer = ''
      for await (const chunk of response.body.pipeThrough(new TextDecoderStream())) {
        buffer += chunk
        let index
        while ((index = buffer.indexOf('\n\n')) >= 0) {
          const body = buffer.slice(0, index).split('\n').find(line => line.startsWith('data: '))
          buffer = buffer.slice(index + 2)
          if (!body) continue
          const event = JSON.parse(body.slice(6))
          batch.push(event)
          if (event.kind === 'execution.finished' && event.payload.executionId === executionId) return batch
        }
      }
      assert.fail('No persisted execution.finished')
    } finally {
      clearTimeout(timer)
      control.abort()
    }
  }

  async function run(name, snapshotKey, mustReject = false) {
    const run = await post('/api/runs', { projectId, requestId: randomUUID(), title: name, objective })
    const root = `/api/runs/${run.id}`
    const snapshot = snapshots[snapshotKey]
    await post(`${root}/context${scoped}`, {
      requestId: randomUUID(), engineReleaseId: release.id, knowledgeConnectionId: conn.id,
    })
    const queued = await post(`${root}/executions${scoped}`, {
      requestId: randomUUID(), sourceIds: [], externalSnapshotId: snapshot.id,
    }, 202)
    const stream = await events(`${root}/events${scoped}`, queued.id)
    assert.equal(stream.some(event => event.kind === 'run.note_added'), false)
    const searchEvents = stream.filter(event => event.payload?.externalSnapshotSearch)
    assert.equal(searchEvents.length, 1)
    const trace = searchEvents[0].payload.externalSnapshotSearch
    const empty = snapshotKey.endsWith('-empty')
    assert.equal(trace.state, 'partial')
    assert.equal(trace.snapshotId, snapshot.id)
    assert.equal(trace.hitCount, empty ? 0 : 2)
    assert.equal(trace.pinnedCount, empty ? 0 : 2)
    assert.deepEqual(trace.sourceGaps, [{
      sourceId: 'schema.sql', relatedSourceId: empty ? null : 'Check.java', reason: empty ? 'timeout' : 'source_unavailable',
    }])
    assert.equal(trace.unavailableReason, null)
    const external = await api('GET', `${root}/external-evidence${scoped}`)
    assert.deepEqual(external.map(evidence => evidence.verifiedSourceId).sort(), empty ? [] : ['Check.java', 'screen.jsp'])
    assert.ok(external.every(evidence => evidence.snapshotId === snapshot.id && evidence.contentHash.length === 64))
    const detail = await api('GET', `${root}/executions/${queued.id}${scoped}`)
    assert.deepEqual(detail.execution.externalEvidenceIds.slice().sort(), external.map(evidence => evidence.id).sort())
    const finished = stream.at(-1)
    if (mustReject) {
      assert.equal(detail.execution.status, 'failed')
      assert.equal(detail.execution.failureCode, 'engine_invalid_output')
      assert.deepEqual(detail.findings, [])
      return
    }
    assert.equal(detail.execution.status, 'succeeded')
    assert.equal(detail.execution.resultKind, 'insufficient_evidence')
    assert.ok(finished.payload.openQuestions.includes(empty ? 'schema.sql：未確認（取得時間切れ）。' : 'Check.java → schema.sql：未確認（取得不可）。'))
    if (empty) {
      assert.deepEqual(detail.findings, [])
      return
    }
    assert.equal(detail.findings.length, 1)
    const [finding] = detail.findings
    assert.equal(finding.target.label, 'JSP → Java')
    assert.equal(finding.impactState, 'unknown')
    assert.deepEqual(finding.evidenceSequences.map(sequence =>
      stream.find(event => event.sequence === sequence)?.payload?.verifiedSourceId).sort(), ['Check.java', 'screen.jsp'])
    return run.id
  }

  const runId = await run('direct-partial-snapshot', 'synthetic-run-db-unavailable')
  // Two fail-closed regressions through the same product execution path.
  await run('direct-partial-snapshot-invalid-decision', 'synthetic-run-db-unavailable', true)
  await run('direct-partial-snapshot-invalid-citation', 'synthetic-run-db-unavailable', true)
  await run('snapshot-auto-no-model direct-partial-empty', 'synthetic-run-db-empty')
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  await page.goto(`/#/investigations/${runId}`)
  await page.getByRole('button', { name: '実行と所見' }).click()
  await expect(page.getByText('一部取得：根拠 2 件を固定／業務影響は未確認', { exact: true })).toBeVisible()
  await expect(page.getByText('Check.java → schema.sql：未確認（取得不可）', { exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: /JSP → Java/ })).toBeVisible()
  console.log('本番 Run 経由（合成 App Server/MCP）: 単一検索で JSP→Java の引用を保持、DB 部分取得不可を永続化、影響断定と未取得引用を拒否。')
} finally {
  await browser.close()
}
