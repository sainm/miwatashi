import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = `review-${randomUUID().slice(0, 8)}`
  const foreign = `${projectId}-foreign`
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), status, await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  for (const id of [projectId, foreign]) {
    await post('/api/projects', { projectId: id, displayName: id, requestId: randomUUID() })
  }
  const name = 'review-input.md'
  const src = (content, project = projectId) => post('/api/local-sources', { projectId: project, name, content })
  const before = await src('入力項目\n上限20\n確認\n')
  const after = await src('入力項目\n上限30\n確認\n')
  const foreignVersion = await src('別プロジェクトの入力項目\n', foreign)
  const makeRun = title => post('/api/runs', { projectId, requestId: randomUUID(), title, objective: title })
  const run = await makeRun('入力上限変更レビュー')
  const otherRun = await makeRun('別 Run')
  const query = `?projectId=${projectId}`
  const paths = id => `/api/runs/${id}`
  const root = paths(run.id)
  const write = `${root}/change-reviews${query}`
  const scoped = `${write}&beforeId=${before.id}&afterId=${after.id}`
  const fields = { target: { label: '入力検証クラス' }, impactState: 'impact', rationale: '上限値を参照している。' }
  const addCandidate = id => post(`${paths(id)}/candidates${query}`, { ...fields, kind: 'technical_asset', requestId: randomUUID() })
  const candidate = await addCandidate(run.id)
  const other = await addCandidate(otherRun.id)
  const body = {
    beforeId: before.id, afterId: after.id, sourceId: after.id, sourceLine: 2,
    candidateId: candidate.id, candidateRevision: 1, decision: 'confirmed', reason: '設定値と検証クラスの参照を確認',
  }
  assert.deepEqual(await api('GET', scoped), { reviews: [], truncated: false })
  await post(write, body, 422) // evidence absent
  await post(write, { ...body, candidateId: other.id }, 404)
  await post(write, { ...body, afterId: foreignVersion.id, sourceId: foreignVersion.id }, 404)
  await api('GET', `${write}&beforeId=${before.id}&afterId=${foreignVersion.id}`, undefined, 404)
  await post(`${root}/evidence${query}`, { sourceId: after.id, line: 1 })
  await post(write, { ...body, sourceLine: 1 }, 400) // unchanged line, even though attached

  await page.goto('/#/explore')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  await page.getByLabel('根拠を追加する調査', { exact: true }).selectOption(String(run.id))
  const diff = page.getByRole('region', { name: 'ローカル資料の版差分' })
  await diff.getByLabel('比較する資料名').selectOption(name)
  await diff.getByRole('button', { name: '差分を表示' }).click()
  const added = diff.getByRole('row').filter({ hasText: '上限30' })
  const [evidenceResponse] = await Promise.all([
    page.waitForResponse(response => response.url().includes(`${root}/evidence?`) && response.request().method() === 'POST'),
    added.getByRole('button', { name: '根拠に追加' }).click(),
  ])
  assert.equal(evidenceResponse.status(), 201)
  const evidence = await evidenceResponse.json()
  const checklist = page.getByRole('region', { name: '変更レビュー・チェックリスト' })
  await checklist.getByLabel('審査する変更行').selectOption(`${after.id}:2`)
  await checklist.getByLabel('審査する影響候補').selectOption(String(candidate.id))
  await checklist.getByLabel('変更レビューの判定').selectOption(body.decision)
  await checklist.getByLabel('変更レビューの理由').fill(body.reason)
  await checklist.getByRole('button', { name: '変更レビューを記録' }).click()
  const history = checklist.getByRole('table', { name: '固定版の変更審査記録' })
  await expect(history).toContainText(body.reason)
  await expect(history).toContainText(`根拠 #${evidence.sequence}`)
  await expect(history).toContainText('上限30')
  const [saved] = (await api('GET', scoped)).reviews
  assert.equal(saved.candidateRevision, 1)
  assert.equal(saved.candidateState, 'impact')
  assert.equal(saved.reviewerId, 'local-user')
  assert.equal(saved.evidenceSequence, evidence.sequence)
  assert.equal((await post(write, body, 200)).id, saved.id)
  await post(write, { ...body, reason: '新しい理由で上書き' }, 422)
  const third = await src('入力項目\n上限40\n確認\n')
  const amended = await api('PATCH', `${root}/candidates/${candidate.id}${query}`, {
    ...fields, rationale: '参照箇所の再確認が必要。', impactState: 'unknown', revision: 1,
  })
  await post(`${root}/evidence${query}`, { sourceId: before.id, line: 2 })
  await post(write, { ...body, sourceId: before.id }, 409)
  await checklist.getByRole('button', { name: '候補と判定を再取得' }).click()
  await expect(history).toContainText('旧版の判定・再審査が必要')
  assert.equal((await api('GET', `${write}&beforeId=${after.id}&afterId=${third.id}`)).reviews.length, 0)
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    checklist.getByRole('button', { name: 'チェックリストを保存（JSON）' }).click(),
  ])
  const report = JSON.parse(await readFile(await download.path(), 'utf8'))
  assert.equal(report.after.id, after.id)
  assert.equal(report.reviews[0].candidateRationale, fields.rationale)
  assert.equal(report.rows.filter(row => row.reviewIds.length).length, 1)
  await post(write, { ...body, candidateRevision: amended.revision, decision: 'needs_more_evidence', reason: '参照元を追加調査する。' }, 200)
  assert.equal((await api('GET', scoped)).reviews.length, 2)
  console.log('製品モード: 固定した差分・根拠・候補・審査結果、別 Run と無変更行の拒否、旧候補版の非上書き、JSON 出力')
} finally {
  await browser.close()
}
