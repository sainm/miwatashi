import { useEffect, useState } from 'react'
import { ClipboardCheck, Layers3, Pencil, Plus } from 'lucide-react'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@openuidev/react-ui/Table'
import { Tag } from '@openuidev/react-ui/Tag'
import { listRunAssessments, listRunCandidates, putRunAssessment, saveRunCandidate } from '../../api/client'
import { newRequestId } from '../../api/config'
import { describeApiError, errorCodeOf } from '../../api/errors'
import type { ImpactState, InvestigationPlan, RunAssessment, RunCandidate } from '../../api/schemas'
import { impactLabels } from '../../app/strings'
import { Button, Empty, Field, Modal, Notice, Panel } from '../../ui/components'

const kindLabels: Record<RunCandidate['kind'], string> = { business_process: '業務工程', business_rule: '業務ルール', technical_asset: '技術資産' }
const kinds = Object.keys(kindLabels) as RunCandidate['kind'][]
const states = Object.keys(impactLabels) as ImpactState[]

export function candidateLabel(candidate: RunCandidate): string {
  const value = candidate.target.label ?? candidate.target.name
  return typeof value === 'string' && value.trim() ? value : `候補 #${candidate.id}`
}

// Domain and process identifiers are independently authored; escape the delimiter.
export function planProcesses(plan?: InvestigationPlan) {
  const part = (value: string) => value.replaceAll('%', '%25').replaceAll(':', '%3A')
  const entries = plan?.tasks.flatMap(task => task.kind === 'business_process' && task.domainId && task.processId
    ? [[`${part(task.domainId)}:${part(task.processId)}`, `${task.domainName ?? task.domainId} ／ ${task.label}`] as const] : []) ?? []
  return new Map<string, string>(entries.filter(([key]) => [...key].length <= 120))
}

function StateSelect({ value, onChange, disabled }: { value: ImpactState; disabled: boolean; onChange: (value: ImpactState) => void }) {
  return <select aria-label="判定" disabled={disabled} value={value} onChange={event => onChange(event.target.value as ImpactState)}>
    {states.map(state => <option key={state} value={state}>{impactLabels[state]}</option>)}
  </select>
}

type CandidateDraft = { type: 'candidate'; original?: RunCandidate; kind: RunCandidate['kind']; label: string; state: ImpactState; rationale: string; requestId: string }
type AssessmentDraft = { type: 'assessment'; original?: RunAssessment; key: string; candidateId: number | null; state: ImpactState; note: string; requestId: string }
type Draft = CandidateDraft | AssessmentDraft

