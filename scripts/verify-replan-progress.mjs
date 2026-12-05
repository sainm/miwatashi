import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Loopback only; start with MIWATASHI_CODEX_BIN=backend/tests/fixtures/replan-app-server.py (absolute path).
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = `test-replan-${randomUUID().slice(0, 8)}`
  const project = `/api/projects/${projectId}`
  async function post(path, data, status = 201) {
    const result = await page.request.post(path, { data })
    assert.equal(result.status(), status, await result.text())
    return result.json()
  }
  await post('/api/projects', { projectId, requestId: randomUUID(), displayName: '補足調査の検証' })
  const refs = []
  for (const [name, content] of [
    ['screen.jsp.txt', '<input name="check_rule">'],
    ['Check.java', 'checkRule("check_rule");'],
    ['schema.sql', 'CREATE TABLE check_rule(id INT);'],
  ]) {
    refs.push((await post('/api/local-sources', { projectId, name, content })).id)
  }
  const draft = {
    objective: '入力チェックの根拠', layers: '画面 → Java → DB', relations: 'uses',
    dynamic: true, replan: true, steps: 3, depth: 3, viewpoints: ['入力チェック'],
    evidence: '原文を引用', completion: '確認',
  }
  const engine = await post(`${project}/engines`, { requestId: randomUUID(), name: '補足調査', draft })
  const enginePath = `${project}/engines/${engine.id}`
  assert.equal((await post(`${enginePath}/validations`, { revision: 1 }, 200)).result, 'passed')
  const release = await post(`${enginePath}/releases`, { revision: 1, requestId: randomUUID() })
  const thread = await post(`${project}/threads`, { title: '入力チェック', requestId: randomUUID() })
  const message = await post(`${project}/threads/${thread.id}/messages`, {
    mode: 'investigation', text: 'browser-pending-supplement 入力チェックの根拠はどこか', requestId: randomUUID(),
  })
  async function bind(id) {
    await post(`/api/runs/${id}/context?projectId=${projectId}`, { requestId: randomUUID(), engineReleaseId: release.id })
  }
  const runId = message.runIds[0]
  await bind(runId)
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  async function openRun(id) {
    await page.goto(`/#/investigations/${id}`)
    await page.getByRole('button', { name: '実行と所見' }).click()
  }
  async function enqueue(id) {
    return post(`/api/runs/${id}/executions?projectId=${projectId}`, { requestId: randomUUID(), sourceIds: refs }, 202)
  }
  async function wait(id, executionId) {
    let detail
    await expect.poll(async () => {
      detail = await (await page.request.get(`/api/runs/${id}/executions/${executionId}?projectId=${projectId}`)).json()
      return detail.execution.status
    }).toBe('succeeded')
    return detail
  }
  await openRun(runId)
  const [queued] = await Promise.all([
    page.waitForResponse(response => response.request().method() === 'POST' && response.url().includes(`/api/runs/${runId}/executions?`)),
    page.getByRole('button', { name: '調査を実行' }).click(),
  ])
  assert.equal(queued.status(), 202, await queued.text())
  const execution = await queued.json()
  // The workspace observes the preparation step over SSE, not a local optimistic status.
  // The synthetic peer pauses only in its supplementary turn.
  await expect(page.getByText('補足調査の結果待ち', { exact: true })).toBeVisible()
  await expect(page.getByText('追加根拠を確認', { exact: true })).toBeVisible()
  const adopted = await wait(runId, execution.id)
  assert.equal(adopted.execution.resultKind, 'findings_proposed')
  assert.equal(adopted.findings[0].evidenceSequences.length, 2)
  await page.reload()
  await page.getByRole('button', { name: '実行と所見' }).click()
  await expect(page.getByText('補足調査の理由', { exact: true })).toBeVisible()
  await expect(page.getByText('追加根拠を確認', { exact: true })).toBeVisible()

  await page.goto(`/#/chat?thread=${thread.id}`)
  await page.getByRole('button', { name: '補足調査', exact: true }).click()
  await expect(page.getByText('追加根拠を確認', { exact: true })).toBeVisible()
  await expect(page.getByRole('link', { name: /差分から調査|OpenUI Inspect/ })).toHaveCount(0)

  const other = await post('/api/runs', { projectId, requestId: randomUUID(), title: '無効な補足', objective: 'invalid-supplement' })
  await bind(other.id)
  const rejected = await enqueue(other.id)
  const retained = await wait(other.id, rejected.id)
  await openRun(other.id)
  assert.equal(retained.execution.resultKind, 'insufficient_evidence')
  assert.deepEqual(retained.findings, [])
  await expect(page.getByText('追加結果は不採用', { exact: true })).toBeVisible()
  await expect(page.getByText('補足調査の結果を検証できなかったため、初回結果を保持した')).toBeVisible()
  await expect(page.getByText('追加根拠を確認', { exact: true })).toHaveCount(0)
  console.log('製品モード: 補足調査の SSE、採否、再読込、Chat 要約、Run の分離を確認')
} finally {
  await browser.close()
}
