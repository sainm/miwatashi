import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

assert.equal(process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION, '1', 'Use npm run verify:product')
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const root = '/api/projects/cis/knowledge/connections'
  const objective = '入力チェックの根拠を調べる。'
  async function json(url, data) {
    const response = data ? await page.request.post(url, { data }) : await page.request.get(url)
    assert.ok(response.ok(), await response.text())
    return response.json()
  }
  const connection = (await json(root)).find(item => item.refKey === 'synthetic-readonly')
    ?? await json(root, { requestId: randomUUID(), kind: 'external_kb', refKey: 'synthetic-readonly', displayName: '合成資料 MCP' })
  const snapshots = `${root}/${connection.id}/snapshots`
  const existing = await json(snapshots)
  const ids = {}
  for (const snapshotKey of ['synthetic-complete', 'synthetic-revised', 'synthetic-empty', 'synthetic-unavailable', 'synthetic-wrong-snapshot']) {
    ids[snapshotKey] = (existing.find(item => item.snapshotKey === snapshotKey)
      ?? await json(snapshots, { requestId: randomUUID(), snapshotKey })).id
  }
  const run = await json('/api/runs', { projectId: 'cis', requestId: randomUUID(), title: '合成 Snapshot 二版比較', objective })
  const runPath = `/api/runs/${run.id}`
  const evidencePath = `${runPath}/external-evidence?projectId=cis`
  const executionsPath = `${runPath}/executions?projectId=cis`
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  await page.goto(`/#/investigations/${run.id}`)
  const panel = page.getByRole('region', { name: 'Run の Snapshot 比較' })
  await expect(panel).toContainText('外部ナレッジ接続がこの Run に固定されていない')
  await json(`${runPath}/context?projectId=cis`, { requestId: randomUUID(), knowledgeConnectionId: connection.id })

  const beforeId = ids['synthetic-complete']
  const searchUrl = `${snapshots}/${beforeId}/search`
  const { hits } = await json(searchUrl, { query: objective })
  const hit = hits.find(item => item.sourceId === 'Check.java')
  assert.ok(hit)
  await json(evidencePath, {
    snapshotId: beforeId, locator: hit.locator, excerpt: hit.excerpt,
    verification: { connectionId: connection.id, sourceId: hit.sourceId, lookup: { kind: 'search', query: objective } },
  })
  const originalEvidence = await json(evidencePath)
  const originalRun = await json(`${runPath}?projectId=cis`)
  const originalExecutions = await json(executionsPath)

  const postUrls = []
  page.on('request', request => {
    if (request.method() === 'POST') postUrls.push(new URL(request.url()).pathname)
  })
  await page.reload()
  await panel.getByRole('button', { name: 'Snapshot 比較を開く' }).click()
  const baseline = panel.getByLabel('基準 Snapshot', { exact: true })
  const candidate = panel.getByLabel('比較 Snapshot', { exact: true })
  const query = panel.getByLabel('2 版で共通の検索語', { exact: true })
  const runComparison = panel.getByRole('button', { name: '固定した 2 版を比較', exact: true })
  const result = panel.getByRole('region', { name: 'Snapshot の比較結果', exact: true })
  const diffs = result.getByRole('table', { name: '2 版の検索結果の差分' })
  const saved = result.getByRole('table', { name: '保存済み引用の照合' })
  await expect(baseline).toHaveValue(String(beforeId))
  await expect(query).toHaveValue(objective)
  await expect(runComparison).toBeDisabled()
  await expect(panel.getByRole('region', { name: 'Snapshot の比較結果' })).toHaveCount(0)

  const openAgainst = async key => {
    await candidate.selectOption(String(ids[key]))
    await expect(result).toHaveCount(0)
    await runComparison.click()
    await expect(result).toBeVisible()
  }
  await openAgainst('synthetic-revised')
  const sameLocatorDiff = diffs.getByRole('row').filter({ hasText: 'Check.java:1' })
  await expect(sameLocatorDiff).toContainText(hit.excerpt)
  await expect(sameLocatorDiff).toContainText('checkRule は更新された入力条件を参照する。')
  await expect(sameLocatorDiff).toContainText('抜粋が変化')
  await expect(diffs.getByRole('row').filter({ hasText: 'screen.jsp:1' })).toContainText('抜粋が一致')
  await expect(diffs.getByRole('row').filter({ hasText: 'schema.sql:1' })).toContainText('基準版の検索結果のみ')
  await expect(diffs.getByRole('row').filter({ hasText: 'notes.md:1' })).toContainText('比較版の検索結果のみ')
  await expect(saved).toContainText('保存済みの抜粋と一致')
  await expect(saved).toContainText('同じ出典位置で抜粋が異なる・要再確認')

  await openAgainst('synthetic-empty')
  await expect(result).toContainText('検索成功・0 件')
  await expect(saved).toContainText('この検索では再取得できず・要再確認')
  await expect(result).toContainText('削除や不存在を意味しません')

  for (const key of ['synthetic-unavailable', 'synthetic-wrong-snapshot']) {
    await openAgainst(key)
    await expect(result).toContainText('検索結果の差分は確定できません')
    await expect(diffs.getByRole('row').filter({ hasText: 'Check.java:1' })).toContainText('片方の取得不可・差分未確認')
    await expect(saved).toContainText('取得不可・未確認')
    await expect(result).not.toContainText('基準版の検索結果のみ')
  }

  await baseline.selectOption(String(ids['synthetic-wrong-snapshot']))
  await expect(runComparison).toBeDisabled()
  await baseline.selectOption(String(beforeId))
  await query.fill('対象外の合成キーワード')
  await openAgainst('synthetic-empty')
  await expect(result.getByText('検索成功・0 件')).toHaveCount(2)
  await expect(diffs).toHaveCount(0)
  await query.fill('入力チェック')
  await expect(result).toHaveCount(0)

  assert.equal(postUrls.length, 10)
  assert.ok(postUrls.every(url => url.startsWith(`${snapshots}/`) && url.endsWith('/search')), JSON.stringify(postUrls))
  assert.deepEqual(await json(evidencePath), originalEvidence)
  assert.deepEqual(await json(`${runPath}?projectId=cis`), originalRun)
  assert.deepEqual(await json(executionsPath), originalExecutions)
  console.log('Run の Snapshot 比較：差分・0 件・取得不可・誤った版・検索語の変更、Run と保存引用の不変性を確認')
} finally {
  await browser.close()
}
