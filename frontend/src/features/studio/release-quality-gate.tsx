import { useEffect, useState } from 'react'
import { getEvalRun, listEvalRuns, publishEngineRelease } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { EngineRelease, EvalRun, EvalRunDetail } from '../../api/schemas'
import { Button, Field, LinkButton, Modal, Notice } from '../../ui/components'

export function ReleaseQualityGate({ projectId, candidate, close, onPublished }: {
  projectId: string
  candidate: EngineRelease
  close: () => void
  onPublished: (release: EngineRelease) => void
}) {
  const [runs, setRuns] = useState<EvalRun[]>([])
  const [selected, setSelected] = useState('')
  const [detail, setDetail] = useState<EvalRunDetail | null>(null)
  const [reviewed, setReviewed] = useState(false)
  const [maxLatency, setMaxLatency] = useState('')
  const [error, setError] = useState('')
  const [pending, setPending] = useState(false)

  useEffect(() => {
    const controller = new AbortController()
    void listEvalRuns(projectId, controller.signal).then(items => {
      if (!controller.signal.aborted) setRuns(items.filter(item => item.comparisonReleaseId === candidate.id && item.state === 'succeeded'
        && item.sourceMode === 'local_sources' && item.sourceIds.length > 0))
    }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, candidate.id])

  useEffect(() => {
    if (!selected) return
    const controller = new AbortController()
    void getEvalRun(projectId, Number(selected), controller.signal).then(item => {
      if (!controller.signal.aborted) setDetail(item)
    }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, selected])

  const results = detail?.results.filter(item => item.side === 'comparison') ?? []
  const limit = Number(maxLatency)
  const valid = reviewed && detail?.evalRun.id === Number(selected) && results.length >= 2 && results.length <= 50
    && results.every(item => item.status === 'passed' && typeof item.detail.adapterElapsedMs === 'number')
    && Number.isInteger(limit) && limit >= 1 && limit <= 300_000

  async function promote() {
    if (!valid || !detail || pending) return
    setPending(true)
    setError('')
    try {
      const result = await publishEngineRelease(projectId, candidate.engineId, {
        revision: candidate.revision,
        promote: {
          candidateReleaseId: candidate.id, evalRunId: detail.evalRun.id, maxLatencyMs: limit,
          reviewedCaseVersionIds: results.map(item => item.caseVersionId),
        },
      })
      onPublished(result.data)
    } catch (cause) {
      setError(describeApiError(cause))
      setPending(false)
    }
  }

  return <Modal title={`未公開候補 ${candidate.id} の品質ゲート`} close={pending ? () => {} : close}
    actions={<Button tone="primary" disabled={!valid || pending} onClick={() => void promote()}>判定して公開</Button>}>
    <div className="form-rows">
      <p>Evals の比較版にこの候補を選びます。期待する出典（資料版・行・影響判定）と、根拠不足時に断定しないケースを用意してください。全ケースで根拠のない影響断定と未検証の引用を 0 件にします。</p>
      <LinkButton to="/evals">Evals で実行・詳細確認</LinkButton>
      {!runs.length && <Notice>条件に合う完了済み評価がありません。資料版を固定して評価を実行してください。</Notice>}
      <Field label="完了済み評価">
        <select disabled={pending} value={selected} onChange={event => {
          setSelected(event.target.value); setDetail(null); setReviewed(false); setError('')
        }}>
          <option value="">選択してください</option>
          {runs.map(run => <option key={run.id} value={run.id}>#{run.id} ／ {run.runtimeProfile} ／ ケース版 {run.caseVersionIds.join(', ')}</option>)}
        </select>
      </Field>
      {detail && <div>
        <small>固定資料版: {detail.evalRun.sourceIds.join(', ')}</small>
        <ul>{results.map(item => <li key={item.id}>
          {String(item.detail.caseKey ?? `ケース版 ${item.caseVersionId}`)}（ID {item.caseVersionId}）／
          {item.status === 'passed' ? '合格' : '不合格・未判定'} ／
          {typeof item.detail.adapterElapsedMs === 'number' ? `${item.detail.adapterElapsedMs} ms` : '計測なし'}
        </li>)}</ul>
        <label><input type="checkbox" disabled={pending} checked={reviewed} onChange={event => setReviewed(event.target.checked)}/>
          この評価のケース版と期待結果を確認しました
        </label>
      </div>}
      <Field label="ケースごとの実行時間の上限（ms）">
        <input type="number" min={1} max={300_000} value={maxLatency} disabled={pending} onChange={event => setMaxLatency(event.target.value)}/>
      </Field>
      {error && <Notice tone="red">{error}</Notice>}
    </div>
  </Modal>
}
