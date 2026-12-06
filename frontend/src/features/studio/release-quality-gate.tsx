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
  const policy = candidate.qualityPolicy
  const [error, setError] = useState('')
  const [pending, setPending] = useState(false)

  useEffect(() => {
    const controller = new AbortController()
    void listEvalRuns(projectId, controller.signal).then(items => {
      if (!controller.signal.aborted) setRuns(items.filter(item => item.comparisonReleaseId === candidate.id && item.state === 'succeeded'
        && item.sourceMode === 'local_sources' && item.sourceIds.length > 0 && policy
        && item.runtimeProfile === policy.runtimeProfile
        && item.baselineReleaseId === (policy.baselineReleaseId ?? candidate.id)
        && item.caseVersionIds.slice().sort((a, b) => a - b).join(',') === policy.requiredCaseVersionIds.join(',')))
    }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, candidate.id, policy])

  useEffect(() => {
    if (!selected) return
    const controller = new AbortController()
    void getEvalRun(projectId, Number(selected), controller.signal).then(item => {
      if (!controller.signal.aborted) setDetail(item)
    }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, selected])

  const results = detail?.results.filter(item => item.side === 'comparison') ?? []
  const valid = policy && reviewed && detail?.evalRun.id === Number(selected) && results.length >= 2 && results.length <= 50
    && results.every(item => item.status === 'passed' && typeof item.detail.adapterElapsedMs === 'number' && item.detail.adapterElapsedMs <= policy.maxLatencyMs)

  async function promote() {
    if (!valid || !detail || !policy || pending) return
    setPending(true)
    setError('')
    try {
      const result = await publishEngineRelease(projectId, candidate.engineId, {
        revision: candidate.revision,
        promote: {
          candidateReleaseId: candidate.id, evalRunId: detail.evalRun.id, maxLatencyMs: policy.maxLatencyMs,
          reviewedCaseVersionIds: policy.requiredCaseVersionIds,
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
      {!policy && <Notice tone="gold">この旧候補には固定評価方針がありません。新しい候補を登録してから再評価してください。</Notice>}
      {policy && <>
        <p>固定ケース版: {policy.requiredCaseVersionIds.join(', ')} ／ 上限 {policy.maxLatencyMs} ms ／ 基準版 {policy.baselineReleaseId ?? '今回の候補（初回公開）'} ／ {policy.runtimeProfile}</p>
        {!runs.length && <Notice>一致する完了済み評価がありません。上記の固定ケース版・基準版と固定資料を選んで評価してください。</Notice>}
      </>}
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
          <details><summary>期待・観測結果と出典</summary><pre>{JSON.stringify({
            checks: item.detail.checks, verifiedEvidence: item.detail.verifiedEvidence,
          }, null, 2)}</pre></details>
        </li>)}</ul>
        <label><input type="checkbox" disabled={pending} checked={reviewed} onChange={event => setReviewed(event.target.checked)}/>
          この評価のケース版と期待結果を確認しました
        </label>
      </div>}
      {error && <Notice tone="red">{error}</Notice>}
    </div>
  </Modal>
}
