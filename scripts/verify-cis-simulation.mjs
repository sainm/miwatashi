import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

// Only registered by verify:product with its temporary DB and fixed local MCP / App Server.
assert.equal(process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION, '1', 'npm run verify:product から実行してください。')
const fixture = JSON.parse(await readFile(new URL('../backend/tests/fixtures/xxx4110g-acceptance.json', import.meta.url), 'utf8'))
const { caseKey, objective, cases } = fixture
const base = 'http://127.0.0.1:4319'
async function readRunEvents(path, executionId) {
  const controller = new AbortController()
  const timeout = setTimeout(() => controller.abort(), 8000)
  try {
    const response = await fetch(base + path, { signal: controller.signal })
    assert.ok(response.ok, `Run events: ${response.status}`)
    let pending = ''
    const events = []
    for await (const chunk of response.body.pipeThrough(new TextDecoderStream())) {
      pending += chunk
      let separator
      while ((separator = pending.indexOf('\n\n')) >= 0) {
        const frame = pending.slice(0, separator)
        pending = pending.slice(separator + 2)
        const data = frame.split('\n').find(line => line.startsWith('data: '))
        if (!data) continue
        const event = JSON.parse(data.slice(6))
        events.push(event)
        if (event.kind === 'execution.finished' && event.payload?.executionId === executionId) return events
      }
    }
    assert.fail('No execution.finished in saved event stream')
  } finally {
    clearTimeout(timeout)
    controller.abort()
  }
}
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: base })
  const project = '/api/projects/cis'
  const query = '?projectId=cis'
  const requestId = randomUUID
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.ok([status].flat().includes(response.status()), await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  const projects = await api('GET', '/api/projects')
  if (!projects.some(item => item.id === 'cis')) {
    await post('/api/projects', { projectId: 'cis', requestId: requestId(), displayName: 'CIS 合成受入（架空）' })
  }
  const connection = await post(`${project}/knowledge/connections`, {
    requestId: 'verify-mcp-connection', kind: 'external_kb', refKey: 'synthetic-readonly', displayName: '合成資料 MCP',
  }, [200, 201])
  const snapshots = new Map()
  for (const test of cases) {
    const snapshot = await post(`${project}/knowledge/connections/${connection.id}/snapshots`, {
      requestId: test.snapshotKey, snapshotKey: test.snapshotKey,
    }, [200, 201])
    snapshots.set(test.snapshotKey, snapshot)
  }
  const draft = {
    objective, layers: '画面、Java、DB', relations: 'depends_on', steps: 8, depth: 2,
    viewpoints: ['入力チェック'], evidence: '固定版の原文を確認', completion: '不明箇所を未確認のまま残す',
  }
  const engine = await post(`${project}/engines`, { requestId: requestId(), name: `XXX4110G 合成受入 ${requestId()}`, draft })
  const engineRoot = `${project}/engines/${engine.id}`
  await post(`${engineRoot}/validations`, { revision: 1 }, 200)
  const release = await post(`${engineRoot}/releases`, { requestId: requestId(), revision: 1 })
  const results = []
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')

  for (const test of cases) {
    const snapshot = snapshots.get(test.snapshotKey)
    assert.ok(snapshot, test.snapshotKey)
    const kb = `${project}/knowledge/connections/${connection.id}/snapshots/${snapshot.id}`
    const search = await post(`${kb}/search`, { query: objective }, 200)
    const traceRequest = { sourceId: 'screen.jsp', direction: 'outgoing', depth: 2 }
    const graph = await post(`${kb}/graph`, traceRequest, 200)
    assert.equal(search.snapshotKey, test.snapshotKey)
    assert.equal(graph.snapshotKey, test.snapshotKey)
    assert.equal(search.state, test.searchState)
    assert.equal(search.hits.length, test.hitCount)
    assert.equal(graph.state, test.graphState)
    assert.deepEqual(graph.edges.map(({ from, to, locator }) => ({ from, to, locator })), test.links)
    if (test.gap) assert.ok(graph.gaps.some(gap => gap.reason === test.gap))
    if (test.searchState === 'source_unavailable') assert.ok(search.unavailableReason)
    else assert.equal(search.unavailableReason, null)

    const run = await post('/api/runs', { projectId: 'cis', requestId: requestId(), title: `${caseKey}: ${test.snapshotKey}`, objective })
    const root = `/api/runs/${run.id}`
    await post(`${root}/context${query}`, { requestId: requestId(), engineReleaseId: release.id, knowledgeConnectionId: connection.id })
    const citations = []
    for (const edge of graph.edges) {
      citations.push(await post(`${root}/external-evidence${query}`, {
        snapshotId: snapshot.id, locator: edge.locator, excerpt: edge.excerpt,
        verification: {
          connectionId: connection.id, sourceId: edge.evidenceSourceId,
          lookup: { kind: 'graph', trace: traceRequest },
        },
      }))
    }
    const observation = `合成検証記録：${test.snapshotKey} ／ 検索 ${search.state} (${search.hits.length} 件) ／ 関係 ${graph.state}${test.gap ? ' ／ ' + test.gap : ''}`
    await post(`${root}/notes${query}`, { requestId: requestId(), text: observation })
    const exec = await post(`${root}/executions${query}`, {
      requestId: requestId(), sourceIds: [], includeVerifiedExternalEvidence: citations.length > 0,
    }, 202)
    let detail
    await expect.poll(async () => {
      detail = await api('GET', `${root}/executions/${exec.id}${query}`)
      return detail.execution.status
    }).toMatch(/^(succeeded|failed)$/)
    assert.equal(detail.execution.status, 'succeeded')
    assert.equal(detail.execution.adapterVersion, 'synthetic-citations-1')
    assert.equal(detail.execution.resultKind, test.links.length === 2 ? 'findings_proposed' : 'insufficient_evidence')
    assert.deepEqual(detail.execution.externalEvidenceIds, citations.map(item => item.id))
    const labels = test.links.length === 2 ? ['JSP → Java', 'Java → DB'] : test.links.length === 1 ? ['JSP → Java'] : []
    assert.deepEqual(detail.findings.map(finding => finding.target.label), labels)
    assert.ok(detail.findings.every(finding => finding.impactState === 'unknown' && finding.evidenceSequences.length === 1))

    // Check the precise finding→citation links and the saved abstention, not just counts.
    const events = await readRunEvents(`${root}/events${query}`, exec.id)
    const bySequence = new Map(events.filter(event => event.kind === 'run.evidence_added').map(event => [event.sequence, event]))
    assert.equal(bySequence.size, test.links.length)
    for (let index = 0; index < citations.length; index++) {
      const saved = bySequence.get(detail.findings[index].evidenceSequences[0])
      assert.equal(saved.payload.locator, citations[index].locator)
      assert.equal(saved.payload.contentHash, citations[index].contentHash)
      assert.equal(saved.text, citations[index].excerpt)
    }
    const terminal = events.at(-1)
    if (test.links.length < 2) assert.ok(terminal.payload.openQuestions.some(question => question.includes('DB 定義は未確認')))
    else assert.deepEqual(terminal.payload.openQuestions, [])

    await page.goto(`/#/investigations/${run.id}`)
    await expect(page.getByRole('heading', { name: run.title, exact: true })).toBeVisible()
    await page.reload()
    await expect(page.getByText(observation, { exact: true })).toBeVisible()
    for (const citation of citations) {
      await expect(page.getByRole('cell', {
        name: `外部 ${citation.verifiedSourceId} ／ ${citation.locator} ／ ${test.snapshotKey}`,
      })).toBeVisible()
    }
    results.push({
      snapshot: test.snapshotKey, retrieval: search.state, graph: graph.state,
      runId: run.id, executionId: exec.id, engineReleaseId: release.id, adapterVersion: detail.execution.adapterVersion,
      citedLinks: labels.length, unsupportedFixtureClaims: 0,
    })
  }

  // The built-in Evals use local input / Agent-only, not the external MCP retrieval above.
  const evalRoot = `${project}/evals`
  const evalCase = await post(`${evalRoot}/cases`, { requestId: requestId(), key: `${caseKey}-${requestId().slice(0, 8)}` })
  const evalVersion = await post(`${evalRoot}/cases/${evalCase.id}/versions`, {
    requestId: requestId(), objective,
    expected: { expectedResultKind: 'insufficient_evidence', maxUnverifiedEvidence: 0 },
  })
  await api('PATCH', engineRoot, { revision: 1, draft: { ...draft, depth: 1 } })
  await post(`${engineRoot}/validations`, { revision: 2 }, 200)
  const comparison = await post(`${engineRoot}/releases`, { requestId: requestId(), revision: 2 })
  const ev = await post(`${evalRoot}/runs`, {
    requestId: requestId(), baselineReleaseId: release.id, comparisonReleaseId: comparison.id,
    runtimeProfile: 'codex-app-server', sourceMode: 'agent_only', caseVersionIds: [evalVersion.id],
  }, 202)
  let evalDetail
  await expect.poll(async () => {
    evalDetail = await api('GET', `${evalRoot}/runs/${ev.id}`)
    return evalDetail.evalRun.state
  }).toMatch(/^(succeeded|failed)$/)
  assert.equal(evalDetail.evalRun.state, 'succeeded')
  assert.equal(evalDetail.results.length, 2)
  assert.ok(evalDetail.results.every(item => item.status === 'passed' && item.detail.verifiedEvidenceCount === 0))
  console.log('XXX4110G 合成受入：検索・関係状態 4/4、完全ケースの根拠 2/2、部分取得 1/2、合成所見の未根拠断定 0、Agent 単体 Evals 2/2')
  console.table(results)
} finally {
  await browser.close()
}
