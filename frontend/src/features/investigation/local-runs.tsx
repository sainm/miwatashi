import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowLeft, BookOpen, Check, ClipboardList, FileText, History, Layers3, Pencil, Play, Plus, RefreshCw, Search, Square } from 'lucide-react'
import { newRequestId } from '../../api/config'
import {
  addRunEvidence, addRunNote, cancelExecution, confirmFinding, createExecution, createRun, getExecution, getRun,
  getInvestigationPlan, getRunReport, listExecutions, listKnowledgeSnapshots, listLocalSources, listRunExternalEvidence, listRuns, patchFinding, searchLocalSources,
} from '../../api/client'
import { describeApiError, errorCodeOf } from '../../api/errors'
import { subscribeRunEvents } from '../../api/events'
import type { EventStreamState } from '../../api/events'
import { executionEventPayloadSchema } from '../../api/schemas'
import type { Execution, ExecutionDetail, ExecutionStatus, Finding, ImpactState, InvestigationPlan, LocalSource, Run, RunEvent, RunExternalEvidence, SearchHit, Target } from '../../api/schemas'
import { ModeGate } from '../../app/mode-gate'
import { isProductMode } from '../../app/mode'
import { useProductProjects } from '../../app/product-projects'
import { go, href, useRoute, useStore } from '../../app/store'
import {
  eventKindLabels, executionFailureLabels, executionModeLabels, executionResultLabels, executionStatusLabels, formatDateTime,
  impactLabels, localRunsText, reviewStateLabels, targetKindLabels,
} from '../../app/strings'
import { Badge, Button, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, SearchBox, Tabs } from '../../ui/components'

import { SnapshotComparison } from './snapshot-comparison'
import { EvidenceContextButton, ExternalEvidenceContextButton, type EvidenceScope } from './evidence-context'
import { evidenceLabel } from './evidence-label'
import { RunPresentation, localSearchFor, runtimeBudgetFor } from './run-presentation'
import { supplementFor } from './supplement-progress'
import { planRankFor, unresolvedFor } from './plan-ranking'
import { RunWorkflow } from './workflow-product'
import { runReportMarkdown } from './report-markdown'

const impactStates: ImpactState[] = ['impact', 'no_impact', 'unknown', 'not_examined']
const activeStatuses: ExecutionStatus[] = ['queued', 'running', 'cancel_requested']

const toImpactState = (value: string): ImpactState => impactStates.find(item => item === value) ?? 'unknown'
const executionTone = (status: ExecutionStatus) => status === 'succeeded' ? 'green' : status === 'failed' ? 'red' : status === 'cancelled' ? 'neutral' : 'blue'
const targetKindLabel = (kind: string) => targetKindLabels[kind] ?? kind

function eventDetail(event: RunEvent): string {
  const parts: string[] = []
  if (event.text) parts.push(event.text)
  if (event.kind === 'run.evidence_added') parts.push(evidenceLabel(event))
  const payload = executionEventPayloadSchema.safeParse(event.payload)
  if (payload.success) {
    if (payload.data.message) parts.push(payload.data.message)
    if (payload.data.status) parts.push(executionStatusLabels[payload.data.status])
    if (payload.data.resultKind) parts.push(executionResultLabels[payload.data.resultKind])
    if (payload.data.failureCode) parts.push(executionFailureLabels[payload.data.failureCode])
  }
  return parts.join(' ／ ')
}

