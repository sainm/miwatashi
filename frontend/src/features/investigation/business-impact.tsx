import { useState } from 'react'
import { BookOpen, GitBranch, Pencil, Plus, Users } from 'lucide-react'
import { businessAssessments, businessDomains, businessScope } from '../../demo/business'
import type { ProcessAssessment } from '../../domain/business'
import type { Impact, Run } from '../../domain/model'
import { statusTone } from '../../domain/model'
import { href } from '../../app/store'
import { Badge, Button, Empty, Field, LinkButton, Modal, Notice, Panel, SourceIcon } from '../../ui/components'

export function BusinessImpactPanel({ run, editing, onChange }: {
  run: Run; editing: boolean; onChange: (rows: ProcessAssessment[], title: string, before?: string) => void
}) {
  const rows = businessAssessments(run)
  const domains = businessDomains(run.context.projectId)
  const assessable = domains.filter(domain => !rows.some(row => row.domainId === domain.id))
  const [selected, setSelected] = useState('')
  const [draft, setDraft] = useState<ProcessAssessment>()
  const [adding, setAdding] = useState(false)
  const [chosen, setChosen] = useState('')
  const selection = rows.find(row => row.processId === selected) ?? rows[0]
  const domain = domains.find(item => item.id === selection?.domainId)
  const process = domain?.processes.find(item => item.id === selection?.processId)
  const requiresEvidence = draft?.impact === '影響あり' || draft?.impact === '影響なし'
  const canSave = !!draft?.statement.trim() && (!requiresEvidence || !!draft.evidenceIds.length)
  return <>
    <div className="page-grid management-layout">
      <Panel title="業務影響の判定" icon={GitBranch} action={editing && assessable.length > 0 && <Button icon={Plus} onClick={() => { setChosen(assessable[0].id); setAdding(true) }}>業務領域を追加</Button>}>
        {rows.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>業務領域 / 工程</th><th>担当</th><th>業務影響</th><th>根拠</th></tr></thead><tbody>
        {rows.map(row => {
          const area = domains.find(item => item.id === row.domainId)
          const stage = area?.processes.find(item => item.id === row.processId)
          return <tr key={row.processId} className={selection?.processId === row.processId ? 'active-row' : ''}>
            <td><small className="block">{area?.name}</small><button className="plain table-link" onClick={() => setSelected(row.processId)}>{stage?.name ?? row.processId}</button></td>
            <td>{stage?.actor ?? '未設定'}</td><td><Badge tone={statusTone(row.impact)}>{row.impact}</Badge></td><td>{row.evidenceIds.length} 件</td>
          </tr>
        })}
        </tbody></table></div> : <Empty title="調査対象の業務領域が設定されていません">{editing && assessable.length ? '業務領域を追加して、影響が想定される工程を確認できます。' : 'この調査に登録された業務影響判定はありません。'}</Empty>}
      </Panel>
      <aside className="side-stack">
        {selection && domain && process && <Panel title="業務工程の詳細" icon={Users} action={<Badge tone="gold">デモ</Badge>}>
          <div className="panel-body"><div className="domain-path"><span>{domain.name}</span><span>{process.stage}</span></div>
            <h3>{process.name}</h3><p>{selection.statement}</p><h3>未確認事項</h3><p>{selection.unknown || '未記入'}</p>
            <div className="actions">{editing && <Button icon={Pencil} onClick={() => setDraft(selection)}>業務影響を編集</Button>}<LinkButton to={`/explore?run=${run.id}&domain=${domain.id}`} icon={BookOpen}>この業務の根拠を探索</LinkButton></div>
          </div>
          {selection.evidenceIds.map(id => {
            const source = run.evidence.find(item => item.id === id)
            return source && <a key={id} className="evidence-row" href={href(`/explore/source/${id}?run=${run.id}`)}><SourceIcon kind={source.kind}/><span><strong>{source.name}</strong><small>{source.locator}</small></span></a>
          })}
        </Panel>}
      </aside>
    </div>
    {adding && <Modal title="調査対象の業務領域を追加" close={() => setAdding(false)} actions={<Button tone="primary" disabled={!chosen} onClick={() => {
      const added = businessScope(run.context.projectId, run.scenario, chosen)
      onChange([...rows, ...added], '調査対象の業務領域を追加')
      setSelected(added[0]?.processId ?? '')
      setAdding(false)
    }}>追加する（デモ）</Button>}><Field label="業務領域"><select value={chosen} onChange={event => setChosen(event.target.value)}>{assessable.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select></Field></Modal>}
    {draft && <Modal title="業務影響を編集" close={() => setDraft(undefined)} actions={<Button tone="primary" disabled={!canSave} onClick={() => {
      const before = rows.find(row => row.processId === draft.processId)
      onChange(rows.map(row => row.processId === draft.processId ? draft : row), '業務影響を修訂', before && `${before.impact} / ${before.statement}`)
      setDraft(undefined)
    }}>保存（デモ）</Button>}>
      <Field label="業務への判定"><select value={draft.impact} onChange={event => setDraft({ ...draft, impact: event.target.value as Impact })}>{(['未確認', '可能性あり', '影響あり', '影響なし'] as const).map(item => <option key={item}>{item}</option>)}</select></Field>
      <Field label="業務への影響・理由"><textarea value={draft.statement} rows={3} onChange={event => setDraft({ ...draft, statement: event.target.value })}/></Field>
      <Field label="業務上の未確認事項"><textarea value={draft.unknown} rows={2} onChange={event => setDraft({ ...draft, unknown: event.target.value })}/></Field>
      <div><h3>判定を裏づける根拠</h3>
      {run.evidence.length ? run.evidence.map(item => <label className="filter-row" key={item.id}><input type="checkbox" checked={draft.evidenceIds.includes(item.id)} onChange={event => setDraft({ ...draft,
        evidenceIds: event.target.checked ? [...draft.evidenceIds, item.id] : draft.evidenceIds.filter(id => id !== item.id),
      })}/>{item.name} ・ {item.locator}</label>) : <Notice>探索で資料をこの調査に追加できます。</Notice>}
      </div>
      {requiresEvidence && !draft.evidenceIds.length && <Notice tone="red">確定判定を付けるには、根拠を一件以上選択してください。</Notice>}
    </Modal>}
  </>
}
