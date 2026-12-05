import { useState } from 'react'
import { Archive, ArrowLeft, BookOpen, Check, ClipboardCheck, ClipboardList, Download, FileText, GitBranch, History, Layers3, MessageSquare, Pencil, Plus, Search, Send } from 'lucide-react'
import { knowledge, makeRun } from '../../demo/adapters'
import { businessAssessments, businessDomains } from '../../demo/business'
import { BusinessImpactPanel } from './business-impact'
import { historyEntry, snapshotLabel, statusTone, uid } from '../../domain/model'
import type { Candidate, Impact, Run, Submission, Task, TaskStatus } from '../../domain/model'
import { go, href, useRoute, useStore } from '../../app/store'
import { Badge, Button, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, SearchBox, SourceIcon, Tabs, download } from '../../ui/components'
import { Graph } from '../../ui/graph'

export function Investigations() {
  const { state, project, context, setState } = useStore()
  const { query } = useRoute()
  const [adding, setAdding] = useState(false)
  const [search, setSearch] = useState('')
  const [filter, setFilter] = useState('')
  const [objective, setObjective] = useState('')
  const [inputRef, setInputRef] = useState('')
  const [domainId, setDomainId] = useState<string>()
  const domains = businessDomains(project.id)
  const chosenDomain = domains.some(item => item.id === (domainId ?? query.get('domain'))) ? domainId ?? query.get('domain') ?? '' : ''
  const rows = state.runs.filter(item => item.context.projectId === project.id && (!filter || item.status === filter) && `${item.id} ${item.objective}`.toLowerCase().includes(search.toLowerCase()))
  const close = () => { setAdding(false); if (query.has('new')) go('/investigations') }
  function create() {
    if (!objective.trim()) return
    const run = makeRun(state.counter, context, objective.trim(), undefined, undefined, inputRef, chosenDomain)
    setState(old => ({ ...old, counter: old.counter + 1, runs: [run, ...old.runs] }))
    close()
    go(`/investigations/${run.id}`)
  }
  return <>
    <PageHeader title="影響調査" description="プロジェクトの調査履歴を確認し、新しい調査を開始します。" actions={<Button tone="primary" icon={Plus} onClick={() => setAdding(true)}>新しい調査</Button>}/>
    <Panel title="調査一覧" icon={ClipboardList} action={<Badge tone="gold">デモ</Badge>}>
      <div className="toolbar"><SearchBox label="調査を検索" value={search} onChange={setSearch}/><select aria-label="調査の状態" value={filter} onChange={event => setFilter(event.target.value)}><option value="">すべての状態</option><option>調査中</option><option>確定済み</option><option>アーカイブ済み</option></select></div>
      {rows.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>調査 ID / リクエスト</th><th>ナレッジ</th><th>状態</th><th>根拠</th></tr></thead><tbody>{rows.map(run => <tr key={run.id}><td><a className="table-link" href={href(`/investigations/${run.id}`)}>{run.objective}</a><small className="block muted">{run.id}</small></td><td>{snapshotLabel(project, run.context.snapshotId)}</td><td><Badge tone={statusTone(run.status)}>{run.status}</Badge></td><td>{run.evidence.length} 件</td></tr>)}</tbody></table></div> : <Empty title="該当する調査がありません">検索条件を変更するか、新しい調査を作成してください。</Empty>}
    </Panel>
    {(adding || query.has('new')) && <Modal title="新しい調査" close={close} actions={<Button disabled={!objective.trim()} tone="primary" onClick={create}>調査を作成（デモ）</Button>}>
      <Notice>{project.name} ／ {snapshotLabel(project, context.snapshotId)} ／ {context.engineVersion}</Notice>
      <Field label="調査リクエスト"><textarea value={objective} onChange={event => setObjective(event.target.value)} rows={4} autoFocus placeholder="対象の画面、変更内容、確認したい範囲など"/></Field>
      <Field label="対象の業務領域"><select value={chosenDomain} onChange={event => setDomainId(event.target.value)}><option value="">依頼内容から選ぶ（デモ）</option>{domains.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select></Field>
      <Field label="差分ファイル（任意）" hint="ファイル名のみを参照として保存します。内容の解析・送信は行いません。"><input type="file" accept=".txt,.md,.diff,.patch,.xlsx,.pdf" onChange={event => setInputRef(event.target.files?.[0]?.name ?? '')}/></Field>
    </Modal>}
  </>
}

const taskStates: TaskStatus[] = ['待機', '確認中', '確認済み', '取消']
const impacts: Impact[] = ['未確認', '可能性あり', '影響あり', '影響なし']
type Dialog = 'task' | 'finding' | 'confirm' | 'archive' | 'submit' | 'candidate'
export function Investigation({ id }: { id: string }) {
  const { state, project } = useStore()
  const run = state.runs.find(item => item.id === id && item.context.projectId === project.id)
  if (!run) return <><PageHeader title="影響調査ワークスペース" description="調査リクエスト、計画、候補と根拠を確認します。"/><Empty title="このプロジェクトに該当する調査はありません"><LinkButton to="/investigations">調査一覧へ</LinkButton></Empty></>
  return <Workspace key={run.id} run={run}/>
}

function Workspace({ run }: { run: Run }) {
  const { state, project, setState, notify } = useStore()
  const [dialog, setDialog] = useState<Dialog>()
  const [task, setTask] = useState<Task>()
  const [candidate, setCandidate] = useState<Candidate>()
  const [conclusion, setConclusion] = useState('')
  const [unresolved, setUnresolved] = useState('')
  const [rationale, setRationale] = useState('')
  const [error, setError] = useState('')
  const [activeSource, setActiveSource] = useState(run.candidates[0]?.sourceId ?? run.evidence[0]?.id ?? '')
  const [impactFilter, setImpactFilter] = useState('')
  const { query } = useRoute()
  const tab = query.get('view') === 'business' ? 'business' : query.get('view') === 'review' ? 'review' : 'result'
  const setTab = (value: string) => go(`/investigations/${run.id}${value === 'result' ? '' : '?view=' + value}`)
  const business = businessAssessments(run)
  const businessAreas = businessDomains(run.context.projectId).filter(item => business.some(row => row.domainId === item.id))
  const graph = knowledge.graph(run.context)
  const submitted = state.submissions.find(item => item.runId === run.id && item.status !== '差戻し')
  const editing = run.status === '調査中'
  const selected = graph.sources.find(item => item.id === activeSource)
  const candidateRows = run.candidates.filter(item => !impactFilter || item.impact === impactFilter)

  function update(change: Partial<Run>, label: string, before?: string) {
    setState(old => ({ ...old, runs: old.runs.map(item => item.id === run.id ? { ...item, ...change, history: [...item.history, historyEntry(label, before)] } : item) }))
    notify(label + '（デモ）')
  }
  function open(value: Dialog) {
    setError('')
    if (value === 'finding') { setConclusion(run.conclusion); setUnresolved(run.unresolved) }
    if (value === 'submit') setRationale('')
    setDialog(value)
  }
  function confirmRun() {
    if (!run.conclusion.trim()) { setError('先に所見を編集してください。'); return }
    if (run.candidates.some(item => ['影響あり', '影響なし'].includes(item.impact) && !run.evidence.some(source => source.id === item.sourceId))) {
      setError('確定判定を付けた候補ごとに根拠を追加してください。'); return
    }
    if ((run.tasks.some(item => ['確認中', '待機'].includes(item.status)) || run.candidates.some(item => ['未確認','可能性あり'].includes(item.impact))) && !run.unresolved.trim()) {
      setError('未完了のタスクや候補について、未確認事項を記入してください。'); return
    }
    if (business.some(item => ['影響あり','影響なし'].includes(item.impact) &&
        (!item.evidenceIds.length || item.evidenceIds.some(id => !run.evidence.some(source => source.id === id))))) {
      setError('確定した業務影響の判定と根拠を確認してください。'); return
    }
    update({ status: '確定済み', businessImpact: business }, '調査結果を確定')
    setDialog(undefined)
  }
  function submitRun() {
    if (!rationale.trim() || submitted || run.status !== 'アーカイブ済み') return
    const submission: Submission = { id: uid(), runId: run.id, projectId: project.id, title: run.objective, rationale: rationale.trim(), status: '審査待ち', comment: '' }
    setState(old => ({ ...old, submissions: [submission, ...old.submissions] }))
    setDialog(undefined)
    notify('ナレッジ登録申請を作成しました（デモ）')
    go('/reviews')
  }
  function report() {
    download(`${run.id}.md`, [
      `# 調査報告（デモ） ${run.id}`, run.objective, `状態: ${run.status}`, `知識: ${run.context.kb} / ${run.context.snapshotId}`, `エンジン: ${run.context.engineId} / ${run.context.engineVersion}`,
      '## 所見', run.conclusion || '未記入', '## 未確認事項', run.unresolved || '未記入', '## 影響候補',
      ...run.candidates.map(item => `- ${graph.sources.find(source => source.id === item.sourceId)?.name ?? item.sourceId} [${item.impact}] ${item.reason}`),
      '## 根拠', ...run.evidence.map(item => `- ${item.path} / ${item.locator} / ${item.context.snapshotId}`),
      '## 業務影響', ...business.map(item => {
        const area = businessAreas.find(area => area.id === item.domainId)
        const stage = area?.processes.find(process => process.id === item.processId)
        return `- ${area?.name ?? item.domainId} / ${stage?.name ?? item.processId} [${item.impact}] ${item.statement}；未確認: ${item.unknown || '未記入'}；根拠: ${item.evidenceIds.join(', ') || '未登録'}`
      }), '## 履歴', ...run.history.map(item => `- ${item.time} ${item.label}`),
    ].join('\n\n'))
  }

  return <>
    <PageHeader title="影響調査ワークスペース" description="設計・実装・ファイル間の関係をもとに、変更の波及を確認します。" meta={<><code>{run.id}</code><Badge tone={statusTone(run.status)}>{run.status}・デモ</Badge></>} actions={<>
      <LinkButton to="/investigations" icon={ArrowLeft}>調査一覧</LinkButton>{run.threadId && <LinkButton to={`/chat?thread=${run.threadId}`} icon={MessageSquare}>会話に戻る</LinkButton>}
    </>}/>
    <div className="context-strip"><span><DatabaseMark/>{run.context.kb} / {snapshotLabel(project, run.context.snapshotId)}</span><span><Layers3 size={16}/>{run.context.engineId} {run.context.engineVersion}</span><span><History size={16}/>固定された調査コンテキスト</span></div>
    <Tabs label="調査タブ" current={tab} onChange={setTab} items={[{ id: 'result', label: '調査結果', icon: ClipboardList }, { id: 'business', label: '業務影響', icon: GitBranch }, { id: 'review', label: '所見・履歴', icon: History }]}/>
    {tab === 'result' && businessAreas.length > 0 && <div className="business-scope" aria-label="対象の業務領域">{businessAreas.map(area => <a key={area.id} href={href(`/explore?run=${run.id}&domain=${area.id}`)}><GitBranch size={14}/>{area.name}</a>)}<button className="button default" onClick={() => setTab('business')}>業務への影響を確認</button></div>}
    {tab === 'business' ? <BusinessImpactPanel run={run} editing={editing} onChange={(rows, label, before) => update({ businessImpact: rows }, label, before)}/> : tab === 'result' ? <>
      <div className="page-grid inv-top">
        <div className="side-stack">
          <Panel title="調査リクエスト" icon={FileText}><div className="request-strip">{run.objective}{run.inputRef && <small>差分参照　{run.inputRef}</small>}</div></Panel>
          <Panel title="調査プラン" icon={ClipboardList} action={editing && <Button icon={Plus} onClick={() => { setTask({ id: uid(), title: '', note: '', status: '待機' }); open('task') }}>タスクを追加</Button>}>
            <ol className="task-list">{run.tasks.map((item, index) => <li key={item.id}><span className={`task-dot ${statusTone(item.status)}`}>{item.status === '確認済み' ? <Check size={13}/> : index + 1}</span><div><strong>{item.title}</strong>{item.note && <small>{item.note}</small>}</div><Badge tone={statusTone(item.status)}>{item.status}</Badge>{editing && <button aria-label={`タスクを編集 ${item.title}`} className="icon-button" onClick={() => { setTask(item); open('task') }}><Pencil size={14}/></button>}</li>)}</ol>
          </Panel>
        </div>
        <Panel title="調査アシスタント" icon={Layers3} action={<Badge tone="gold">デモ</Badge>}>
          <div className="panel-body"><h3>現在の所見</h3><p className="note-block">{run.conclusion || '所見はまだ入力されていません。資料と候補を確認し、判定の理由を記録してください。'}</p>
            <h3>未確認事項</h3><p>{run.unresolved || '未確認事項は未記入です。'}</p>
            {editing && <Button icon={Pencil} onClick={() => open('finding')}>所見を編集</Button>}
          </div>
        </Panel>
      </div>
      <div className="inv-results">
        <Panel title={`影響候補（${run.candidates.length} 件）`} icon={Layers3} action={<select aria-label="影響候補の判定" value={impactFilter} onChange={event => setImpactFilter(event.target.value)}><option value="">すべて</option>{impacts.map(item => <option key={item}>{item}</option>)}</select>}>
          {candidateRows.length ? <div className="table-scroll"><table className="data-table mini"><thead><tr><th>対象</th><th>判定</th></tr></thead><tbody>{candidateRows.map(item => {
            const source = graph.sources.find(source => source.id === item.sourceId)
            return <tr key={item.sourceId} className={item.sourceId === activeSource ? 'active-row' : ''}><td><button className="plain table-link" onClick={() => setActiveSource(item.sourceId)}>{source && <SourceIcon kind={source.kind}/>} {source?.name ?? item.sourceId}</button></td><td><Badge tone={statusTone(item.impact)}>{item.impact}</Badge></td></tr>
          })}</tbody></table></div> : <Empty title="候補がありません"/>}
          {selected && <div className="selected-details"><strong>{selected.name}</strong><p>{run.candidates.find(item => item.sourceId === selected.id)?.reason ?? selected.note}</p>
            {editing && <Button icon={Pencil} onClick={() => { setCandidate(run.candidates.find(item => item.sourceId === selected.id) ?? { sourceId: selected.id, impact: '未確認', reason: '' }); open('candidate') }}>候補を編集</Button>}</div>}
        </Panel>
        <Panel title="影響関係" icon={GitBranch} action={<a className="muted-link" href={href(`/explore?run=${run.id}&node=${activeSource}`)}>探索で開く</a>}>
          <Graph sources={graph.sources} relations={graph.relations} selected={activeSource} onSelect={setActiveSource} compact/>
        </Panel>
        <Panel title={`根拠（${run.evidence.length} 件）`} icon={BookOpen}>
          {run.evidence.length ? run.evidence.map(item => <a className="evidence-row" key={item.id} href={href(`/explore/source/${item.id}?run=${run.id}`)}><SourceIcon kind={item.kind}/><span><strong>{item.name}</strong><small>{item.locator}</small></span><Badge tone="blue">{item.kind}</Badge></a>) : <Empty title="根拠がありません"/>}
          {editing && <div className="panel-footer"><LinkButton icon={Search} to={`/explore?run=${run.id}`}>探索から根拠を追加</LinkButton></div>}
        </Panel>
      </div>
    </> : <div className="page-grid"><Panel title="所見と未確認事項" icon={ClipboardCheck}><div className="panel-body"><h3>所見</h3><p>{run.conclusion || '未記入'}</p><h3>未確認事項</h3><p>{run.unresolved || '未記入'}</p>{editing && <Button icon={Pencil} onClick={() => open('finding')}>所見を編集</Button>}</div></Panel>
      <Panel title="修訂履歴" icon={History}><div className="panel-body"><ol className="timeline">{[...run.history].reverse().map((entry, index) => <li key={index}><strong>{entry.label}</strong><small>{new Date(entry.time).toLocaleString('ja-JP')}</small>{entry.before && <details><summary>変更前</summary><p>{entry.before}</p></details>}</li>)}</ol></div></Panel></div>}
    <div className="page-actions"><Button icon={Download} onClick={report}>レポートを出力</Button>{editing && <Button icon={ClipboardCheck} onClick={() => setTab('review')}>レビュー</Button>}
      {editing && <Button icon={Check} tone="primary" onClick={() => open('confirm')}>調査結果を確定</Button>}
      {run.status === '確定済み' && <Button icon={Archive} tone="primary" onClick={() => open('archive')}>調査をアーカイブ</Button>}
      {run.status === 'アーカイブ済み' && (submitted ? <LinkButton to="/reviews" icon={ClipboardCheck}>申請を確認</LinkButton> : <Button icon={Send} tone="primary" onClick={() => open('submit')}>ナレッジ登録申請</Button>)}
    </div>
    {dialog === 'task' && task && <Modal title={run.tasks.some(item => item.id === task.id) ? '調査タスクを編集' : '調査タスクを追加'} close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!task.title.trim()} onClick={() => {
      const old = run.tasks.find(item => item.id === task.id)
      update({ tasks: old ? run.tasks.map(item => item.id === task.id ? task : item) : [...run.tasks, task] }, old ? '調査タスクを修訂' : '調査タスクを追加', old && `${old.title} / ${old.status} / ${old.note}`)
      setDialog(undefined)
    }}>保存（デモ）</Button>}>
      <Field label="タスク名"><input value={task.title} onChange={e => setTask({ ...task, title: e.target.value })}/></Field><Field label="調査内容"><textarea rows={3} value={task.note} onChange={e => setTask({ ...task, note: e.target.value })}/></Field><Field label="状態"><select value={task.status} onChange={e => setTask({ ...task, status: e.target.value as TaskStatus })}>{taskStates.map(item => <option key={item}>{item}</option>)}</select></Field>
    </Modal>}
    {dialog === 'candidate' && candidate && <Modal title="影響候補を編集" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!candidate.reason.trim()} onClick={() => {
      const old = run.candidates.find(item => item.sourceId === candidate.sourceId)
      update({ candidates: old ? run.candidates.map(item => item.sourceId === candidate.sourceId ? candidate : item) : [...run.candidates, candidate] }, '影響判定を修訂', old && `${old.impact}: ${old.reason}`)
      setDialog(undefined)
    }}>保存（デモ）</Button>}><Field label="判定"><select value={candidate.impact} onChange={e => setCandidate({ ...candidate, impact: e.target.value as Impact })}>{impacts.map(item => <option key={item}>{item}</option>)}</select></Field><Field label="判定の理由"><textarea rows={4} value={candidate.reason} onChange={e => setCandidate({ ...candidate, reason: e.target.value })}/></Field></Modal>}
    {dialog === 'finding' && <Modal title="所見を編集" close={() => setDialog(undefined)} actions={<Button tone="primary" onClick={() => { update({ conclusion, unresolved }, '所見を修訂', `${run.conclusion}\n未確認: ${run.unresolved}`); setDialog(undefined) }}>保存（デモ）</Button>}>
      <Field label="所見"><textarea rows={4} value={conclusion} onChange={event => setConclusion(event.target.value)}/></Field><Field label="未確認事項"><textarea rows={3} value={unresolved} onChange={event => setUnresolved(event.target.value)}/></Field>
    </Modal>}
    {dialog === 'confirm' && <Modal title="調査結果を確定" close={() => setDialog(undefined)} actions={<Button tone="primary" onClick={confirmRun}>人が確認して確定（デモ）</Button>}><p>{run.id} の所見と根拠を確定します。未確認事項は報告に残ります。</p>{error && <Notice tone="red">{error}</Notice>}</Modal>}
    {dialog === 'archive' && <Modal title="調査をアーカイブ" close={() => setDialog(undefined)} actions={<Button tone="primary" onClick={() => { update({ status: 'アーカイブ済み' }, '調査記録をアーカイブ'); setDialog(undefined) }}>アーカイブする（デモ）</Button>}><p>{run.id} をプロジェクトの調査履歴に保存します。正式ナレッジへの登録は別途申請できます。</p></Modal>}
    {dialog === 'submit' && <Modal title="ナレッジ登録申請" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!rationale.trim()} onClick={submitRun}>審査に提出（デモ）</Button>}><Notice>調査記録 {run.id} の登録申請を作成します。審査状態はデモ用です。</Notice><Field label="申請理由"><textarea rows={4} value={rationale} onChange={event => setRationale(event.target.value)}/></Field></Modal>}
  </>
}
function DatabaseMark() { return <BookOpen size={16}/> }

