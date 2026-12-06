import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const projectId = 'verify-role-' + randomUUID().slice(0, 8)
  const url = '/api/projects/' + projectId + '/members'
  async function post(path, data) {
    const response = await page.request.post(path, { data })
    assert.equal(response.status(), 201, await response.text())
  }
  await post('/api/projects', { projectId, displayName: '取消検証', requestId: randomUUID() })
  await post(url, { requestId: randomUUID(), subjectId: 'local-user', role: 'reader' })
  await page.goto('/#/members')
  await page.getByLabel('現在のプロジェクト').selectOption(projectId)
  const adminRow = page.getByRole('row').filter({ hasText: 'admin（管理）' })
  const readerRow = page.getByRole('row').filter({ hasText: 'reader（閲覧）' })
  await expect(adminRow.getByRole('button', { name: 'この役割を取り消す' })).toBeDisabled()
  await readerRow.getByRole('button', { name: 'この役割を取り消す' }).click()
  const dialog = page.getByRole('dialog', { name: '役割の取り消し' })
  await expect(dialog.getByText('利用者アカウントは削除しません。', { exact: false })).toBeVisible()
  const [response] = await Promise.all([
    page.waitForResponse(response => response.url().endsWith(url + '/revocations') && response.request().method() === 'POST'),
    dialog.getByRole('button', { name: '役割を取り消す', exact: true }).click(),
  ])
  assert.equal(response.status(), 200, await response.text())
  const saved = await response.json()
  assert.equal(saved.projectId, projectId)
  assert.equal(saved.subjectId, 'local-user')
  assert.equal(saved.revokedBy, 'local-user')
  assert.equal(saved.role, 'reader')
  await expect(readerRow).toHaveCount(0)
  await expect(adminRow).toBeVisible()
  console.log('メンバー取消: 指定した役割だけを削除し、管理者役割とアカウントは保持。')
} finally {
  await browser.close()
}
