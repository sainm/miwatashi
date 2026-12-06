import { useEffect, useMemo, useState } from 'react'
import { ArrowLeft, Check, CloudUpload, CodeXml, FlaskConical, GitCompare, Layers3, ListChecks, Plus, RefreshCw, Save, ShieldCheck, Target, Trash2 } from 'lucide-react'
import { stringify } from 'yaml'
import {
  createEngine,
  getEngine,
  getProjectSettings,
  listAssetReleases,
  listAssets,
  listEngineReleases,
  listEngines,
  listMarketReleases,
  listPluginGrants,
  patchEngine,
  publishEngineRelease,
  updateProjectSettings,
  validateEngine,
} from '../../api/client'
import { describeApiError } from '../../api/errors'
import { ReleaseQualityGate } from './release-quality-gate'
import { StageQualityPolicy, type StageQualityPolicyInput } from './stage-quality-policy'
import type { Engine, EngineRelease, EngineValidation, ProjectSettings } from '../../api/schemas'
import { useProductProjects } from '../../app/product-projects'
import { go } from '../../app/store'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Diff, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, Tabs } from '../../ui/components'

const sections = [
  { id: 'model', label: 'プロジェクトモデル', icon: Layers3 }, { id: 'strategy', label: '調査戦略', icon: Target }, { id: 'viewpoints', label: '調査観点', icon: ListChecks },
  { id: 'evidence', label: '根拠ポリシー', icon: ShieldCheck }, { id: 'finish', label: '完了条件', icon: Check },
]
const blankDraft: Record<string, unknown> = {
  objective: '', layers: '', relations: '', dynamic: false, replan: false, localSearch: false, steps: 12, depth: 3,
  viewpoints: [], evidence: '', completion: '', refs: [],
}
function budgetOf(draft: Record<string, unknown>): Record<string, unknown> {
  const value = draft.budget
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}
}
const schemaView = (value: unknown) => stringify(value, { lineWidth: 45 })
const text = (value: unknown) => (typeof value === 'string' ? value : '')
const count = (value: unknown) => (typeof value === 'number' && Number.isFinite(value) ? value : 1)
const texts = (value: unknown) => (Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [])
const numbers = (value: unknown) => (Array.isArray(value) ? value.filter((item): item is number => typeof item === 'number') : [])
type AssetOption = { id: number; releaseId: number; version: number; label: string }
type MarketOption = { grantId: number; assetVersionId: number; label: string }
const problemsOf = (validation: EngineValidation | null) => texts(validation?.detail.problems)

