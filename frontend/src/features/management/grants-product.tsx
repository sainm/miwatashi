import { useEffect, useState } from 'react'
import { Puzzle, RefreshCw, ShieldCheck } from 'lucide-react'
import { createPluginGrant, listMarketReleases, listPluginGrants, updatePluginGrant } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { MarketRelease, PluginGrant } from '../../api/schemas'
import { useProductProjects } from '../../app/product-projects'
import { go } from '../../app/store'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Empty, LinkButton, Modal, Notice, PageHeader, Panel } from '../../ui/components'
import { CopilotExport } from './market-copilot-export'
import { releaseContent, strings } from './market-shared'

const stateLabel: Record<PluginGrant['state'], string> = { enabled: '有効', disabled: '無効', revoked: '撤回済み' }
const stateTone: Record<PluginGrant['state'], string> = { enabled: 'green', disabled: 'gold', revoked: 'red' }

type DialogProps = {
  projectId: string
  release: MarketRelease
  grant?: PluginGrant
  close: () => void
  onDone: (message: string) => void
}

/** 配布版の詳細と要求能力を確認し、プロジェクト単位の利用許可を付与・変更する。 */
export function GrantDialog({ projectId, release, grant, close, onDone }: DialogProps) {
  const content = releaseContent(release)
  const [consent, setConsent] = useState<string[]>(grant ? strings(grant.consent.permissions) : [])
  const [pending, setPending] = useState('')
  const [error, setError] = useState('')
  const required = content.permissions
  const missing = required.filter(permission => !consent.includes(permission))
  const [step, setStep] = useState<'detail' | 'install' | 'revoke'>('detail')

  async function run(action: string, task: () => Promise<void>) {
    if (pending) return
    setPending(action)
    setError('')
    try {
      await task()
    } catch (cause) {
      setError(describeApiError(cause))
    } finally {
      setPending('')
    }
  }

  function install() {
    void run('install', async () => {
      const result = await createPluginGrant(projectId, {
        marketReleaseId: release.id,
        consent: { permissions: consent },
      })
      close()
      onDone(result.created
        ? `「${content.name}」の利用を許可しました。`
        : `「${content.name}」は既に許可済みです。最新の許可を表示します。`)
    })
  }

  function change(next: PluginGrant['state']) {
    if (!grant) return
    void run(next, async () => {
      const updated = await updatePluginGrant(projectId, grant.id, { revision: grant.revision, state: next })
      close()
      onDone(`利用許可を「${stateLabel[updated.state]}」に変更しました。`)
    })
  }

  const actions = grant
    ? step === 'revoke'
      ? <Button tone="danger" disabled={pending !== ''} onClick={() => change('revoked')}>撤回を確定</Button>
      : <>
        {grant.state === 'enabled' && <Button disabled={pending !== ''} onClick={() => change('disabled')}>無効化</Button>}
        {grant.state === 'disabled' && <Button disabled={pending !== ''} onClick={() => change('enabled')}>有効化</Button>}
        {grant.state !== 'revoked' && <Button tone="danger" disabled={pending !== ''} onClick={() => setStep('revoke')}>撤回</Button>}
      </>
    : step === 'install'
      ? <Button tone="primary" disabled={pending !== '' || missing.length > 0} onClick={install}>同意して許可を付与</Button>
      : <Button tone="primary" onClick={() => setStep('install')}>導入と権限を確認</Button>

  return <Modal title={content.name} close={close} actions={actions}>
    <p>{content.summary}</p>
    <dl className="key-values">
      <dt>カテゴリ</dt><dd>{content.category}</dd>
      <dt>バージョン</dt><dd>{content.semver}（配布版 release {release.releaseNo}）</dd>
      <dt>収録した公開版</dt><dd>{release.assetVersionIds.length ? release.assetVersionIds.map(id => `公開版 ${id}`).join('、') : 'なし'}</dd>
      <dt>公開日時</dt><dd>{formatDateTime(release.publishedAt)}</dd>
      <dt>内容ハッシュ</dt><dd><code className="mono">{release.contentHash.slice(0, 16)}…</code></dd>
    </dl>
    <h3>要求する能力</h3>
    {required.length ? <ul>{required.map(permission => <li key={permission}>{permission}</li>)}</ul> : <Notice>この配布版は能力を要求しません。</Notice>}
    {grant && <>
      <h3>このプロジェクトの利用許可</h3>
      <dl className="key-values">
        <dt>状態</dt><dd><Badge tone={stateTone[grant.state]}>{stateLabel[grant.state]}</Badge></dd>
        <dt>同意した能力</dt><dd>{strings(grant.consent.permissions).join('、') || 'なし'}</dd>
        <dt>revision</dt><dd><code>{grant.revision}</code></dd>
        <dt>更新日時</dt><dd>{formatDateTime(grant.updatedAt)}</dd>
      </dl>
    </>}
    {!grant && step === 'install' && <>
      <h3>同意する能力</h3>
      {required.map(permission => <label className="filter-row" key={permission}>
        <input type="checkbox" checked={consent.includes(permission)} onChange={event => setConsent(current =>
          event.target.checked ? [...current, permission] : current.filter(item => item !== permission))}/>
        {permission}
      </label>)}
      {missing.length > 0 && <Notice tone="gold">要求能力をすべて同意してください（未同意: {missing.join('、')}）。</Notice>}
      <Notice>許可はプロジェクト単位です。撤回した配布版は再導入できません。</Notice>
    </>}
    {grant && step === 'revoke' && <Notice tone="red">撤回するとこの配布版は再導入できません。この許可を使う新規実行は拒否されます。既存の実行記録は残ります。</Notice>}
    {step === 'detail' && <CopilotExport key={`${projectId}:${release.id}`} projectId={projectId} release={release}/>}
    {error && <Notice tone="red">{error}</Notice>}
  </Modal>
}

