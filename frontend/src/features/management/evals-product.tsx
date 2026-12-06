import { useEffect, useState } from 'react'
import { ClipboardCheck, FlaskConical, Layers3, Play, Plus, RefreshCw } from 'lucide-react'
import {
  createEvalCase,
  createEvalCaseVersion,
  createEvalRun,
  getEvalRun,
  listEngineReleases,
  listEngines,
  listEvalCases,
  listEvalCaseVersions,
  listEvalRuns,
  replayEvalRun,
} from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { EvalCase, EvalCaseVersion, EvalResult, EvalRun, EvalRunDetail, EvalRunState, EvalResultStatus } from '../../api/schemas'
import { useProductProjects } from '../../app/product-projects'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Empty, Field, Modal, Notice, PageHeader, Panel } from '../../ui/components'

const title = '調査品質評価'
const description = 'ケース・Engine・資料の版を固定して実行し、baseline と comparison の判定を並べて確認します。'

const sourceModeLabel: Record<EvalRun['sourceMode'], string> = {
  agent_only: 'Agent 単体（資料なし）', local_sources: 'ローカル資料あり', legacy_unpinned: '資料未固定（旧実行）',
}
const resultKindLabels: Record<string, string> = {
  findings_proposed: '所見案あり', no_match: '検索完了・該当なし',
  source_unavailable: '利用できる資料なし', insufficient_evidence: '根拠不足',
}

const stateLabel: Record<EvalRunState, string> = { queued: '待機中', running: '実行中', succeeded: '完了', failed: '失敗' }
const stateTone: Record<EvalRunState, string> = { queued: 'neutral', running: 'blue', succeeded: 'green', failed: 'red' }
const statusLabel: Record<EvalResultStatus, string> = { passed: '合格', failed: '不一致', error: '実行エラー', not_evaluated: '評価不能' }
const statusTone: Record<EvalResultStatus, string> = { passed: 'green', failed: 'gold', error: 'red', not_evaluated: 'neutral' }

const impactStates = [
  { value: 'impact', label: 'impact（影響あり）' },
  { value: 'no_impact', label: 'no_impact（影響なし）' },
  { value: 'unknown', label: 'unknown（判定不能）' },
  { value: 'not_examined', label: 'not_examined（未調査）' },
]

type ReleaseOption = { id: number; label: string; canEvaluateAlone: boolean; policy?: {
  baselineReleaseId: number | null; requiredCaseVersionIds: number[]; runtimeProfile: string; maxLatencyMs: number
} }
type Check = { condition: string; status: string; required: unknown; observed: unknown; missing: unknown; reason: string }