function ExternalRunEvidence({ projectId, runId, token, connectionId, objective, baselineId, executionId, snapshotTrace, planReady }: {
  projectId: string; runId: number; token: number; connectionId?: number; objective: string;
  baselineId?: number; executionId?: number; snapshotTrace?: ReturnType<typeof executionEventPayloadSchema.parse>['externalSnapshotSearch']; planReady: boolean;
}) {
  const [items, setItems] = useState<RunExternalEvidence[]>()
  const [error, setError] = useState('')
  useEffect(() => {
    const controller = new AbortController()
    setError('')
    listRunExternalEvidence(projectId, runId, controller.signal)
      .then(records => { if (!controller.signal.aborted) setItems(records) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, runId, token])
  return <Panel title="外部ナレッジの根拠" icon={BookOpen} action={<LinkButton to={`/explore?run=${runId}`}>外部根拠を探す</LinkButton>}>
    <div className="panel-body">
      {error ? <Notice tone="red">{error}</Notice>
        : !items ? <p role="status">外部根拠を読み込んでいます…</p>
        : items.length === 0 ? <p className="muted">外部ナレッジの根拠はまだ追加されていません。</p>
        : items.map(item => <details key={item.id}>
          <summary>{item.locator} ／ {item.snapshotKey}</summary>
          <small className="block">{item.verifiedSourceId ? `接続先で再確認済み：${item.verifiedSourceId}` : '手動引用（未検証）'}</small>
          <p>{item.excerpt}</p><small>SHA-256：<code>{item.contentHash}</code></small>
          <div><ExternalEvidenceContextButton evidence={item}/></div>
        </details>)}
      {planReady && <SnapshotComparison key={connectionId ?? 'not-configured'} projectId={projectId} runId={runId}
        connectionId={connectionId} objective={objective} baselineId={baselineId} evidence={items} evidenceError={error}
        storedSearch={executionId && snapshotTrace ? { executionId, ...snapshotTrace } : undefined}/>}
    </div>
  </Panel>
}

type ProductScope = { id: string; name: string }

export function LocalRuns({ project, investigation = false }: { project?: ProductScope; investigation?: boolean }) {
  const { notify } = useStore()
  const { query } = useRoute()
  const route = investigation ? '/investigations' : '/local-runs'
  const listTitle = investigation ? '影響調査' : localRunsText.listTitle
  const [diff, setDiff] = useState<{ name: string; content: string }>()
  const [diffError, setDiffError] = useState('')
  const [readingDiff, setReadingDiff] = useState(false)
  const [runs, setRuns] = useState<Run[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [search, setSearch] = useState('')
  const [creating, setCreating] = useState(query.get('new') === '1')
  const [title, setTitle] = useState('')
  const [objective, setObjective] = useState('')
  const [pending, setPending] = useState(false)
  const [formError, setFormError] = useState('')
  const requestId = useRef(newRequestId())

  useEffect(() => {
    if (!isProductMode || !project) return
    const controller = new AbortController()
    setLoading(true)
    setError('')
    listRuns(project.id, controller.signal)
      .then(result => { if (!controller.signal.aborted) setRuns(result) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
      .finally(() => { if (!controller.signal.aborted) setLoading(false) })
    return () => controller.abort()
  }, [project, token])

  async function create() {
    if (!project || pending || readingDiff || diffError || !title.trim() || !objective.trim()) return
    setPending(true)
    setFormError('')
    try {
      const result = await createRun({
        projectId: project.id, title: title.trim(), objective: objective.trim(), requestId: requestId.current,
        designDiff: diff,
      })
      requestId.current = newRequestId()
      setCreating(false)
      setTitle('')
      setObjective('')
      setDiff(undefined)
      notify(result.created ? localRunsText.created : localRunsText.replayed)
      go(`${route}/${result.data.id}`)
    } catch (cause) {
      setFormError(describeApiError(cause))
    } finally {
      setPending(false)
    }
  }

  if (!isProductMode) return <ModeGate title={listTitle} description={localRunsText.listDescription} path="/local-runs"/>

  if (!project) return <Empty title="プロジェクトを選択してください。"/>

  const rows = runs.filter(run => `${run.title} ${run.objective}`.toLowerCase().includes(search.trim().toLowerCase()))
  return <>
    <PageHeader title={listTitle} description={localRunsText.listDescription} actions={<>
      <Button icon={RefreshCw} disabled={loading} onClick={() => setToken(current => current + 1)}>{localRunsText.reload}</Button>
      <Button tone="primary" icon={Plus} onClick={() => { setFormError(''); setCreating(true) }}>{localRunsText.create}</Button>
    </>}/>
    <Panel title={listTitle} icon={ClipboardList} action={<Badge tone="blue">{rows.length} {localRunsText.count}</Badge>}>
      <div className="toolbar"><SearchBox label={localRunsText.searchLabel} value={search} onChange={setSearch}/></div>
      {loading ? <div className="panel-body" role="status">{localRunsText.loading}</div>
        : error ? <div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>{localRunsText.retry}</Button></div>
        : rows.length ? <div className="table-scroll"><table className="data-table">
          <thead><tr><th>{localRunsText.columns.title}</th><th>{localRunsText.columns.objective}</th><th>{localRunsText.columns.created}</th></tr></thead>
          <tbody>{rows.map(run => <tr key={run.id}>
            <td><a className="table-link" href={href(`${route}/${run.id}`)}>{run.title}</a></td>
            <td>{run.objective}</td>
            <td>{formatDateTime(run.createdAt)}</td>
          </tr>)}</tbody>
        </table></div>
        : <Empty title={localRunsText.emptyTitle}>{localRunsText.emptyBody}</Empty>}
    </Panel>
    {creating && <Modal title={localRunsText.createTitle} close={() => { if (!pending && !readingDiff) { setCreating(false); setDiff(undefined); setDiffError(''); if (query.has('new')) go(route) } }} actions={<Button tone="primary" disabled={pending || readingDiff || !!diffError || !title.trim() || !objective.trim()} onClick={() => void create()}>{localRunsText.createAction}</Button>}>
      <Field label={localRunsText.form.title} hint={localRunsText.form.titleHint}><input value={title} onChange={event => setTitle(event.target.value)} autoFocus/></Field>
      <Field label={localRunsText.form.objective} hint={localRunsText.form.objectiveHint}><textarea rows={5} value={objective} onChange={event => setObjective(event.target.value)}/></Field>
      {investigation && <Field label="差分ファイル（任意）" hint="UTF-8 テキスト（256 KiB、1 行 4,000 文字まで）。作成時の差分を実行入力の初期値として固定します。">
        <input type="file" accept=".diff,.patch,.txt,.md" disabled={pending || readingDiff} onChange={event => {
          const file = event.target.files?.[0]
          setDiff(undefined)
          setFormError('')
          setDiffError('')
          if (!file) return
          if (file.size > 256 * 1024) {
            setDiffError('差分ファイルは 256 KiB 以下にしてください。')
            return
          }
          if (!/^.+\.(diff|patch|txt|md)$/i.test(file.name)) {
            setDiffError('差分ファイルは diff、patch、txt、md で指定してください。')
            return
          }
          setReadingDiff(true)
          void file.arrayBuffer().then(bytes => {
            const content = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes)
            if (!content.trim() || content.includes('\0')) setDiffError('差分ファイルには NUL 文字を含まない UTF-8 テキストを入力してください。')
            else if (content.split(/\r?\n/).some(line => Array.from(line).length > 4000)) setDiffError('差分ファイルの 1 行は 4,000 文字以下にしてください。')
            else setDiff({ name: file.name, content })
          }).catch(() => setDiffError('差分ファイルを UTF-8 テキストとして読み込めませんでした。')).finally(() => setReadingDiff(false))
        }}/>
      </Field>}
      {diffError && <Notice tone="red">{diffError} 差分なしで作成する場合は、いったん閉じてください。</Notice>}
      {formError && <Notice tone="red">{formError}</Notice>}
    </Modal>}
  </>
}

type Draft = {
  findingId: number
  executionId: number
  revision: number
  kind: string
  label: string
  domainId: string
  processId: string
  roles: string
  impactState: ImpactState
  rationale: string
  questions: string
  sequences: number[]
  assetRef: string
  error: string
}

function draftFrom(finding: Finding): Draft {
  return {
    findingId: finding.id,
    executionId: finding.executionId,
    revision: finding.revision,
    kind: finding.target.kind,
    label: finding.target.label,
    domainId: finding.target.domainId ?? '',
    processId: finding.target.processId ?? '',
    roles: (finding.target.roleIds ?? []).join('、'),
    impactState: finding.impactState,
    rationale: finding.rationale,
    questions: finding.openQuestions.join('\n'),
    sequences: [...finding.evidenceSequences],
    assetRef: finding.target.assetRef ?? '',
    error: '',
  }
}

export function LocalRunDetail({ id, project, investigation = false }: { id: string; project: ProductScope; investigation?: boolean }) {
  const { query: routeQuery } = useRoute()
  const product = useProductProjects()
  const canEditWorkflow = product.projects.some(item => item.id === project.id && item.roles.some(role => role === 'admin' || role === 'investigator'))
  const thread = routeQuery.get('thread')
  const route = investigation ? '/investigations' : '/local-runs'
  const listTitle = investigation ? '影響調査' : localRunsText.listTitle
  const runId = Number.parseInt(id, 10)
  const valid = Number.isInteger(runId) && runId > 0 && String(runId) === id
  const [plan, setPlan] = useState<InvestigationPlan>()
  const [planError, setPlanError] = useState('')
  const [run, setRun] = useState<Run | null>(null)
  const [events, setEvents] = useState<RunEvent[]>([])
  const [sources, setSources] = useState<LocalSource[]>([])
  const [pinned, setPinned] = useState<number[]>([])
  const sourceSelectionInitialized = useRef(false)
  const [includeExternal, setIncludeExternal] = useState(false)
  const [includeMcp, setIncludeMcp] = useState(false)
  const [snapshotId, setSnapshotId] = useState(0)
  const [snapshots, setSnapshots] = useState<Awaited<ReturnType<typeof listKnowledgeSnapshots>>>([])
  const [snapshotError, setSnapshotError] = useState('')
  const connectionId = plan?.knowledgeConnectionId
  useEffect(() => { setIncludeExternal(false); setIncludeMcp(false); setSnapshotId(0) }, [project.id, runId])
  useEffect(() => {
    setSnapshots([])
    setSnapshotError('')
    if (!investigation || !canEditWorkflow || !connectionId) return
    const controller = new AbortController()
    listKnowledgeSnapshots(project.id, connectionId, controller.signal)
      .then(items => { if (!controller.signal.aborted) setSnapshots(items) })
      .catch(cause => { if (!controller.signal.aborted) setSnapshotError(describeApiError(cause)) })
    return () => controller.abort()
  }, [project.id, runId, investigation, canEditWorkflow, connectionId])
  const [executions, setExecutions] = useState<Execution[]>([])
  const [detail, setDetail] = useState<ExecutionDetail | null>(null)
  const [selected, setSelected] = useState<number | null>(null)
  const selectedRef = useRef<number | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [backgroundError, setBackgroundError] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [token, setToken] = useState(0)
  const [tab, setTab] = useState(routeQuery.get('tab') === 'execution' ? 'execution' : 'overview')
  const [streamState, setStreamState] = useState<EventStreamState>('connecting')
  const [streamError, setStreamError] = useState('')
  const [noteText, setNoteText] = useState('')
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<SearchHit[]>([])
  const [truncated, setTruncated] = useState(false)
  const [searched, setSearched] = useState(false)
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState('')
  const [pendingAction, setPendingAction] = useState('')
  const [draft, setDraft] = useState<Draft | null>(null)
  const [confirming, setConfirming] = useState<Finding | null>(null)
  const noteRequestId = useRef(newRequestId())
  const executionRequestId = useRef(newRequestId())
  const confirmRequestId = useRef(newRequestId())
  const refreshTimer = useRef<number | null>(null)

  const mergeEvents = useCallback((incoming: RunEvent[]) => {
    setEvents(current => {
      const bySequence = new Map(current.map(item => [item.sequence, item]))
      for (const event of incoming) bySequence.set(event.sequence, event)
      return [...bySequence.values()].sort((left, right) => left.sequence - right.sequence)
    })
  }, [])

  const loadExecutions = useCallback(async (signal?: AbortSignal) => {
    const list = await listExecutions(project.id, runId, signal)
    if (!signal?.aborted) setExecutions(list)
    return list
  }, [project.id, runId])

  const loadDetail = useCallback(async (executionId: number, signal?: AbortSignal) => {
    const result = await getExecution(project.id, runId, executionId, signal)
    if (!signal?.aborted) setDetail(result)
    return result
  }, [project.id, runId])

  useEffect(() => {
    if (!valid || !isProductMode) return
    const controller = new AbortController()
    getInvestigationPlan(project.id, runId, controller.signal)
      .then(result => { if (!controller.signal.aborted) { setPlan(result); setPlanError('') } })
      .catch(cause => { if (!controller.signal.aborted) setPlanError(describeApiError(cause)) })
    return () => controller.abort()
  }, [project.id, runId, token, valid])

  const selectExecution = useCallback(async (executionId: number | null, signal?: AbortSignal) => {
    selectedRef.current = executionId
    setSelected(executionId)
    if (executionId === null) { setDetail(null); return }
    await loadDetail(executionId, signal)
  }, [loadDetail])

  const load = useCallback(async (signal: AbortSignal) => {
    setLoading(true)
    setError('')
    try {
      const [runResult, sourceResult, executionResult] = await Promise.all([
        getRun(project.id, runId, signal), listLocalSources(project.id, signal), listExecutions(project.id, runId, signal),
      ])
      if (signal.aborted) return
      setRun(runResult)
      setSources(sourceResult)
      setExecutions(executionResult)
      if (!sourceSelectionInitialized.current) {
        sourceSelectionInitialized.current = true
        setPinned(runResult.designDiff ? [runResult.designDiff.id] : sourceResult.slice(0, 32).map(item => item.id))
      }
      const current = selectedRef.current
      if (current === null && executionResult.length) await selectExecution(executionResult[0].id, signal)
      else if (current !== null) await loadDetail(current, signal)
    } catch (cause) {
      if (!signal.aborted) setError(describeApiError(cause))
    } finally {
      if (!signal.aborted) setLoading(false)
    }
  }, [project.id, runId, selectExecution, loadDetail])

  useEffect(() => {
    selectedRef.current = null
    if (refreshTimer.current !== null) { window.clearTimeout(refreshTimer.current); refreshTimer.current = null }
    setSelected(null)
    setDetail(null)
    setEvents([])
    setRun(null)
    setExecutions([])
    setSources([])
    sourceSelectionInitialized.current = false
    setPinned([])
    setBackgroundError('')
    setActionError('')
    setNotice('')
    setStreamError('')
    setDraft(null)
    setConfirming(null)
    return () => { if (refreshTimer.current !== null) { window.clearTimeout(refreshTimer.current); refreshTimer.current = null } }
  }, [project.id, runId])

  useEffect(() => {
    if (!isProductMode || !valid) return
    const controller = new AbortController()
    void load(controller.signal)
    return () => controller.abort()
  }, [load, token, valid])

  const scheduleRefresh = useCallback((executionId: number | null) => {
    if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current)
    refreshTimer.current = window.setTimeout(() => {
      refreshTimer.current = null
      void loadExecutions().catch(cause => setBackgroundError(describeApiError(cause)))
      if (executionId !== null) void loadDetail(executionId).catch(cause => setBackgroundError(describeApiError(cause)))
    }, 200)
  }, [loadExecutions, loadDetail])

  const handleEvent = useCallback((event: RunEvent) => {
    mergeEvents([event])
    if (event.kind.startsWith('execution.') || event.kind.startsWith('finding.')) scheduleRefresh(selectedRef.current)
  }, [mergeEvents, scheduleRefresh])

  useEffect(() => {
    if (!isProductMode || !valid) return
    return subscribeRunEvents({
      projectId: project.id,
      runId,
      onEvent: handleEvent,
      onState: (state, cause) => { setStreamState(state); setStreamError(cause ? describeApiError(cause) : '') },
    })
  }, [project.id, runId, valid, handleEvent])

  const active = executions.some(item => activeStatuses.includes(item.status))
  useEffect(() => {
    if (!active) return
    const controller = new AbortController()
    const timer = window.setInterval(() => {
      void loadExecutions(controller.signal).catch(cause => { if (!controller.signal.aborted) setBackgroundError(describeApiError(cause)) })
      const current = selectedRef.current
      if (current !== null) void loadDetail(current, controller.signal).catch(cause => { if (!controller.signal.aborted) setBackgroundError(describeApiError(cause)) })
    }, 2000)
    return () => { controller.abort(); window.clearInterval(timer) }
  }, [active, loadExecutions, loadDetail])

  const evidenceEvents = events.filter(event => event.kind === 'run.evidence_added')
  const noteEvents = events.filter(event => event.kind === 'run.note_added')
  const selectedExecution = executions.find(item => item.id === selected)
  const pinnedSnapshotId = executions.find(item => item.externalSnapshotId)?.externalSnapshotId
  const snapshotTrace = [...events].reverse().flatMap(event => {
    if (!selectedExecution || event.kind !== 'execution.progress') return []
    const result = executionEventPayloadSchema.safeParse(event.payload)
    return result.success && result.data.executionId === selectedExecution.id && result.data.externalSnapshotSearch
      ? [result.data.externalSnapshotSearch] : []
  })[0]
  const supplement = supplementFor(selectedExecution, events)
  const rankedPlan = planRankFor(selectedExecution, events)
  const quoted = (sourceId: number, line: number) => evidenceEvents.some(event => event.source?.id === sourceId && event.source.line === line)

  async function submitNote() {
    const text = noteText.trim()
    if (!text || pendingAction) return
    setPendingAction('note')
    setActionError('')
    try {
      const result = await addRunNote(project.id, runId, { text, requestId: noteRequestId.current })
      noteRequestId.current = newRequestId()
      mergeEvents([result.data])
      setNoteText('')
      setNotice(localRunsText.notes.added)
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPendingAction('')
    }
  }

  async function search() {
    const term = query.trim()
    if (!term || searching) return
    setSearching(true)
    setSearchError('')
    try {
      const result = await searchLocalSources(project.id, term)
      setHits(result.hits)
      setTruncated(result.truncated)
      setSearched(true)
    } catch (cause) {
      setSearchError(describeApiError(cause))
    } finally {
      setSearching(false)
    }
  }

  async function addEvidence(hit: SearchHit) {
    if (pendingAction) return
    setPendingAction('evidence')
    setActionError('')
    try {
      const result = await addRunEvidence(project.id, runId, { sourceId: hit.source.id, line: hit.source.line })
      mergeEvents([result.data])
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPendingAction('')
    }
  }

  const retainedVersions = new Map<number, { id: number; name: string }>()
  const latestIds = new Set(sources.map(source => source.id))
  // The uploaded diff is a Run input, not inferred from citations or a project search.
  // It must remain selectable even before the event stream has loaded.
  const designDiff = run?.designDiff
  if (designDiff && !latestIds.has(designDiff.id)) retainedVersions.set(designDiff.id, designDiff)
  for (const event of events) {
    if (event.kind === 'run.evidence_added' && event.source && !latestIds.has(event.source.id)) {
      retainedVersions.set(event.source.id, { id: event.source.id, name: event.source.name })
    }
  }
  const selectableIds = new Set([...latestIds, ...retainedVersions.keys()])

  async function startExecution() {
    if (pendingAction) return
    const sourceIds = pinned.filter(id => selectableIds.has(id))
    setPendingAction('execute')
    setActionError('')
    try {
      const result = await createExecution(project.id, runId, { sourceIds, requestId: executionRequestId.current, includeVerifiedExternalEvidence: includeExternal, includeReadOnlyMcp: includeMcp, externalSnapshotId: snapshotId || undefined })
      executionRequestId.current = newRequestId()
      setIncludeExternal(false)
      setIncludeMcp(false)
      setSnapshotId(0)
      await loadExecutions()
      await selectExecution(result.data.id)
      setNotice(localRunsText.executions.starting)
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPendingAction('')
    }
  }

  async function cancel(execution: Execution) {
    if (pendingAction) return
    setPendingAction('cancel')
    setActionError('')
    try {
      await cancelExecution(project.id, runId, execution.id)
      await loadExecutions()
      setNotice(localRunsText.executions.cancelling)
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPendingAction('')
    }
  }

  async function saveDraft() {
    if (!draft || pendingAction) return
    const target: Target = { kind: draft.kind.trim(), label: draft.label.trim() }
    if (draft.domainId.trim()) target.domainId = draft.domainId.trim()
    if (draft.processId.trim()) target.processId = draft.processId.trim()
    if (draft.assetRef.trim()) target.assetRef = draft.assetRef.trim()
    const roleIds = draft.roles.split(/[、,]/).map(item => item.trim()).filter(Boolean)
    if (roleIds.length) target.roleIds = roleIds
    const openQuestions = draft.questions.split('\n').map(item => item.trim()).filter(Boolean)
    setPendingAction('finding')
    try {
      const updated = await patchFinding(project.id, runId, draft.findingId, {
        revision: draft.revision, rationale: draft.rationale, impactState: draft.impactState, target, openQuestions, evidenceSequences: draft.sequences,
      })
      setDetail(current => current ? { ...current, findings: current.findings.map(item => item.id === updated.id ? updated : item) } : current)
      setDraft(null)
      setNotice(localRunsText.findings.updated)
    } catch (cause) {
      const message = describeApiError(cause)
      if (errorCodeOf(cause) === 'revision_conflict') {
        const latest = await loadDetail(draft.executionId).catch(() => null)
        const latestFinding = latest?.findings.find(item => item.id === draft.findingId)
        setDraft({ ...draft, revision: latestFinding?.revision ?? draft.revision, error: message })
      } else {
        setDraft({ ...draft, error: message })
      }
    } finally {
      setPendingAction('')
    }
  }

  async function confirm() {
    if (!confirming || pendingAction) return
    setPendingAction('confirm')
    setActionError('')
    try {
      const updated = await confirmFinding(project.id, runId, confirming.id, { revision: confirming.revision, requestId: confirmRequestId.current })
      confirmRequestId.current = newRequestId()
      setDetail(current => current ? { ...current, findings: current.findings.map(item => item.id === updated.id ? updated : item) } : current)
      setConfirming(null)
      setNotice(localRunsText.findings.confirmed)
    } catch (cause) {
      setActionError(describeApiError(cause))
      if (errorCodeOf(cause) === 'revision_conflict') {
        await loadDetail(confirming.executionId).catch(() => null)
        setConfirming(null)
      }
    } finally {
      setPendingAction('')
    }
  }

  async function downloadReport() {
    setActionError('')
    try {
      const report = await getRunReport(project.id, runId, undefined, tab === 'execution' ? selected ?? undefined : undefined)
      const url = URL.createObjectURL(new Blob([runReportMarkdown(report)], { type: 'text/markdown;charset=utf-8' }))
      const link = document.createElement('a')
      link.href = url
      link.download = `miwatashi-run-${runId}-execution-${report.execution?.id ?? 'unknown'}.md`
      link.click()
      window.setTimeout(() => URL.revokeObjectURL(url), 1000)
    } catch (cause) {
      setActionError(describeApiError(cause))
    }
  }

  if (!isProductMode) return <ModeGate title={localRunsText.detailDescription} description={localRunsText.listDescription} path={`/local-runs/${id}`}/>
  if (!valid) return <NotFound listTitle={listTitle} route={route}/>
  if (loading && !run) return <><PageHeader title={listTitle} description={localRunsText.loading}/><Panel title={localRunsText.loading} icon={ClipboardList}><div className="panel-body" role="status">{localRunsText.loading}</div></Panel></>
  if (error || !run) return <>
    <PageHeader title={listTitle} description={localRunsText.detailDescription} actions={<LinkButton to={route} icon={ArrowLeft}>{localRunsText.backToList}</LinkButton>}/>
    <Panel title={localRunsText.notFoundTitle} icon={ClipboardList}><div className="panel-body">
      <Notice tone="red">{error || localRunsText.notFoundBody}</Notice>
      <Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>{localRunsText.retry}</Button>
    </div></Panel>
  </>

  return <>
    <PageHeader title={run.title} description={run.objective} meta={<><code>Run {run.id}</code><Badge tone="blue">{project.name}</Badge></>} actions={<>
      <LinkButton to={route} icon={ArrowLeft}>{localRunsText.backToList}</LinkButton>
      {thread && /^\d+$/.test(thread) && <LinkButton to={`/chat?thread=${thread}`}>会話に戻る</LinkButton>}
      <LinkButton to={`/reviews?run=${run.id}`}>アーカイブ・審査</LinkButton>
      <Button icon={FileText} onClick={() => void downloadReport()}>Markdown 出力</Button>
      <Button icon={RefreshCw} disabled={loading} onClick={() => setToken(current => current + 1)}>{localRunsText.refresh}</Button>
    </>}/>
    <div className="context-strip">
      <span><Layers3 size={16}/>{localRunsText.projectLabel}: {project.name}</span>
      <span><History size={16}/>{formatDateTime(run.createdAt)}</span>
      <span>{localRunsText.history.stream}: {localRunsText.history.streamStates[streamState]}</span>
      <span>{localRunsText.executions.title} {executions.length} {localRunsText.count}</span>
      <span>報告の対象：{tab === 'execution' && selected ? `選択中の実行 #${selected}` : '最新の実行のみ'}</span>
    </div>
    {streamError && <Notice tone="red">{streamError}</Notice>}
    {backgroundError && <Notice tone="red">{backgroundError}</Notice>}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <Tabs label="ローカル調査タブ" current={tab} onChange={setTab} items={[
      { id: 'overview', label: localRunsText.tabs.overview, icon: FileText },
      { id: 'execution', label: localRunsText.tabs.execution, icon: Play },
      ...(investigation ? [{ id: 'workflow', label: '候補と工程評価', icon: ClipboardList }] : []),
      { id: 'history', label: localRunsText.tabs.history, icon: History },
    ]}/>
    {tab === 'overview' && <div className="page-grid">
      <div className="side-stack">
        <Panel title="調査計画" icon={ClipboardList}>
          <div className="panel-body">{planError ? <Notice tone="red">{planError}</Notice> : <RunPresentation section="plan" plan={plan}/>}</div>
        </Panel>
        <Panel title={localRunsText.notes.title} icon={FileText} action={<Badge tone="blue">{noteEvents.length} {localRunsText.count}</Badge>}>
          <div className="panel-body">
            <Field label={localRunsText.notes.label}><textarea rows={3} value={noteText} placeholder={localRunsText.notes.placeholder} onChange={event => setNoteText(event.target.value)}/></Field>
            <Button icon={Plus} disabled={pendingAction !== '' || !noteText.trim()} onClick={() => void submitNote()}>{localRunsText.notes.action}</Button>
          </div>
          {noteEvents.length ? <ol className="timeline panel-body">{[...noteEvents].reverse().map(event => <li key={event.sequence}><strong>{eventKindLabels[event.kind]}</strong><small>{formatDateTime(event.occurredAt)}</small><div>{event.text}</div></li>)}</ol>
            : <Empty title={localRunsText.notes.empty}/>}
        </Panel>
      </div>
      <div className="side-stack">
        <Panel title={localRunsText.sources.title} icon={BookOpen} action={<LinkButton to="/local-knowledge" icon={BookOpen}>{localRunsText.sources.openKnowledge}</LinkButton>}>
          <div className="toolbar"><SearchBox label={localRunsText.sources.search} value={query} onChange={setQuery} placeholder={localRunsText.sources.searchPlaceholder}/><Button icon={Search} disabled={!query.trim() || searching} onClick={() => void search()}>{localRunsText.sources.searchAction}</Button></div>
          {searchError && <div className="panel-body"><Notice tone="red">{searchError}</Notice></div>}
          {searched && !searchError && (hits.length ? <div className="table-scroll"><table className="data-table mini">
            <thead><tr><th>{localRunsText.sources.hits}</th><th>{localRunsText.sources.addEvidence}</th></tr></thead>
            <tbody>{hits.map(hit => <tr key={`${hit.source.id}-${hit.source.line}`}>
              <td><strong>{hit.source.name} {hit.source.line} {localRunsText.line}</strong><small className="block">{hit.text}</small></td>
              <td>{quoted(hit.source.id, hit.source.line) ? <Badge tone="green">{localRunsText.sources.added}</Badge>
                : <Button icon={Plus} disabled={pendingAction !== ''} onClick={() => void addEvidence(hit)}>{localRunsText.sources.addEvidence}</Button>}</td>
            </tr>)}</tbody>
          </table></div> : <Empty title={localRunsText.sources.noHits}/>)}
          {truncated && <div className="panel-footer"><Notice>{localRunsText.sources.truncated}</Notice></div>}
          <div className="panel-body"><h3>{localRunsText.sources.evidence}（{evidenceEvents.length} {localRunsText.count}）</h3>
            <RunPresentation section="evidence" evidence={evidenceEvents} evidenceScope={{ projectId: project.id, runId }}/>
          </div>
        </Panel>
        {investigation && <ExternalRunEvidence key={`${project.id}:${runId}`} projectId={project.id} runId={runId} token={token}
          connectionId={connectionId ?? undefined} objective={run.objective} baselineId={selectedExecution?.externalSnapshotId ?? pinnedSnapshotId}
          executionId={selectedExecution?.id} snapshotTrace={snapshotTrace} planReady={!!plan && !planError}/>}

      </div>
    </div>}
    {tab === 'execution' && <div className="page-grid">
      <div className="side-stack">
        <Panel title={localRunsText.executions.title} icon={Play} action={<Button tone="primary" icon={Play} disabled={pendingAction !== ''} onClick={() => void startExecution()}>{localRunsText.executions.start}</Button>}>
          <div className="panel-body">
            <h3>{localRunsText.executions.sources}</h3>
            {designDiff ? <Notice>作成時の差分：{designDiff.name} ／ 版 #{designDiff.id}。初期選択はこの版のみです。</Notice>
              : <p className="muted">この調査には固定した差分入力がありません。実行前に資料版を確認してください。{localRunsText.executions.sourcesHint}</p>}
            {sources.length ? sources.map(source => <label className="filter-row" key={source.id}>
              <input type="checkbox" checked={pinned.includes(source.id)} disabled={pendingAction !== '' || (!pinned.includes(source.id) && pinned.filter(id => selectableIds.has(id)).length >= 32)} onChange={event => setPinned(current => event.target.checked ? [...current, source.id] : current.filter(item => item !== source.id))}/>
              <span>{source.name}</span><small>版 #{source.id} ／ {formatDateTime(source.importedAt)}</small>
            </label>) : <Notice>{localRunsText.executions.noSources}</Notice>}
            {retainedVersions.size > 0 && <>
              <h4>固定差分または根拠で参照した旧版（必要な版だけ選択）</h4>
              {[...retainedVersions.values()].map(source => <label className="filter-row" key={source.id}>
                <input type="checkbox" checked={pinned.includes(source.id)}
                  disabled={pendingAction !== '' || (!pinned.includes(source.id) && pinned.filter(id => selectableIds.has(id)).length >= 32)}
                  onChange={event => setPinned(current => event.target.checked ? [...current, source.id] : current.filter(item => item !== source.id))}/>
                <span>{source.name} ／ 旧版 #{source.id}</span>
              </label>)}
            </>}
            {pinned.filter(id => selectableIds.has(id)).length >= 32 && <Notice>固定する資料は最大 32 版です。選択を外して入れ替えられます。</Notice>}
            {investigation && canEditWorkflow && connectionId && <Field label="外部 Snapshot を読み取り専用で検索"
              hint="選択した版に調査目的の先頭 500 文字までを送信します。一致した根拠を最大 8 件固定し、入力上限内でモデルに渡します。0 件または全件取得不可では所見を作りません。一部取得では業務影響を断定しません。">
              <select value={snapshotId || ''} disabled={pendingAction !== '' || includeExternal || includeMcp}
                onChange={event => setSnapshotId(Number(event.target.value))}>
                <option value="">自動検索しない</option>
                {snapshots.filter(item => !pinnedSnapshotId || item.id === pinnedSnapshotId).map(item =>
                  <option key={item.id} value={item.id}>{item.snapshotKey} ／ #{item.id}</option>)}
              </select>
              {snapshotError && <Notice tone="red">{snapshotError}</Notice>}
            </Field>}
            {investigation && <label className="filter-row">
              <input type="checkbox" checked={includeExternal} disabled={pendingAction !== '' || snapshotId !== 0} onChange={event => setIncludeExternal(event.target.checked)}/>
              <span>再確認済みの外部根拠を使用</span>
              <small>接続モードで、この Run の固定版の引用を最大 8 件、設定済みのモデルに送ります。</small>
            </label>}
            {investigation && <label className="filter-row">
              <input type="checkbox" checked={includeMcp} disabled={pendingAction !== '' || snapshotId !== 0} onChange={event => setIncludeMcp(event.target.checked)}/>
              <span>読み取り専用 MCP を照会</span>
              <small>運用設定によっては調査の問いのみを外部に送ります。資料・引用は送られません。応答は根拠にしません。</small>
            </label>}
          </div>
          {executions.length ? <div className="table-scroll"><table className="data-table mini">
            <thead><tr><th>{localRunsText.executions.status}</th><th>{localRunsText.executions.mode}</th><th>{localRunsText.executions.result}</th><th>{localRunsText.executions.queuedAt}</th><th>{localRunsText.executions.title}</th></tr></thead>
            <tbody>{executions.map(execution => <tr key={execution.id} className={execution.id === selected ? 'active-row' : ''}>
              <td><Badge tone={executionTone(execution.status)}>{executionStatusLabels[execution.status]}</Badge></td>
              <td>{executionModeLabels[execution.mode]}<small className="block">{execution.adapter} v{execution.adapterVersion}</small>{execution.externalSnapshotId && <small className="block">固定 Snapshot #{execution.externalSnapshotId}</small>}{!!execution.externalEvidenceIds?.length && <small className="block">外部引用 {execution.externalEvidenceIds.length} 件固定</small>}</td>
              <td>{execution.resultKind ? executionResultLabels[execution.resultKind] : '—'}{execution.failureCode && <small className="block">{executionFailureLabels[execution.failureCode]}</small>}</td>
              <td>{formatDateTime(execution.queuedAt)}</td>
              <td><Button disabled={execution.id === selected} onClick={() => void selectExecution(execution.id).catch(cause => setActionError(describeApiError(cause)))}>{execution.id === selected ? localRunsText.executions.selected : localRunsText.executions.select}</Button>
                {(execution.status === 'queued' || execution.status === 'running') && <Button icon={Square} disabled={pendingAction !== ''} onClick={() => void cancel(execution)}>{localRunsText.executions.cancel}</Button>}</td>
            </tr>)}</tbody>
          </table></div> : <Empty title={localRunsText.executions.empty}/>}
        </Panel>
      </div>
      <div className="side-stack">
        {snapshotTrace && <Panel title="固定 Snapshot の検索結果" icon={BookOpen}>
          <div className="panel-body">
            <p>{snapshotTrace.snapshotKey} ／ #{snapshotTrace.snapshotId}</p>
            {snapshotTrace.state === 'matched' ? <p>一致 {snapshotTrace.hitCount} 件 ／ 根拠 {snapshotTrace.pinnedCount} 件を固定</p>
              : snapshotTrace.state === 'partial' ? <>
                <p>一部取得：根拠 {snapshotTrace.pinnedCount} 件を固定／業務影響は未確認</p>
                <ul>{snapshotTrace.sourceGaps?.map(gap => <li key={gap.sourceId}>
                  {gap.relatedSourceId ? `${gap.relatedSourceId} → ` : ''}{gap.sourceId}：未確認（{{ source_unavailable: '取得不可', timeout: '取得時間切れ', permission_denied: '利用権限なし' }[gap.reason]}）
                </li>)}</ul>
              </> : snapshotTrace.state === 'no_match' ? <p>検索成功：該当なし（0 件）</p>
              : <p>取得不可（{snapshotTrace.unavailableReason}）</p>}
          </div>
        </Panel>}
        {rankedPlan && <Panel title={`実行時の調査順序（実行 #${selectedExecution?.id}）`} icon={ClipboardList}>
          <div className="panel-body"><RunPresentation section="rankedPlan" execution={selectedExecution} rankingEvents={events}/></div>
        </Panel>}
        {runtimeBudgetFor(selectedExecution, events).length > 0 && <Panel title="調査エンジンの実行制限" icon={History}>
          <div className="panel-body"><RunPresentation section="runtimeBudget" execution={selectedExecution} rankingEvents={events}/></div>
        </Panel>}
        {localSearchFor(selectedExecution, events) && <Panel title="ローカル資料の自動検索" icon={ClipboardList}>
          <div className="panel-body"><RunPresentation section="localSearch" execution={selectedExecution} rankingEvents={events}/></div>
        </Panel>}
        {!!unresolvedFor(selectedExecution, events).length && <Panel title="実行後の未確認事項" icon={ClipboardList}>
          <div className="panel-body"><RunPresentation section="unresolved" execution={selectedExecution} rankingEvents={events}/></div>
        </Panel>}
        {supplement && <Panel title={`補足調査（実行 #${selectedExecution?.id}）`} icon={History}>
          <div className="panel-body"><RunPresentation section="supplement" execution={selectedExecution}
            supplementEvents={supplement.outcome ? [supplement.started, supplement.outcome] : [supplement.started]}/></div>
        </Panel>}
        <Panel title={localRunsText.findings.title} icon={Layers3}>
          <div className="panel-body"><RunPresentation section="findings" findings={detail?.findings} plan={plan}
            renderFinding={finding => <FindingCard finding={finding} events={events} evidenceScope={{ projectId: project.id, runId }} onEdit={() => setDraft(draftFrom(finding))} onConfirm={() => setConfirming(finding)}/>}/></div>
        </Panel>
      </div>
    </div>}
    {tab === 'workflow' && investigation && <RunWorkflow projectId={project.id} runId={runId} plan={plan}
      canEdit={canEditWorkflow} sequence={events.reduce((seq, item) => item.kind === 'run.candidate_updated' || item.kind === 'run.assessment_updated' ? item.sequence : seq, 0)}/>}
    {tab === 'history' && <Panel title={localRunsText.history.title} icon={History} action={<Badge tone={streamState === 'open' ? 'green' : 'gold'}>{localRunsText.history.streamStates[streamState]}</Badge>}>
      {events.length ? <div className="panel-body"><ol className="timeline">{[...events].reverse().map(event => <li key={event.sequence}>
        <strong>{eventKindLabels[event.kind]}</strong><small>{formatDateTime(event.occurredAt)}</small><div>{eventDetail(event)}</div>
      </li>)}</ol></div> : <Empty title={localRunsText.history.empty}/>}
    </Panel>}
    {draft && <Modal title={localRunsText.findings.editTitle} close={() => setDraft(null)} actions={<Button tone="primary" disabled={pendingAction !== '' || !draft.rationale.trim() || !draft.label.trim() || !draft.kind.trim()} onClick={() => void saveDraft()}>{localRunsText.findings.save}</Button>}>
      <Field label={localRunsText.findings.kind}><input value={draft.kind} onChange={event => setDraft({ ...draft, kind: event.target.value })}/></Field>
      <Field label={localRunsText.findings.label}><input value={draft.label} onChange={event => setDraft({ ...draft, label: event.target.value })}/></Field>
      <Field label={localRunsText.findings.impact}><select value={draft.impactState} onChange={event => setDraft({ ...draft, impactState: toImpactState(event.target.value) })}>{impactStates.map(item => <option key={item} value={item}>{impactLabels[item]}</option>)}</select></Field>
      <Field label={localRunsText.findings.domain}><input value={draft.domainId} onChange={event => setDraft({ ...draft, domainId: event.target.value })}/></Field>
      <Field label={localRunsText.findings.process}><input value={draft.processId} onChange={event => setDraft({ ...draft, processId: event.target.value })}/></Field>
      <Field label={localRunsText.findings.roles}><input value={draft.roles} onChange={event => setDraft({ ...draft, roles: event.target.value })}/></Field>
      <Field label={localRunsText.findings.rationale} hint={localRunsText.findings.rationaleHint}><textarea rows={4} value={draft.rationale} onChange={event => setDraft({ ...draft, rationale: event.target.value })}/></Field>
      <Field label={localRunsText.findings.openQuestions} hint={localRunsText.findings.questionsHint}><textarea rows={3} value={draft.questions} onChange={event => setDraft({ ...draft, questions: event.target.value })}/></Field>
      <div className="field"><span>{localRunsText.findings.evidence}</span>
        {evidenceEvents.length ? evidenceEvents.map(event => <label className="filter-row" key={event.sequence}>
          <input type="checkbox" checked={draft.sequences.includes(event.sequence)} onChange={event_ => setDraft({ ...draft, sequences: event_.target.checked ? [...draft.sequences, event.sequence] : draft.sequences.filter(item => item !== event.sequence) })}/>
          <span>{evidenceLabel(event)}</span><small>{event.text}</small>
        </label>) : <Notice>{localRunsText.findings.noEvidence}</Notice>}
      </div>
      {draft.error && <Notice tone="red">{draft.error}</Notice>}
    </Modal>}
    {confirming && <Modal title={localRunsText.findings.confirmTitle} close={() => setConfirming(null)} actions={<Button tone="primary" disabled={pendingAction !== ''} onClick={() => void confirm()}>{localRunsText.findings.confirmAction}</Button>}>
      <p>{localRunsText.findings.confirmBody}</p>
      <Notice>{confirming.target.label} ／ {impactLabels[confirming.impactState]} ／ {localRunsText.findings.revision} {confirming.revision}</Notice>
    </Modal>}
  </>
}

function NotFound({ listTitle, route }: { listTitle: string; route: string }) {
  return <>
    <PageHeader title={listTitle} description={localRunsText.detailDescription} actions={<LinkButton to={route} icon={ArrowLeft}>{localRunsText.backToList}</LinkButton>}/>
    <Panel title={localRunsText.notFoundTitle} icon={ClipboardList}><Empty title={localRunsText.notFoundTitle}>{localRunsText.notFoundBody}</Empty></Panel>
  </>
}

function FindingCard({ finding, events, evidenceScope, onEdit, onConfirm }: { finding: Finding; events: RunEvent[]; evidenceScope: EvidenceScope; onEdit: () => void; onConfirm: () => void }) {
  const evidence = finding.evidenceSequences.map(sequence => events.find(event => event.sequence === sequence)).filter((event): event is RunEvent => Boolean(event))
  const draft = finding.reviewState === 'draft'
  return <div className="panel-body">
    <div className="context-strip">
      <span><Layers3 size={16}/>{targetKindLabel(finding.target.kind)}</span>
      <span><strong>{finding.target.label}</strong></span>
      <span><Badge tone={finding.impactState === 'impact' ? 'gold' : finding.impactState === 'no_impact' ? 'green' : 'neutral'}>{impactLabels[finding.impactState]}</Badge></span>
      <span><Badge tone={draft ? 'blue' : 'green'}>{reviewStateLabels[finding.reviewState]}</Badge></span>
      <span>{localRunsText.findings.revision} {finding.revision}</span>
    </div>
    <dl className="key-values">
      {finding.target.roleIds?.length ? <><dt>{localRunsText.findings.roles}</dt><dd>{finding.target.roleIds.join('、')}</dd></> : null}
      {finding.target.domainId ? <><dt>{localRunsText.findings.domain}</dt><dd>{finding.target.domainId}</dd></> : null}
      {finding.target.processId ? <><dt>{localRunsText.findings.process}</dt><dd>{finding.target.processId}</dd></> : null}
      {finding.confirmedAt ? <><dt>{localRunsText.findings.confirmedAt}</dt><dd>{formatDateTime(finding.confirmedAt)}</dd></> : null}
    </dl>
    <h3>{localRunsText.findings.rationale}</h3><p className="note-block">{finding.rationale}</p>
    <h3>{localRunsText.findings.openQuestions}</h3>
    {finding.openQuestions.length ? <ul>{finding.openQuestions.map(question => <li key={question}>{question}</li>)}</ul> : <p className="muted">—</p>}
    <h3>{localRunsText.findings.evidence}</h3>
    {evidence.length ? evidence.map(event => <div className="evidence-row" key={event.sequence}><BookOpen size={16}/><span><strong>{evidenceLabel(event)}</strong><small>{event.text}</small></span><EvidenceContextButton event={event} scope={evidenceScope}/></div>) : <p className="muted">{localRunsText.findings.noEvidence}</p>}
    {draft && <div className="actions"><Button icon={Pencil} onClick={onEdit}>{localRunsText.findings.edit}</Button><Button tone="primary" icon={Check} onClick={onConfirm}>{localRunsText.findings.confirm}</Button></div>}
  </div>
}
