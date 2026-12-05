import { useState } from 'react'
import { ArrowLeft, BookOpen, Compass, Database, FileText, Filter, GitBranch, Plus, SearchCode } from 'lucide-react'
import { knowledge, makeRun } from '../demo/adapters'
import { businessDomains } from '../demo/business'
import { processSources } from '../domain/business'
import { historyEntry, sameSourceContext, snapshotLabel, statusTone } from '../domain/model'
import type { Evidence, SourceKind } from '../domain/model'
import { Graph } from '../ui/graph'
import { go, href, useRoute, useStore } from '../app/store'
import { Badge, Button, Diff, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, SearchBox, SourceIcon, Tabs } from '../ui/components'

const kinds: SourceKind[] = ['画面', 'Java', '設計書', 'DB', '共通部品']
export function Explorer() {
  const { state, project, context } = useStore()
  const { query } = useRoute()
  const sourceRun = state.runs.find(item => item.id === query.get('run') && item.context.projectId === project.id)
  const graphContext = sourceRun?.context ?? context
  const { sources, relations } = knowledge.graph(graphContext)
  const [search, setSearch] = useState('')
  const [selectedKinds, setKinds] = useState<SourceKind[]>(kinds)
  const [relationType, setRelationType] = useState('')
  const [direction, setDirection] = useState('all')
  const [domainId, setDomainId] = useState<string>()
  const [processId, setProcessId] = useState('')
  const domains = businessDomains(project.id)
  const domain = domains.find(item => item.id === (domainId ?? query.get('domain')))
  const process = domain?.processes.find(item => item.id === processId)
  const inScope = process ? sources.filter(item => process.sourceIds.includes(item.id)) : domain ? processSources(domain, sources) : sources
  const [focus, setFocus] = useState(query.get('node') ?? '')
  const [add, setAdd] = useState(false)
  const filtered = inScope.filter(item => selectedKinds.includes(item.kind) && `${item.name} ${item.path} ${item.excerpt} ${item.note}`.toLowerCase().includes(search.trim().toLowerCase()))
  const selected = filtered.find(item => item.id === focus) ?? filtered[0]
  const evidence = selected && knowledge.evidence(graphContext, selected.id)
  const relevant = relations.filter(item => (!relationType || item.kind === relationType) &&
    (direction === 'all' || (direction === 'up' && item.to === selected?.id) || (direction === 'down' && item.from === selected?.id)))
  const neighbors = new Set(relevant.flatMap(item => [item.from, item.to]))
  const displayed = direction === 'all' && !relationType ? filtered : filtered.filter(item => item.id === selected?.id || neighbors.has(item.id))
  const linkSuffix = sourceRun ? `?run=${sourceRun.id}` : ''

  return <>
    <PageHeader title="ナレッジ探索" description="資料・ソースコード・ファイル関係を確認し、調査に使う根拠を見つけます。" actions={<Button tone="primary" icon={Plus} disabled={!evidence} onClick={() => setAdd(true)}>調査に追加</Button>}/>
    <div className="explore-toolbar panel"><SearchBox label="ナレッジを検索" value={search} onChange={setSearch} placeholder="資料名、ファイル、本文を検索…"/><span><Database size={16}/>{snapshotLabel(project, graphContext.snapshotId)}</span><Badge tone="gold">{sourceRun ? `${sourceRun.id} の固定版` : 'サンプルデータ'}</Badge></div>
    <div className="explore-layout">
      <aside><Panel title="絞り込み" icon={Filter}><div className="filter-stack"><h3>ソース種別</h3>
        {kinds.map(kind => <label className="filter-row" key={kind}><input type="checkbox" checked={selectedKinds.includes(kind)} onChange={event => setKinds(event.target.checked ? [...selectedKinds, kind] : selectedKinds.filter(item => item !== kind))}/><SourceIcon kind={kind}/><span>{kind}</span><small>{sources.filter(item => item.kind === kind).length}</small></label>)}
        <Field label="業務領域"><select value={domain?.id ?? ''} onChange={event => { setDomainId(event.target.value); setProcessId(''); setFocus('') }}><option value="">すべての領域</option>{domains.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select></Field>
        {domain && <Field label="業務工程"><select value={processId} onChange={event => { setProcessId(event.target.value); setFocus('') }}><option value="">すべての工程</option>{domain.processes.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select></Field>}
        <Field label="関係種別"><select value={relationType} onChange={event => setRelationType(event.target.value)}><option value="">すべて</option>{[...new Set(relations.map(item => item.kind))].map(item => <option key={item}>{item}</option>)}</select></Field>
        <Field label="探索方向"><select value={direction} onChange={event => setDirection(event.target.value)}><option value="all">すべて表示</option><option value="up">上流を表示</option><option value="down">下流を表示</option></select></Field>
        <Button onClick={() => { setSearch(''); setKinds(kinds); setDirection('all'); setRelationType(''); setFocus(''); setDomainId(''); setProcessId('') }}>絞り込みを解除</Button>
      </div></Panel></aside>
      <div className="side-stack">
        {domain && <Panel title="業務の範囲" icon={Compass}><div className="panel-body"><div className="domain-path"><span>{domain.name}</span>{process && <span>{process.stage}</span>}</div><p>{process ? `${process.actor} ／ ${process.expected}` : domain.summary}</p>{process && !process.sourceIds.length && <Notice>この工程にはナレッジ資料がまだ紐付いていません。</Notice>}</div></Panel>}
        <Panel title="関係探索" icon={GitBranch} action={<Badge tone="blue">{displayed.length} ノード</Badge>}>
          <Graph key={graphContext.snapshotId} sources={displayed} relations={relevant} selected={selected?.id ?? ''} onSelect={setFocus}/>
          <div className="graph-legend"><span><i className="legend-dot screen-node"/>画面</span><span><i className="legend-dot java-node"/>Java</span><span><i className="legend-dot doc-node"/>設計書</span><span><i className="legend-dot db-node"/>DB</span><span><i className="legend-dot shared-node"/>共通部品</span></div>
        </Panel>
        <Panel title={`関連コンテンツ（${filtered.length} 件）`} icon={BookOpen}>
          {filtered.length ? filtered.map(item => <button className={`related-row ${item.id === selected?.id ? 'active-row' : ''}`} type="button" key={item.id} onClick={() => { setFocus(item.id); setDirection('all') }}><SourceIcon kind={item.kind}/><strong>{item.name}</strong><small>{item.locator}</small></button>) : <Empty title="検索条件に一致する資料がありません"/>}
        </Panel>
      </div>
      <aside className="side-stack">
        <Panel title="選択中のノード" icon={Compass}>
          {selected ? <><div className="source-head"><span className="source-avatar"><SourceIcon kind={selected.kind} size={21}/></span><div><strong>{selected.name}</strong><small>{selected.kind}</small></div></div>
            <dl className="key-values"><dt>プロジェクト</dt><dd>{project.name}</dd><dt>スナップショット</dt><dd>{snapshotLabel(project, graphContext.snapshotId)}</dd><dt>位置</dt><dd>{selected.locator}</dd><dt>業務領域</dt><dd>{domains.filter(area => area.processes.some(item => item.sourceIds.includes(selected.id))).map(area => area.name).join('、') || '未紐付け'}</dd></dl>
            <div className="panel-body"><p>{selected.note}</p><LinkButton to={`/explore/source/${selected.id}${linkSuffix}`} icon={FileText}>ソース詳細を開く</LinkButton></div>
          </> : <Empty title="資料を選択してください"/>}
        </Panel>
        {selected && <Panel title="抜粋" icon={SearchCode}><pre className="code soft-code">{selected.excerpt}</pre></Panel>}
      </aside>
    </div>
    {add && evidence && <AddEvidence evidence={evidence} domainId={domain?.id} suggestedRun={sourceRun?.id} close={() => setAdd(false)}/>}
  </>
}

export function SourceDetail({ id }: { id: string }) {
  const { state, project, context } = useStore()
  const { query } = useRoute()
  const run = state.runs.find(item => item.id === query.get('run') && item.context.projectId === project.id)
  const source = run?.evidence.find(item => item.id === id) ?? knowledge.evidence(run?.context ?? context, id)
  const [tab, setTab] = useState('source')
  const [add, setAdd] = useState(false)
  if (!source) return <><PageHeader title="資料・ソース詳細" description="出典と変更内容を確認します。"/><Empty title="このプロジェクトに資料がありません"><LinkButton to="/explore">探索に戻る</LinkButton></Empty></>
  return <>
    <PageHeader title={source.name} description={source.note} meta={<Badge tone="gold">サンプル資料</Badge>} actions={<><LinkButton to={run ? `/investigations/${run.id}` : `/explore?node=${id}`} icon={ArrowLeft}>戻る</LinkButton><Button tone="primary" icon={Plus} onClick={() => setAdd(true)}>調査に追加</Button></>}/>
    <div className="context-strip"><span><Database size={16}/>{snapshotLabel(project, source.context.snapshotId)}</span><span><FileText size={16}/>{source.path}</span><span>{source.locator}</span></div>
    <Tabs label="資料の表示" current={tab} onChange={setTab} items={[{ id: 'source', label: '原文抜粋' }, { id: 'diff', label: 'サンプル差分' }]}/>
    <Panel title={tab === 'diff' ? '前回版との比較（デモ）' : '根拠の抜粋'} icon={FileText}><div className="panel-body">{tab === 'diff' ? <Diff before={source.previous} after={source.excerpt}/> : <pre className="code">{source.excerpt}</pre>}</div></Panel>
    {add && <AddEvidence evidence={source} suggestedRun={run?.id} close={() => setAdd(false)}/>}
  </>
}

function AddEvidence({ evidence, suggestedRun, domainId, close }: { evidence: Evidence; suggestedRun?: string; domainId?: string; close: () => void }) {
  const { state, context, project, setState, notify } = useStore()
  const eligible = state.runs.filter(run => run.context.projectId === project.id && run.status === '調査中')
  const [target, setTarget] = useState(eligible.find(run => run.id === suggestedRun)?.id ?? eligible.find(run => sameSourceContext(evidence.context, run.context))?.id ?? 'new')
  const selected = eligible.find(run => run.id === target)
  const mismatch = !!selected && !sameSourceContext(evidence.context, selected.context)
  const exists = !!selected?.evidence.some(item => item.id === evidence.id)
  function add() {
    if (mismatch || exists) return
    if (selected) {
      setState(old => ({ ...old, runs: old.runs.map(run => run.id === selected.id ? { ...run, evidence: [...run.evidence, evidence], history: [...run.history, historyEntry(`根拠を追加: ${evidence.name}`)] } : run) }))
      go(`/investigations/${selected.id}`)
    } else {
      const run = makeRun(state.counter, { ...context, ...evidence.context }, `${evidence.name} に関する影響調査`, undefined, evidence, undefined, domainId)
      setState(old => ({ ...old, counter: old.counter + 1, runs: [run, ...old.runs] }))
      go(`/investigations/${run.id}`)
    }
    notify('根拠を調査に追加しました（デモ）')
    close()
  }
  return <Modal title="根拠を調査に追加" close={close} actions={<Button tone="primary" disabled={mismatch || exists} onClick={add}>根拠を追加（デモ）</Button>}>
    <Notice>{evidence.name} ／ {evidence.locator} ／ {snapshotLabel(project, evidence.context.snapshotId)}</Notice>
    <Field label="追加先"><select value={target} onChange={event => setTarget(event.target.value)}>{eligible.map(run => <option key={run.id} value={run.id}>{run.id} · {snapshotLabel(project, run.context.snapshotId)}</option>)}<option value="new">同じ版で新しい調査を作成</option></select></Field>
    {mismatch && <Notice tone="red">追加先と資料のスナップショットが異なります。同じ版の調査を選んでください。</Notice>}
    {exists && <Notice>この根拠は追加済みです。</Notice>}{selected && <Badge tone={statusTone(selected.status)}>{selected.status}</Badge>}
  </Modal>
}
