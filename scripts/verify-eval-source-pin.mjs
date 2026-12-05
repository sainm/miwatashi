import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Dedicated loopback development instance with MIWATASHI_EXECUTION_ADAPTER=fixture.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const project = `test-eval-${randomUUID().slice(0, 8)}`
  const root = `/api/projects/${project}`
  async function write(path, data, expected = 201, method = 'POST') {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  await write('/api/projects', { projectId: project, displayName: '固定資料 Evals 検証', requestId: randomUUID() })
  const draft = {
    objective: '受付番号の影響', layers: '画面', relations: 'uses', steps: 12, depth: 3,
    viewpoints: ['入力工程'], evidence: '原文を引用', completion: '要確認を残す',
  }
  const engine = await write(`${root}/engines`, { name: '評価用 Engine', requestId: randomUUID(), draft })
  const enginePath = `${root}/engines/${engine.id}`
  await write(`${enginePath}/validations`, { revision: 1 }, 200)
  const baseline = await write(`${enginePath}/releases`, { revision: 1, requestId: randomUUID() })
  await write(enginePath, { revision: 1, draft: { ...draft, depth: 2 } }, 200, 'PATCH')
  await write(`${enginePath}/validations`, { revision: 2 }, 200)
  const comparison = await write(`${enginePath}/releases`, { revision: 2, requestId: randomUUID() })
  const objective = '受付番号を任意にした場合の影響'
  const initial = await write('/api/local-sources', {
    projectId: project, name: '受付.md', content: '受付番号は必須。\n受付番号を後続工程に連携する。',
  })
  const replacement = await write('/api/local-sources', {
    projectId: project, name: '受付.md', content: '改訂版には対象の記述がありません。',
  })
  assert.notEqual(initial.id, replacement.id)
  async function version(key, expected) {
    const evalCase = await write(`${root}/evals/cases`, { key, requestId: randomUUID() })
    return write(`${root}/evals/cases/${evalCase.id}/versions`, { objective, expected, requestId: randomUUID() })
  }
  const supported = await version('fixed-old-source', { minVerifiedEvidence: 2, expectedResultKind: 'findings_proposed', maxUnverifiedEvidence: 0 })
  const agent = await version('agent-only-abstention', { requiredTaskKinds: ['plan'], expectedResultKind: 'source_unavailable', maxUnverifiedEvidence: 0 })
  const noMatch = await version('readable-but-no-hits', { expectedResultKind: 'no_match' })
  const common = { baselineReleaseId: baseline.id, comparisonReleaseId: comparison.id, runtimeProfile: 'fixture' }
  const evals = `${root}/evals/runs`
  async function results(run) {
    let detail
    await expect.poll(async () => {
      detail = await (await page.request.get(`${evals}/${run.id}`)).json()
      return detail.evalRun.state
    }).toMatch(/^(succeeded|failed)$/)
    assert.equal(detail.evalRun.state, 'succeeded')
    assert.equal(detail.results.length, 2)
    assert.deepEqual(new Set(detail.results.map(item => item.side)), new Set(['baseline', 'comparison']))
    return detail
  }
  const requestId = randomUUID()
  const pinned = await write(evals, { ...common, requestId, caseVersionIds: [supported.id], sourceMode: 'local_sources', sourceIds: [initial.id] }, 202)
  assert.deepEqual(pinned.sourceIds, [initial.id])
  const checked = await results(pinned)
  assert.ok(checked.results.every(item => item.status === 'passed'
    && item.detail.sourceIds[0] === initial.id
    && item.detail.verifiedEvidenceCount === 2 && item.detail.unverifiedEvidenceCount === 0))
  await write(evals, { ...common, requestId, caseVersionIds: [supported.id], sourceMode: 'local_sources', sourceIds: [replacement.id] }, 409)
  const abstention = await write(evals, { ...common, requestId: randomUUID(), caseVersionIds: [agent.id], sourceMode: 'agent_only' }, 202)
  assert.deepEqual(abstention.sourceIds, [])
  assert.ok((await results(abstention)).results.every(item => item.status === 'passed' && item.detail.resultKind === 'source_unavailable'))
  const latest = await write(evals, { ...common, requestId: randomUUID(), caseVersionIds: [noMatch.id] }, 202)
  assert.deepEqual(latest.sourceIds, [replacement.id])
  assert.ok((await results(latest)).results.every(item => item.status === 'passed' && item.detail.resultKind === 'no_match'))
  await write(evals, { ...common, requestId: randomUUID(), caseVersionIds: [noMatch.id], sourceIds: [999999991] }, 404)

  const revised = await write(`${root}/evals/cases/${supported.caseId}/versions`, {
    objective: '改訂版では別の対象を評価する', expected: { expectedResultKind: 'no_match' }, requestId: randomUUID(),
  })
  assert.notEqual(revised.id, supported.id)
  await page.goto('/#/evals')
  await page.getByLabel('現在のプロジェクト').selectOption(project)
  const caseRow = page.getByRole('row').filter({ hasText: 'fixed-old-source' })
  await caseRow.getByRole('button', { name: '版の履歴' }).click()
  const history = page.getByRole('dialog', { name: '「fixed-old-source」の版の履歴' })
  await expect(history.getByText(revised.objective)).toBeVisible()
  const originalVersion = history.locator('section').filter({ hasText: objective })
  await expect(originalVersion.getByText('minVerifiedEvidence')).toBeVisible()
  await originalVersion.getByRole('button', { name: 'この版で評価' }).click()
  await history.getByRole('button', { name: '閉じる' }).click()
  await expect(page.getByRole('checkbox', { name: 'fixed-old-source v1', exact: true })).toBeChecked()
  const line = page.getByRole('row').filter({ has: page.getByText(`#${pinned.id}`, { exact: true }) })
  await line.getByRole('button', { name: /結果を見る|表示中/ }).click()
  await expect(page.getByText(`固定資料版 ID：${initial.id}`)).toBeVisible()
  await expect(page.getByText('baseline：合格 1/1、実行エラー 0、評価不能 0')).toBeVisible()
  await expect(page.getByText('照合済み出典 2 件 ／ 照合できない出典 0 件')).toHaveCount(2)
  await page.getByRole('button', { name: '同じ条件で再実行' }).click()
  const replayDialog = page.getByRole('dialog', { name: `実行 #${pinned.id} と同じ条件で再実行` })
  await expect(replayDialog.getByText(`固定ケース版 ID：${supported.id}`)).toBeVisible()
  const replayResponse = page.waitForResponse(response => response.url().endsWith(`${evals}/${pinned.id}/replays`))
  await replayDialog.getByRole('button', { name: '再実行を登録' }).click()
  const response = await replayResponse
  assert.equal(response.status(), 202)
  const replay = await response.json()
  assert.notEqual(replay.id, pinned.id)
  for (const field of ['sourceMode', 'sourceIds', 'baselineReleaseId', 'comparisonReleaseId', 'runtimeProfile', 'caseVersionIds']) {
    assert.deepEqual(replay[field], pinned[field], field)
  }
  assert.ok((await results(replay)).results.every(item => item.status === 'passed' && item.caseVersionId === supported.id
    && item.detail.sourceIds[0] === initial.id))
  await expect(page.getByRole('heading', { name: `実行 #${replay.id} の結果` })).toBeVisible()
  console.log('製品モード: ケース履歴から旧版を選択し、元のケース・資料・Engine 版で再実行')
  console.log('製品モード: 固定旧版・Agent 単体・成功ゼロ件を 3 組×両 side で確認。版と出典数を表示')
} finally {
  await browser.close()
}