export function RunWorkflow({ projectId, runId, plan, sequence, canEdit }: {
  projectId: string; runId: number; plan?: InvestigationPlan; sequence: number; canEdit: boolean
}) {
  const [data, setData] = useState<{ candidates: RunCandidate[]; assessments: RunAssessment[] }>()
  const [reload, setReload] = useState(0)
  const [error, setError] = useState('')
  const [draft, setDraft] = useState<Draft>()
  const [formError, setFormError] = useState('')
  const [conflict, setConflict] = useState(false)
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const processes = planProcesses(plan)
  useEffect(() => {
    const controller = new AbortController()
    setError('')
    Promise.all([listRunCandidates(projectId, runId, controller.signal), listRunAssessments(projectId, runId, controller.signal)])
      .then(([candidates, assessments]) => { if (!controller.signal.aborted) setData({ candidates, assessments }) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, runId, sequence, reload])

  function open(value: Draft) {
    setFormError('')
    setConflict(false)
    setNotice('')
    setDraft(value)
  }
  function candidate(original?: RunCandidate) {
    open({ type: 'candidate', original, label: original ? candidateLabel(original) : '', kind: original?.kind ?? 'business_process',
      state: original?.impactState ?? 'unknown', rationale: original?.rationale ?? '', requestId: newRequestId() })
  }
  function assess(original?: RunAssessment) {
    open({ type: 'assessment', original, key: original?.processKey ?? '', candidateId: original?.candidateId ?? null,
      state: original?.state ?? 'unknown', note: original?.note ?? '', requestId: newRequestId() })
  }

  async function save() {
    if (!canEdit || busy || !draft || conflict) return
    setBusy(true)
    setFormError('')
    try {
      if (draft.type === 'candidate') {
        const values = { target: { ...draft.original?.target, label: draft.label.trim() },
          impactState: draft.state, rationale: draft.rationale.trim() }
        const saved = await saveRunCandidate(projectId, runId, draft.original
          ? { ...values, id: draft.original.id, revision: draft.original.revision }
          : { ...values, kind: draft.kind, requestId: draft.requestId })
        setNotice(`候補 #${saved.id} を保存しました（版 ${saved.revision}）。`)
      } else {
        const saved = await putRunAssessment(projectId, runId, draft.key.trim(), {
          requestId: draft.requestId, revision: draft.original?.revision, state: draft.state,
          candidateId: draft.candidateId, note: draft.note.trim(),
        })
        setNotice(`工程評価を保存しました（版 ${saved.revision}）。`)
      }
      setDraft(undefined)
      setReload(token => token + 1)
    } catch (cause) {
      if (errorCodeOf(cause) === 'revision_conflict') {
        setConflict(true)
        setReload(token => token + 1)
        setFormError('別の更新が保存されています。編集を閉じ、一覧の最新版を開いて内容を確認してください。')
      } else {
        setFormError(describeApiError(cause))
      }
    } finally {
      setBusy(false)
    }
  }

  const labelOf = (id: number | null) => {
    const item = data?.candidates.find(record => record.id === id)
    return id === null ? 'なし' : item ? `#${id} ${candidateLabel(item)}` : `#${id}`
  }
  const existingKey = draft?.type === 'assessment' && !draft.original
    && data?.assessments.some(item => item.processKey === draft.key.trim())
  const valid = draft?.type === 'candidate'
    ? !!draft.label.trim() && !!draft.rationale.trim()
    : draft?.type === 'assessment' && !!draft.key.trim() && !!draft.note.trim() && !existingKey
  return <div className="side-stack">
    <Notice>ここで保存するのは確認用の候補と工程評価です。所見の確定やナレッジの登録は行いません。</Notice>
    {error && <Notice tone="red">{error} <Button onClick={() => setReload(token => token + 1)}>再読み込み</Button></Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    {!data && !error && <p role="status">候補と工程評価を読み込み中…</p>}
    <Panel title="影響候補" icon={Layers3} action={canEdit && <Button icon={Plus} disabled={!data || !!error} onClick={() => candidate()}>候補を追加</Button>}>
      {data && (data.candidates.length ? <div className="table-scroll"><Table>
        <TableHeader><TableRow><TableHead>対象</TableHead><TableHead>判定（案）</TableHead><TableHead>理由</TableHead>{canEdit && <TableHead>操作</TableHead>}</TableRow></TableHeader>
        <TableBody>{data.candidates.map(item => <TableRow key={item.id}>
          <TableCell><strong>{candidateLabel(item)}</strong><small className="block muted">#{item.id} ／ {kindLabels[item.kind]} ／ 版 {item.revision}</small></TableCell>
          <TableCell><Tag text={impactLabels[item.impactState]}/></TableCell><TableCell>{item.rationale}</TableCell>
          {canEdit && <TableCell><Button icon={Pencil} onClick={() => candidate(item)}>候補を編集</Button></TableCell>}
        </TableRow>)}</TableBody>
      </Table></div> : <Empty title="影響候補はまだありません。"/>)}
    </Panel>
    <Panel title="工程評価" icon={ClipboardCheck} action={canEdit && <Button icon={Plus} disabled={!data || !!error} onClick={() => assess()}>工程評価を追加</Button>}>
      {data && (data.assessments.length ? <div className="table-scroll"><Table>
        <TableHeader><TableRow><TableHead>工程</TableHead><TableHead>判定（案）</TableHead><TableHead>候補</TableHead><TableHead>記録</TableHead>{canEdit && <TableHead>操作</TableHead>}</TableRow></TableHeader>
        <TableBody>{data.assessments.map(item => <TableRow key={item.id}>
          <TableCell><strong>{processes.get(item.processKey) ?? item.processKey}</strong><small className="block muted">版 {item.revision}</small></TableCell>
          <TableCell><Tag text={impactLabels[item.state]}/></TableCell><TableCell>{labelOf(item.candidateId)}</TableCell><TableCell>{item.note}</TableCell>
          {canEdit && <TableCell><Button icon={Pencil} onClick={() => assess(item)}>工程評価を編集</Button></TableCell>}
        </TableRow>)}</TableBody>
      </Table></div> : <Empty title="工程評価はまだありません。"/>)}
    </Panel>
    {draft && canEdit && <Modal title={draft.type === 'candidate' ? '影響候補の記録' : '工程評価の記録'}
      close={() => { if (!busy) setDraft(undefined) }} actions={<Button tone="primary" disabled={!valid || busy || conflict} onClick={() => void save()}>保存</Button>}>
      {draft.type === 'candidate' ? <>
        <Field label="候補種別"><select disabled={!!draft.original || busy} value={draft.kind} onChange={event =>
          setDraft({ ...draft, kind: event.target.value as CandidateDraft['kind'], requestId: newRequestId() })}>
          {kinds.map(kind => <option key={kind} value={kind}>{kindLabels[kind]}</option>)}
        </select></Field>
        <Field label="候補名"><input disabled={busy} maxLength={200} value={draft.label} onChange={event =>
          setDraft({ ...draft, label: event.target.value, requestId: newRequestId() })}/></Field>
        <Field label="判断理由"><textarea disabled={busy} rows={4} maxLength={2000} value={draft.rationale} onChange={event =>
          setDraft({ ...draft, rationale: event.target.value, requestId: newRequestId() })}/></Field>
      </> : <>
        {!draft.original && processes.size > 0 && <Field label="固定計画の工程"><select disabled={busy} value={processes.has(draft.key) ? draft.key : ''} onChange={event =>
          setDraft({ ...draft, key: event.target.value, requestId: newRequestId() })}>
          <option value="">工程を選ぶ、またはキーを入力</option>
          {[...processes].map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select></Field>}
        <Field label="工程キー" hint="保存後は変更できません。"><input disabled={!!draft.original || busy} maxLength={120} value={draft.key} onChange={event =>
          setDraft({ ...draft, key: event.target.value, requestId: newRequestId() })}/></Field>
        {existingKey && <Notice tone="gold">この工程は評価済みです。一覧から編集してください。</Notice>}
        <Field label="関連する影響候補"><select disabled={busy} value={draft.candidateId ?? ''} onChange={event =>
          setDraft({ ...draft, candidateId: event.target.value ? Number(event.target.value) : null, requestId: newRequestId() })}>
          <option value="">なし</option>
          {data?.candidates.map(item => <option key={item.id} value={item.id}>{labelOf(item.id)}</option>)}
        </select></Field>
        <Field label="評価メモ"><textarea disabled={busy} rows={4} maxLength={2000} value={draft.note} onChange={event =>
          setDraft({ ...draft, note: event.target.value, requestId: newRequestId() })}/></Field>
      </>}
      <StateSelect disabled={busy} value={draft.state} onChange={value => { if (!busy) setDraft({ ...draft, state: value, requestId: newRequestId() }) }}/>
      {formError && <Notice tone="red">{formError}</Notice>}
    </Modal>}
  </div>
}
