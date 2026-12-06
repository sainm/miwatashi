import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Only runs against the synthetic loopback product fixture and temporary database.
assert.equal(process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION, '1', 'Use npm run verify:product')
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const project = '/api/projects/cis'
  const assets = `${project}/assets`
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), status, await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  const requestId = randomUUID
  const suffix = requestId().slice(0, 8)
  const mcp = (await api('GET', `${assets}?kind=mcp`)).find(row => row.latestReleaseId === 77101)
  assert.ok(mcp, 'This test requires the immutable synthetic MCP seeded in the temporary database.')
  const descriptor = (slug, marker) => `---\nname: ${slug}\ndescription: 組合せの合成試験\n---\n${marker}\n`
  const skillDraft = marker => ({ name: `組合せ Skill ${suffix}`, summary: '合成', files: { 'SKILL.md': descriptor('studio-skill', marker) } })
  const skill = await post(assets, { requestId: requestId(), name: skillDraft('').name, kind: 'skill', draft: skillDraft('MIWATASHI_STUDIO_SKILL_V1') })
  const skillPath = `${assets}/${skill.id}`
  async function publishSkill(revision) {
    assert.equal((await post(`${skillPath}/validations`, { revision }, 200)).result, 'passed')
    const trial = await post(`${skillPath}/trials`, { revision, runtimeProfile: 'codex-app-server', input: '合成入力' }, 200)
    assert.equal(trial.result, 'passed', JSON.stringify(trial))
    assert.equal(trial.detail.trialMode, 'model_text')
    return post(`${skillPath}/releases`, { requestId: requestId(), revision })
  }
  const skillV1 = await publishSkill(1)
  const name = `組合せ Agent ${suffix}`
  const agent = await post(assets, {
    requestId: requestId(), name, kind: 'agent',
    draft: {
      name, summary: '合成', files: { 'AGENT.md': descriptor('studio-agent', 'MIWATASHI_STUDIO_COMBO') },
      agent: { model: 'codex', maxSteps: 8, refs: [{ id: skill.id, version: 1 }, { id: mcp.id, version: 1 }] },
    },
  })
  const agentPath = `${assets}/${agent.id}`
  const dependencyIds = [skillV1.id, 77101].sort((a, b) => a - b)
  const validation = await post(`${agentPath}/validations`, { revision: 1 }, 200)
  assert.equal(validation.result, 'passed')
  assert.deepEqual(validation.detail.dependencyIds, dependencyIds)

  const preflight = await post(`${agentPath}/trials`, { revision: 1, runtimeProfile: 'codex-app-server', input: 'studio-combo-trial' }, 200)
  assert.equal(preflight.result, 'blocked')
  assert.equal(preflight.detail.reason, 'engine_mcp_opt_in_required')
  await post(`${agentPath}/releases`, { requestId: requestId(), revision: 1, dependencyIds }, 422)

  await page.goto('/#/agents')
  await page.getByLabel('現在のプロジェクト').selectOption('cis')
  await page.getByRole('link', { name, exact: true }).click()
  const optIn = page.getByRole('checkbox', { name: /固定した読み取り専用 MCP/ })
  await expect(optIn).not.toBeChecked()
  await page.getByRole('textbox', { name: 'テスト入力', exact: true }).fill('studio-combo-trial')
  await optIn.check()
  const [response] = await Promise.all([
    page.waitForResponse(result => result.url().endsWith(`/assets/${agent.id}/trials`) && result.request().method() === 'POST'),
    page.getByRole('button', { name: '試行を記録' }).click(),
  ])
  assert.equal(response.status(), 200, await response.text())
  const tried = await response.json()
  assert.equal(tried.result, 'passed', JSON.stringify(tried))
  assert.equal(tried.detail.trialMode, 'agent_readonly_mcp')
  assert.deepEqual(tried.detail.dependencyIds, dependencyIds)
  assert.equal(tried.detail.mcpReleaseId, 77101)
  assert.equal(tried.detail.mcpTool, 'check_metadata')
  assert.equal(JSON.stringify(tried).includes('SYNTHETIC_METADATA_HINT'), false)
  await expect(page.getByText('組合せ試行 ／ MCP 版 77101 ／ check_metadata')).toBeVisible()
  await expect(optIn).not.toBeChecked()
  const agentV1 = await post(`${agentPath}/releases`, { requestId: requestId(), revision: 1, dependencyIds })
  assert.deepEqual(agentV1.dependencyIds, dependencyIds)
  assert.equal(agentV1.contentHash, tried.contentHash)
  await api('PATCH', skillPath, { revision: 1, draft: skillDraft('MIWATASHI_STUDIO_SKILL_V2') })
  const skillV2 = await publishSkill(2)
  assert.notEqual(skillV2.id, skillV1.id)

  const category = `合成-${suffix}`
  const permission = '読み取り専用の合成資料'
  const pack = await post(`${project}/market/packages`, {
    requestId: requestId(), name: `組合せパック ${suffix}`, category, semver: '1.0.0',
    draft: { summary: '合成のみ', permissions: [permission], assets: [
      { assetId: agent.id, releaseNo: 1 }, { assetId: skill.id, releaseNo: 1 }, { assetId: mcp.id, releaseNo: 1 },
    ] },
  })
  const submission = await post(`${project}/market/packages/${pack.id}/submissions`, { requestId: requestId(), revision: 1 })
  await post(`${project}/market/submissions/${submission.id}/decision`, { requestId: requestId(), decision: 'approved' }, 200)
  const [market] = await api('GET', `/api/market/releases?category=${encodeURIComponent(category)}`)
  assert.ok(market)
  const grant = await post(`${project}/grants`, { requestId: requestId(), marketReleaseId: market.id, consent: { permissions: [permission] } })
  const versionIds = [agentV1.id, ...dependencyIds].sort((a, b) => a - b)
  const engine = await post(`${project}/engines`, {
    requestId: requestId(), name: `組合せ Engine ${suffix}`,
    draft: {
      objective: '合成の根拠確認', layers: '画面', relations: 'uses', steps: 8, depth: 2,
      viewpoints: ['入力確認'], evidence: '引用する', completion: '未確認を記録',
      marketRefs: versionIds.map(assetVersionId => ({ grantId: grant.id, assetVersionId })),
    },
  })
  const enginePath = `${project}/engines/${engine.id}`
  const engineValidation = await post(`${enginePath}/validations`, { revision: 1 }, 200)
  assert.equal(engineValidation.result, 'passed', JSON.stringify(engineValidation))
  const engineV1 = await post(`${enginePath}/releases`, { revision: 1, requestId: requestId(), assetVersionIds: versionIds })
  async function makeRun() {
    const record = await post('/api/runs', { requestId: requestId(), projectId: 'cis', title: 'studio-combo-run', objective: 'studio-combo-run' })
    await post(`/api/runs/${record.id}/context?projectId=cis`, { requestId: requestId(), engineReleaseId: engineV1.id })
    return record
  }
  const run = await makeRun()
  const optInBody = { sourceIds: [], includeReadOnlyMcp: true }
  const executed = await post(`/api/runs/${run.id}/executions?projectId=cis`, { requestId: requestId(), ...optInBody }, 202)
  const executedPath = `/api/runs/${run.id}/executions/${executed.id}?projectId=cis`
  let detail
  await expect.poll(async () => {
    detail = await api('GET', executedPath)
    return detail.execution.status
  }).toMatch(/^(succeeded|failed)$/)
  assert.equal(detail.execution.status, 'succeeded')
  assert.equal(detail.execution.resultKind, 'insufficient_evidence')
  assert.deepEqual(detail.findings, [])
  await page.goto(`/#/investigations/${run.id}`)
  await page.getByRole('button', { name: '履歴' }).click()
  await expect(page.getByText(`公開 Agent 版 ${agentV1.id} で調査計画を作成する`)).toBeVisible()
  await expect(page.getByText(/MCP 版 77101 ／ check_metadata の応答を受領/)).toBeVisible()
  await expect(page.getByText(`固定 Skill 版：${skillV1.id}`, { exact: true })).toBeVisible()

  const revoked = await api('PATCH', `${project}/grants/${grant.id}`, { revision: 1, state: 'revoked' })
  assert.equal(revoked.state, 'revoked')
  const next = await makeRun()
  const blocked = await post(`/api/runs/${next.id}/executions?projectId=cis`, { requestId: requestId(), ...optInBody }, 422)
  assert.equal(blocked.code, 'invalid_transition')
  assert.match(blocked.error, /利用許可/)
  assert.deepEqual(await api('GET', `/api/runs/${next.id}/executions?projectId=cis`), [])
  assert.deepEqual(await api('GET', executedPath), detail)
  console.log('製品モード: Agent＋Skill＋MCP の明示試行、同じ公開版の Engine 実行、許可撤回後の新規受付拒否と既存履歴の保持')
} finally {
  await browser.close()
}
