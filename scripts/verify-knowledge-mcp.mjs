import assert from 'node:assert/strict'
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
  for (const snapshotKey of ['synthetic-complete', 'synthetic-empty', 'synthetic-unavailable', 'synthetic-partial']) {
    await post(`${root}/${connection.id}/snapshots`, { requestId: snapshotKey, snapshotKey })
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
  console.log('製品モード: 関係の深さ、2 本の出典付きの辺、無命中、一部取得と不明箇所を確認')
  console.log('製品モード: 命中・成功 0 件・取得不可 3/3、出典位置・固定版の表示、no-store を確認')
} finally {
  await browser.close()
}
