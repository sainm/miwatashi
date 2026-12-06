import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { chromium, expect } from '@playwright/test'

// Synthetic temporary product fixture only, never use a real marketplace or Copilot account.
assert.equal(process.env.MIWATASHI_VERIFY_EXTERNAL_EXECUTION, '1', 'Use npm run verify:product')
const baseURL = process.env.MIWATASHI_VERIFY_MARKET_URL || 'http://127.0.0.1:4319'
assert.ok(/^http:\/\/127\.0\.0\.1:\d+$/.test(baseURL))
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {})
try {
  const page = await browser.newPage({ baseURL, acceptDownloads: true })
  const suffix = randomUUID().slice(0, 8)
  const sourceProject = `publisher-${suffix}`
  const project = `/api/projects/${sourceProject}`
  const assets = `${project}/assets`
  const permissions = ['読み取り専用の合成資料']
  const downloaded = []
  page.on('download', asset => downloaded.push(asset))
  async function api(method, path, data, status = 200) {
    const response = await page.request.fetch(path, { method, data })
    assert.equal(response.status(), status, await response.text())
    return response.json()
  }
  const post = (path, data, status = 201) => api('POST', path, data, status)
  await post('/api/projects', { projectId: sourceProject, displayName: sourceProject, requestId: randomUUID() })
  const descriptor = (slug, marker, extra = '') => `---\nname: ${slug}\ndescription: 合成テストの説明\n${extra}---\n\n# ${marker}\n`
  const skillDraft = marker => ({
    name: `配布用 Skill ${suffix}`, summary: '合成',
    files: { 'SKILL.md': descriptor('review-skill', marker, 'allowed-tools: [execute]\n') },
  })
  const skill = await post(assets, { requestId: randomUUID(), name: skillDraft('').name, kind: 'skill', draft: skillDraft('固定スキル-V1') })
  async function publish(asset, revision, dependencyIds = []) {
    const path = `${assets}/${asset.id}`
    assert.equal((await post(`${path}/validations`, { revision }, 200)).result, 'passed')
    const trial = await post(`${path}/trials`, { revision, runtimeProfile: 'codex-app-server', input: '合成入力' }, 200)
    assert.equal(trial.result, 'passed', JSON.stringify(trial))
    return post(`${path}/releases`, { requestId: randomUUID(), revision, dependencyIds })
  }
  const v1 = await publish(skill, 1)
  const agentName = `配布用 Agent ${suffix}`
  const agent = await post(assets, { requestId: randomUUID(), name: agentName, kind: 'agent', draft: {
    name: agentName, summary: '合成',
    files: { 'AGENT.md': descriptor('review-agent', '固定エージェント', 'model: do-not-export\ntools: [execute]\n') },
    agent: { model: 'codex', maxSteps: 5, refs: [{ id: skill.id, version: 1 }] },
  } })
  const agentRelease = await publish(agent, 1, [v1.id])
  await api('PATCH', `${assets}/${skill.id}`, { revision: 1, draft: skillDraft('新しいが未収録-V2') })
  const v2 = await publish(skill, 2)
  assert.notEqual(v1.id, v2.id)

  async function listPackage(label, refs) {
    const name = `Copilot ${label} ${suffix}`
    const category = `合成-${label}-${suffix}`
    const pkg = await post(`${project}/market/packages`, {
      requestId: randomUUID(), name, category, semver: '1.4.1',
      draft: { summary: '合成のみ', permissions, assets: refs },
    })
    const submission = await post(`${project}/market/packages/${pkg.id}/submissions`, { requestId: randomUUID(), revision: 1 })
    assert.deepEqual(await api('GET', `/api/market/releases?category=${encodeURIComponent(category)}`), [])
    await post(`${project}/market/submissions/${submission.id}/decision`, { requestId: randomUUID(), decision: 'approved' }, 200)
    const [release] = await api('GET', `/api/market/releases?category=${encodeURIComponent(category)}`)
    assert.ok(release)
    return { pkg, name, release }
  }
  const main = await listPackage('bundle', [{ assetId: skill.id, releaseNo: 1 }, { assetId: agent.id, releaseNo: 1 }])
  const missing = await listPackage('missing', [{ assetId: skill.id, releaseNo: 2 }, { assetId: agent.id, releaseNo: 1 }])
  const grant = (forProject, releases) => post(`${forProject}/grants`, { requestId: randomUUID(), marketReleaseId: releases.release.id, consent: { permissions } })

  await page.goto('/#/market')
  const chooser = page.getByLabel('現在のプロジェクト')
  await chooser.selectOption(sourceProject)
  const panel = page.getByRole('region', { name: 'VS Code 用の出力' })
  const button = panel.getByRole('button', { name: 'Copilot 用 ZIP をダウンロード' })
  async function open({ name }) {
    await page.getByText(name, { exact: true }).locator('xpath=../..').getByRole('button', { name: '詳細を見る' }).click()
    await expect(button).toBeDisabled()
    await panel.getByRole('checkbox').check()
  }
  const close = () => page.getByRole('button', { name: '閉じる', exact: true }).click()
  await open(main)
  await button.click()
  await expect(panel.getByText(/有効な利用許可がありません/)).toBeVisible()
  assert.equal(downloaded.length, 0)
  await close()

  const enabled = await grant(project, main)
  await grant(project, missing)
  await open(missing)
  await button.click()
  await expect(panel.getByText(/収録されていない Skill/)).toBeVisible()
  assert.equal(downloaded.length, 0)
  await close()

  const another = `copy-${suffix}`
  await post('/api/projects', { projectId: another, displayName: another, requestId: randomUUID() })
  await grant(`/api/projects/${another}`, main)
  await page.reload()
  await chooser.selectOption(another)
  await open(main)
  await button.click()
  await expect(panel.getByText(/出品元のプロジェクトでのみ/)).toBeVisible()
  assert.equal(downloaded.length, 0)
  await close()
  await chooser.selectOption(sourceProject)
  await open(main)
  const pendingDownload = page.waitForEvent('download')
  await button.click()
  const zip = await pendingDownload
  const stem = `miwatashi-p${main.pkg.id}-r1`
  assert.equal(zip.suggestedFilename(), `${stem}.zip`)
  // Independent standard-library reader checks directory, all CRCs and UTF-8 content.
  const archive = JSON.parse(execFileSync('python3', ['-c',
    'import json,sys,zipfile\nwith zipfile.ZipFile(sys.argv[1]) as archive:\n assert archive.testzip() is None\n print(json.dumps({name:archive.read(name).decode("utf-8") for name in archive.namelist()}))',
    await zip.path()], { encoding: 'utf8' }))
  assert.deepEqual(Object.keys(archive).sort(), [
    `${stem}/README.md`, `${stem}/com.github.copilot/agents/review-agent.agent.md`, `${stem}/plugin.json`, `${stem}/skills/review-skill/SKILL.md`,
  ])
  const manifest = JSON.parse(archive[`${stem}/plugin.json`])
  assert.deepEqual(manifest, {
    $schema: 'https://agent-plugins.org/schemas/1.0.0/plugin.schema.json',
    name: `miwatashi-p${main.pkg.id}`, description: 'Miwatashi の審査済み Skill / Agent', version: '1.4.1',
  })
  const archivedSkill = archive[`${stem}/skills/review-skill/SKILL.md`]
  assert.match(archivedSkill, /固定スキル-V1/)
  assert.doesNotMatch(archivedSkill, /新しいが未収録-V2|allowed-tools/)
  const archivedAgent = archive[`${stem}/com.github.copilot/agents/review-agent.agent.md`]
  assert.match(archivedAgent, /target: github-copilot/)
  assert.match(archivedAgent, /tools: \["read", "search"\]/)
  assert.match(archivedAgent, /skills: \["review-skill"\]/)
  assert.doesNotMatch(archivedAgent, /model:|execute|do-not-export/)
  const readme = archive[`${stem}/README.md`]
  for (const contentHash of [v1.contentHash, agentRelease.contentHash, main.release.contentHash]) assert.ok(readme.includes(contentHash))
  await expect(button).toBeEnabled()

  let grantReads = 0
  await page.route(`**${project}/grants`, async route => {
    if (++grantReads === 2) {
      const revoked = await api('PATCH', `${project}/grants/${enabled.id}`, { revision: enabled.revision, state: 'revoked' })
      assert.equal(revoked.state, 'revoked')
    }
    await route.continue()
  })
  await button.click()
  await expect(panel.getByText(/有効な利用許可がありません/)).toBeVisible()
  assert.equal(grantReads, 2)
  assert.equal(downloaded.length, 1)
  console.log('Copilot 配布: 審査前非公開、許可なし・別プロジェクト・依存不一致を拒否、固定版 ZIP を確認、出力直前の撤回を拒否')
} finally {
  await browser.close()
}
