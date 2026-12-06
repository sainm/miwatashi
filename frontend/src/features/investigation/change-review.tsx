import { useEffect, useRef, useState } from 'react'
import { ClipboardCheck, Download } from 'lucide-react'
import { listChangeReviews, listRunCandidates, recordChangeReview } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { ChangeReview, LocalSourceDiff, RunCandidate } from '../../api/schemas'
import { formatDateTime, impactLabels } from '../../app/strings'
import { useProductProjects } from '../../app/product-projects'
import { Button, Field, LinkButton, Notice, Panel } from '../../ui/components'
import { candidateLabel } from './workflow-product'

const decisions: Record<ChangeReview['decision'], string> = {
  confirmed: '関連を確認', rejected: '関連なし', needs_more_evidence: '要追加調査',
}
type Props = { projectId: string; runId: number; result: LocalSourceDiff }
const keyFor = (source: number, line: number) => `${source}:${line}`

export function ChangeReviewChecklist({ projectId, runId, result }: Props) {
  const { projects } = useProductProjects()
  const roles = projects.find(project => project.id === projectId)?.roles ?? []
  const reviewer = roles.some(role => role === 'reviewer' || role === 'admin')
  const [reviews, setReviews] = useState<ChangeReview[]>()
  const [truncated, setTruncated] = useState(false)
  const [candidates, setCandidates] = useState<RunCandidate[]>([])
  const [lineKey, setLineKey] = useState('')
  const [candidateId, setCandidateId] = useState(0)
  const [decision, setDecision] = useState<ChangeReview['decision'] | ''>('')
  const [reason, setReason] = useState('')
  const [queryError, setQueryError] = useState('')
  const [saveError, setSaveError] = useState('')
  const [saving, setSaving] = useState(false)
  const [reload, setReload] = useState(0)
  const active = useRef<AbortController | null>(null)
  const { before, after, diff } = result
  const row = diff.rows.find(item => keyFor(item.sourceId, item.line) === lineKey)
  const candidate = candidates.find(item => item.id === candidateId)
  const existing = row && candidate && reviews?.some(item => item.sourceId === row.sourceId && item.sourceLine === row.line
    && item.candidateId === candidate.id && item.candidateRevision === candidate.revision)
  const reviewedRows = new Set(reviews?.map(item => keyFor(item.sourceId, item.sourceLine))).size
  useEffect(() => () => active.current?.abort(), [])
  useEffect(() => {
    const controller = new AbortController()
    setQueryError('')
    setReviews(undefined)
    Promise.all([listChangeReviews(projectId, runId, before.id, after.id, controller.signal),
      listRunCandidates(projectId, runId, controller.signal)])
      .then(([values, items]) => {
        if (controller.signal.aborted) return
        setReviews(values.reviews)
        setTruncated(values.truncated)
        setCandidates(items)
      }).catch(error => { if (!controller.signal.aborted) setQueryError(describeApiError(error)) })
    return () => controller.abort()
  }, [projectId, runId, before.id, after.id, reload])

  async function save() {
    if (!reviewer || !row || !candidate || !decision || !reason.trim() || !reviews || existing ||
        active.current || diff.algorithm !== 'line_lcs') return
    const controller = new AbortController()
    active.current = controller
    setSaving(true)
    setSaveError('')
    try {
      await recordChangeReview(projectId, runId, {
        beforeId: before.id, afterId: after.id, sourceId: row.sourceId, sourceLine: row.line,
        candidateId: candidate.id, candidateRevision: candidate.revision, decision, reason: reason.trim(),
      }, controller.signal)
      if (!controller.signal.aborted) {
        setReason('')
        setDecision('')
        setReload(value => value + 1)
      }
    } catch (error) {
      if (!controller.signal.aborted) setSaveError(describeApiError(error))
    } finally {
      active.current = null
      if (!controller.signal.aborted) setSaving(false)
    }
  }

  function download() {
    if (!reviews) return
    const url = URL.createObjectURL(new Blob([JSON.stringify({
      projectId, runId, before, after, truncated, omittedDiffRows: diff.omittedRows,
      rows: diff.rows.map(row => ({ ...row, reviewIds: reviews.filter(value => value.sourceId === row.sourceId && value.sourceLine === row.line).map(value => value.id) })),
      reviews,
    }, null, 2) + '\n'], { type: 'application/json;charset=utf-8' }))
    const link = document.createElement('a')
    link.href = url
    link.download = `change-review-run-${runId}-${before.id}-${after.id}.json`
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  return <Panel title="変更レビュー・チェックリスト" icon={ClipboardCheck}>
    <section aria-label="変更レビュー・チェックリスト" className="form-rows">
      <Notice>Run #{runId} ／ 版 #{before.id} → #{after.id}。変更行は上の差分から調査の根拠に追加してください。候補との関連のみを審査し、所見の確定やナレッジ登録は行いません。</Notice>
      {queryError && <Notice tone="red">{queryError}</Notice>}
      <div className="form-line">
        <Button disabled={saving} onClick={() => setReload(value => value + 1)}>候補と判定を再取得</Button>
        <Button icon={Download} disabled={!reviews || saving} onClick={download}>チェックリストを保存（JSON）</Button>
      </div>
      {reviews && <p>表示 {diff.rows.length} 行のうち判定記録あり {reviewedRows} 行{truncated ? '（取得範囲内）' : ''}。</p>}
      {!!diff.omittedRows && <Notice tone="gold">省略された {diff.omittedRows} 行は審査対象に含まれません。</Notice>}
      {truncated && <Notice tone="gold">最新 500 件のみを表示・出力しています。</Notice>}
      {diff.algorithm !== 'line_lcs' && <Notice tone="gold">照合できない置換ブロックは、行単位では審査できません。</Notice>}
      {!!reviews?.length && <div className="table-scroll"><table className="data-table mini" aria-label="固定版の変更審査記録">
        <thead><tr><th>変更行と根拠</th><th>候補の固定版</th><th>審査結果</th></tr></thead>
        <tbody>{reviews.map(review => {
          const latest = candidates.find(value => value.id === review.candidateId)
          return <tr key={review.id}>
            <td>版 #{review.sourceId} ／ L{review.sourceLine} ／ 根拠 #{review.evidenceSequence}
              <code className="block" style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{review.excerpt || '（空行）'}</code></td>
            <td>{review.candidateLabel} #{review.candidateId} ／ 版 {review.candidateRevision}
              {latest && latest.revision !== review.candidateRevision && <strong className="block">旧版の判定・再審査が必要</strong>}
              <small className="block">{impactLabels[review.candidateState]}（当時の案）: {review.candidateRationale}</small></td>
            <td><strong>{decisions[review.decision]}</strong><p>{review.reason}</p><small>{review.reviewerId} ／ {formatDateTime(review.reviewedAt)}</small></td>
          </tr>
        })}</tbody>
      </table></div>}
      {reviewer && reviews && diff.algorithm === 'line_lcs' && (candidates.length ? <>
        <div className="form-line">
          <Field label="審査する変更行"><select value={lineKey} disabled={saving} onChange={event => setLineKey(event.target.value)}>
            <option value="">変更行を選択</option>
            {diff.rows.map(item => <option key={keyFor(item.sourceId, item.line)} value={keyFor(item.sourceId, item.line)}>
              {item.kind === 'added' ? '追加' : '削除'} ／ 版 #{item.sourceId} L{item.line} ／ {item.text.slice(0, 80) || '（空行）'}
            </option>)}
          </select></Field>
          <Field label="審査する影響候補"><select value={candidateId || ''} disabled={saving} onChange={event => setCandidateId(Number(event.target.value))}>
            <option value="">候補を選択</option>
            {candidates.map(item => <option key={item.id} value={item.id}>#{item.id} ／ 版 {item.revision} ／ {candidateLabel(item)}</option>)}
          </select></Field>
        </div>
        {candidate && <p>{impactLabels[candidate.impactState]}（案）: {candidate.rationale}</p>}
        {existing && <Notice>同じ候補版の判定は記録済みです。候補を更新した後で再審査できます。</Notice>}
        <Field label="変更レビューの判定"><select value={decision} disabled={saving} onChange={event => setDecision(event.target.value as typeof decision)}>
          <option value="">判定を選択</option>
          {Object.entries(decisions).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select></Field>
        <Field label="変更レビューの理由"><textarea rows={3} maxLength={2000} value={reason} disabled={saving} onChange={event => setReason(event.target.value)}/></Field>
        <Button tone="primary" disabled={!row || !candidate || !decision || !reason.trim() || existing || saving} onClick={() => void save()}>変更レビューを記録</Button>
        {saveError && <Notice tone="red">{saveError}</Notice>}
      </> : <Notice>影響候補がありません。<LinkButton to={`/investigations/${runId}`}>調査で候補を記録する</LinkButton></Notice>)}
      {!reviewer && <Notice>判定の記録には審査者権限が必要です。</Notice>}
    </section>
  </Panel>
}