export function GrantsProduct() {
  const product = useProductProjects()
  const projectId = product.projectId
  const [grants, setGrants] = useState<PluginGrant[]>([])
  const [releases, setReleases] = useState<MarketRelease[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [notice, setNotice] = useState('')
  const [selected, setSelected] = useState<MarketRelease>()
  const [onlyGranted, setOnlyGranted] = useState(false)

  useEffect(() => {
    if (!projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const [grantList, releaseList] = await Promise.all([
          listPluginGrants(projectId, controller.signal),
          listMarketReleases({}, controller.signal),
        ])
        if (controller.signal.aborted) return
        setGrants(grantList)
        setReleases(releaseList)
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => { setNotice('') }, [projectId])

  const header = <PageHeader title="プラグイン" description="プロジェクトに導入した配布版と、同意した能力を管理します。"
    actions={<>
      <LinkButton to="/market" icon={Puzzle} primary>市場を開く</LinkButton>
      <Button icon={RefreshCw} disabled={loading} onClick={() => setToken(current => current + 1)}>再読み込み</Button>
    </>}/>

  if (!projectId) {
    return <>
      <PageHeader title="プラグイン" description="プロジェクトに導入した配布版と、同意した能力を管理します。"/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
  }
  if (loading) return <>{header}<div className="panel-body" role="status">読み込み中…</div></>
  if (error) return <>{header}<div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div></>

  const grantedIds = new Set(grants.map(grant => grant.marketReleaseId))
  const items = releases.filter(release => !onlyGranted || grantedIds.has(release.id))
  const grantFor = (releaseId: number) => grants.find(grant => grant.marketReleaseId === releaseId)

  return <>
    {header}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid management-layout">
      <Panel title={`承認済みの配布版（${items.length} 件）`} icon={Puzzle} action={<Badge tone="blue">許可 {grants.length} 件</Badge>}>
        <div className="toolbar">
          <label className="check-inline"><input type="checkbox" checked={onlyGranted} onChange={event => setOnlyGranted(event.target.checked)}/>許可済みのみ</label>
        </div>
        {items.length ? items.map(release => {
          const content = releaseContent(release)
          const grant = grantFor(release.id)
          return <div className="plugin-row" key={release.id}>
            <span className="source-avatar"><Puzzle size={20}/></span>
            <div>
              <strong>{content.name}</strong>
              <p>{content.summary}</p>
              <div className="actions">
                <Badge tone="blue">{content.category}</Badge>
                <Badge>{content.semver}</Badge>
                <Badge tone={grant ? stateTone[grant.state] : 'neutral'}>{grant ? stateLabel[grant.state] : '未許可'}</Badge>
              </div>
            </div>
            <Button onClick={() => setSelected(release)}>{grant ? '許可を管理' : '詳細を見る'}</Button>
          </div>
        }) : <Empty title="該当する配布版がありません">{onlyGranted ? 'このプロジェクトはまだ配布版を許可していません。' : '市場に出品された配布版がありません。'}</Empty>}
      </Panel>
      <aside className="side-stack">
        <Panel title="適用先" icon={ShieldCheck}>
          <dl className="key-values">
            <dt>プロジェクト</dt><dd>{projectId}</dd>
            <dt>許可の範囲</dt><dd>このプロジェクトのみ</dd>
          </dl>
          <div className="panel-body">
            <p>許可の付与と状態変更はプロジェクト管理者のみが行えます。付与には配布版が要求する能力への同意が必要です。</p>
            <Notice>撤回した配布版は再導入できません。この許可を参照する新規実行には利用できません。</Notice>
            <Button onClick={() => go('/market?view=publish')}>出品管理を開く</Button>
          </div>
        </Panel>
      </aside>
    </div>
    {selected && <GrantDialog projectId={projectId} release={selected} grant={grantFor(selected.id)} close={() => setSelected(undefined)}
      onDone={message => { setNotice(message); setToken(current => current + 1) }}/>}
  </>
}
