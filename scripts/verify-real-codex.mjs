import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

assert.equal(process.env.MIWATASHI_VERIFY_ISOLATED_CODEX, '1', 'Run npm run verify:codex')
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const project = '/api/projects/cis'
  const query = '?projectId=cis'
  async function api(method, path, data, status) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), status, `${path}: ${await response.text()}`)
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, { requestId: randomUUID(), ...data }, status)
  const get = path => api('GET', path, undefined, 200)
  await post('/api/projects', { projectId: 'cis', displayName: '合成ランタイム検証' })
  const connection = await post(`${project}/knowledge/connections`, {
    kind: 'external_kb', refKey: 'synthetic-readonly', displayName: 'Codex 実プロセス検証用',
  })
  const snapshot = await post(`${project}/knowledge/connections/${connection.id}/snapshots`, {
    snapshotKey: 'synthetic-complete',
  })
  const draft = { objective: '合成資料の入力チェックを検証する', layers: '画面', relations: 'depends_on',
    steps: 5, depth: 1, viewpoints: ['入力チェック'], evidence: '出典照合', completion: '未確認は断定しない',
    dynamic: false, replan: false, budget: { maxModelTurns: 1, timeoutSeconds: 20 } }
  const engine = await post(`${project}/engines`, { name: '実プロセス検証用', draft })
  const enginePath = `${project}/engines/${engine.id}`
  assert.equal((await api('POST', `${enginePath}/validations`, { revision: 1 }, 200)).result, 'passed')
  const release = await post(`${enginePath}/releases`, { revision: 1 })
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  for (const [title, status, failure] of [
    ['miwa-runtime-match', 'succeeded', null],
    ['miwa-runtime-invalid', 'failed', 'engine_invalid_output'],
    ['miwa-runtime-provider-failure', 'failed', 'engine_unavailable'],
  ]) {
    const run = await post('/api/runs', { projectId: 'cis', title, objective: draft.objective })
    const root = `/api/runs/${run.id}`
    await post(`${root}/context${query}`, { engineReleaseId: release.id, knowledgeConnectionId: connection.id })
    const created = await post(`${root}/executions${query}`, { sourceIds: [], externalSnapshotId: snapshot.id }, 202)
    let result
    await expect.poll(async () => {
      result = await get(`${root}/executions/${created.id}${query}`)
      return result.execution.status
    }, { timeout: 25_000 }).toMatch(/^(succeeded|failed)$/)
    const { execution, findings } = result
    assert.equal(execution.adapter, 'codex-app-server')
    assert.match(execution.adapterVersion, /^codex-cli \d+\.\d+\.\d+/)
    assert.equal(execution.status, status, JSON.stringify(execution))
    assert.equal(execution.failureCode, failure)
    assert.equal(execution.externalSnapshotId, snapshot.id)
    assert.equal(execution.externalEvidenceIds.length, 3)
    if (failure) {
      assert.equal(execution.resultKind, null)
      assert.deepEqual(findings, [])
    } else {
      assert.equal(execution.resultKind, 'findings_proposed')
      assert.equal(findings.length, 1)
      assert.equal(findings[0].impactState, 'unknown')
      assert.equal(findings[0].evidenceSequences.length, 1)
      const citations = await get(`${root}/external-evidence${query}`)
      const quote = citations.find(item => item.locator === 'screen.jsp:1')
      assert.ok(quote && execution.externalEvidenceIds.includes(quote.id))
      assert.equal(quote.snapshotKey, 'synthetic-complete')
      await page.goto(`/#/investigations/${run.id}`)
      await page.reload()
      await expect(page.getByRole('cell', { name: '外部 screen.jsp ／ screen.jsp:1 ／ synthetic-complete' })).toBeVisible()
    }
    console.log(`${execution.adapterVersion}: ${title} => ${execution.resultKind ?? execution.failureCode}`)
  }
  console.log('Codex 実プロセス: 正常な固定引用・範囲外引用の拒否・Provider 拒否を製品経路で照合（3/3）')
} finally {
  await browser.close()
}
