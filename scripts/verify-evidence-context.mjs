import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Loopback integration test with synthetic records and the deterministic execution adapter.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), status, await response.text())
    return { body: await response.json(), headers: response.headers() }
  }
  const post = async (path, data, status = 201) => (await api('POST', path, data, status)).body
  const addProject = async name => {
    const projectId = `context-${randomUUID().slice(0, 8)}`
    await post('/api/projects', { projectId, requestId: randomUUID(), displayName: name })
    return projectId
  }
  const projectId = await addProject('固定資料の前後行')
  const otherProject = await addProject('別のプロジェクト')
  const query = `?projectId=${projectId}`
  const objective = '受付番号'
  const run = await post('/api/runs', { projectId, requestId: randomUUID(), title: '固定資料の調査', objective })
  const root = `/api/runs/${run.id}`
  const connectionPath = `/api/projects/${projectId}/knowledge/connections`
  const connection = await post(connectionPath, { requestId: randomUUID(), kind: 'snapshot_import', refKey: 'synthetic-evidence-context', displayName: '合成外部資料' })
  const external = await post(`${connectionPath}/${connection.id}/snapshots`, { requestId: randomUUID(), snapshotKey: 'snapshot-original' })
  await post(`${root}/context${query}`, { requestId: randomUUID(), knowledgeConnectionId: connection.id })
  await post(`${root}/external-evidence${query}`, { snapshotId: external.id, locator: 'manual-doc#L13', excerpt: '保存済みの外部抜粋' })

  const beforeText = '前の行にだけある固定文脈'
  const afterText = '後の行にだけある固定文脈'
  const quote = '受付番号の入力条件は固定。'
  const content = ['先頭', '二行目', '三行目', 'あ'.repeat(1201), beforeText, quote,
    '受付番号を次工程へ連携。', afterText, '九行目', '十行目', '十一行目', '末尾'].join('\r\n') + '\r\n'
  const sourceName = 'Trace.java'
  const before = await post('/api/local-sources', { projectId, name: sourceName, content })
  const exec = await post(`${root}/executions${query}`, { requestId: randomUUID(), sourceIds: [before.id] }, 202)
  let detail
  await expect.poll(async () => {
    detail = (await api('GET', `${root}/executions/${exec.id}${query}`)).body
    return detail.execution.status
  }).toBe('succeeded')
  const [finding] = detail.findings
  assert.ok(finding, JSON.stringify(detail))
  await post(`${root}/findings/${finding.id}/confirm${query}`, { requestId: randomUUID(), revision: finding.revision }, 200)
  const archivePath = `${root}/archives${query}`
  const archive = await post(archivePath, { requestId: randomUUID(), executionId: exec.id, revision: 1 })
  const saved = archive.report.evidence.find(item => item.source?.id === before.id && item.source.line === 6)
  assert.ok(saved)
  const after = await post('/api/local-sources', { projectId, name: sourceName, content: '別の版の内容：最新テキストのみ。' })
  assert.notEqual(after.id, before.id)
  const laterEvidence = await post(`${root}/evidence${query}`, { sourceId: before.id, line: 10 })
  const note = await post(`${root}/notes${query}`, { requestId: randomUUID(), text: '根拠ではないメモ' })
  const unrelated = await post('/api/runs', { projectId, requestId: randomUUID(), title: '別 Run', objective })
  const originalContext = `${root}/evidence/${saved.sequence}/context`
  const fixed = (await api('GET', `${originalContext}${query}`)).body
  assert.equal(fixed.source.id, before.id)
  assert.equal(fixed.source.name, sourceName)
  assert.equal(fixed.anchorLine, 6)
  assert.equal(fixed.lines.length, 11)
  assert.deepEqual(fixed.lines.find(row => row.line === 6), { line: 6, text: quote, clipped: false })
  assert.equal(fixed.lines.find(row => row.line === 4)?.clipped, true)
  assert.equal(fixed.omittedBefore, false)
  assert.equal(fixed.omittedAfter, true)
  const frozen = await api('GET', `${originalContext}${query}&archiveId=${archive.id}`)
  assert.deepEqual(frozen.body, fixed)
  assert.equal(frozen.headers['cache-control'], 'no-store')
  await api('GET', `${originalContext}?projectId=${otherProject}`, undefined, 404)
  await api('GET', `${originalContext}?projectId=context-nonmember`, undefined, 404)
  await api('GET', `/api/runs/${unrelated.id}/evidence/${saved.sequence}/context${query}`, undefined, 404)
  await api('GET', `${root}/evidence/${note.sequence}/context${query}`, undefined, 404)
  await api('GET', `${root}/evidence/${laterEvidence.sequence}/context${query}&archiveId=${archive.id}`, undefined, 404)
  await api('GET', `${originalContext}${query}&archiveId=0`, undefined, 400)

  const linkedName = `${sourceName} L6 ／ 版 #${before.id} の固定資料を見る`
  const dialog = page.getByRole('dialog', { name: '根拠の固定資料', exact: true })
  const checkContext = async () => {
    const lines = dialog.getByRole('table', { name: '固定した資料版の前後の行' })
    await expect(lines).toContainText(beforeText)
    await expect(lines.getByRole('row').filter({ hasText: '引用行' })).toContainText(quote)
    await expect(lines).toContainText(afterText)
    await expect(lines).not.toContainText('最新テキスト')
    await expect(dialog).toContainText(`資料版 #${before.id}`)
  }
  const closeDialog = () => dialog.getByRole('button', { name: '閉じる', exact: true }).click()
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  await page.goto(`/#/investigations/${run.id}`)
  await page.getByRole('button', { name: linkedName, exact: true }).click()
  await checkContext()
  await closeDialog()

  const externalDetails = page.getByText('manual-doc#L13 ／ snapshot-original', { exact: true })
  await externalDetails.click()
  const externalRequests = []
  const observe = request => {
    const path = new URL(request.url()).pathname
    if (path.startsWith('/api/') && /\/(context|search|graph)$/.test(path)) externalRequests.push(path)
  }
  page.on('request', observe)
  await page.getByRole('button', { name: 'manual-doc#L13 の固定資料を見る', exact: true }).click()
  await expect(dialog).toContainText('snapshot-original')
  await expect(dialog).toContainText('保存済みの外部抜粋')
  await expect(dialog).toContainText('接続先には照会しません。')
  await closeDialog()
  page.off('request', observe)
  assert.deepEqual(externalRequests, [])

  await page.getByRole('button', { name: '実行と所見', exact: true }).click()
  await page.getByRole('button', { name: /受付内容の入力/ }).click()
  await page.getByRole('button', { name: linkedName, exact: true }).click()
  await checkContext()
  await closeDialog()

  await page.goto(`/#/reviews?run=${run.id}`)
  await page.getByRole('button', { name: '固定版を見る', exact: true }).click()
  const archived = page.getByRole('dialog', { name: 'アーカイブの確認', exact: true })
  await expect(archived).toContainText(archive.contentHash)
  const started = page.waitForResponse(response => response.url().includes(`/${saved.sequence}/context`) && response.url().includes(`archiveId=${archive.id}`))
  await archived.getByRole('button', { name: linkedName, exact: true }).click()
  assert.equal((await started).status(), 200)
  await checkContext()
  await closeDialog()
  await expect(archived).toBeVisible()
  assert.deepEqual((await api('GET', archivePath)).body, [archive])
  console.log('固定根拠の文脈: Run・所見・アーカイブで旧版の前後行を表示し、別プロジェクト・未保存根拠を拒否。外部引用の再照会なし。')
} finally {
  await browser.close()
}
