import { useEffect, useState } from 'react'
import { listEvalCases, listEvalCaseVersions } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { EvalCase, EvalCaseVersion } from '../../api/schemas'
import { Button, Field, LinkButton, Notice } from '../../ui/components'

export type StageQualityPolicyInput = { requiredCaseVersionIds: number[]; maxLatencyMs: number }

export function StageQualityPolicy({ projectId, pending, onPolicy }: {
  projectId: string; pending: boolean; onPolicy: (policy?: StageQualityPolicyInput) => void
}) {
  const [cases, setCases] = useState<EvalCase[]>([])
  const [caseId, setCaseId] = useState(0)
  const [versions, setVersions] = useState<EvalCaseVersion[]>([])
  const [pinned, setPinned] = useState<EvalCaseVersion[]>([])
  const [error, setError] = useState('')
  const [latency, setLatency] = useState('')
  const [reviewed, setReviewed] = useState(false)
  useEffect(() => {
    const controller = new AbortController()
    listEvalCases(projectId, controller.signal).then(value => {
      if (!controller.signal.aborted) setCases(value)
    }).catch(cause => {
      if (!controller.signal.aborted) setError(describeApiError(cause))
    })
    return () => controller.abort()
  }, [projectId])
  useEffect(() => {
    if (!caseId) return
    const controller = new AbortController()
    listEvalCaseVersions(projectId, caseId, controller.signal).then(value => {
      if (!controller.signal.aborted) setVersions(value)
    }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, caseId])
  useEffect(() => {
    const ms = Number(latency)
    onPolicy(reviewed && pinned.length >= 2 && pinned.length <= 50 && Number.isInteger(ms) && ms >= 1 && ms <= 300000
      ? { requiredCaseVersionIds: pinned.map(item => item.id).sort((a, b) => a - b), maxLatencyMs: ms } : undefined)
    return () => onPolicy(undefined)
  }, [pinned, latency, reviewed, onPolicy])

  return <div className="form-rows" aria-label="候補の固定評価方針">
    <Notice>案件のケース版と 1 件ごとの実測時間上限を候補登録時に固定します。正しい出典付きの判定と、根拠不足で断定しないケースの両方が必要です。既存公開版がある場合はその版が基準となります。</Notice>
    {error && <Notice tone="red">{error}</Notice>}
    {!cases.length && <LinkButton to="/evals">Evals でケースを作成・確認</LinkButton>}
    <Field label="評価ケース"><select disabled={pending} value={caseId || ''} onChange={event => {
      setVersions([]); setCaseId(Number(event.target.value)); setError('')
    }}><option value="">ケースを選択</option>{cases.map(item => <option key={item.id} value={item.id}>{item.key}</option>)}</select></Field>
    {versions.map(item => <details key={item.id}>
      <summary>版 {item.versionNo} ／ #{item.id} ／ {item.objective}</summary>
      <pre>{JSON.stringify(item.expected, null, 2)}</pre>
      <Button disabled={pending || pinned.length >= 50 || pinned.some(previous => previous.id === item.id)} onClick={() => {
        setPinned(previous => [...previous, item]); setReviewed(false)
      }}>このケース版を固定</Button>
    </details>)}
    <ul>{pinned.map(item => <li key={item.id}>版 #{item.id} ／ {item.objective} <Button disabled={pending} onClick={() => {
      setPinned(previous => previous.filter(record => record.id !== item.id)); setReviewed(false)
    }}>外す</Button></li>)}</ul>
    <Field label="固定するケースごとの実行時間上限（ms）"><input type="number" min={1} max={300000} disabled={pending} value={latency} onChange={event => {
      setLatency(event.target.value); setReviewed(false)
    }}/></Field>
    <label><input type="checkbox" disabled={pending || pinned.length < 2} checked={reviewed} onChange={event => setReviewed(event.target.checked)}/>
      ケース版すべての期待結果と上限を確認しました
    </label>
  </div>
}
