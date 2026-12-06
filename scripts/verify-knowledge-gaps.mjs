import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

assert.equal(process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION, '1', 'Use npm run verify:product')
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319', acceptDownloads: true })
  const root = '/api/projects/cis/knowledge/connections'
  const listed = await page.request.get(root)
  assert.equal(listed.status(), 200, await listed.text())
  const connection = (await listed.json()).find(item => item.refKey === 'synthetic-readonly')
  assert.ok(connection)
  const response = await page.request.post(`${root}/${connection.id}/snapshots`, {
    data: { requestId: 'verify-gap-conflicting-snapshot', snapshotKey: 'synthetic-source-conflict' },
  })
  assert.ok(response.ok(), await response.text())
  const conflicting = await response.json()
  await page.goto('/#/explore')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  await page.getByLabel('ナレッジ接続').selectOption(String(connection.id))

  const snapshot = page.getByLabel('検索対象のスナップショット')
  const panel = page.getByRole('region', { name: 'ナレッジの不足チェック', exact: true })
  const result = page.getByRole('region', { name: 'ナレッジの不足チェック結果' })
  const fill = async () => {
    await panel.getByLabel('不足チェックの検索語').fill('入力チェック <非表示> | 合成')
    await panel.getByLabel('画面資料のソース ID').fill('screen.jsp')
    await panel.getByLabel('Java 資料のソース ID').fill('Check.java')
    await panel.getByLabel('DB 定義のソース ID').fill('schema.sql')
  }
  const cases = [
    ['synthetic-complete', '検索成功・命中', ['根拠あり', '根拠あり'], 2],
    ['synthetic-empty', '検索成功・0 件', ['該当なし', '該当なし'], 0],
    ['synthetic-partial', '検索成功・命中', ['根拠あり', '取得・確認できず'], 1],
    ['synthetic-unavailable', '検索結果の取得不可', ['取得・確認できず', '取得・確認できず'], 0],
    ['synthetic-source-conflict', '検索成功・命中', ['根拠あり', '出典が不一致'], 1],
  ]
  for (const [key, searchState, statuses, supported] of cases) {
    await snapshot.selectOption({ label: key })
    await expect(result).toHaveCount(0)
    await fill()
    const promise = page.waitForResponse(res => res.url().endsWith('/graph') && res.request().method() === 'POST')
    await panel.getByRole('button', { name: '不足を確認', exact: true }).click()
    assert.equal((await promise).status(), 200)
    await expect(result.getByText(`固定版：${key} ／ 根拠付きの関係 ${supported} / 2`, { exact: true })).toBeVisible()
    await expect(result.getByText(`資料検索：${searchState}`, { exact: false })).toBeVisible()
    for (const [index, hop] of ['screen.jsp → Check.java', 'Check.java → schema.sql'].entries()) {
      const row = result.getByRole('row').filter({ hasText: hop })
      await expect(row.getByRole('cell', { name: statuses[index], exact: true })).toBeVisible()
    }
    if (key === 'synthetic-partial') {
      await expect(result.getByText('Check.java：DB 定義を取得できません。')).toBeVisible()
      await expect(result.getByText('screen.jsp ／ screen.jsp:1')).toBeVisible()
    }
    if (key === 'synthetic-source-conflict') {
      await expect(result.getByText(/同じ版・資料 ID・出典位置で抜粋が一致しません/)).toBeVisible()
      const download = page.waitForEvent('download')
      await result.getByRole('button', { name: '不足リストを Markdown で保存' }).click()
      const artifact = await download
      assert.equal(artifact.suggestedFilename(), `miwatashi-knowledge-gaps-${conflicting.id}.md`)
      const markdown = await readFile(await artifact.path(), 'utf8')
      for (const visible of ['synthetic-source-conflict', '根拠付きの関係: 1 / 2', '出典が不一致', 'Check.java:1',
        '該当箇所の原文と接続先の索引を照合', '入力チェック &lt;非表示&gt; \\| 合成']) {
        assert.ok(markdown.includes(visible), visible)
      }
      assert.ok(!markdown.includes('<非表示>'))
    }
  }
  // A changed target invalidates the report instead of making old evidence exportable.
  await panel.getByLabel('DB 定義のソース ID').fill('Check.java')
  await expect(result).toHaveCount(0)
  await expect(panel.getByRole('button', { name: '不足を確認', exact: true })).toBeDisabled()
  console.log('ナレッジの不足チェック: 5 条件、画面→Java→DB の関係、出典・再調査手順、版を固定した Markdown を確認')
} finally {
  await browser.close()
}
