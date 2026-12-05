import { useEffect, useMemo, useState } from 'react'
import { ClipboardCheck, PackagePlus, Puzzle, RefreshCw, Send, Settings2, Store } from 'lucide-react'
import {
  createMarketPackage,
  createMarketSubmission,
  decideMarketSubmission,
  listMarketPackages,
  listMarketReleases,
} from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { MarketPackage, MarketRelease, MarketSubmission } from '../../api/schemas'
import { useProductProjects } from '../../app/product-projects'
import { go, useRoute } from '../../app/store'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, SearchBox, Tabs } from '../../ui/components'
import { GrantDialog } from './grants-product'
import {
  assetLabel,
  loadAssetOptions,
  marketCategories,
  packageContent,
  packageProblems,
  permissionChoices,
  releaseContent,
  type AssetOption,
} from './market-shared'

const stateLabel: Record<'none' | MarketSubmission['state'], string> = {
  none: '未申請', submitted: '申請中', approved: '公開済み', returned: '差戻し',
}
const stateTone: Record<'none' | MarketSubmission['state'], string> = {
  none: 'neutral', submitted: 'gold', approved: 'green', returned: 'red',
}

function useCatalog(projectId: string | null, filters: { category: string; q: string }, token: number) {
  const [releases, setReleases] = useState<MarketRelease[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  useEffect(() => {
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const list = await listMarketReleases(
          { category: filters.category || undefined, q: filters.q || undefined },
          controller.signal,
        )
        if (!controller.signal.aborted) setReleases(list)
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, filters.category, filters.q, token])
  return { releases, loading, error }
}

function CatalogTab({ projectId }: { projectId: string }) {
  const [category, setCategory] = useState('')
  const [input, setInput] = useState('')
  const [applied, setApplied] = useState('')
  const [token, setToken] = useState(0)
  const [selected, setSelected] = useState<MarketRelease>()
  const [notice, setNotice] = useState('')
  const { releases, loading, error } = useCatalog(projectId, { category, q: applied }, token)

  return <>
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid management-layout">
      <Panel title={`公開パッケージ（${releases.length} 件）`} icon={Puzzle} action={<Button icon={RefreshCw} disabled={loading} onClick={() => setToken(current => current + 1)}>再読み込み</Button>}>
        <form className="toolbar" onSubmit={event => { event.preventDefault(); setApplied(input.trim()) }}>
          <SearchBox label="パッケージを検索" value={input} onChange={setInput} placeholder="名前または概要（120 文字以内）"/>
          <select aria-label="市場カテゴリ" value={category} onChange={event => setCategory(event.target.value)}>
            <option value="">すべてのカテゴリ</option>
            {marketCategories.map(item => <option key={item}>{item}</option>)}
          </select>
          <Button type="submit" disabled={loading}>検索</Button>
        </form>
        {loading ? <div className="panel-body" role="status">読み込み中…</div>
          : error ? <div className="panel-body"><Notice tone="red">{error}</Notice></div>
          : releases.length ? releases.map(release => {
            const content = releaseContent(release)
            return <div className="plugin-row" key={release.id}>
              <span className="source-avatar"><Puzzle size={20}/></span>
              <div>
                <strong>{content.name}</strong>
                <p>{content.summary}</p>
                <div className="actions">
                  <Badge tone="blue">{content.category}</Badge>
                  <Badge>{content.semver}</Badge>
                  <Badge>release {release.releaseNo}</Badge>
                  {content.permissions.length > 0 && <Badge tone="gold">要求能力 {content.permissions.length}</Badge>}
                </div>
              </div>
              <Button onClick={() => setSelected(release)}>詳細を見る</Button>
            </div>
          }) : <Empty title="該当するパッケージがありません">審査承認前のパッケージは検索に出ません。</Empty>}
      </Panel>
      <aside className="side-stack">
        <Panel title="市場の決まり" icon={Store}><div className="panel-body">
          <p>承認済みの配布版だけがカタログに出ます。申請と審査は「出品管理」から行います。</p>
          <Notice>カタログは全プロジェクト共通です。導入の許可はプロジェクト単位で記録します。</Notice>
        </div></Panel>
      </aside>
    </div>
    {selected && <GrantDialog projectId={projectId} release={selected} close={() => setSelected(undefined)}
      onDone={message => { setNotice(message); setToken(current => current + 1) }}/>}
  </>
}

type Draft = { name: string; category: string; semver: string; summary: string; permissions: string[]; assets: { assetId: number; releaseNo: number }[] }

function PublishTab({ projectId }: { projectId: string }) {
  const [packages, setPackages] = useState<MarketPackage[]>([])
  const [options, setOptions] = useState<AssetOption[]>([])
  const [submissions, setSubmissions] = useState<Record<number, MarketSubmission>>({})
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [draft, setDraft] = useState<Draft>()
  const [review, setReview] = useState<MarketPackage>()
  const [comment, setComment] = useState('')
  const { releases } = useCatalog(projectId, { category: '', q: '' }, token)

  useEffect(() => {
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const [list, assetOptions] = await Promise.all([
          listMarketPackages(projectId, controller.signal),
          loadAssetOptions(projectId, controller.signal),
        ])
        if (controller.signal.aborted) return
        setPackages(list)
        setOptions(assetOptions)
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => { setNotice(''); setActionError('') }, [projectId])

  const published = useMemo(() => {
    const map = new Map<number, MarketRelease>()
    for (const release of releases) {
      const current = map.get(release.packageId)
      if (!current || release.releaseNo > current.releaseNo) map.set(release.packageId, release)
    }
    return map
  }, [releases])

  const stateOf = (item: MarketPackage): 'none' | MarketSubmission['state'] =>
    submissions[item.id]?.state ?? (published.has(item.id) ? 'approved' : 'none')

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

  function create() {
    if (!draft) return
    void run('create', async () => {
      const result = await createMarketPackage(projectId, {
        name: draft.name.trim(),
        category: draft.category,
        semver: draft.semver.trim(),
        draft: { summary: draft.summary, permissions: draft.permissions, assets: draft.assets },
      })
      setDraft(undefined)
      setNotice(result.created
        ? `パッケージ「${result.data.name}」を作成しました。続けて審査に提出できます。`
        : `同じ内容のパッケージ「${result.data.name}」が既にあります。`)
      setToken(current => current + 1)
    })
  }

  function submit(item: MarketPackage) {
    void run(`submit-${item.id}`, async () => {
      const result = await createMarketSubmission(projectId, item.id, { revision: item.revision })
      setSubmissions(current => ({ ...current, [item.id]: result.data }))
      setNotice(result.created
        ? `「${item.name}」を審査に提出しました。`
        : `「${item.name}」は既に申請済みです。`)
    })
  }

  function decide(decision: 'approved' | 'returned') {
    if (!review) return
    const submission = submissions[review.id]
    if (!submission) return
    void run(`decide-${submission.id}`, async () => {
      const decided = await decideMarketSubmission(projectId, submission.id, {
        decision,
        ...(comment.trim() ? { comment: comment.trim() } : {}),
      })
      setSubmissions(current => ({ ...current, [review.id]: decided }))
      setReview(undefined)
      setComment('')
      setNotice(decision === 'approved'
        ? `「${review.name}」を承認しました。配布版がカタログに出ます。`
        : `「${review.name}」を差し戻しました。`)
      setToken(current => current + 1)
    })
  }

  const draftProblems = draft ? packageProblems(draft) : []
  const label = (assetId: number) => {
    const option = options.find(item => item.asset.id === assetId)
    return option ? assetLabel(option.asset) : `asset ${assetId}`
  }

  return <>
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <Notice tone="gold">申請の一覧を取得する操作が契約にないため、申請中の内容は再読み込みで失われます。審査は提出直後の画面で行ってください。差し戻し後の再申請は新しいバージョンでパッケージを作成します。</Notice>
    <Panel title="このプロジェクトの出品" icon={Store} action={<Button tone="primary" icon={PackagePlus} disabled={pending !== ''} onClick={() => setDraft({ name: '', category: marketCategories[0], semver: '1.0.0', summary: '', permissions: [], assets: [] })}>パッケージを作成</Button>}>
      {loading ? <div className="panel-body" role="status">読み込み中…</div>
        : error ? <div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div>
        : packages.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>パッケージ</th><th>収録内容</th><th>要求能力</th><th>出品状況</th><th>操作</th></tr></thead><tbody>
          {packages.map(item => {
            const content = packageContent(item)
            const state = stateOf(item)
            const release = published.get(item.id)
            return <tr key={item.id}>
              <td><strong>{item.name}</strong><small className="block muted">{item.category} ／ {item.semver}</small><small className="block muted">{content.summary}</small></td>
              <td>{content.assets.map(entry => `${label(Number(entry.assetId))} v${String(entry.releaseNo)}`).join('、') || '未設定'}</td>
              <td>{content.permissions.join('、') || 'なし'}</td>
              <td>
                <Badge tone={stateTone[state]}>{stateLabel[state]}</Badge>
                {release && <small className="block muted">release {release.releaseNo} ／ {formatDateTime(release.publishedAt)}</small>}
                {submissions[item.id]?.comment && <small className="block muted">{submissions[item.id].comment}</small>}
              </td>
              <td>
                {state === 'submitted' && <Button icon={ClipboardCheck} disabled={pending !== ''} onClick={() => { setReview(item); setComment('') }}>出品を審査</Button>}
                {state === 'none' && <Button icon={Send} disabled={pending !== ''} onClick={() => submit(item)}>審査に提出</Button>}
                {state === 'returned' && <small className="muted">新しいバージョンで再出品してください。</small>}
                {state === 'approved' && !submissions[item.id] && <small className="muted">公開済み</small>}
              </td>
            </tr>
          })}
        </tbody></table></div>
        : <Empty title="出品はありません">公開済みの Skill・MCP・Agent を選んでパッケージにまとめます。</Empty>}
    </Panel>
    {draft && <Modal title="市場に出品するパッケージ" close={() => setDraft(undefined)} actions={<Button tone="primary" disabled={pending !== '' || draftProblems.length > 0 || !draft.name.trim() || !draft.semver.trim()} onClick={create}>パッケージを作成</Button>}>
      <div className="form-line">
        <Field label="パッケージ名"><input value={draft.name} onChange={event => setDraft({ ...draft, name: event.target.value })}/></Field>
        <Field label="バージョン"><input value={draft.semver} onChange={event => setDraft({ ...draft, semver: event.target.value })}/></Field>
      </div>
      <Field label="カテゴリ"><select value={draft.category} onChange={event => setDraft({ ...draft, category: event.target.value })}>{marketCategories.map(item => <option key={item}>{item}</option>)}</select></Field>
      <Field label="パッケージの説明" hint="2,000 文字以内"><textarea rows={3} value={draft.summary} onChange={event => setDraft({ ...draft, summary: event.target.value })}/></Field>
      <div><h3>収録する公開版</h3>
        {options.length ? options.map(option => <Field key={option.asset.id} label={`${assetLabel(option.asset)} の収録版`}>
          <select value={draft.assets.find(entry => entry.assetId === option.asset.id)?.releaseNo ?? ''} onChange={event => {
            const others = draft.assets.filter(entry => entry.assetId !== option.asset.id)
            setDraft({ ...draft, assets: event.target.value ? [...others, { assetId: option.asset.id, releaseNo: Number(event.target.value) }] : others })
          }}>
            <option value="">収録しない</option>
            {option.releases.map(release => <option key={release.id} value={release.releaseNo}>v{release.releaseNo}</option>)}
          </select>
        </Field>) : <Notice>このプロジェクトに公開済みの資産がありません。先に Skill・MCP・Agent を公開してください。</Notice>}
      </div>
      <div><h3>要求する能力</h3>
        {permissionChoices.map(permission => <label className="filter-row" key={permission}>
          <input type="checkbox" checked={draft.permissions.includes(permission)} onChange={event => setDraft({
            ...draft,
            permissions: event.target.checked ? [...draft.permissions, permission] : draft.permissions.filter(item => item !== permission),
          })}/>{permission}
        </label>)}
        <small className="muted">導入時に同意を求める能力です。0 件でも出品できます。</small>
      </div>
      {draftProblems.length > 0 && <Notice tone="gold">{draftProblems.map((problem, index) => <div key={index}>{problem}</div>)}</Notice>}
      <Notice>パッケージの下書きは作成後に変更できません。内容を確定してから作成してください。</Notice>
    </Modal>}
    {review && <Modal title="市場への出品を審査" close={() => setReview(undefined)} actions={<>
      <Button disabled={pending !== ''} onClick={() => decide('returned')}>差し戻す</Button>
      <Button tone="primary" disabled={pending !== ''} onClick={() => decide('approved')}>承認して市場に公開</Button>
    </>}>
      <p>{review.name} {review.semver} ／ {packageContent(review).assets.map(entry => `${label(Number(entry.assetId))} v${String(entry.releaseNo)}`).join('、')}</p>
      <dl className="key-values">
        <dt>申請</dt><dd>{submissions[review.id] ? `#${submissions[review.id].id}（revision ${submissions[review.id].revision}）` : '—'}</dd>
        <dt>内容ハッシュ</dt><dd><code className="mono">{submissions[review.id]?.contentHash.slice(0, 16)}…</code></dd>
        <dt>要求能力</dt><dd>{packageContent(review).permissions.join('、') || 'なし'}</dd>
      </dl>
      <Notice>承認すると配布版が発行され、カタログ検索に出るようになります。申請後に草案が変わっている場合は承認できません。</Notice>
      <Field label="審査コメント" hint="2,000 文字以内。省略できます。"><textarea rows={3} value={comment} onChange={event => setComment(event.target.value)}/></Field>
    </Modal>}
  </>
}

export function MarketProduct() {
  const product = useProductProjects()
  const projectId = product.projectId
  const { query } = useRoute()
  const tab = query.get('view') === 'publish' ? 'publish' : 'catalog'

  const header = <PageHeader title="プラグイン市場" description="公開済みのパッケージを探し、プロジェクトで利用する機能を選びます。"
    actions={<LinkButton to="/plugins" icon={Settings2}>導入状況を管理</LinkButton>}/>
  const tabs = <Tabs label="市場メニュー" items={[{ id: 'catalog', label: 'パッケージを探す', icon: Puzzle }, { id: 'publish', label: '出品管理', icon: ClipboardCheck }]}
    current={tab} onChange={next => go(next === 'publish' ? '/market?view=publish' : '/market')}/>

  if (!projectId) {
    return <>
      <PageHeader title="プラグイン市場" description="公開済みのパッケージを探し、プロジェクトで利用する機能を選びます。"/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
  }
  return <>
    {header}
    {tabs}
    {tab === 'publish' ? <PublishTab projectId={projectId}/> : <CatalogTab projectId={projectId}/>}
  </>
}
