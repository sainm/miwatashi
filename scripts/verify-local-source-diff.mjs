import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = `test-source-diff-${randomUUID().slice(0, 8)}`
  const other = `${projectId}-other`
  const query = `?projectId=${projectId}`
  async function api(method, path, data, expected = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), expected, await response.text())
    if (path.startsWith('/api/local-sources/') && expected === 200) {
      assert.equal(response.headers()['cache-control'], 'no-store')
    }
    return response.json()
  }
  const post = (path, data) => api('POST', path, data, 201)
  await post('/api/projects', { projectId, requestId: randomUUID(), displayName: '本物のローカル資料差分' })
  await post('/api/projects', { projectId: other, requestId: randomUUID(), displayName: '別プロジェクト' })
  const filename = 'screen-check.md'
  const write = (content, id = projectId, name = filename) => post('/api/local-sources', { projectId: id, name, content })
  const first = await write('入力画面\n入力上限: 20\n確認終了\n')
  const second = await write('入力画面\n\n入力上限: 30\n確認終了\n')
  const unrelated = await write('別の資料\n', projectId, 'different.md')
  const foreign = await write('参照してはいけない別プロジェクトの資料\n', other)
  const run = await post('/api/runs', {
    projectId, requestId: randomUUID(), title: '入力上限の版差分', objective: '入力上限の変更を確認',
  })
  const endpoint = (a, b) => `/api/local-sources/diff${query}&beforeId=${a}&afterId=${b}`
  const lineage = await api('GET', `/api/local-sources/versions${query}&sourceId=${second.id}`)
  assert.deepEqual(lineage.versions.map(version => version.id), [second.id, first.id])
  await api('GET', endpoint(first.id, unrelated.id), undefined, 400)
  await api('GET', endpoint(first.id, first.id), undefined, 400)
  await api('GET', endpoint(first.id, foreign.id), undefined, 404)
  await api('GET', `/api/local-sources/versions${query}&sourceId=${foreign.id}`, undefined, 404)

  await page.goto('/#/explore')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  const diff = page.getByRole('region', { name: 'ローカル資料の版差分' })
  await diff.getByLabel('比較する資料名').selectOption(filename)
  await expect(diff.getByLabel('比較元の版')).toHaveValue(String(first.id))
  await expect(diff.getByLabel('比較先の版')).toHaveValue(String(second.id))
  await diff.getByRole('button', { name: '差分を表示' }).click()
  await expect(diff.getByRole('status')).toContainText('追加 2 行 ／ 削除 1 行')
  const oldLine = diff.getByRole('row').filter({ hasText: '入力上限: 20' })
  const newLine = diff.getByRole('row').filter({ hasText: '入力上限: 30' })
  await expect(oldLine).toContainText(`版 #${first.id} ／ L2`)
  await expect(newLine).toContainText(`版 #${second.id} ／ L3`)
  await expect(newLine.getByRole('button', { name: '根拠に追加' })).toBeDisabled()
  await page.getByLabel('根拠を追加する調査', { exact: true }).selectOption(String(run.id))
  for (const row of [oldLine, newLine]) {
    const [save] = await Promise.all([
      page.waitForResponse(response => response.url().includes(`/api/runs/${run.id}/evidence?`) && response.request().method() === 'POST'),
      row.getByRole('button', { name: '根拠に追加' }).click(),
    ])
    assert.equal(save.status(), 201, await save.text())
    await expect(row.getByRole('button', { name: '追加済み' })).toBeDisabled()
  }
  const third = await write('入力画面\n入力上限: 40\n確認終了\n')
  assert.notEqual(third.id, second.id)
  await page.reload()
  await diff.getByLabel('比較する資料名').selectOption(filename)
  await diff.getByLabel('比較元の版').selectOption(String(first.id))
  await diff.getByLabel('比較先の版').selectOption(String(second.id))
  await diff.getByRole('button', { name: '差分を表示' }).click()
  await expect(diff).toContainText('入力上限: 20')
  await expect(diff).toContainText('入力上限: 30')
  await expect(diff).not.toContainText('入力上限: 40')

  await page.goto(`/#/investigations/${run.id}`)
  await page.reload()
  const label = (id, line) => `${filename} L${line} ／ 版 #${id}`
  await expect(page.getByRole('cell', { name: label(first.id, 2) })).toBeVisible()
  await expect(page.getByRole('cell', { name: label(second.id, 3) })).toBeVisible()
  await expect(page.getByRole('cell', { name: '入力上限: 20' })).toBeVisible()
  await expect(page.getByRole('cell', { name: '入力上限: 30' })).toBeVisible()
  await page.getByRole('button', { name: '実行と所見' }).click()
  for (const source of [first, second]) {
    const box = page.getByRole('checkbox', { name: `${filename} ／ 旧版 #${source.id}`, exact: true })
    await expect(box).not.toBeChecked()
    await box.check()
  }
  for (const source of [third, unrelated]) {
    await page.getByRole('checkbox', { name: new RegExp(`版 #${source.id}(?:\\D|$)`) }).uncheck()
  }
  const [queued] = await Promise.all([
    page.waitForResponse(response => response.url().includes(`/api/runs/${run.id}/executions?`) && response.request().method() === 'POST'),
    page.getByRole('button', { name: '調査を実行' }).click(),
  ])
  assert.equal(queued.status(), 202, await queued.text())
  assert.deepEqual((await queued.json()).sourceIds, [first.id, second.id])
  console.log('製品モード: 固定した同名資料の 20→30 差分、旧版 L2 と新版 L3 の引用、40 を取り込んでも履歴と調査入力が不変')
} finally {
  await browser.close()
}