export function EngineStudioProduct({ id, compare }: { id?: string; compare: boolean }) {
  const product = useProductProjects()
  const projectId = product.projectId
  const [assetOptions, setAssetOptions] = useState<AssetOption[]>([])
  const [assetError, setAssetError] = useState('')
  const [assetRef, setAssetRef] = useState('')
  const [marketOptions, setMarketOptions] = useState<MarketOption[]>([])
  const [marketRef, setMarketRef] = useState('')
  const [engines, setEngines] = useState<Engine[]>([])
  const [engine, setEngine] = useState<Engine | null>(null)
  const [draft, setDraft] = useState<Record<string, unknown>>({})
  const [releases, setReleases] = useState<EngineRelease[]>([])
  const [settings, setSettings] = useState<ProjectSettings | null>(null)
  const [validation, setValidation] = useState<EngineValidation | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [tab, setTab] = useState('strategy')
  const [viewpoint, setViewpoint] = useState('')
  const [baseline, setBaseline] = useState('')
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [dialog, setDialog] = useState<'publish' | 'activate' | 'create' | 'promote'>()
  const [stagePolicy, setStagePolicy] = useState<StageQualityPolicyInput>()
  const [target, setTarget] = useState<EngineRelease | null>(null)
  const [name, setName] = useState('')

  useEffect(() => {
    if (!projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    setBaseline('')
    void (async () => {
      try {
        const list = await listEngines(projectId, controller.signal)
        if (controller.signal.aborted) return
        setEngines(list)
        const selected = (id ? list.find(item => item.id === Number(id)) : undefined) ?? list[0]
        if (!selected) { setEngine(null); setDraft({}); setReleases([]); setSettings(null); setValidation(null); return }
        const [detail, releaseList, projectSettings] = await Promise.all([
          getEngine(projectId, selected.id, controller.signal),
          listEngineReleases(projectId, selected.id, controller.signal),
          getProjectSettings(projectId, controller.signal),
        ])
        if (controller.signal.aborted) return
        setEngine(detail)
        setDraft(detail.draft)
        setValidation(detail.latestValidation ?? null)
        setReleases(releaseList)
        setSettings(projectSettings)
        setBaseline('')
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, id, token])

  useEffect(() => {
    if (!projectId) return
    const controller = new AbortController()
    setAssetOptions([])
    setAssetRef('')
    setAssetError('')
    void (async () => {
      try {
        const assets = await listAssets(projectId, undefined, controller.signal)
        const releases = await Promise.all(assets.map(async asset =>
          (await listAssetReleases(projectId, asset.id, controller.signal)).map(release => ({
            id: asset.id, releaseId: release.id, version: release.releaseNo, label: `${asset.name} (${asset.kind}) / release ${release.releaseNo}`,
          }))))
        if (!controller.signal.aborted) setAssetOptions(releases.flat())
      } catch (cause) {
        if (!controller.signal.aborted) setAssetError(describeApiError(cause))
      }
    })()
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => {
    if (!projectId) return
    const controller = new AbortController()
    setMarketOptions([])
    setMarketRef('')
    Promise.all([listPluginGrants(projectId, controller.signal), listMarketReleases({}, controller.signal)])
      .then(([grants, releases]) => {
        if (controller.signal.aborted) return
        setMarketOptions(grants.filter(grant => grant.state === 'enabled').flatMap(grant => {
          const release = releases.find(item => item.id === grant.marketReleaseId)
          return release ? release.assetVersionIds.map(assetVersionId => ({
            grantId: grant.id, assetVersionId, label: `${release.content.name ?? '市場の配布版'} / 資産版 ${assetVersionId}`,
          })) : []
        }))
      })
      .catch(cause => { if (!controller.signal.aborted) setAssetError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, token])

  const refs = Array.isArray(draft.refs) ? draft.refs as { id: number | string; version: number | string }[] : []
  const marketRefs = Array.isArray(draft.marketRefs) ? draft.marketRefs as { grantId: number; assetVersionId: number }[] : []
  const localRefIds = assetOptions.filter(asset => refs.some(ref => Number(ref?.id) === asset.id && Number(ref?.version) === asset.version)).map(asset => asset.releaseId)
  const availableAssets = assetOptions.filter(asset => !localRefIds.includes(asset.releaseId) && !marketRefs.some(ref => ref?.assetVersionId === asset.releaseId))
  const availableMarket = marketOptions.filter(asset => !localRefIds.includes(asset.assetVersionId) && !marketRefs.some(ref => ref?.assetVersionId === asset.assetVersionId))
  const selectedMarket = availableMarket.find(asset => `${asset.grantId}:${asset.assetVersionId}` === marketRef)
  const selectedAsset = availableAssets.find(asset => `${asset.id}:${asset.version}` === assetRef)

  // 対象が変わったときだけ操作結果の通知を捨てる。再読み込みでは保持する。
  useEffect(() => {
    setNotice('')
    setActionError('')
  }, [projectId, id])

  const dirty = useMemo(() => engine !== null && JSON.stringify(draft) !== JSON.stringify(engine.draft), [draft, engine])
  const validated = validation !== null && validation.revision === engine?.revision && validation.result === 'passed'
  const problems = problemsOf(validation)
  const activeReleaseId = settings?.engineReleaseId ?? null
  const yaml = schemaView(draft)
  const published = releases.filter(release => !release.candidate)
  const qualityGateRequired = releases.some(release => release.candidate || release.qualityGate)
  const baselineRelease = published.find(item => String(item.id) === baseline) ?? published[0] ?? null

  function edit(change: Record<string, unknown>) {
    setDraft(current => ({ ...current, ...change }))
    setNotice('')
    setActionError('')
  }

  async function run(action: string, task: () => Promise<void>) {
    if (pending) return
    setPending(action)
    setActionError('')
    setNotice('')
    try {
      await task()
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPending('')
    }
  }

  function save() {
    if (!engine || !projectId) return
    void run('save', async () => {
      const updated = await patchEngine(projectId, engine.id, { revision: engine.revision, draft })
      setEngine(updated)
      setDraft(updated.draft)
      setValidation(updated.latestValidation ?? null)
      setEngines(list => list.map(item => (item.id === updated.id ? updated : item)))
      setNotice(`下書きを保存しました（revision ${updated.revision}）。公開するには再検証が必要です。`)
    })
  }

  function check() {
    if (!engine || !projectId) return
    void run('validate', async () => {
      const result = await validateEngine(projectId, engine.id, engine.revision)
      setValidation(result)
      setNotice(result.result === 'passed' ? '検証に合格しました。公開できます。' : '検証に不合格です。問題を修正して再検証してください。')
    })
  }

  function publish(stageForEvaluation: boolean) {
    if (!engine || !projectId || !validation || (stageForEvaluation && !stagePolicy)) return
    void run('publish', async () => {
      const result = await publishEngineRelease(projectId, engine.id, {
        revision: engine.revision,
        assetVersionIds: numbers(validation.detail.assetVersionIds),
        stageForEvaluation, qualityPolicy: stageForEvaluation ? stagePolicy : undefined,
      })
      setDialog(undefined)
      setNotice(result.data.candidate ? `未公開候補 ${result.data.id} を登録しました。Evals で確認してください。` : `release ${result.data.releaseNo} を公開しました。`)
      setToken(current => current + 1)
    })
  }

  function activate() {
    if (!projectId || !settings || !target || target.candidate) return
    void run('activate', async () => {
      const updated = await updateProjectSettings(projectId, { revision: settings.revision, engineReleaseId: target.id })
      setSettings(updated)
      setDialog(undefined)
      setNotice(`有効版を release ${target.releaseNo} に切り替えました。新規調査から適用されます。`)
    })
  }

  function create() {
    if (!projectId || !name.trim()) return
    void run('create', async () => {
      const result = await createEngine(projectId, { name: name.trim(), draft: blankDraft })
      setDialog(undefined)
      setName('')
      go(`/engines/${result.data.id}`)
      setToken(current => current + 1)
    })
  }

  if (!projectId) {
    return <>
      <PageHeader title="調査エンジン設計スタジオ" description="プロジェクトに適用する調査構成を公開・切り替えします。"/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
  }

  const header = <PageHeader title="調査エンジン設計スタジオ" description="下書きの保存、検証、公開、有効版の切り替えを API で行います。" actions={<>
    {compare && engine && <LinkButton to={`/engines/${engine.id}`} icon={ArrowLeft}>設計に戻る</LinkButton>}
    <Button icon={RefreshCw} disabled={loading || pending !== ''} onClick={() => setToken(current => current + 1)}>再読み込み</Button>
    <Button icon={Plus} disabled={pending !== ''} onClick={() => { setName(''); setDialog('create') }}>エンジンを作成</Button>
  </>}/>

  if (loading) return <>{header}<div className="panel-body" role="status">読み込み中…</div></>
  if (error) return <>{header}<div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div></>
  if (!engine) return <>{header}<Empty title="エンジンがありません"><Button icon={Plus} onClick={() => { setName(''); setDialog('create') }}>最初のエンジンを作成</Button></Empty>{createDialog()}</>

  function createDialog() {
    return dialog === 'create' ? <Modal title="エンジンを作成" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={pending !== '' || !name.trim()} onClick={create}>作成</Button>}>
      <Field label="エンジン名"><input value={name} onChange={event => setName(event.target.value)}/></Field>
      <Notice>空の下書きを作成します。目的・観点・根拠・完了条件を入力して検証すると公開できます。</Notice>
    </Modal> : null
  }

  const selector = <Field label="エンジン"><select value={engine.id} onChange={event => go(`/engines/${event.target.value}`)}>{engines.map(item => <option key={item.id} value={item.id}>{item.name}（revision {item.revision}）</option>)}</select></Field>
  const context = <div className="context-strip">
    <span><Layers3 size={16}/><strong>{engine.name}</strong></span>
    <span>プロジェクト {projectId}</span>
    <span>revision <code>{engine.revision}</code></span>
    <span>有効版 <code>{activeReleaseId ? `release ${releases.find(item => item.id === activeReleaseId)?.releaseNo ?? activeReleaseId}` : '未設定'}</code></span>
    <Badge tone={dirty ? 'gold' : 'blue'}>{dirty ? '未保存の変更あり' : '保存済み'}</Badge>
    <Badge tone={validated ? 'green' : 'neutral'}>{validated ? '検証済み' : '未検証'}</Badge>
  </div>

  if (compare) {
    return <>
      {header}
      {context}
      <div className="page-grid engine-layout">
        <Panel title="構成の差分" icon={GitCompare}><div className="panel-body">
          {selector}
          {published.length ? <>
            <Field label="比較元の公開版"><select value={baseline || String(published[0].id)} onChange={event => setBaseline(event.target.value)}>{published.map(release => <option key={release.id} value={release.id}>release {release.releaseNo}（revision {release.revision}）</option>)}</select></Field>
            <Diff before={schemaView(baselineRelease?.content ?? {})} after={yaml}/>
      {projectId && <StageQualityPolicy key={projectId} projectId={projectId} pending={pending !== ''} onPolicy={setStagePolicy}/>}

          </> : <Notice>公開版がありません。先に検証して公開してください。</Notice>}
        </div></Panel>
        <Panel title="公開版の履歴" icon={CloudUpload}>{published.length ? published.map(release => <div key={release.id} className="side-record">
          <strong>release {release.releaseNo}</strong><small className="muted">revision {release.revision} ／ {formatDateTime(release.publishedAt)}</small>
          {release.id === activeReleaseId ? <Badge tone="green">有効</Badge> : <Button disabled={pending !== ''} onClick={() => { setTarget(release); setDialog('activate') }}>有効版にする</Button>}
        </div>) : <div className="panel-body"><Notice>まだ公開していません。</Notice></div>}</Panel>
      </div>
      {activateDialog()}
    </>
  }

  function activateDialog() {
    return dialog === 'activate' && target ? <Modal title="有効版を切り替え" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={pending !== ''} onClick={activate}>有効版を切り替え</Button>}>
      <p>{engine?.name} の有効版を release {target.releaseNo} に切り替えます。新規調査から適用され、進行中の調査の版は変わりません。</p>
    </Modal> : null
  }

  return <>
    {header}
    {context}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid engine-layout">
      <div className="side-stack">
        <Tabs label="構成セクション" current={tab} onChange={setTab} items={sections}/>
        <Panel title={sections.find(item => item.id === tab)?.label} icon={sections.find(item => item.id === tab)?.icon}>
          <div className="form-rows">
            {selector}
            {tab === 'model' && <>
              <Field label="システムのレイヤー"><input value={text(draft.layers)} onChange={event => edit({ layers: event.target.value })}/></Field>
              <Field label="Graph の関係種別"><input value={text(draft.relations)} onChange={event => edit({ relations: event.target.value })}/></Field>
              <Notice>関連は文書・ファイル単位で扱います。</Notice>
            </>}
            {tab === 'strategy' && <>
              <Field label="調査の目的"><textarea rows={3} value={text(draft.objective)} onChange={event => edit({ objective: event.target.value })}/></Field>
              <div className="form-line">
                <label><input type="checkbox" checked={draft.dynamic === true} onChange={event => edit({ dynamic: event.target.checked })}/>動的な調査計画を有効化</label>
                <label><input type="checkbox" checked={draft.replan === true} onChange={event => edit({ replan: event.target.checked })}/>調査中の計画修正を許可</label>
              </div>
              <label><input type="checkbox" checked={draft.localSearch === true} onChange={event => edit({ localSearch: event.target.checked })}/>選択したローカル資料を調査観点ごとに検索</label>
              {draft.localSearch === true && <Field label="ローカル資料検索方式">
                <select value={text(draft.localSearchStrategy) || 'keyword'} onChange={event => edit({ localSearchStrategy: event.target.value })}>
                  <option value="keyword">キーワード</option>
                  <option value="identifier_context">識別子を優先・前後の行を添付</option>
                </select>
              </Field>}
              {draft.localSearch === true && <Notice>Codex 接続モードでのみ有効です。選択した固定版からキーワードに一致する行を抽出します。外部検索は行いません。</Notice>}
              {draft.dynamic === true && <Notice>接続モードで条件を満たす場合のみ、固定計画の順序をモデルが提案します。対象や資料は増えません。</Notice>}
              <div className="form-line">
                <Field label="最大調査ステップ数"><input type="number" min="1" max="100" value={count(draft.steps)} onChange={event => edit({ steps: Number(event.target.value) })}/></Field>
                <Field label="最大探索深度"><input type="number" min="1" max="100" value={count(draft.depth)} onChange={event => edit({ depth: Number(event.target.value) })}/></Field>
              </div>
              <div className="form-line">
                <Field label="調査エンジンの時間上限（秒）" hint="未指定なら運用側の上限を使用。接続準備や保存は対象外。">
                  <input type="number" min="1" max="3600" step="1" value={String(budgetOf(draft).timeoutSeconds ?? '')}
                    onChange={event => {
                      const copy = { ...budgetOf(draft) }
                      if (event.target.value === '') delete copy.timeoutSeconds
                      else copy.timeoutSeconds = Number(event.target.value)
                      edit({ budget: copy })
                    }}/>
                </Field>
                <Field label="モデル呼出の上限" hint="順位付け・本調査・補足を合計。失敗した呼出も数えます。">
                  <select value={String(budgetOf(draft).maxModelTurns ?? 3)}
                    onChange={event => edit({ budget: { ...budgetOf(draft), maxModelTurns: Number(event.target.value) } })}>
                    {[1, 2, 3].map(number => <option key={number} value={number}>{number} 回</option>)}
                  </select>
                </Field>
              </div>
              <Notice>最大調査ステップ数は扱う観点数の上限です。探索深度は Graph 用の設定で、このローカル調査の時間や検索範囲は広げません。</Notice>
              {assetError && <Notice tone="red">{assetError}</Notice>}
              <Field label="公開済み Skill／MCP／Agent">
                <div className="editable-row">
                  <select aria-label="公開済み資産版" value={assetRef} onChange={event => setAssetRef(event.target.value)}>
                    <option value="">参照する版を選択</option>
                    {availableAssets.map(asset => <option key={`${asset.id}:${asset.version}`} value={`${asset.id}:${asset.version}`}>{asset.label}</option>)}
                  </select>
                  <Button disabled={!selectedAsset || refs.length + marketRefs.length >= 100} icon={Plus} onClick={() => {
                    if (!selectedAsset) return
                    edit({ refs: [...refs, { id: selectedAsset.id, version: selectedAsset.version }] })
                    setAssetRef('')
                  }}>参照を追加</Button>
                </div>
              </Field>
              {refs.map((ref, index) => <div className="editable-row" key={index}>
                <span>{assetOptions.find(asset => asset.id === Number(ref?.id) && asset.version === Number(ref?.version))?.label ?? `資産 ${ref?.id ?? '—'} / release ${ref?.version ?? '—'}`}</span>
                <Button icon={Trash2} aria-label={`資産参照 ${index + 1} を削除`} onClick={() => edit({ refs: refs.filter((_, position) => index !== position) })}/>
              </div>)}
              <Field label="市場の利用許可がある資産版">
                <div className="editable-row">
                  <select aria-label="市場の資産版" value={marketRef} onChange={event => setMarketRef(event.target.value)}>
                    <option value="">参照する版を選択</option>
                    {availableMarket.map(asset => <option key={`${asset.grantId}:${asset.assetVersionId}`} value={`${asset.grantId}:${asset.assetVersionId}`}>{asset.label}</option>)}
                  </select>
                  <Button disabled={!selectedMarket || refs.length + marketRefs.length >= 100} icon={Plus} onClick={() => {
                    if (!selectedMarket) return
                    edit({ marketRefs: [...marketRefs, { grantId: selectedMarket.grantId, assetVersionId: selectedMarket.assetVersionId }] })
                    setMarketRef('')
                  }}>市場の資産版を追加</Button>
                </div>
              </Field>
              {marketRefs.map((ref, index) => <div className="editable-row" key={index}>
                <span>{marketOptions.find(asset => asset.grantId === ref?.grantId && asset.assetVersionId === ref?.assetVersionId)?.label ?? `利用許可のない参照（資産版 ${ref?.assetVersionId ?? '—'}）`}</span>
                <Button icon={Trash2} aria-label={`市場資産参照 ${index + 1} を削除`} onClick={() => edit({ marketRefs: marketRefs.filter((_, position) => index !== position) })}/>
              </div>)}
            </>}
            {tab === 'viewpoints' && <>
              {texts(draft.viewpoints).map((item, index) => <div className="editable-row" key={index}>
                <Badge tone="blue">{index + 1}</Badge>
                <input aria-label={`調査観点 ${index + 1}`} value={item} onChange={event => edit({ viewpoints: texts(draft.viewpoints).map((value, i) => (i === index ? event.target.value : value)) })}/>
                <Button icon={Trash2} aria-label={`調査観点 ${index + 1} を削除`} onClick={() => edit({ viewpoints: texts(draft.viewpoints).filter((_, i) => i !== index) })}/>
              </div>)}
              <div className="editable-row">
                <input aria-label="追加する観点" placeholder="調査観点を追加…" value={viewpoint} onChange={event => setViewpoint(event.target.value)}/>
                <Button icon={Plus} disabled={!viewpoint.trim()} onClick={() => { edit({ viewpoints: [...texts(draft.viewpoints), viewpoint.trim()] }); setViewpoint('') }}>追加</Button>
              </div>
            </>}
            {tab === 'evidence' && <Field label="根拠の要件"><textarea rows={7} value={text(draft.evidence)} onChange={event => edit({ evidence: event.target.value })}/></Field>}
            {tab === 'finish' && <Field label="調査の完了条件"><textarea rows={7} value={text(draft.completion)} onChange={event => edit({ completion: event.target.value })}/></Field>}
          </div>
        </Panel>
        <Panel title="公開候補と公開版" icon={CloudUpload} action={<Badge tone="blue">{releases.length} 件</Badge>}>
          {releases.length ? releases.map(release => <div key={release.id} className="side-record">
            <strong>{release.candidate ? `未公開候補 ${release.id}` : `release ${release.releaseNo}`}</strong>
            <small className="muted">revision {release.revision} ／ {formatDateTime(release.publishedAt)}</small>
            {release.qualityGate && <small className="muted">品質ゲート合格 ／ Evals #{release.qualityGate.evalRunId}</small>}
            {release.candidate ? <Button disabled={pending !== '' || dirty || engine.revision !== release.revision} onClick={() => {
              setTarget(release); setDialog('promote')
            }}>品質ゲートを確認</Button>
            : release.id === activeReleaseId ? <Badge tone="green">有効</Badge> : <Button disabled={pending !== ''} onClick={() => { setTarget(release); setDialog('activate') }}>有効版にする</Button>}
          </div>) : <div className="panel-body"><Notice>まだ公開していません。検証に合格すると公開できます。</Notice></div>}
        </Panel>
      </div>
      <aside className="side-stack">
        <Panel title="構成プレビュー" icon={CodeXml}><pre className="code numbered">{yaml.split('\n').map((line, index) => <span key={index}><i>{index + 1}</i>{line}{'\n'}</span>)}</pre></Panel>
        <Panel title="検証結果" icon={FlaskConical}><div className="panel-body">
          {validation && validation.revision !== engine.revision && <Notice tone="gold">検証結果は revision {validation.revision} のものです。現在の revision {engine.revision} で再検証してください。</Notice>}
          {problems.length ? <Notice tone="red">{problems.map((problem, index) => <div key={index}>{problem}</div>)}</Notice>
            : validated ? <Notice tone="green">revision {engine.revision} の検証に合格しました。</Notice>
            : <Notice>下書きを保存して検証すると、公開できます。</Notice>}
          {validation && <small className="muted">検証日時 {formatDateTime(validation.createdAt)} ／ hash {validation.contentHash.slice(0, 12)}…</small>}
        </div></Panel>
      </aside>
    </div>
    <div className="page-actions">
      <Button icon={Save} disabled={pending !== '' || !dirty} onClick={save}>下書きを保存</Button>
      <Button icon={FlaskConical} disabled={pending !== '' || dirty} onClick={check}>検証を実行</Button>
      <Button icon={CloudUpload} tone="primary" disabled={pending !== '' || dirty || !validated} onClick={() => setDialog('publish')}>公開候補を確認</Button>
    </div>
    {dialog === 'publish' && <Modal title="エンジン構成を公開" close={() => setDialog(undefined)} actions={<>
      {!qualityGateRequired && <Button disabled={pending !== ''} onClick={() => publish(false)}>確認して公開</Button>}
      <Button tone="primary" disabled={pending !== '' || !stagePolicy} onClick={() => publish(true)}>品質ゲート用の候補に登録</Button>
    </>}>
      <p>{engine.name} の revision {engine.revision}。候補を登録すると、このエンジンの以降の公開には品質ゲートを通過する必要があります。未公開候補は Evals でのみ使用できます。</p>
      <Diff before={schemaView(baselineRelease?.content ?? {})} after={yaml}/>
    </Modal>}
    {dialog === 'promote' && target?.candidate && projectId && <ReleaseQualityGate
      key={`${projectId}/${target.id}`} projectId={projectId} candidate={target}
      close={() => setDialog(undefined)}
      onPublished={release => { setDialog(undefined); setNotice(`品質ゲートに合格し release ${release.releaseNo} を公開しました。`); setToken(current => current + 1) }}
    />}
    {activateDialog()}
    {createDialog()}
  </>
}
