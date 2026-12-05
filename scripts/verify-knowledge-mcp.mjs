import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Run only against the loopback development instance with the synthetic MCP fixture.
const base = 'http://127.0.0.1:4319'
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: base })
  const root = '/api/projects/cis/knowledge/connections'
  async function post(path, data) {
    const response = await page.request.post(path, { data })
    assert.ok(response.ok(), await response.text())
    return response.json()
  }
  const connection = await post(root, { requestId: 'verify-mcp-connection', kind: 'external_kb', refKey: 'synthetic-readonly', displayName: '合成資料 MCP' })
  const snapshots = {}
  for (const snapshotKey of ['synthetic-complete', 'synthetic-empty', 'synthetic-unavailable', 'synthetic-partial']) {
    snapshots[snapshotKey] = await post(`${root}/${connection.id}/snapshots`, { requestId: snapshotKey, snapshotKey })
  }
  await page.goto('/#/explore')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  await page.getByLabel('ナレッジ接続').selectOption({ label: '合成資料 MCP' })
  const scope = page.getByLabel('検索対象のスナップショット')
  const query = '入力チェックはどこですか。'
  const output = page.getByRole('region', { name: '外部ナレッジの検索結果' })
  for (const [snapshot, expected, rows] of [
    ['synthetic-complete', 'screen.jsp:1', 4],
    ['synthetic-empty', '選択した版では 0 件', 0],
    ['synthetic-unavailable', '取得不可', 0],
  ]) {
    await scope.selectOption({ label: snapshot })
    await page.getByLabel('外部ナレッジの検索語').fill(query)
    const responsePromise = page.waitForResponse(response => response.url().endsWith('/search') && response.request().method() === 'POST')
    await page.getByRole('button', { name: '外部ナレッジを検索' }).click()
    const response = await responsePromise
    assert.equal(response.headers()['cache-control'], 'no-store')
    await expect(output).toContainText(snapshot)
    await expect(output).toContainText(expected)
    await expect(output.getByRole('row')).toHaveCount(rows)
  }
  const graph = page.getByRole('region', { name: '外部ナレッジの関係探索' })
  for (const [snapshot, sourceId, depth, expected, rows] of [
    ['synthetic-complete', 'screen.jsp', '2', 'schema.sql', 3],
    ['synthetic-complete', 'screen.jsp', '1', 'Check.java', 2],
    ['synthetic-complete', 'schema.sql', '2', '関係は 0 件', 0],
    ['synthetic-partial', 'screen.jsp', '2', 'DB 定義を取得できません', 2],
  ]) {
    await scope.selectOption({ label: snapshot })
    await page.getByRole('button', { name: '外部ナレッジを検索' }).click()
    await expect(output).toContainText(snapshot)
    await graph.getByLabel('探索の起点').selectOption(sourceId)
    await graph.getByLabel('探索の深さ').selectOption(depth)
    await graph.getByRole('button', { name: '関係を探索' }).click()
    await expect(graph).toContainText(expected)
    await expect(graph.getByRole('row')).toHaveCount(rows)
    if (rows > 0) {
      await expect(graph.getByRole('img', { name: '固定版の関係グラフ' })).toBeVisible()
      await expect(graph.locator('summary').first()).toContainText('screen.jsp:1')
      await expect(graph.getByRole('row').nth(1)).toContainText('Check.java')
      if (rows === 3) {
        await expect(graph.getByRole('row').nth(2)).toContainText('schema.sql')
        await expect(graph.locator('summary').nth(1)).toContainText('Check.java:1')
      } else {
        await expect(graph.getByRole('row').nth(1)).not.toContainText('schema.sql')
      }
    }
  }
  const verifyExecution = process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION === '1'
  let engineReleaseId
  if (verifyExecution) {
    const enginePath = '/api/projects/cis/engines'
    const draft = {
      objective: '入力チェックを確認', layers: '画面、Java、DB', relations: 'depends_on',
      dynamic: true, replan: false, steps: 12, depth: 3,
      viewpoints: ['入力工程'], evidence: '原文を引用。', completion: '要確認を残す。',
      refs: [], budget: { maxSteps: 12 },
    }
    const engine = await post(enginePath, { requestId: randomUUID(), name: `合成引用の試験エンジン ${randomUUID()}`, draft })
    await post(`${enginePath}/${engine.id}/validations`, { revision: 1 })
    engineReleaseId = (await post(`${enginePath}/${engine.id}/releases`, { requestId: randomUUID(), revision: 1 })).id
  }
  async function newRun(pinned = true, objective = query) {
    const record = await post('/api/runs', { projectId: 'cis', requestId: randomUUID(), title: '外部根拠の受入検証', objective })
    if (pinned) await post(`/api/runs/${record.id}/context?projectId=cis`, { requestId: randomUUID(), knowledgeConnectionId: connection.id, engineReleaseId })
    return record.id
  }
  const runId = await newRun()
  const evidencePath = `/api/runs/${runId}/external-evidence?projectId=cis`
  await page.reload()
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  await page.getByLabel('ナレッジ接続').selectOption({ label: '合成資料 MCP' })
  await page.getByLabel('外部根拠を追加する調査').selectOption(String(runId))
  await scope.selectOption({ label: 'synthetic-complete' })
  await page.getByLabel('外部ナレッジの検索語').fill(query)
  await page.getByRole('button', { name: '外部ナレッジを検索' }).click()
  await expect(output).toContainText('synthetic-complete')
  const { hits } = await (await page.request.post(`${root}/${connection.id}/snapshots/${snapshots['synthetic-complete'].id}/search`, { data: { query } })).json()
  const hit = hits[0]
  const body = {
    snapshotId: snapshots['synthetic-complete'].id, locator: hit.locator, excerpt: hit.excerpt,
    verification: { connectionId: connection.id, sourceId: hit.sourceId, lookup: { kind: 'search', query } },
  }
  const assertStatus = async (path, data, expected) => {
    const response = await page.request.post(path, { data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  await assertStatus(evidencePath, { ...body, excerpt: '接続先には存在しない抜粋' }, 409)
  const empty = await page.request.get(evidencePath)
  assert.equal(empty.headers()['cache-control'], 'no-store')
  assert.deepEqual(await empty.json(), [])
  await assertStatus(evidencePath, { ...body, snapshotId: snapshots['synthetic-unavailable'].id }, 503)
  const unboundRun = await newRun(false)
  await assertStatus(`/api/runs/${unboundRun}/external-evidence?projectId=cis`, body, 409)
  await output.getByRole('row').filter({ hasText: hit.locator }).getByRole('button', { name: '外部根拠を追加' }).click()
  await expect(page.getByText(`Run ${runId} に外部根拠を追加しました。`)).toBeVisible()
  const replay = await assertStatus(evidencePath, body, 200)
  assert.equal(replay.verifiedSourceId, hit.sourceId)
  await graph.getByRole('button', { name: '関係を探索' }).click()
  await graph.getByRole('row').filter({ hasText: 'schema.sql' }).getByRole('button', { name: '外部根拠を追加' }).click()
  await expect(graph.getByRole('row').filter({ hasText: 'schema.sql' }).getByRole('button', { name: '追加済み' })).toBeDisabled()
  await assertStatus(evidencePath, { ...body, snapshotId: snapshots['synthetic-partial'].id }, 409)
  // The compatibility endpoint must not bypass the pin, even without a verification parameter.
  await assertStatus(evidencePath, { snapshotId: snapshots['synthetic-partial'].id, locator: 'manual.txt:1', excerpt: '別の版' }, 409)
  const records = await (await page.request.get(evidencePath)).json()
  assert.deepEqual(records.map(item => item.verifiedSourceId), ['screen.jsp', 'Check.java'])
  assert.ok(records.every(item => item.snapshotKey === 'synthetic-complete' && /^[0-9a-f]{64}$/.test(item.contentHash)))
  await page.getByRole('link', { name: '追加先の調査を開く' }).click()
  await page.reload()
  await expect(page.getByText('Check.java:1 ／ synthetic-complete')).toBeVisible()
  await page.getByText('Check.java:1 ／ synthetic-complete').click()
  await expect(page.getByText('接続先で再確認済み：Check.java')).toBeVisible()
  const raceRun = await newRun()
  const racePath = `/api/runs/${raceRun}/external-evidence?projectId=cis`
  const race = await Promise.all([body, { ...body, snapshotId: snapshots['synthetic-partial'].id }].map(data => page.request.post(racePath, { data })))
  assert.deepEqual(race.map(response => response.status()).sort(), [201, 409])
  const raceRows = await (await page.request.get(racePath)).json()
  assert.equal(raceRows.length, 1)
  if (verifyExecution) {
    await assertStatus(evidencePath, {
      snapshotId: snapshots['synthetic-complete'].id, locator: '手動メモ:1', excerpt: 'MANUAL_ONLY_DO_NOT_USE',
    }, 201)
    const execPath = `/api/runs/${runId}/executions?projectId=cis`
    async function waitExecution(run, execution) {
      const header = `/api/runs/${run}/executions/${execution}?projectId=cis`
      let detail
      await expect.poll(async () => {
        const response = await page.request.get(header)
        detail = await response.json()
        return detail.execution.status
      }).toMatch(/^(succeeded|failed)$/)
      return detail
    }
    const without = await assertStatus(execPath, { requestId: randomUUID(), sourceIds: [] }, 202)
    assert.deepEqual(without.externalEvidenceIds, [])
    assert.equal((await waitExecution(runId, without.id)).execution.resultKind, 'insufficient_evidence')
    await page.getByRole('button', { name: '実行と所見' }).click()
    const optIn = page.getByRole('checkbox', { name: /再確認済みの外部根拠を使用/ })
    await expect(optIn).not.toBeChecked()
    await optIn.check()
    const enqueue = page.waitForResponse(response => response.request().method() === 'POST' && response.url().includes('/executions?'))
    await page.getByRole('button', { name: '調査を実行' }).click()
    const response = await enqueue
    assert.equal(response.status(), 202, await response.text())
    const withQuotes = await response.json()
    assert.deepEqual(withQuotes.externalEvidenceIds, records.map(item => item.id))
    const detail = await waitExecution(runId, withQuotes.id)
    assert.equal(detail.execution.status, 'succeeded')
    assert.equal(detail.findings.length, 1)
    assert.equal(detail.findings[0].evidenceSequences.length, 2)
    await page.getByText('入力チェックの参照関係', { exact: true }).click()
    await expect(page.getByText('外部 Check.java ／ Check.java:1 ／ synthetic-complete')).toBeVisible()
    await expect(page.getByText('外部 screen.jsp ／ screen.jsp:1 ／ synthetic-complete')).toBeVisible()
    await page.getByRole('button', { name: '調査と資料' }).click()
    await page.reload()
    await expect(page.getByRole('cell', { name: '外部 Check.java ／ Check.java:1 ／ synthetic-complete' })).toBeVisible()

    const badRun = await newRun(true, 'invalid-external-ref')
    await assertStatus(`/api/runs/${badRun}/external-evidence?projectId=cis`, body, 201)
    const badExec = await assertStatus(`/api/runs/${badRun}/executions?projectId=cis`, {
      requestId: randomUUID(), sourceIds: [], includeVerifiedExternalEvidence: true,
    }, 202)
    const failed = await waitExecution(badRun, badExec.id)
    assert.equal(failed.execution.failureCode, 'engine_invalid_output')
    assert.deepEqual(failed.findings, [])
    console.log('製品モード: 明示選択の外部根拠 2 件から所見を保存して再表示。既定・手動・不正な引用を除外')
  }
  console.log('製品モード: 検索・Graph の根拠 2 件を同じ Run に保存して再表示。改変・取得不可・接続未固定・別版・同時書込みを検証')
  console.log('製品モード: 関係の深さ、2 本の出典付きの辺、無命中、一部取得と不明箇所を確認')
  console.log('製品モード: 命中・成功 0 件・取得不可 3/3、出典位置・固定版の表示、no-store を確認')
} finally {
  await browser.close()
}
