import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

// Loopback test instance with the deterministic execution adapter.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = `test-workflow-${randomUUID().slice(0, 8)}`
  const project = `/api/projects/${projectId}`
  async function api(method, path, data, status = 200) {
    const result = await page.request.fetch(path, { method, data })
    assert.equal(result.status(), status, await result.text())
    return result.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  await post('/api/projects', { projectId, requestId: randomUUID(), displayName: '工程評価の検証' })
  const profile = await post(`${project}/profiles`, { key: 'intake', name: '受付', requestId: randomUUID() })
  const version = await post(`${project}/profiles/${profile.id}/versions`, { requestId: randomUUID(), content: {
    domains: [{ id: 'intake', name: '受付領域', processes: [{ id: 'validate', name: '受付番号の確認' }] }],
  } })
  const objective = '受付番号の確認手順'
  const run = await post('/api/runs', { projectId, requestId: randomUUID(), title: objective, objective })
  const query = `?projectId=${projectId}`
  const root = `/api/runs/${run.id}`
  await post(`${root}/context${query}`, { requestId: randomUUID(), profileVersionId: version.id })
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  await page.getByRole('link', { name: objective, exact: true }).click()
  const workflow = page.getByRole('button', { name: '候補と工程評価', exact: true })
  await workflow.click()
  await page.getByRole('button', { name: '候補を追加' }).click()
  const candidateModal = page.getByRole('dialog', { name: '影響候補の記録' })
  await candidateModal.getByLabel('候補名').fill('受付チェック候補')
  await candidateModal.getByLabel('判断理由').fill('受付番号の入力条件を確認する。')
  await candidateModal.getByLabel('判定', { exact: true }).selectOption('impact')
  await candidateModal.getByRole('button', { name: '保存', exact: true }).click()
  const candidateRow = page.getByRole('row').filter({ hasText: '受付チェック候補' })
  await expect(candidateRow).toContainText('影響あり')

  await candidateRow.getByRole('button', { name: '候補を編集' }).click()
  const [candidate] = await api('GET', `${root}/candidates${query}`)
  await api('PATCH', `${root}/candidates/${candidate.id}${query}`, {
    revision: candidate.revision, target: candidate.target, impactState: 'unknown', rationale: '別の画面で更新した理由。',
  })
  await candidateModal.getByLabel('判断理由').fill('古い版から上書きしない。')
  await candidateModal.getByRole('button', { name: '保存', exact: true }).click()
  await expect(candidateModal.getByRole('alert')).toContainText('別の更新が保存されています')
  await candidateModal.getByRole('button', { name: '閉じる' }).click()
  await expect(candidateRow).toContainText('別の画面で更新した理由。')
  await expect(candidateRow).toContainText('版 2')

  await page.getByRole('button', { name: '工程評価を追加' }).click()
  const assessment = page.getByRole('dialog', { name: '工程評価の記録' })
  await assessment.getByLabel('固定計画の工程').selectOption('intake:validate')
  await expect(assessment.getByLabel('工程キー')).toHaveValue('intake:validate')
  await assessment.getByLabel('関連する影響候補').selectOption(String(candidate.id))
  await assessment.getByLabel('評価メモ').fill('担当者による確認が必要。')
  await assessment.getByRole('button', { name: '保存', exact: true }).click()
  const processRow = page.getByRole('row').filter({ hasText: '受付領域 ／ 受付番号の確認' })
  await expect(processRow).toContainText('担当者による確認が必要。')
  await page.reload()
  await workflow.click()
  await expect(processRow).toContainText('受付チェック候補')
  await processRow.getByRole('button', { name: '工程評価を編集' }).click()
  await assessment.getByLabel('評価メモ').fill('理由を追記した。')
  await assessment.getByRole('button', { name: '保存', exact: true }).click()
  await expect(processRow).toContainText('理由を追記した。')
  await expect(processRow).toContainText('版 2')
  await api('GET', `${root}/report${query}`, undefined, 422)

  const source = await post('/api/local-sources', { projectId, name: 'intake.md', content: '受付番号の確認手順：画面で入力する。\n受付番号の確認手順：後続へ渡す。' })
  const exec = await post(`${root}/executions${query}`, { requestId: randomUUID(), sourceIds: [source.id] }, 202)
  let detail
  await expect.poll(async () => {
    detail = await api('GET', `${root}/executions/${exec.id}${query}`)
    return detail.execution.status
  }).toBe('succeeded')
  const [finding] = detail.findings
  await post(`${root}/findings/${finding.id}/confirm${query}`, { requestId: randomUUID(), revision: finding.revision }, 200)
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByRole('button', { name: 'Markdown 出力' }).click(),
  ])
  const markdown = await readFile(await download.path(), 'utf-8')
  assert.match(markdown, /影響候補（確認用）/)
  assert.match(markdown, /受付チェック候補/)
  assert.match(markdown, /工程評価（確認用）/)
  assert.match(markdown, /理由を追記した。/)
  const archives = `${root}/archives${query}`
  const first = await post(archives, { requestId: randomUUID(), revision: 1 })
  const savedEvidence = first.report.evidence.find(item => item.source?.id === source.id)
  assert.ok(savedEvidence?.text.includes('受付番号'))
  assert.ok(first.report.findings.some(item => item.evidenceSequences.includes(savedEvidence.sequence)))
  await post(`${root}/review-submissions${query}`, {
    requestId: randomUUID(), archiveId: first.id, reason: '固定版の根拠を確認する。',
  })
  await post('/api/local-sources', { projectId, name: 'intake.md', content: '更新された資料は最初の版には存在しない。' })
  const [latestAssessment] = await api('GET', `${root}/assessments${query}`)
  await api('PUT', `${root}/assessments/intake%3Avalidate${query}`, {
    requestId: randomUUID(), revision: latestAssessment.revision, state: latestAssessment.state,
    candidateId: candidate.id, note: '新しい工程評価は旧版に混入しない。',
  })
  const latest = await post(archives, { requestId: randomUUID(), revision: 2 })
  assert.equal(latest.report.assessments[0].note, '新しい工程評価は旧版に混入しない。')
  assert.notEqual(latest.contentHash, first.contentHash)
  assert.deepEqual((await api('GET', archives)).find(item => item.id === first.id), first)

  await page.goto(`/#/reviews?run=${run.id}`)
  await page.getByRole('button', { name: '審査を開く', exact: true }).click()
  const review = page.getByRole('dialog', { name: 'ナレッジ登録申請の審査' })
  const archivedReport = review.getByRole('region', { name: '固定版の報告' })
  await expect(archivedReport).toContainText(first.contentHash)
  await expect(archivedReport).toContainText(`intake.md L${savedEvidence.source.line} ／ 版 #${source.id}`)
  await expect(archivedReport).toContainText(savedEvidence.text)
  await expect(archivedReport).toContainText('理由を追記した。')
  await expect(archivedReport).not.toContainText('新しい工程評価は旧版に混入しない。')
  const [fixedDownload] = await Promise.all([
    page.waitForEvent('download'),
    review.getByRole('button', { name: '固定版 JSON を保存' }).click(),
  ])
  assert.deepEqual(JSON.parse(await readFile(await fixedDownload.path(), 'utf-8')), first)
  await review.getByRole('button', { name: '承認を記録' }).click()
  await expect(page.getByRole('button', { name: '審査記録を開く' })).toBeVisible()
  await page.reload()
  await page.getByRole('button', { name: '審査記録を開く' }).click()
  await expect(archivedReport).toContainText(first.contentHash)
  console.log('製品モード: 最新 Run と異なる固定版の所見・出典と JSON を審査し、承認後も再表示')
  console.log('製品モード: 影響候補と工程評価、版競合、再読込、所見確定後の Markdown を確認')
} finally {
  await browser.close()
}
