import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Loopback development only: uses the explicitly seeded asset and two scripted peers.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const root = '/api/projects/cis'
  async function post(path, data, expected) {
    const response = await page.request.post(path, { data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  const list = await (await page.request.get(`${root}/assets?kind=mcp`)).json()
  const asset = list.find(item => item.latestReleaseId === 77101)
  assert.ok(asset, 'run the loopback synthetic asset seeder first')
  const draft = {
    objective: '合成調査', layers: '入力', relations: 'uses', steps: 12, depth: 3, replan: true,
    viewpoints: ['合成の検査'], evidence: '根拠を確認', completion: '要確認項目を保存',
    refs: [{ id: asset.id, version: 1 }], budget: { maxSteps: 12 },
  }
  const engine = await post(`${root}/engines`, { name: `MCP 受入 ${randomUUID()}`, requestId: randomUUID(), draft }, 201)
  const enginePath = `${root}/engines/${engine.id}`
  const validation = await post(`${enginePath}/validations`, { revision: 1 }, 200)
  assert.equal(validation.result, 'passed')
  const release = await post(`${enginePath}/releases`, { revision: 1, requestId: randomUUID(), assetVersionIds: [77101] }, 201)
  async function run(objective) {
    const result = await post('/api/runs', { projectId: 'cis', requestId: randomUUID(), title: objective, objective }, 201)
    await post(`/api/runs/${result.id}/context?projectId=cis`, { requestId: randomUUID(), engineReleaseId: release.id }, 201)
    return result.id
  }
  const path = id => `/api/runs/${id}/executions?projectId=cis`
  async function wait(id, execution) {
    let result
    await expect.poll(async () => {
      result = await (await page.request.get(`/api/runs/${id}/executions/${execution.id}?projectId=cis`)).json()
      return result.execution.status
    }).toMatch(/^(succeeded|failed)$/)
    return result
  }
  const id = await run('miwatashi-mcp-synthetic')
  const requestId = randomUUID()
  const blocked = await post(path(id), { requestId, sourceIds: [] }, 202)
  assert.equal((await wait(id, blocked)).execution.failureCode, 'engine_mcp_opt_in_required')
  await post(path(id), { requestId, sourceIds: [], includeReadOnlyMcp: true }, 409)

  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  await page.locator(`a[href="#/investigations/${id}"]`).click()
  await page.getByRole('button', { name: '実行と所見' }).click()
  const consent = page.getByRole('checkbox', { name: /読み取り専用 MCP を照会/ })
  await expect(consent).not.toBeChecked()
  await consent.check()
  const [response] = await Promise.all([
    page.waitForResponse(r => r.request().method() === 'POST' && r.url().includes('/executions?')),
    page.getByRole('button', { name: '調査を実行' }).click(),
  ])
  assert.equal(response.status(), 202, await response.text())
  const success = await wait(id, await response.json())
  assert.equal(success.execution.resultKind, 'insufficient_evidence')
  assert.deepEqual(success.findings, [])
  await page.getByRole('button', { name: '履歴' }).click()
  await expect(page.getByText(/MCP 版 77101 ／ check_metadata の応答を受領/)).toBeVisible()
  assert.equal(await page.getByText('SYNTHETIC_METADATA_HINT').count(), 0)

  const invalidRun = await run('miwatashi-mcp-invalid')
  const invalid = await post(path(invalidRun), { requestId: randomUUID(), sourceIds: [], includeReadOnlyMcp: true }, 202)
  const failure = await wait(invalidRun, invalid)
  assert.equal(failure.execution.failureCode, 'engine_mcp_invalid_data')
  assert.deepEqual(failure.findings, [])
  console.log('製品モード: 明示許可の固定 MCP に問いだけを送信。応答は引用不可、未許可とスキーマ違反は所見なしで停止')
} finally {
  await browser.close()
}
