import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

// Disposable PostgreSQL and deterministic local fixture only.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = `report-scope-${randomUUID().slice(0, 8)}`
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), status, await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  await post('/api/projects', { projectId, requestId: randomUUID(), displayName: '実行単位の報告' })
  const oldQuote = '受付番号は旧条件のみ適用する。'
  const newQuote = '受付番号は新条件で適用する。'
  const name = '受付仕様.md'
  const source = content => post('/api/local-sources', { projectId, name, content })
  const old = await source(`${oldQuote}\n受付番号の旧手順を確認する。`)
  const next = await source(`${newQuote}\n受付番号の新手順を確認する。`)
  const zero = await source('変更された仕様書に関連する記述はありません。')
  const run = await post('/api/runs', { projectId, requestId: randomUUID(), title: '実行単位の報告', objective: '受付番号' })
  const query = `?projectId=${projectId}`
  const root = `/api/runs/${run.id}`
  const report = `${root}/report${query}`
  const archive = `${root}/archives${query}`
  const execution = async sourceIds => {
    const created = await post(`${root}/executions${query}`, { requestId: randomUUID(), sourceIds }, 202)
    let detail
    await expect.poll(async () => {
      detail = await api('GET', `${root}/executions/${created.id}${query}`)
      return detail.execution.status
    }).toBe('succeeded')
    return detail
  }
  const confirm = f => post(`${root}/findings/${f.id}/confirm${query}`, { revision: f.revision, requestId: randomUUID() }, 200)
  await api('GET', report, undefined, 422)
  const first = await execution([old.id])
  const [oldFinding] = first.findings
  await confirm(oldFinding)
  const archivedRequest = { requestId: randomUUID(), revision: 1, executionId: first.execution.id }
  const firstArchive = await post(archive, archivedRequest)
  assert.equal(firstArchive.report.execution.id, first.execution.id)
  assert.deepEqual(firstArchive.report.execution.sourceIds, [old.id])
  assert.ok(firstArchive.report.evidence.some(event => event.text === oldQuote))

  const second = await execution([next.id])
  const [newFinding] = second.findings
  await api('GET', report, undefined, 422)
  await post(archive, { requestId: randomUUID() }, 422)
  assert.deepEqual(await post(archive, archivedRequest), firstArchive) // idempotent after rerun
  const historical = await api('GET', `${report}&executionId=${first.execution.id}`)
  assert.deepEqual(historical.findings.map(finding => finding.id), [oldFinding.id])
  const revised = await api('PATCH', `${root}/findings/${newFinding.id}${query}`, {
    revision: newFinding.revision, rationale: '改訂後は影響なしと判定した。', target: newFinding.target,
    impactState: 'no_impact', openQuestions: [], evidenceSequences: newFinding.evidenceSequences,
  })
  await confirm(revised)
  await post(archive, { requestId: randomUUID(), executionId: first.execution.id }, 409)
  const latest = await api('GET', report)
  assert.deepEqual(latest.findings.map(finding => [finding.id, finding.impactState]), [[newFinding.id, 'no_impact']])
  assert.deepEqual(latest.execution.sourceIds, [next.id])
  assert.ok(latest.evidence.some(event => event.text === newQuote))
  assert.ok(latest.evidence.every(event => event.text !== oldQuote))
  const secondArchive = await post(archive, { requestId: randomUUID(), revision: 2, executionId: second.execution.id })
  assert.deepEqual(secondArchive.report.findings.map(finding => finding.id), [newFinding.id])
  assert.deepEqual((await api('GET', archive))[0], firstArchive)

  // Browser download must include the exact quote and exclude the other execution.
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  await page.goto(`/#/investigations/${run.id}`)
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByRole('button', { name: 'Markdown 出力' }).click(),
  ])
  const markdown = await readFile(await download.path(), 'utf8')
  assert.ok(markdown.includes(newQuote) && markdown.includes('実行 #' + second.execution.id))
  assert.ok(!markdown.includes(oldQuote))
  await page.goto(`/#/reviews?run=${run.id}`)
  await page.getByRole('row').filter({ hasText: 'revision 1' }).getByRole('button', { name: '固定版を見る' }).click()
  const [frozen] = await Promise.all([
    page.waitForEvent('download'), page.getByRole('button', { name: '固定版 Markdown を保存' }).click(),
  ])
  const frozenMarkdown = await readFile(await frozen.path(), 'utf8')
  assert.ok(frozenMarkdown.includes(oldQuote) && frozenMarkdown.includes(firstArchive.contentHash))
  assert.ok(!frozenMarkdown.includes(newQuote))

  const outcome = await execution([zero.id])
  const outcomeReport = await api('GET', report)
  assert.equal(outcomeReport.outcomeOnly, true)
  assert.equal(outcomeReport.execution.id, outcome.execution.id)
  assert.equal(outcomeReport.execution.resultKind, 'no_match')
  assert.deepEqual(outcomeReport.findings, [])
  const outcomeArchive = await post(archive, { requestId: randomUUID(), revision: 3 })
  await post(`${root}/review-submissions${query}`, {
    requestId: randomUUID(), archiveId: outcomeArchive.id, reason: '結果のみのため拒否すべき。',
  }, 422)
  const unavailable = await execution([])
  const unavailableReport = await api('GET', report)
  assert.equal(unavailableReport.outcomeOnly, true)
  assert.equal(unavailableReport.execution.id, unavailable.execution.id)
  assert.equal(unavailableReport.execution.resultKind, 'source_unavailable')
  assert.deepEqual(unavailableReport.findings, [])
  assert.equal((await api('GET', `${report}&executionId=${outcome.execution.id}`)).execution.resultKind, 'no_match')
  console.log('報告スコープ: 反対判定を実行単位に分離、未確認の最新版で旧判定に切替不可、固定 Markdown の出典、結果のみは承認申請不可。')
} finally {
  await browser.close()
}
