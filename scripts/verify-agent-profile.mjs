import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// For a loopback dev instance configured with the synthetic app-server peer only.
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL: 'http://127.0.0.1:4319' })
  const project = `test-agent-${randomUUID().slice(0, 8)}`
  const root = `/api/projects/${project}`
  async function write(path, data, expected, method = 'POST') {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), expected, await response.text())
    return response.json()
  }
  await write('/api/projects', { projectId: project, displayName: 'Agent 統合検証', requestId: randomUUID() }, 201)
  const assets = `${root}/assets`
  const descriptor = (name, marker) => `---\nname: ${name}\ndescription: 合成資料の調査\n---\n\n${marker}\n`
  const skillDraft = marker => ({ name: '合成 Skill', summary: '合成 Skill', files: { 'SKILL.md': descriptor('sample-skill', marker) } })
  const skill = await write(assets, { name: '合成 Skill', kind: 'skill', requestId: randomUUID(), draft: skillDraft('MIWATASHI_SKILL_V1') }, 201)
  async function validateAndTrial(assetId, revision, dependencies) {
    const path = `${assets}/${assetId}`
    const validation = await write(`${path}/validations`, { revision }, 200)
    assert.equal(validation.result, 'passed', JSON.stringify(validation))
    assert.deepEqual(validation.detail.dependencyIds, dependencies)
    const trial = await write(`${path}/trials`, { revision, runtimeProfile: 'codex-app-server', input: '合成の入力を読み取る' }, 200)
    assert.equal(trial.result, 'passed', JSON.stringify(trial))
    assert.deepEqual(trial.detail.dependencyIds, dependencies)
    return path
  }
  const skillPath = await validateAndTrial(skill.id, 1, [])
  const skillV1 = await write(`${skillPath}/releases`, { revision: 1, requestId: randomUUID() }, 201)
  await write(skillPath, { revision: 1, draft: skillDraft('MIWATASHI_SKILL_V2') }, 200, 'PATCH')
  await validateAndTrial(skill.id, 2, [])
  const skillV2 = await write(`${skillPath}/releases`, { revision: 2, requestId: randomUUID() }, 201)

  const agentDraft = {
    name: '合成 Agent', summary: '合成 Agent', files: { 'AGENT.md': descriptor('sample-agent', 'MIWATASHI_AGENT_V1') },
    agent: { model: 'codex', maxSteps: 1, refs: [{ id: skill.id, version: 1 }] },
  }
  const agent = await write(assets, { name: '合成 Agent', kind: 'agent', requestId: randomUUID(), draft: agentDraft }, 201)
  const agentPath = await validateAndTrial(agent.id, 1, [skillV1.id])
  for (const wrong of [[], [skillV2.id]]) {
    const rejected = await write(`${agentPath}/releases`, { revision: 1, dependencyIds: wrong, requestId: randomUUID() }, 422)
    assert.equal(rejected.code, 'stale_validation')
  }
  const agentRelease = await write(`${agentPath}/releases`, { revision: 1, dependencyIds: [skillV1.id], requestId: randomUUID() }, 201)
  assert.deepEqual(agentRelease.dependencyIds, [skillV1.id])

  const draft = {
    objective: '確認', layers: '業務', relations: 'uses', dynamic: true, replan: true,
    steps: 12, depth: 3, viewpoints: ['入力工程'], evidence: '引用', completion: '確認',
    refs: [{ id: agent.id, version: 1 }], budget: { maxSteps: 12 },
  }
  const engine = await write(`${root}/engines`, { name: 'Agent 統合', requestId: randomUUID(), draft }, 201)
  const enginePath = `${root}/engines/${engine.id}`
  const validation = await write(`${enginePath}/validations`, { revision: 1 }, 200)
  assert.equal(validation.result, 'passed')
  const release = await write(`${enginePath}/releases`, { revision: 1, requestId: randomUUID(), assetVersionIds: [agentRelease.id] }, 201)

  async function makeRun(objective) {
    const run = await write('/api/runs', { projectId: project, requestId: randomUUID(), title: objective, objective }, 201)
    await write(`/api/runs/${run.id}/context?projectId=${project}`, { requestId: randomUUID(), engineReleaseId: release.id }, 201)
    return run.id
  }
  const run = await makeRun('agent-profile-acceptance')
  await page.goto('/#/investigations')
  await page.getByLabel('現在のプロジェクト').selectOption(project)
  await page.getByRole('link', { name: 'agent-profile-acceptance' }).click()
  await page.getByRole('button', { name: '実行と所見' }).click()
  const [response] = await Promise.all([
    page.waitForResponse(response => response.request().method() === 'POST' && response.url().includes('/executions?')),
    page.getByRole('button', { name: '調査を実行' }).click(),
  ])
  assert.equal(response.status(), 202, await response.text())
  const queued = await response.json()
  async function wait(runId, executionId) {
    let data
    await expect.poll(async () => {
      data = await (await page.request.get(`/api/runs/${runId}/executions/${executionId}?projectId=${project}`)).json()
      return data.execution.status
    }).toMatch(/^(succeeded|failed)$/)
    return data
  }
  const result = await wait(run, queued.id)
  assert.equal(result.execution.status, 'succeeded')
  assert.equal(result.execution.resultKind, 'insufficient_evidence')
  await page.getByRole('button', { name: '履歴' }).click()
  await expect(page.getByText(`公開 Agent 版 ${agentRelease.id} で調査計画を作成する`)).toBeVisible()

  const bad = await makeRun('agent-profile-disallowed-item')
  const disallowed = await write(`/api/runs/${bad}/executions?projectId=${project}`, { requestId: randomUUID(), sourceIds: [] }, 202)
  const rejected = await wait(bad, disallowed.id)
  assert.equal(rejected.execution.failureCode, 'engine_asset_unsupported')
  assert.deepEqual(rejected.findings, [])
  console.log('製品モード: 依存 Skill v1 の試行・公開・調査・履歴、公開時の依存差替えと想定外のツール通知を拒否')
} finally {
  await browser.close()
}
