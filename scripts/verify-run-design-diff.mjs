import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: process.env.MIWATASHI_DIFF_TEST_URL ?? 'http://127.0.0.1:4319' })
  const projectId = `design-diff-${randomUUID().slice(0, 8)}`
  async function api(method, path, data, expected = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  const post = (path, data, expected = 201) => api('POST', path, data, expected)
  const projectQuery = `?projectId=${projectId}`
  await post('/api/projects', { projectId, requestId: randomUUID(), displayName: 'アップロード差分の固定版' })
  const name = 'screen-design.diff'
  const first = '入力上限 20 → 30\n住所入力チェックを変更\n'
  const revised = '入力上限 30 → 40\n入力項目追加\n'
  const upload = (filename, content) => post('/api/local-sources', { projectId, name: filename, content })

  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  await page.getByRole('button', { name: '新しい調査', exact: true }).click()
  const dialog = page.getByRole('dialog', { name: '新しい調査を作成' })
  await dialog.getByLabel('件名').fill('入力上限の変更')
  await dialog.getByLabel('目的').fill('受付番号の入力上限の変更を調べる')
  const file = dialog.locator('input[type=file]')
  await file.setInputFiles({ name, mimeType: 'text/plain', buffer: Buffer.alloc(256 * 1024 + 1, 'x') })
  await expect(dialog).toContainText('差分ファイルは 256 KiB 以下')
  await expect(dialog.getByRole('button', { name: '調査を作成', exact: true })).toBeDisabled()
  await file.setInputFiles({ name, mimeType: 'text/plain', buffer: Buffer.from([0xff, 0x0a]) })
  await expect(dialog).toContainText('UTF-8 テキストとして読み込めませんでした')
  await expect(dialog.getByRole('button', { name: '調査を作成', exact: true })).toBeDisabled()
  await file.setInputFiles({ name, mimeType: 'text/plain', buffer: Buffer.from(first) })
  const [created] = await Promise.all([
    page.waitForResponse(response => response.request().method() === 'POST' && new URL(response.url()).pathname === '/api/runs'),
    dialog.getByRole('button', { name: '調査を作成', exact: true }).click(),
  ])
  assert.equal(created.status(), 201, await created.text())
  const saved = await created.json()
  assert.equal(saved.designDiff.name, name)
  const replay = created.request().postDataJSON()
  assert.deepEqual(replay.designDiff, { name, content: first })
  await expect(page.getByRole('heading', { name: '入力上限の変更', exact: true })).toBeVisible()
  await expect(page.getByRole('cell', { name: '入力上限 20 → 30', exact: true })).toBeVisible()

  const newest = await upload(name, revised)
  const unrelated = await upload('unrelated.md', '別件の資料')
  assert.notEqual(newest.id, saved.designDiff.id)
  const current = await api('GET', `/api/runs/${saved.id}${projectQuery}`)
  assert.deepEqual(current.designDiff, saved.designDiff)
  const replayed = await post('/api/runs', replay, 200)
  assert.deepEqual(replayed, saved)
  await post('/api/runs', { ...replay, designDiff: { name: 'conflict.diff', content: revised } }, 409)
  await post('/api/runs', { ...replay, requestId: randomUUID(), designDiff: { name: 'empty.diff', content: '\n' } }, 400)
  await post('/api/runs', { ...replay, requestId: randomUUID(), designDiff: { name: 'large.diff', content: 'x\n'.repeat(132_000) } }, 400)
  assert.equal((await api('GET', '/api/runs' + projectQuery)).length, 1)
  assert.deepEqual((await api('GET', '/api/local-sources' + projectQuery)).map(row => row.name).sort(), [name, 'unrelated.md'])

  await page.reload()
  await page.getByRole('button', { name: '実行と所見', exact: true }).click()
  await expect(page.getByText(`作成時の差分：${name} ／ 版 #${saved.designDiff.id}。初期選択はこの版のみです。`)).toBeVisible()
  await expect(page.getByRole('checkbox', { name: `${name} ／ 旧版 #${saved.designDiff.id}`, exact: true })).toBeChecked()
  await expect(page.getByRole('checkbox', { name: new RegExp(`版 #${newest.id}(?:\\D|$)`) })).not.toBeChecked()
  await expect(page.getByRole('checkbox', { name: new RegExp(`版 #${unrelated.id}(?:\\D|$)`) })).not.toBeChecked()
  const endpoint = `/api/runs/${saved.id}/executions${projectQuery}`
  const [fromUi] = await Promise.all([
    page.waitForResponse(response => response.request().method() === 'POST' && new URL(response.url()).pathname === `/api/runs/${saved.id}/executions`),
    page.getByRole('button', { name: '調査を実行', exact: true }).click(),
  ])
  assert.equal(fromUi.status(), 202, await fromUi.text())
  assert.deepEqual((await fromUi.json()).sourceIds, [saved.designDiff.id])

  async function finished(execution) {
    await expect.poll(async () => (await api('GET', `/api/runs/${saved.id}/executions/${execution.id}${projectQuery}`)).execution.status)
      .toMatch(/^(succeeded|failed|cancelled)$/)
  }
  await finished(await fromUi.json())
  const defaultedRequest = { requestId: randomUUID() }
  const defaulted = await post(endpoint, defaultedRequest, 202)
  assert.deepEqual(defaulted.sourceIds, [saved.designDiff.id])
  await finished(defaulted)
  assert.deepEqual((await post(endpoint, defaultedRequest, 200)).sourceIds, [saved.designDiff.id])
  const override = await post(endpoint, { requestId: randomUUID(), sourceIds: [newest.id] }, 202)
  assert.deepEqual(override.sourceIds, [newest.id])
  await finished(override)
  const none = await post(endpoint, { requestId: randomUUID(), sourceIds: [] }, 202)
  assert.deepEqual(none.sourceIds, [])
  const legacy = await post('/api/runs', { projectId, requestId: randomUUID(), title: '差分なし', objective: '引継ぎ' })
  assert.equal(legacy.designDiff, null)
  console.log('固定差分入力: ブラウザーのアップロード、同名新版と再読込、原文の保持、冪等再送と拒否時の孤立防止、明示的な上書きを確認')
} finally {
  await browser.close()
}