export function Reviews() {
  const { state, project, setState, notify } = useStore()
  const [selected, setSelected] = useState<Submission>()
  const [comment, setComment] = useState('')
  const rows = state.submissions.filter(item => item.projectId === project.id)
  const onReview = (status: Submission['status']) => {
    if (!selected || !comment.trim()) return
    setState(old => ({ ...old, submissions: old.submissions.map(item => item.id === selected.id && item.status === '審査待ち' ? { ...item, status, comment } : item) }))
    notify('審査結果を保存しました（デモ）')
    setSelected(undefined)
  }
  return <>
    <PageHeader title="レビュー・ナレッジ登録申請" description="アーカイブから明示的に提出された申請と、その審査結果を確認します。"/>
    <Panel title="登録申請一覧" icon={ClipboardCheck} action={<Badge tone="gold">審査デモ</Badge>}>
      {rows.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>対象調査</th><th>申請理由</th><th>状態</th><th>操作</th></tr></thead><tbody>{rows.map(item => <tr key={item.id}>
        <td><a className="table-link" href={href(`/investigations/${item.runId}`)}>{item.title}</a><small className="block muted">{item.runId}</small></td><td>{item.rationale}</td><td><Badge tone={statusTone(item.status)}>{item.status}</Badge>{item.comment && <small className="block">{item.comment}</small>}</td><td>{item.status === '審査待ち' && <Button onClick={() => { setSelected(item); setComment('') }}>審査を開く</Button>}</td>
      </tr>)}</tbody></table></div> : <Empty title="登録申請はありません"><LinkButton to="/investigations">調査履歴を開く</LinkButton></Empty>}
    </Panel>
    {selected && <Modal title="ナレッジ登録申請の審査（デモ）" close={() => setSelected(undefined)} actions={<><Button disabled={!comment.trim()} onClick={() => onReview('差戻し')}>差戻し</Button><Button tone="primary" disabled={!comment.trim()} onClick={() => onReview('承認済み')}>承認を記録</Button></>}>
      <p>{selected.rationale}</p><Notice>審査結果はローカルにのみ記録されます。</Notice><Field label="審査コメント"><textarea rows={4} value={comment} onChange={event => setComment(event.target.value)}/></Field>
    </Modal>}
  </>
}
