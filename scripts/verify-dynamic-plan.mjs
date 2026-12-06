import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Loopback only; use the scripted peer at backend/tests/fixtures/replan-app-server.py.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = `test-ranking-${randomUUID().slice(0, 8)}`
  const project = `/api/projects/${projectId}`
  async function api(method, path, data, status = 200) {
    const res = await page.request.fetch(path, { method, data })
    assert.equal(res.status(), status, await res.text())
    return res.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  await post('/api/projects', { projectId, requestId: randomUUID(), displayName: '調査順序の検証' })
  const sources = []
  for (const [name, content] of [
    ['screen.jsp', '<%@ page pageEncoding="UTF-8" %>\n<form action="Check.java">'],
    ['Check.java', 'String table = "check_rule"; // SYNTHETIC_SOURCE_ONLY'],
    ['schema.sql', 'CREATE TABLE check_rule (id INTEGER);'],
  ]) {
    sources.push((await post('/api/local-sources', { projectId, name, content })).id)
  }
  const draft = {
    objective: '入力条件の確認', layers: '画面・DB', relations: 'uses', steps: 3, depth: 3,
    viewpoints: ['画面確認', 'DB確認'], evidence: '原文を引用', completion: '確認', dynamic: true, replan: false,
  }
  const engine = await post(`${project}/engines`, { requestId: randomUUID(), name: '調査順序', draft })
  const enginePath = `${project}/engines/${engine.id}`
  async function publish(revision) {
    assert.equal((await post(`${enginePath}/validations`, { revision }, 200)).result, 'passed')
    return post(`${enginePath}/releases`, { revision, requestId: randomUUID() })
  }
  const dynamic = await publish(1)
  await api('PATCH', enginePath, { revision: 1, draft: { ...draft, dynamic: false } })
  const fixed = await publish(2)
  const thread = await post(`${project}/threads`, { title: '順位の検証', requestId: randomUUID() })
  const message = await post(`${project}/threads/${thread.id}/messages`, {
    mode: 'investigation', text: 'dynamic-order', requestId: randomUUID(),
  })
  const query = `?projectId=${projectId}`
  async function execute(runId, engineReleaseId) {
    const runPath = `/api/runs/${runId}`
    await post(`${runPath}/context${query}`, { requestId: randomUUID(), engineReleaseId })
    const execution = await post(`${runPath}/executions${query}`, { requestId: randomUUID(), sourceIds: sources }, 202)
    let detail
    await expect.poll(async () => {
      detail = await api('GET', `${runPath}/executions/${execution.id}${query}`)
      return detail.execution.status
    }).toBe('succeeded')
    // The scripted peer refuses the investigation turn if its received order is wrong.
    assert.equal(detail.execution.resultKind, 'insufficient_evidence')
    assert.deepEqual(detail.execution.sourceIds, sources)
    assert.deepEqual(detail.findings, [])
    return execution
  }
  const dynamicRun = message.runIds[0]
  const selected = await execute(dynamicRun, dynamic.id)
  function newRun(objective) {
    return post('/api/runs', { projectId, requestId: randomUUID(), title: objective, objective })
  }
  const invalidRun = await newRun('invalid-order')
  await execute(invalidRun.id, dynamic.id)
  const staticRun = await newRun('static-order')
  await execute(staticRun.id, fixed.id)
  const unusual = await newRun('2時間停電後、受付と後続の処理はどうなるか')
  await execute(unusual.id, dynamic.id)
  const malformed = await newRun('2時間停電・不正候補の拒否')
  await execute(malformed.id, dynamic.id)

  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  async function inspect(runId) {
    await page.goto(`/#/investigations/${runId}`)
    await page.getByRole('button', { name: '実行と所見' }).click()
  }
  await inspect(dynamicRun)
  const heading = page.getByRole('heading', { name: `実行時の調査順序（実行 #${selected.id}）` })
  const panel = heading.locator('xpath=..').locator('xpath=..')
  await expect(panel.getByText('動的な順序を採用', { exact: true })).toBeVisible()
  assert.match(await panel.innerText(), /DB確認[\s\S]*画面確認/)
  await page.reload()
  await page.getByRole('button', { name: '実行と所見' }).click()
  await expect(panel.getByText('動的な順序を採用', { exact: true })).toBeVisible()
  await page.goto(`/#/chat?thread=${thread.id}`)
  await page.getByRole('button', { name: '実行時の調査順序', exact: true }).click()
  await expect(page.getByText('動的な順序を採用', { exact: true })).toBeVisible()
  await inspect(invalidRun.id)
  await expect(page.getByText('固定順序に戻した', { exact: true })).toBeVisible()
  await inspect(staticRun.id)
  await expect(page.getByText('動的な順序を採用', { exact: true })).toHaveCount(0)
  await expect(page.getByText('固定順序に戻した', { exact: true })).toHaveCount(0)
  await inspect(unusual.id)
  const proposal = page.getByRole('region', { name: '臨時の確認候補' })
  await expect(proposal.getByText('復電後に処理が再送された記録はあるか？', { exact: true })).toBeVisible()
  await expect(proposal.getByText('確認に必要：実行ログ')).toBeVisible()
  await expect(page.getByText('復電後の再送有無を確認できる実行ログがない。')).toBeVisible()
  await page.reload()
  await page.getByRole('button', { name: '実行と所見' }).click()
  await expect(proposal).toBeVisible()
  await inspect(malformed.id)
  await expect(page.getByText('固定順序に戻した', { exact: true })).toBeVisible()
  await expect(proposal).toHaveCount(0)
  console.log('製品モード: 非定型の問いで臨時の確認候補と証拠不足を別に保存・表示。不正な項目は拒否')
  console.log('製品モード: 動的順序を本調査に適用、不正順序は固定順序で続行、無効時は順位付けなし、Run と Chat で再表示')
} finally {
  await browser.close()
}
