import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Only run with the synthetic replan-app-server.py peer and a disposable database.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const project = `test-gate-${randomUUID().slice(0, 8)}`
  const root = `/api/projects/${project}`
  async function write(path, data, expected = 201, method = 'POST') {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  await write('/api/projects', { projectId: project, displayName: '品質ゲート合成検証', requestId: randomUUID() })
  const draft = {
    objective: 'XXX4110G 入力チェックの影響', layers: '画面', relations: 'uses', steps: 12, depth: 3,
    viewpoints: ['入力チェック'], evidence: '原文を引用', completion: '要確認を残す', localSearch: false,
  }
  const engine = await write(`${root}/engines`, { name: '品質ゲート Engine', requestId: randomUUID(), draft })
  const enginePath = `${root}/engines/${engine.id}`
  await write(`${enginePath}/validations`, { revision: 1 }, 200)
  const releasePath = `${enginePath}/releases`
  const candidate = await write(releasePath, { requestId: randomUUID(), revision: 1, stageForEvaluation: true })
  assert.equal(candidate.candidate, true)
  assert.equal((await (await page.request.get(enginePath)).json()).latestReleaseId, null)
  await write(releasePath, { requestId: randomUUID(), revision: 1 }, 422)
  await write(`${root}/settings`, { revision: 1, engineReleaseId: candidate.id }, 404, 'PUT')
  const investigation = await write('/api/runs', {
    projectId: project, requestId: randomUUID(), title: '候補版を指定できない', objective: '品質ゲート確認',
  })
  await write(`/api/runs/${investigation.id}/context?projectId=${project}`, {
    requestId: randomUUID(), engineReleaseId: candidate.id,
  }, 404)
  await write(`/api/runs/${investigation.id}/executions?projectId=${project}`, {
    requestId: randomUUID(),
  }, 503)
  const source = await write('/api/local-sources', {
    projectId: project, name: 'XXX4110G.jsp',
    content: [...Array(119).fill('合成データ'), 'XXX4110G 入力チェックは Java を呼び出す。'].join('\n'),
  })
  async function version(key, objective, expected) {
    const item = await write(`${root}/evals/cases`, { requestId: randomUUID(), key })
    return write(`${root}/evals/cases/${item.id}/versions`, {
      requestId: randomUUID(), objective, expected: { maxUnsupportedImpactClaims: 0, maxUnverifiedEvidence: 0, ...expected },
    })
  }
  const success = await version('eval-local-evidence-gate-positive', 'XXX4110G gate-positive', {
    requiredFindingEvidence: [{ targetRef: 'jsp-to-java', impactState: 'impact', sourceId: source.id, line: 120 }],
  })
  const failed = await version('eval-local-evidence-gate-wrong-line', 'XXX4110G の遷移', {
    requiredFindingEvidence: [{ targetRef: 'jsp-to-java', impactState: 'impact', sourceId: source.id, line: 1 }],
  })
  const abstention = await version('gate-abstention', '根拠不足なら配下を断定しない', { expectedResultKind: 'insufficient_evidence' })
  const evalPath = `${root}/evals/runs`
  async function evaluate(versions) {
    const run = await write(evalPath, {
      requestId: randomUUID(), baselineReleaseId: candidate.id, comparisonReleaseId: candidate.id,
      runtimeProfile: 'codex-app-server', caseVersionIds: versions, sourceMode: 'local_sources', sourceIds: [source.id],
    }, 202)
    let detail
    await expect.poll(async () => {
      detail = await (await page.request.get(`${evalPath}/${run.id}`)).json()
      return detail.evalRun.state
    }, { timeout: 20000 }).toMatch(/^(succeeded|failed)$/)
    assert.equal(detail.evalRun.state, 'succeeded', JSON.stringify(detail))
    assert.equal(detail.results.length, 4)
    return detail
  }
  const readyPolicy = { candidateReleaseId: candidate.id, maxLatencyMs: 20000, reviewedCaseVersionIds: [success.id, abstention.id] }
  const premature = await write(releasePath, {
    requestId: randomUUID(), revision: 1, promote: { ...readyPolicy, evalRunId: 99999999 },
  }, 422)
  assert.match(premature.error, /完了評価/)
  const negative = await evaluate([failed.id, abstention.id])
  const rejectCitation = await write(releasePath, {
    requestId: randomUUID(), revision: 1,
    promote: { ...readyPolicy, evalRunId: negative.evalRun.id, reviewedCaseVersionIds: [failed.id, abstention.id] },
  }, 422)
  assert.match(rejectCitation.error, /合格していません/)
  const measured = await evaluate([success.id, abstention.id])
  assert.ok(measured.results.every(item => item.status === 'passed' && item.detail.adapterElapsedMs > 0), JSON.stringify(measured.results))
  const wrongReview = await write(releasePath, {
    requestId: randomUUID(), revision: 1,
    promote: { ...readyPolicy, evalRunId: measured.evalRun.id, reviewedCaseVersionIds: [success.id, failed.id] },
  }, 422)
  assert.match(wrongReview.error, /ケース版 ID を一致/)
  const tooSlow = await write(releasePath, {
    requestId: randomUUID(), revision: 1,
    promote: { ...readyPolicy, evalRunId: measured.evalRun.id, maxLatencyMs: 1 },
  }, 422)
  assert.match(tooSlow.error, /実行時間/)

  await page.goto('/#/engines')
  await page.getByLabel('現在のプロジェクト').selectOption(project)
  await page.goto(`/#/engines/${engine.id}`)
  await page.getByRole('button', { name: '品質ゲートを確認' }).click()
  const dialog = page.getByRole('dialog', { name: `未公開候補 ${candidate.id} の品質ゲート` })
  await dialog.getByLabel('完了済み評価').selectOption(String(measured.evalRun.id))
  await dialog.getByLabel('ケースごとの実行時間の上限（ms）').fill('20000')
  await expect(dialog.getByRole('button', { name: '判定して公開' })).toBeDisabled()
  await dialog.getByLabel('この評価のケース版と期待結果を確認しました').check()
  const response = page.waitForResponse(item => item.request().method() === 'POST' && item.url().endsWith(releasePath))
  await dialog.getByRole('button', { name: '判定して公開' }).click()
  const promotedResponse = await response
  assert.equal(promotedResponse.status(), 201, await promotedResponse.text())
  const promoted = await promotedResponse.json()
  assert.equal(promoted.id, candidate.id)
  assert.equal(promoted.candidate, undefined)
  assert.equal(promoted.qualityGate.evalRunId, measured.evalRun.id)
  assert.equal(promoted.qualityGate.candidateContentHash, candidate.contentHash)
  assert.ok(promoted.qualityGate.caseResults.some(item => item.citationCase && item.matchedFindingEvidence === 1))
  assert.ok(promoted.qualityGate.caseResults.some(item => item.abstentionCase))
  assert.deepEqual(promoted.qualityGate.sourceIds, [source.id])
  await expect(page.getByText(`品質ゲート合格 ／ Evals #${measured.evalRun.id}`)).toBeVisible()
  await write(`${root}/settings`, { revision: 1, engineReleaseId: candidate.id }, 200, 'PUT')
  console.log('品質ゲート: 未公開候補は有効化・直接公開不可。出典、棄権、ケース版の確認、実測時間を満たした同一候補のみ公開。')
} finally {
  await browser.close()
}