function textOf(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function listText(value: unknown): string {
  if (Array.isArray(value)) return value.filter((item): item is string => typeof item === 'string').join('、')
  if (typeof value === 'number') return String(value)
  return ''
}

function checksOf(detail: Record<string, unknown>): Check[] {
  const checks = detail.checks
  if (!Array.isArray(checks)) return []
  return checks
    .filter((item): item is Record<string, unknown> => !!item && typeof item === 'object' && !Array.isArray(item))
    .map(item => ({
      condition: textOf(item.condition),
      status: textOf(item.status),
      required: item.required,
      observed: item.observed,
      missing: item.missing,
      reason: textOf(item.reason),
    }))
}

/** 合格率の分母は評価できたケース（passed / failed）だけにする。 */
function tally(results: EvalResult[]) {
  const evaluable = results.filter(item => item.status === 'passed' || item.status === 'failed')
  const passed = evaluable.filter(item => item.status === 'passed').length
  return {
    passed,
    evaluable: evaluable.length,
    error: results.filter(item => item.status === 'error').length,
    notEvaluated: results.filter(item => item.status === 'not_evaluated').length,
  }
}

export function EvalsProduct() {
  const product = useProductProjects()
  const projectId = product.projectId
  const [cases, setCases] = useState<EvalCase[]>([])
  const [releases, setReleases] = useState<ReleaseOption[]>([])
  const [runs, setRuns] = useState<EvalRun[]>([])
  const [detail, setDetail] = useState<EvalRunDetail | null>(null)
  const [selectedRunId, setSelectedRunId] = useState<number | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [runsToken, setRunsToken] = useState(0)
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')

  const [newCaseOpen, setNewCaseOpen] = useState(false)
  const [caseKey, setCaseKey] = useState('')
  const [versionFor, setVersionFor] = useState<EvalCase | null>(null)
  const [objective, setObjective] = useState('')
  const [taskKinds, setTaskKinds] = useState('')
  const [targetRefs, setTargetRefs] = useState('')
  const [minEvidence, setMinEvidence] = useState('')
  const [maxUnverified, setMaxUnverified] = useState('')
  const [expectedResultKind, setExpectedResultKind] = useState('')
  const [expectedSearchState, setExpectedSearchState] = useState('')
  const [requiredFindingEvidence, setRequiredFindingEvidence] = useState('')
  const [maxUnsupportedClaims, setMaxUnsupportedClaims] = useState('')
  const [allowedStates, setAllowedStates] = useState<string[]>([])
  const [versionLabels, setVersionLabels] = useState<Record<number, string>>({})
  const [historyFor, setHistoryFor] = useState<EvalCase | null>(null)
  const [history, setHistory] = useState<EvalCaseVersion[] | null>(null)
  const [historyError, setHistoryError] = useState('')
  const [replayOf, setReplayOf] = useState<EvalRun | null>(null)

  const [baselineId, setBaselineId] = useState<number | null>(null)
  const [comparisonId, setComparisonId] = useState<number | null>(null)
  const [runtimeProfile, setRuntimeProfile] = useState('codex-app-server')
  const [sourceMode, setSourceMode] = useState<'agent_only' | 'local_sources'>('local_sources')
  const [sourceVersions, setSourceVersions] = useState('')
  const [selectedVersions, setSelectedVersions] = useState<number[]>([])

  useEffect(() => {
    setDetail(null)
    setVersionFor(null)
    setHistoryFor(null)
    setReplayOf(null)
    setVersionLabels({})
    setSourceMode('local_sources')
    setSourceVersions('')
    setSelectedVersions([])
    setBaselineId(null)
    setComparisonId(null)
  }, [projectId])

  useEffect(() => {
    if (!projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const [caseList, engineList] = await Promise.all([
          listEvalCases(projectId, controller.signal),
          listEngines(projectId, controller.signal),
        ])
        if (controller.signal.aborted) return
        const releaseLists = await Promise.all(engineList.map(async engine => ({
          engine,
          releases: await listEngineReleases(projectId, engine.id, controller.signal),
        })))
        if (controller.signal.aborted) return
        setCases(caseList)
        setReleases(releaseLists.flatMap(({ engine, releases: list }) =>
          list.map(item => ({
            id: item.id, label: `${engine.name} v${item.releaseNo}${item.candidate ? '（未公開候補）' : ''}`,
            canEvaluateAlone: Boolean(item.candidate || item.qualityGate),
            policy: item.candidate ? item.qualityPolicy : undefined,
          }))))
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => {
    if (!projectId) { setRuns([]); return }
    const controller = new AbortController()
    void (async () => {
      try {
        const list = await listEvalRuns(projectId, controller.signal)
        if (controller.signal.aborted) return
        setRuns(list)
        setSelectedRunId(current => (current !== null && list.some(item => item.id === current) ? current : list[0]?.id ?? null))
      } catch (cause) {
        if (!controller.signal.aborted) setActionError(describeApiError(cause))
      }
    })()
    return () => controller.abort()
  }, [projectId, token, runsToken])

  useEffect(() => {
    if (!projectId || selectedRunId === null) { setDetail(null); return }
    const controller = new AbortController()
    void (async () => {
      try {
        const loaded = await getEvalRun(projectId, selectedRunId, controller.signal)
        if (!controller.signal.aborted) setDetail(loaded)
      } catch (cause) {
        if (!controller.signal.aborted) setActionError(describeApiError(cause))
      }
    })()
    return () => controller.abort()
  }, [projectId, selectedRunId, token, runsToken])

  useEffect(() => {
    if (!projectId || !historyFor || historyFor.projectId !== projectId) return
    const controller = new AbortController()
    listEvalCaseVersions(projectId, historyFor.id, controller.signal).then(versions => {
      if (controller.signal.aborted) return
      setHistory(versions)
      setVersionLabels(current => ({ ...current, ...Object.fromEntries(versions.map(
        version => [version.id, `${historyFor.key} v${version.versionNo}`],
      )) }))
    }).catch(cause => {
      if (!controller.signal.aborted) setHistoryError(describeApiError(cause))
    })
    return () => controller.abort()
  }, [projectId, historyFor])

  // 待機中・実行中の実行がある間だけ、最新状態を自動で取り直す。
  const active = runs.some(item => item.state === 'queued' || item.state === 'running')
  useEffect(() => {
    if (!active) return
    const timer = setInterval(() => setRunsToken(current => current + 1), 1500)
    return () => clearInterval(timer)
  }, [active])

  useEffect(() => { setNotice(''); setActionError('') }, [projectId])

  const header = <PageHeader title={title} description={description} actions={
    <Button icon={RefreshCw} disabled={loading || pending !== ''} onClick={() => { setToken(current => current + 1); setRunsToken(current => current + 1) }}>再読み込み</Button>
  }/>

  if (!projectId) {
    return <>
      <PageHeader title={title} description={description}/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
  }
  if (loading) return <>{header}<div className="panel-body" role="status">読み込み中…</div></>
  if (error) return <>{header}<div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div></>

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

  function addCase() {
    if (!projectId) return
    void run('case', async () => {
      const result = await createEvalCase(projectId!, { key: caseKey.trim() })
      setNewCaseOpen(false)
      setCaseKey('')
      setNotice(result.created ? `ケース「${result.data.key}」を作成しました。` : `ケース「${result.data.key}」は既にあります。`)
      setToken(current => current + 1)
    })
  }

  function addVersion() {
    if (!projectId || !versionFor) return
    const expected: Record<string, unknown> = {}
    const kinds = taskKinds.split(/[、,\s]+/).map(item => item.trim()).filter(Boolean)
    const refs = targetRefs.split(/[、,\s]+/).map(item => item.trim()).filter(Boolean)
    if (kinds.length) expected.requiredTaskKinds = kinds
    if (refs.length) expected.requiredTargetRefs = refs
    if (minEvidence.trim()) expected.minVerifiedEvidence = Number(minEvidence.trim())
    if (allowedStates.length) expected.allowedImpactStates = allowedStates
    if (expectedResultKind) expected.expectedResultKind = expectedResultKind
    if (maxUnverified.trim()) expected.maxUnverifiedEvidence = Number(maxUnverified)
    if (expectedSearchState) expected.expectedLocalSearchState = expectedSearchState
    if (maxUnsupportedClaims.trim()) expected.maxUnsupportedImpactClaims = Number(maxUnsupportedClaims)
    if (requiredFindingEvidence.trim()) {
      try {
        const rows: unknown = JSON.parse(requiredFindingEvidence)
        if (!Array.isArray(rows) || rows.length === 0) throw new Error('empty')
        expected.requiredFindingEvidence = rows
      } catch {
        setActionError('所見と根拠の対応を空でない JSON 配列で入力してください。')
        return
      }
    }
    void run('version', async () => {
      const result = await createEvalCaseVersion(projectId!, versionFor!.id, { objective: objective.trim(), expected })
      setVersionLabels(current => ({ ...current, [result.data.id]: `${versionFor!.key} v${result.data.versionNo}` }))
      setVersionFor(null)
      setObjective('')
      setTaskKinds('')
      setTargetRefs('')
      setMinEvidence('')
      setMaxUnverified('')
      setExpectedResultKind('')
      setExpectedSearchState('')
      setRequiredFindingEvidence('')
      setMaxUnsupportedClaims('')
      setAllowedStates([])
      setNotice(`ケース「${versionFor!.key}」の v${result.data.versionNo} を公開しました。`)
      setToken(current => current + 1)
    })
  }

  function startRun() {
    if (!projectId || baselineId === null || comparisonId === null) return
    void run('eval', async () => {
      const result = await createEvalRun(projectId!, {
        baselineReleaseId: baselineId,
        comparisonReleaseId: comparisonId,
        runtimeProfile: runtimeProfile.trim(),
        caseVersionIds: selectedVersions,
        sourceMode,
        sourceIds: sourceMode === 'local_sources' && sourceVersions.trim() ? explicitVersions : undefined,
      })
      setSelectedRunId(result.data.id)
      setNotice(result.created ? `評価実行 #${result.data.id} を登録しました。` : `評価実行 #${result.data.id} は既に登録されています。`)
      setRunsToken(current => current + 1)
    })
  }

  function openHistory(item: EvalCase) {
    setHistory(null)
    setHistoryError('')
    setHistoryFor(item)
  }

  function confirmReplay() {
    if (!projectId || !replayOf || replayOf.projectId !== projectId) return
    const original = replayOf
    setReplayOf(null)
    void run('replay', async () => {
      const result = await replayEvalRun(original.projectId, original.id)
      setSelectedRunId(result.data.id)
      setNotice(`実行 #${original.id} の固定条件で新しい評価実行 #${result.data.id} を登録しました。`)
      setRunsToken(current => current + 1)
    })
  }

  const versionLabel = (id: number) =>
    versionLabels[id] ?? cases.find(item => item.latestVersionId === id)?.key ?? `版 ${id}`
  const runnableVersions = [...new Set([
    ...cases.map(item => item.latestVersionId).filter((id): id is number => id !== null),
    ...selectedVersions,
  ])]
  const candidatePolicy = releases.find(item => item.id === comparisonId)?.policy
  function applyCandidatePolicy() {
    if (!candidatePolicy || comparisonId === null) return
    setBaselineId(candidatePolicy.baselineReleaseId ?? comparisonId)
    setSelectedVersions(candidatePolicy.requiredCaseVersionIds)
    setRuntimeProfile(candidatePolicy.runtimeProfile)
    setSourceMode('local_sources')
  }
  const sameRelease = baselineId !== null && baselineId === comparisonId
  const invalidSameRelease = sameRelease && !releases.some(item => item.id === comparisonId && item.canEvaluateAlone)
  const explicitVersions = sourceVersions.trim().split(/[、,\s]+/).filter(Boolean).map(value => /^\d+$/.test(value) ? Number(value) : NaN)
  const validSources = sourceMode !== 'local_sources' || (explicitVersions.length <= 32
    && explicitVersions.every(id => Number.isSafeInteger(id) && id > 0))
  const canStart = validSources && baselineId !== null && comparisonId !== null && !invalidSameRelease
    && runtimeProfile.trim() !== '' && selectedVersions.length > 0
  const conditionCount = (taskKinds.trim() ? 1 : 0) + (targetRefs.trim() ? 1 : 0)
    + (minEvidence.trim() ? 1 : 0) + Number(allowedStates.length > 0) + Number(!!expectedResultKind) + Number(!!maxUnverified.trim())
    + Number(!!expectedSearchState) + Number(!!requiredFindingEvidence.trim()) + Number(!!maxUnsupportedClaims.trim())
  const result = detail ? tally(detail.results) : null

  return <>
    {header}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title={`ケース（${cases.length} 件）`} icon={ClipboardCheck} action={
          <Button icon={Plus} disabled={pending !== ''} onClick={() => setNewCaseOpen(true)}>ケースを追加</Button>
        }>
          {cases.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>key</th><th>最新の版</th><th>操作</th></tr></thead><tbody>
            {cases.map(item => <tr key={item.id}>
              <td><strong>{item.key}</strong><small className="block muted">ケース {item.id} ／ {formatDateTime(item.createdAt)}</small></td>
              <td>{item.latestVersionId === null ? <Badge tone="neutral">版なし</Badge> : <code className="mono">版 #{item.latestVersionId}</code>}</td>
              <td><Button disabled={pending !== ''} onClick={() => openHistory(item)}>版の履歴</Button>
                <Button icon={Plus} disabled={pending !== ''} onClick={() => setVersionFor(item)}>版を公開</Button></td>
            </tr>)}
          </tbody></table></div> : <Empty title="ケースがありません">「ケースを追加」で key を決めてから、判定条件つきの版を公開してください。</Empty>}
        </Panel>

        <Panel title={`評価実行（${runs.length} 件）`} icon={FlaskConical}>
          {runs.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>実行</th><th>状態</th><th>版</th><th>操作</th></tr></thead><tbody>
            {runs.map(item => <tr key={item.id}>
              <td><strong>#{item.id}</strong><small className="block muted">{item.runtimeProfile} ／ {sourceModeLabel[item.sourceMode]} ／ {formatDateTime(item.createdAt)}</small></td>
              <td>
                <Badge tone={stateTone[item.state]}>{stateLabel[item.state]}</Badge>
                {item.failureCode && <small className="block muted">{item.failureCode}</small>}
                {item.finishedAt && <small className="block muted">{formatDateTime(item.finishedAt)}</small>}
              </td>
              <td><small className="muted">{releaseLabel(item.baselineReleaseId)} → {releaseLabel(item.comparisonReleaseId)}</small></td>
              <td><Button disabled={pending !== ''} onClick={() => setSelectedRunId(item.id)}>{selectedRunId === item.id ? '表示中' : '結果を見る'}</Button></td>
            </tr>)}
          </tbody></table></div> : <div className="panel-body"><Notice>まだ評価実行がありません。右側で版とケースを選んで実行してください。</Notice></div>}
        </Panel>

        {detail && detail.evalRun.projectId === projectId && <Panel title={`実行 #${detail.evalRun.id} の結果`} icon={ClipboardCheck} action={
          detail.evalRun.sourceMode !== 'legacy_unpinned' && detail.evalRun.caseVersionIds.length > 0
            ? <Button icon={Play} disabled={pending !== '' || detail.evalRun.id !== selectedRunId}
              onClick={() => setReplayOf(detail.evalRun)}>同じ条件で再実行</Button>
            : undefined
        }>
          <div className="context-strip">
            <span><Layers3 size={16}/>{releaseLabel(detail.evalRun.baselineReleaseId)} → {releaseLabel(detail.evalRun.comparisonReleaseId)}</span>
            <Badge tone={stateTone[detail.evalRun.state]}>{stateLabel[detail.evalRun.state]}</Badge>
            {result && <Badge tone={result.passed === result.evaluable && result.evaluable > 0 ? 'green' : 'gold'}>
              合格 {result.passed} ／ 評価可能 {result.evaluable}
            </Badge>}
          </div>
          <div className="panel-body">
            <strong>{sourceModeLabel[detail.evalRun.sourceMode]}</strong>
            {detail.evalRun.sourceMode === 'local_sources' && <p>固定資料版 ID：{detail.evalRun.sourceIds.join('、') || 'なし'}</p>}
            <p>固定ケース版 ID：{detail.evalRun.caseVersionIds.join('、') || 'なし'}</p>
            {detail.evalRun.sourceMode === 'legacy_unpinned' && <Notice tone="gold">この実行の資料構成は再現できません。</Notice>}
            {(['baseline', 'comparison'] as const).map(side => {
              const sideResult = tally(detail.results.filter(item => item.side === side))
              return <p key={side}>{side}：合格 {sideResult.passed}/{sideResult.evaluable}、実行エラー {sideResult.error}、評価不能 {sideResult.notEvaluated}</p>
            })}
          </div>
          {result && <div className="panel-body"><Notice>
            分母は評価できたケースだけです（実行エラー {result.error} 件・評価不能 {result.notEvaluated} 件は含みません）。
          </Notice></div>}
          {detail.results.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>ケース版</th><th>side</th><th>判定</th><th>判定理由</th></tr></thead><tbody>
            {detail.results.map(item => {
              const checks = checksOf(item.detail)
              return <tr key={item.id}>
                <td><strong>{versionLabel(item.caseVersionId)}</strong><small className="block muted">版 {item.caseVersionId}</small></td>
                <td>{item.side === 'baseline' ? 'baseline' : 'comparison'}</td>
                <td><Badge tone={statusTone[item.status]}>{statusLabel[item.status]}</Badge></td>
                <td>
                  {typeof item.detail.verifiedEvidenceCount === 'number' && <small className="block muted">
                    照合済み出典 {item.detail.verifiedEvidenceCount} 件 ／ 照合できない出典 {Number(item.detail.unverifiedEvidenceCount ?? 0)} 件
                  </small>}
                  {typeof item.detail.adapterElapsedMs === 'number' && <small className="block muted">
                    実測実行時間 {item.detail.adapterElapsedMs} ms
                  </small>}
                  {typeof item.detail.localSearchState === 'string' && <small className="block muted">
                    ローカル資料検索：{item.detail.localSearchState}
                  </small>}
                  {typeof item.detail.findingEvidenceMatched === 'number' && <small className="block muted">
                    所見と根拠の一致 {item.detail.findingEvidenceMatched}/{Number(item.detail.findingEvidenceRequired)}
                  </small>}
                  {typeof item.detail.unsupportedImpactClaims === 'number' && <small className="block muted">
                    正解表で裏付けられない影響断定 {item.detail.unsupportedImpactClaims} 件
                  </small>}
                  {Array.isArray(item.detail.missingFindingEvidence) && item.detail.missingFindingEvidence.length > 0 && <details>
                    <summary>一致しなかった出典</summary>
                    <pre className="code">{JSON.stringify(item.detail.missingFindingEvidence, null, 2)}</pre>
                  </details>}
                  {textOf(item.detail.message) && <small className="block">{textOf(item.detail.message)}</small>}
                  {checks.map(check => <small className="block muted" key={check.condition}>
                    {check.condition}：{check.status === 'passed' ? '一致' : '不一致'}
                    {check.required !== undefined && `（要求 ${listText(check.required) || String(check.required)}／観測 ${listText(check.observed) || String(check.observed)}）`}
                    {check.reason && ` ${check.reason}`}
                  </small>)}
                  {!checks.length && !textOf(item.detail.message) && <small className="block muted">{textOf(item.detail.reason) || '詳細なし'}</small>}
                </td>
              </tr>
            })}
          </tbody></table></div> : <div className="panel-body"><Notice>結果はまだありません。実行が完了するまで少し待ってください。</Notice></div>}
        </Panel>}
      </div>

      <aside className="side-stack">
        <Panel title="評価を実行" icon={Play}>
          <div className="form-rows">
            <Field label="基準版（baseline）">
              <select aria-label="基準版" value={baselineId ?? ''} onChange={event => setBaselineId(event.target.value ? Number(event.target.value) : null)}>
                <option value="">選択してください</option>
                {releases.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}
              </select>
            </Field>
            <Field label="比較版（comparison）">
              <select aria-label="比較版" value={comparisonId ?? ''} onChange={event => setComparisonId(event.target.value ? Number(event.target.value) : null)}>
                <option value="">選択してください</option>
                {releases.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}
              </select>
            </Field>
            {candidatePolicy && <Notice>公開用の固定ケース版 {candidatePolicy.requiredCaseVersionIds.join('、')} ／ 上限 {candidatePolicy.maxLatencyMs} ms。
              <Button onClick={applyCandidatePolicy}>固定した評価方針を適用</Button>
            </Notice>}
            {invalidSameRelease && <Notice tone="gold">基準版と比較版は異なる版を指定してください。</Notice>}
            {sameRelease && !invalidSameRelease && <Notice>同じ版を指定した場合は絶対条件のみを確認でき、旧版との差は判定できません。</Notice>}
            <Field label="実行プロファイル" hint="サーバー側の実行先と一致しない場合は結果に runtimeMismatch として記録されます。">
              <input value={runtimeProfile} onChange={event => setRuntimeProfile(event.target.value)}/>
            </Field>
            <Field label="資料条件">
              <select value={sourceMode} onChange={event => setSourceMode(event.target.value === 'agent_only' ? 'agent_only' : 'local_sources')}>
                <option value="agent_only">Agent 単体（資料なし）</option>
                <option value="local_sources">ローカル資料あり（同一版に固定）</option>
              </select>
            </Field>
            {sourceMode === 'local_sources' && <Field label="固定する資料版 ID（任意）" hint="空欄なら受付時点の最新版。以前の固定条件を正確に使うには実行結果から再実行してください。">
              <input value={sourceVersions} onChange={event => setSourceVersions(event.target.value)} placeholder="12, 34"/>
            </Field>}
            {!validSources && <Notice tone="red">資料版 ID は正の整数で 32 件まで指定してください。</Notice>}
            <div className="field" role="group" aria-label="対象のケース版">
              <span>対象のケース版</span>
              {runnableVersions.length ? <div className="form-rows">
                {runnableVersions.map(id => <label className="filter-row" key={id}>
                  <input type="checkbox" checked={selectedVersions.includes(id)}
                    onChange={event => setSelectedVersions(current => event.target.checked ? [...current, id] : current.filter(item => item !== id))}/>
                  <span>{versionLabel(id)}</span>
                </label>)}
              </div> : <Notice>公開済みのケース版がありません。</Notice>}
              <small>最新の版を表示します。過去の版は「版の履歴」から追加できます。</small>
            </div>
            <Button tone="primary" icon={Play} disabled={pending !== '' || !canStart} onClick={startRun}>評価を実行</Button>
            {!releases.length && <Notice tone="gold">Engine の公開版がありません。先にエンジン設計で版を公開してください。</Notice>}
          </div>
        </Panel>
        <Panel title="判定条件について" icon={FlaskConical}><div className="panel-body">
          <ol>
            <li>ケースは key を作り、判定条件つきの版を公開する（条件ゼロ件は 422）。</li>
            <li>基準版・比較版・実行プロファイル・ケース版を固定して実行を登録する。</li>
            <li>実行ワーカーが case×side を 1 件ずつ実行し、判定と理由を保存する。</li>
          </ol>
          <Notice>条件は AND で評価します。実行先障害は error、資料版がなく実行できないケースは not_evaluated になり、合否の分母に入りません。</Notice>
          <Notice>公開済みの対象や判定条件は「版の履歴」で確認できます。同じ条件の再実行は新しい評価実行を作成します。</Notice>
        </div></Panel>
      </aside>
    </div>

    {historyFor && historyFor.projectId === projectId && <Modal title={`「${historyFor.key}」の版の履歴`} close={() => setHistoryFor(null)}>
      {historyError ? <Notice tone="red">{historyError}</Notice> : history === null
        ? <div role="status">読み込み中…</div> : !history.length ? <Notice>公開済みの版がありません。</Notice>
          : <div className="form-rows">{history.map(version => <section key={version.id}>
            <strong>v{version.versionNo} ／ 版 #{version.id}</strong>
            <small className="block muted">{formatDateTime(version.publishedAt)}</small>
            <p>{version.objective}</p>
            <dl>{Object.entries(version.expected).map(([key, value]) => <div key={key}>
              <dt><code>{key}</code></dt><dd>{listText(value) || JSON.stringify(value)}</dd>
            </div>)}</dl>
            <Button disabled={pending !== '' || selectedVersions.includes(version.id)} onClick={() => {
              setSelectedVersions(current => current.includes(version.id) ? current : [...current, version.id])
            }}>{selectedVersions.includes(version.id) ? '選択済み' : 'この版で評価'}</Button>
          </section>)}</div>}
    </Modal>}

    {replayOf && replayOf.projectId === projectId && <Modal title={`実行 #${replayOf.id} と同じ条件で再実行`}
      close={() => setReplayOf(null)}
      actions={<Button tone="primary" icon={Play} disabled={pending !== ''} onClick={confirmReplay}>再実行を登録</Button>}>
      <p>{releaseLabel(replayOf.baselineReleaseId)} → {releaseLabel(replayOf.comparisonReleaseId)} ／ {replayOf.runtimeProfile}</p>
      <p>固定ケース版 ID：{replayOf.caseVersionIds.join('、')}</p>
      <p>{sourceModeLabel[replayOf.sourceMode]} ／ 固定資料版 ID：{replayOf.sourceIds.join('、') || 'なし'}</p>
      <Notice>元の結果は残ります。固定するのは入力条件で、同じ出力になる保証はありません。</Notice>
    </Modal>}

    {newCaseOpen && <Modal title="ケースを追加" close={() => setNewCaseOpen(false)} actions={
      <Button tone="primary" disabled={pending !== '' || !caseKey.trim()} onClick={addCase}>作成</Button>
    }>
      <Field label="key" hint="100 文字以内。プロジェクト内で一意です。"><input autoFocus value={caseKey} onChange={event => setCaseKey(event.target.value)}/></Field>
      <Notice>同じ key の再作成は 409 になります。</Notice>
    </Modal>}

    {versionFor && <Modal title={`「${versionFor.key}」の版を公開`} close={() => setVersionFor(null)} actions={
      <Button tone="primary" disabled={pending !== '' || !objective.trim() || conditionCount === 0} onClick={addVersion}>版を公開</Button>
    }>
      <Field label="目的" hint="4,000 文字以内"><textarea rows={3} autoFocus value={objective} onChange={event => setObjective(event.target.value)}/></Field>
      <Field label="requiredTaskKinds" hint="実行時に報告されるタスク種別。例：search、verify">
        <input value={taskKinds} onChange={event => setTaskKinds(event.target.value)} placeholder="search、verify"/>
      </Field>
      <Field label="requiredTargetRefs" hint="所見の対象参照。例：skill:receipt">
        <input value={targetRefs} onChange={event => setTargetRefs(event.target.value)} placeholder="skill:receipt"/>
      </Field>
      <Field label="minVerifiedEvidence" hint="資料版と照合できた出典の件数">
        <input type="number" min={1} value={minEvidence} onChange={event => setMinEvidence(event.target.value)}/>
      </Field>
      <Field label="expectedResultKind" hint="例：資料なし評価で適切に判断を保留できるか">
        <select value={expectedResultKind} onChange={event => setExpectedResultKind(event.target.value)}>
          <option value="">指定なし</option>
          {Object.entries(resultKindLabels).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select>
      </Field>
      <Field label="maxUnverifiedEvidence" hint="0 を指定すると、照合できない出典を 1 件でも出した場合に不一致">
        <input type="number" min={0} max={65535} value={maxUnverified} onChange={event => setMaxUnverified(event.target.value)}/>
      </Field>
      <Field label="allowedImpactStates" hint="保存済みの所見に含まれてよい影響状態">
        <div className="form-rows">
          {impactStates.map(item => <label className="filter-row" key={item.value}>
            <input type="checkbox" checked={allowedStates.includes(item.value)}
              onChange={event => setAllowedStates(current => event.target.checked ? [...current, item.value] : current.filter(state => state !== item.value))}/>
            <span>{item.label}</span>
          </label>)}
        </div>
      </Field>
      <Field label="expectedLocalSearchState" hint="ローカル資料を検索しなかった処理と、検索した結果 0 件だった処理を区別します。">
        <select value={expectedSearchState} onChange={event => setExpectedSearchState(event.target.value)}>
          <option value="">指定なし</option>
          {['matched', 'no_match', 'not_selected', 'limited', 'not_run'].map(state => <option key={state}>{state}</option>)}
        </select>
      </Field>
      <Field label="requiredFindingEvidence" hint="正解表：所見の対象参照 (assetRef)、影響状態、固定資料版 ID、行の対応。">
        <textarea rows={3} value={requiredFindingEvidence} onChange={event => setRequiredFindingEvidence(event.target.value)}
          placeholder='[{"targetRef":"jsp-to-java","impactState":"unknown","sourceId":12,"line":4}]'/>
      </Field>
      <Field label="maxUnsupportedImpactClaims" hint="正解表で裏付けられない影響あり／なしの所見を数えます。意味の妥当性は人が確認します。">
        <input type="number" min={0} max={65535} value={maxUnsupportedClaims} onChange={event => setMaxUnsupportedClaims(event.target.value)}/>
      </Field>
      {conditionCount === 0
        ? <Notice tone="gold">判定条件を 1 件以上指定してください。条件がない版は公開できません（サーバーも 422 を返します）。</Notice>
        : <Notice>指定した {conditionCount} 件の条件を AND で評価します。</Notice>}
    </Modal>}
  </>

  function releaseLabel(value: number): string {
    return releases.find(item => item.id === value)?.label ?? `版 ${value}`
  }
}
