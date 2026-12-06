import { useEffect, useRef, useState } from 'react'
import { Download } from 'lucide-react'
import { getAsset, listAssetReleases, listMarketPackages, listMarketReleases, listPluginGrants } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { MarketRelease } from '../../api/schemas'
import { Button, Notice } from '../../ui/components'
import { makeCopilotPackage, pinnedAssetRefs } from './market-copilot-package'
import { releaseContent, strings } from './market-shared'

export function CopilotExport({ projectId, release }: { projectId: string; release: MarketRelease }) {
  const [confirmed, setConfirmed] = useState(false)
  const [pending, setPending] = useState(false)
  const [outcome, setOutcome] = useState<{ done: boolean; text: string }>()
  const operation = useRef<AbortController | undefined>(undefined)
  const { name, category, semver, permissions } = releaseContent(release)

  useEffect(() => () => operation.current?.abort(), [])

  async function verifyApproval(signal: AbortSignal) {
    const [packages, releases] = await Promise.all([
      listMarketPackages(projectId, signal),
      listMarketReleases({ category, q: [...name].slice(0, 120).join('') }, signal),
    ])
    if (!packages.some(item => item.id === release.packageId && item.projectId === projectId)) {
      throw new Error('出品元のプロジェクトでのみ ZIP を出力できます。')
    }
    const current = releases.find(item => item.id === release.id && item.packageId === release.packageId)
    if (!current || current.contentHash !== release.contentHash || current.releaseNo !== release.releaseNo
        || current.assetVersionIds.length !== release.assetVersionIds.length
        || current.assetVersionIds.some(id => !release.assetVersionIds.includes(id))) {
      throw new Error('承認済みの固定配布版を確認できません。市場を再読み込みしてください。')
    }
    return current
  }

  async function checkGrant(signal: AbortSignal) {
    const grants = await listPluginGrants(projectId, signal)
    const grant = grants.find(item => item.projectId === projectId && item.marketReleaseId === release.id)
    const consent = strings(grant?.consent.permissions)
    if (grant?.state !== 'enabled' || permissions.some(permission => !consent.includes(permission))) {
      throw new Error('この固定配布版への有効な利用許可がありません。先に許可を確認してください。')
    }
  }

  async function download() {
    if (operation.current || !confirmed) return
    const controller = new AbortController()
    operation.current = controller
    const { signal } = controller
    setOutcome(undefined)
    setPending(true)
    try {
      const current = await verifyApproval(signal)
      await checkGrant(signal)
      const assets = []
      // 大きいパッケージでも並列接続を制限する。
      const refs = pinnedAssetRefs(current)
      for (let i = 0; i < refs.length; i += 4) {
        const batch = await Promise.all(refs.slice(i, i + 4).map(async ({ assetId, releaseNo }) => {
          const asset = await getAsset(projectId, assetId, signal)
          if (asset.projectId !== projectId || asset.id !== assetId) {
            throw new Error('出品元のプロジェクトの資産を確認できません。')
          }
          if (asset.kind === 'mcp') throw new Error('MCP を含むパッケージは Copilot 用に出力できません。')
          const versions = await listAssetReleases(projectId, assetId, signal)
          const pinned = versions.find(item => item.assetId === assetId && item.releaseNo === releaseNo && current.assetVersionIds.includes(item.id))
          if (!pinned) throw new Error(`資産 ${assetId} の固定公開版 v${releaseNo} を確認できません。`)
          return { ...pinned, kind: asset.kind }
        }))
        assets.push(...batch)
      }
      const bundle = makeCopilotPackage(current, assets)
      // 過去に表示した許可や、取得後に無効化された許可を使わない。
      await verifyApproval(signal)
      await checkGrant(signal)
      if (signal.aborted) return
      const url = URL.createObjectURL(new Blob([bundle.archive], { type: 'application/zip' }))
      const link = document.createElement('a')
      link.href = url
      link.download = `${bundle.root}.zip`
      document.body.append(link)
      link.click()
      link.remove()
      window.setTimeout(() => URL.revokeObjectURL(url), 30_000)
      setOutcome({ done: true, text: `配布版 ${semver}（release ${release.releaseNo}）の ZIP をダウンロードしました。解凍後に VS Code から導入してください。` })
    } catch (error) {
      if (!signal.aborted) setOutcome({ done: false, text: describeApiError(error) })
    } finally {
      if (operation.current === controller) operation.current = undefined
      if (!signal.aborted) setPending(false)
    }
  }

  return <section aria-label="VS Code 用の出力">
    <h3>VS Code 用の出力（GitHub Copilot）</h3>
    <p>出品元のプロジェクトで、この固定配布版への利用許可が有効な場合のみ出力できます。MCP、追加ファイル、実行スクリプトは同梱できません。</p>
    <ol>
      <li>ZIP を解凍して README と指示の本文を確認します。</li>
      <li>Copilot を選択し、VS Code の <code>Chat: Install Plugin from Source</code> で <code>plugin.json</code> のあるフォルダーを指定します。</li>
    </ol>
    <p><a href="https://code.visualstudio.com/docs/agent-customization/agent-plugins#_install-a-plugin-from-source" target="_blank" rel="noreferrer">VS Code 公式の導入手順</a></p>
    <Notice tone="gold">Miwatashi の接続・権限は引き継ぎません。本文に機密情報がないか確認し、許可した範囲だけで利用してください。許可を撤回しても導入済みのローカルコピーは自動削除されません。</Notice>
    <label className="check-inline"><input type="checkbox" checked={confirmed} disabled={pending} onChange={event => setConfirmed(event.target.checked)}/>制約を確認し、この配布版をローカルで利用する</label>
    <Button icon={Download} disabled={!confirmed || pending} onClick={() => void download()}>{pending ? '固定版と許可を確認中…' : 'Copilot 用 ZIP をダウンロード'}</Button>
    {outcome && <Notice tone={outcome.done ? 'green' : 'red'}>{outcome.text}</Notice>}
  </section>
}
