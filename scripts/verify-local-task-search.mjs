import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Runs against only the temporary local Codex fixture and product UI.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const id = 'test-local-search-' + randomUUID().slice(0, 8)
  const project = `/api/projects/${id}`
  const query = `?projectId=${id}`
  const requestId = randomUUID
  async function api(method, path, data, expected = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  await post('/api/projects', { requestId: requestId(), projectId: id, displayName: 'ローカル資料の自動検索検証' })
  const draft = {
    objective: '入力チェック', layers: '画面と Java', relations: 'uses',
    localSearch: true, steps: 8, depth: 2, viewpoints: ['入力チェック'],
    evidence: '固定版の行を引用', completion: '判断できない場合は未確認とする',
  }
  const engine = await post(`${project}/engines`, { name: 'ローカル資料検索', requestId: requestId(), draft })
  const enginePath = `${project}/engines/${engine.id}`
  await post(`${enginePath}/validations`, { revision: 1 }, 200)
  const release = await post(`${enginePath}/releases`, { requestId: requestId(), revision: 1 })
  assert.equal(release.content.localSearch, true)

  const writeSource = (name, content) => post('/api/local-sources', { projectId: id, name, content })
  const line = 120
  const excerpt = 'XXX4110G 入力チェックは Java を呼び出す。'
  const pinned = await writeSource('XXX4110G.jsp', ['NOT_A_MATCH_HEADER', ...Array(line - 2).fill('filler'), excerpt].join('\n'))
  const newer = await writeSource(pinned.name, 'XXX4110G 入力チェック UNSELECTED_VERSION')
  const unrelated = await writeSource('unrelated.txt', 'No matching identifiers.')
  assert.notEqual(pinned.id, newer.id)
  const objective = 'XXX4110G の入力チェック'
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(id)

  async function run(title, sourceIds, linkedRecord) {
    const record = linkedRecord ?? await post('/api/runs', { projectId: id, requestId: requestId(), title, objective })
    const root = `/api/runs/${record.id}`
    await post(`${root}/context${query}`, { requestId: requestId(), engineReleaseId: release.id })
    const execution = await post(`${root}/executions${query}`, { requestId: requestId(), sourceIds }, 202)
    let detail
    await expect.poll(async () => {
      detail = await api('GET', `${root}/executions/${execution.id}${query}`)
      return detail.execution.status
    }).toMatch(/^(succeeded|failed)$/)
    return { record, detail }
  }

  async function openTrace(record) {
    await page.goto(`/#/investigations/${record.id}?tab=execution`)
    await expect(page.getByRole('heading', { name: record.title, exact: true })).toBeVisible()
    await page.reload()
    return page.getByRole('region', { name: 'ローカル資料の自動検索結果' })
  }

  const thread = await post(`${project}/threads`, { title: objective, requestId: requestId() })
  const message = await post(`${project}/threads/${thread.id}/messages`, {
    mode: 'investigation', text: 'local-task-search-fixture ' + objective, requestId: requestId(),
  })
  const matched = await run('local-task-search-fixture', [pinned.id], await api('GET', `/api/runs/${message.runIds[0]}${query}`))
  assert.equal(matched.detail.execution.resultKind, 'findings_proposed')
  assert.equal(matched.detail.findings.length, 1)
  assert.equal(matched.detail.findings[0].evidenceSequences.length, 1)
  const trace = await openTrace(matched.record)
  await expect(trace).toContainText('一致する行あり')
  await expect(trace).toContainText(`版 #${pinned.id}`)
  await expect(trace).not.toContainText(`版 #${newer.id}`)
  await expect(trace.getByRole('row').filter({ hasText: '入力チェック' }))
    .toContainText(`XXX4110G.jsp L${line} ／ 版 #${pinned.id}`)
  await page.getByRole('button', { name: '調査と資料' }).click()
  await expect(page.getByRole('cell', { name: excerpt, exact: true })).toBeVisible()

  await page.goto(`/#/chat?thread=${thread.id}`)
  await page.getByText('ローカル資料の自動検索', { exact: true }).click()
  await expect(page.getByRole('region', { name: 'ローカル資料の自動検索結果' })).toContainText(`XXX4110G.jsp L${line}`)

  const none = await run('local-task-search-no-model', [unrelated.id])
  assert.equal(none.detail.execution.resultKind, 'no_match')
  assert.deepEqual(none.detail.findings, [])
  await expect(await openTrace(none.record)).toContainText('検索成功・一致 0 件')

  const absent = await run('local-task-search-no-model', [])
  assert.equal(absent.detail.execution.resultKind, 'insufficient_evidence')
  assert.deepEqual(absent.detail.findings, [])
  await expect(await openTrace(absent.record)).toContainText('資料の選択なし')

  const invalid = await run('local-task-search-invalid-fixture', [pinned.id])
  assert.equal(invalid.detail.execution.failureCode, 'engine_invalid_output')
  assert.deepEqual(invalid.detail.findings, [])
  await api('PATCH', enginePath, { revision: 1, draft: { ...draft, localSearch: false } })
  await post(`${enginePath}/validations`, { revision: 2 }, 200)
  const baseline = await post(`${enginePath}/releases`, { requestId: requestId(), revision: 2 })
  const evals = `${project}/evals`
  async function caseVersion(key, expectedLine) {
    const entry = await post(`${evals}/cases`, { requestId: requestId(), key })
    return post(`${evals}/cases/${entry.id}/versions`, {
      requestId: requestId(), objective,
      expected: {
        expectedLocalSearchState: 'matched', maxUnsupportedImpactClaims: 0, minVerifiedEvidence: 1,
        requiredFindingEvidence: [{ targetRef: 'jsp-to-java', impactState: 'impact', sourceId: pinned.id, line: expectedLine }],
      },
    })
  }
  const positive = await caseVersion('eval-local-evidence-positive', 120)
  const negative = await caseVersion('eval-local-evidence-wrong-line', 1)
  const measured = await post(`${evals}/runs`, {
    requestId: requestId(), baselineReleaseId: baseline.id, comparisonReleaseId: release.id,
    runtimeProfile: 'codex-app-server', sourceMode: 'local_sources', caseVersionIds: [positive.id, negative.id], sourceIds: [pinned.id],
  }, 202)
  let result
  await expect.poll(async () => {
    result = await api('GET', `${evals}/runs/${measured.id}`)
    return result.evalRun.state
  }).toMatch(/^(succeeded|failed)$/)
  assert.equal(result.evalRun.state, 'succeeded')
  assert.equal(result.results.length, 4)
  const side = (version, name) => result.results.find(item => item.caseVersionId === version && item.side === name)
  const legacy = side(positive.id, 'baseline')
  assert.equal(legacy.status, 'failed')
  assert.equal(legacy.detail.localSearchState, 'not_run')
  const measuredPositive = side(positive.id, 'comparison')
  assert.equal(measuredPositive.status, 'passed')
  assert.equal(measuredPositive.detail.localSearchState, 'matched')
  assert.ok(measuredPositive.detail.localSearch.queries.some(query => query.label === '入力チェック'))
  assert.equal(measuredPositive.detail.findingEvidenceMatched, 1)
  assert.equal(measuredPositive.detail.unsupportedImpactClaims, 0)
  const measuredNegative = side(negative.id, 'comparison')
  assert.equal(measuredNegative.status, 'failed')
  assert.equal(measuredNegative.detail.verifiedEvidenceCount, 1)
  assert.equal(measuredNegative.detail.findingEvidenceMatched, 0)
  assert.equal(measuredNegative.detail.unsupportedImpactClaims, 1)
  await page.goto('/#/evals')
  await page.getByRole('row').filter({ has: page.getByText(`#${measured.id}`, { exact: true }) })
    .getByRole('button', { name: /結果を見る|表示中/ }).click()
  await expect(page.getByText('所見と根拠の一致 1/1', { exact: true }).first()).toBeVisible()
  await expect(page.getByText('正解表で裏付けられない影響断定 1 件', { exact: true }).first()).toBeVisible()
  const symbolSource = await writeSource('CheckRule.java', [
    'UNRELATED_BEFORE', 'boolean validate() {', 'return checkRule();', '}', 'UNRELATED_AFTER',
  ].join('\n'))
  await api('PATCH', enginePath, { revision: 2, draft: { ...draft, localSearchStrategy: 'identifier_context' } })
  await post(`${enginePath}/validations`, { revision: 3 }, 200)
  const improved = await post(`${enginePath}/releases`, { requestId: requestId(), revision: 3 })
  const symbolCase = await post(`${evals}/cases`, { requestId: requestId(), key: 'eval-identifier-context' })
  const symbolVersion = await post(`${evals}/cases/${symbolCase.id}/versions`, {
    requestId: requestId(), objective: 'CHECK_RULE',
    expected: {
      expectedLocalSearchState: 'matched',
      requiredFindingEvidence: [{ targetRef: 'check-rule', impactState: 'unknown', sourceId: symbolSource.id, line: 3 }],
      maxUnsupportedImpactClaims: 0,
    },
  })
  const scored = await post(`${evals}/runs`, {
    requestId: requestId(), baselineReleaseId: release.id, comparisonReleaseId: improved.id,
    runtimeProfile: 'codex-app-server', sourceMode: 'local_sources', caseVersionIds: [symbolVersion.id], sourceIds: [symbolSource.id],
  }, 202)
  let score
  await expect.poll(async () => {
    score = await api('GET', `${evals}/runs/${scored.id}`)
    return score.evalRun.state
  }).toMatch(/^(succeeded|failed)$/)
  assert.equal(score.evalRun.state, 'succeeded')
  const before = score.results.find(item => item.side === 'baseline')
  const after = score.results.find(item => item.side === 'comparison')
  assert.equal(before.status, 'failed')
  assert.equal(before.detail.localSearchState, 'no_match')
  assert.equal(before.detail.findingEvidenceMatched, 0)
  assert.equal(after.status, 'passed')
  assert.equal(after.detail.findingEvidenceMatched, 1)
  assert.deepEqual(after.detail.localSearch.contextHits.map(hit => hit.line), [2, 4])
  console.log('Evals: CHECK_RULE → checkRule で従来 0/1、識別子検索 1/1。前後行は一致行と分けて記録')
  console.log('Evals: 同じ固定版で検索あり／なしを比較し、正しい引用件数でも所見との位置対応が誤れば不合格')
  console.log('製品モード: 固定版の末尾を観点別に検索、行と出典を再表示、未提示の行は引用不可、正常 0 件と資料未選択を区別')
} finally {
  await browser.close()
}
