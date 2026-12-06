import { useEffect, useState } from 'react'
import { Archive, ClipboardCheck, RefreshCw, Send } from 'lucide-react'
import {
  createRunArchive,
  createRunReviewSubmission,
  decideRunReviewSubmission,
  listProjectReviewSubmissions,
  listExecutions,
  listRunArchives,
  listRuns,
} from '../../api/client'
import { describeApiError } from '../../api/errors'
import { runReportSchema } from '../../api/schemas'
import type { Execution, Run, RunArchive, RunReviewSubmission, SubmissionState } from '../../api/schemas'
import { useRoute } from '../../app/store'
import { useProductProjects } from '../../app/product-projects'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel } from '../../ui/components'

import { ArchivePreview, missingArchiveEvidence } from './archive-preview'

const title = 'レビュー・申請'
const description = '調査の報告をアーカイブし、明示的に提出した申請を人が審査します。'
const stateLabel: Record<SubmissionState, string> = { submitted: '審査待ち', approved: '承認済み', returned: '差戻し' }
const stateTone: Record<SubmissionState, string> = { submitted: 'gold', approved: 'green', returned: 'red' }

export function ReviewsProduct() {
  const product = useProductProjects()
  const projectId = product.projectId
  const [runs, setRuns] = useState<Run[]>([])
  const { query } = useRoute()
  const requestedRun = Number(query.get('run'))
  const [runId, setRunId] = useState<number | null>(requestedRun || null)
  const [archives, setArchives] = useState<RunArchive[]>([])
  const [archiveExecution, setArchiveExecution] = useState<Execution>()
  const [submissions, setSubmissions] = useState<RunReviewSubmission[]>([])
  const [allSubmissions, setAllSubmissions] = useState<RunReviewSubmission[]>([])
  const [filter, setFilter] = useState<'' | SubmissionState>('')
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [applyTo, setApplyTo] = useState<RunArchive>()
  const [reason, setReason] = useState('')
  const [review, setReview] = useState<RunReviewSubmission>()
  const [preview, setPreview] = useState<RunArchive>()
  const [reviewArchive, setReviewArchive] = useState<RunArchive>()
  const [reviewError, setReviewError] = useState('')
  const [retryReview, setRetryReview] = useState(0)
  const [comment, setComment] = useState('')

  useEffect(() => {
    if (!projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const [runList, submissionList, everySubmission] = await Promise.all([
          listRuns(projectId, controller.signal),
          listProjectReviewSubmissions(projectId, filter || undefined, controller.signal),
          listProjectReviewSubmissions(projectId, undefined, controller.signal),
        ])
        if (controller.signal.aborted) return
        setRuns(runList)
        setSubmissions(submissionList)
        setAllSubmissions(everySubmission)
        setRunId(current => (current !== null && runList.some(item => item.id === current) ? current : runList[0]?.id ?? null))
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, filter, token])

  useEffect(() => {
    setArchiveExecution(undefined)
    if (!projectId || runId === null) { setArchives([]); return }
    const controller = new AbortController()
    setArchives([])
    void (async () => {
      try {
        const [list, executions] = await Promise.all([
          listRunArchives(projectId, runId, controller.signal), listExecutions(projectId, runId, controller.signal),
        ])
        if (!controller.signal.aborted) {
          setArchives(list)
          setArchiveExecution([...executions].sort((a, b) => b.id - a.id)[0])
        }
      } catch (cause) {
        if (!controller.signal.aborted) setActionError(describeApiError(cause))
      }
    })()
    return () => controller.abort()
  }, [projectId, runId, token])

  useEffect(() => {
    if (!projectId || !review) return
    const controller = new AbortController()
    setReviewArchive(undefined)
    setReviewError('')
    listRunArchives(projectId, review.runId, controller.signal).then(list => {
      if (controller.signal.aborted) return
      const selected = list.find(item => item.id === review.archiveId && item.runId === review.runId)
      if (selected) setReviewArchive(selected)
      else setReviewError('申請が参照するアーカイブが見つかりません。')
    }).catch(cause => {
      if (!controller.signal.aborted) setReviewError(describeApiError(cause))
    })
    return () => controller.abort()
  }, [projectId, review, retryReview])

  const activeArchive = review ? (reviewArchive?.id === review.archiveId ? reviewArchive : undefined) : preview
  const parsed = activeArchive ? runReportSchema.safeParse(activeArchive.report) : undefined
  const report = parsed?.success && parsed.data.runId === activeArchive?.runId ? parsed.data : undefined
  const canApprove = report !== undefined && !missingArchiveEvidence(report)

  const header = <PageHeader title={title} description={description} actions={
    <Button icon={RefreshCw} disabled={loading || pending !== ''} onClick={() => setToken(current => current + 1)}>再読み込み</Button>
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

  function archive() {
    if (!projectId || runId === null || !archiveExecution) return
    void run('archive', async () => {
      // 次の版番号を期待値として送り、別の操作と重なったら 409 で気づけるようにする。
      const result = await createRunArchive(projectId, runId, { revision: archives.length + 1, executionId: archiveExecution.id })
      setNotice(`報告をアーカイブしました（revision ${result.data.revision}）。`)
      setToken(current => current + 1)
    })
  }

  function apply() {
    if (!projectId || !applyTo) return
    void run('apply', async () => {
      const result = await createRunReviewSubmission(projectId, applyTo.runId, { archiveId: applyTo.id, reason: reason.trim() })
      setApplyTo(undefined)
      setReason('')
      setNotice(result.created
        ? `申請 #${result.data.id} を提出しました。`
        : `同じ内容の申請 #${result.data.id} が既にあります。`)
      setToken(current => current + 1)
    })
  }

  function decide(decision: 'approved' | 'returned') {
    if (!projectId || !review || !activeArchive || (decision === 'approved' && !canApprove)) return
    void run('decide', async () => {
      const decided = await decideRunReviewSubmission(projectId, review.runId, review.id, {
        decision,
        ...(comment.trim() ? { comment: comment.trim() } : {}),
      })
      setReview(undefined)
      setComment('')
      setNotice(decision === 'approved'
        ? `申請 #${decided.id} を承認しました。`
        : `申請 #${decided.id} を差し戻しました。`)
      setToken(current => current + 1)
    })
  }

  const runTitle = (id: number) => runs.find(item => item.id === id)?.title ?? `Run ${id}`
  const openFor = (archiveId: number) =>
    allSubmissions.find(item => item.archiveId === archiveId && (item.state === 'submitted' || item.state === 'approved'))

  return <>
    {header}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title={`登録申請（${submissions.length} 件）`} icon={ClipboardCheck} action={
          <select aria-label="申請の状態" value={filter} onChange={event => setFilter(event.target.value as '' | SubmissionState)}>
            <option value="">すべての状態</option>
            <option value="submitted">審査待ち</option>
            <option value="approved">承認済み</option>
            <option value="returned">差戻し</option>
          </select>
        }>
          {submissions.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>対象調査</th><th>申請理由</th><th>状態</th><th>操作</th></tr></thead><tbody>
            {submissions.map(item => <tr key={item.id}>
              <td><strong>{runTitle(item.runId)}</strong><small className="block muted">Run {item.runId} ／ アーカイブ {item.archiveId} ／ 申請 #{item.id}</small></td>
              <td>{item.reason}<small className="block muted">{item.submittedBy ?? '—'} ／ {formatDateTime(item.createdAt)}</small></td>
              <td>
                <Badge tone={stateTone[item.state]}>{stateLabel[item.state]}</Badge>
                {item.decisionComment && <small className="block muted">{item.decisionComment}</small>}
                {item.decidedAt && <small className="block muted">{item.reviewerId ?? '—'} ／ {formatDateTime(item.decidedAt)}</small>}
              </td>
              <td><Button icon={ClipboardCheck} disabled={pending !== ''} onClick={() => {
                setReviewArchive(undefined); setReviewError(''); setReview(item); setComment('')
              }}>{item.state === 'submitted' ? '審査を開く' : '審査記録を開く'}</Button></td>
            </tr>)}
          </tbody></table></div> : <Empty title="登録申請はありません">{filter ? 'この状態の申請はありません。' : 'アーカイブした報告から「審査を申請」してください。'}</Empty>}
        </Panel>
        <Panel title="報告をアーカイブ" icon={Archive} action={
          <Button icon={Archive} disabled={pending !== '' || runId === null || !archiveExecution || !['succeeded', 'cancelled', 'failed'].includes(archiveExecution.status)} onClick={archive}>報告をアーカイブ</Button>
        }>
          <div className="toolbar">
            <label className="field"><span>対象の調査</span>
              <select aria-label="対象の調査" value={runId ?? ''} onChange={event => setRunId(event.target.value ? Number(event.target.value) : null)}>
                {runs.length ? runs.map(item => <option key={item.id} value={item.id}>Run {item.id} ／ {item.title}</option>) : <option value="">調査がありません</option>}
              </select>
            </label>
          </div>
          <div className="panel-body">対象は最新の実行{archiveExecution ? ` #${archiveExecution.id}` : '（なし）'}です。実行結果だけの記録は保存できますが、知識登録の審査には使えません。</div>
          {archives.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>版</th><th>内容ハッシュ</th><th>アーカイブ日時</th><th>操作</th></tr></thead><tbody>
            {archives.map(item => {
              const parsed = runReportSchema.safeParse(item.report)
              const canSubmit = parsed.success && parsed.data.runId === item.runId && !missingArchiveEvidence(parsed.data)
              return <tr key={item.id}>
              <td><strong>revision {item.revision}</strong><small className="block muted">アーカイブ {item.id} ／ {item.archivedBy ?? '—'}
                {parsed.success && parsed.data.execution && ` ／ 実行 #${parsed.data.execution.id}`}</small></td>
              <td><code className="mono">{item.contentHash.slice(0, 12)}…</code></td>
              <td><small className="muted">{formatDateTime(item.archivedAt)}</small></td>
              <td>
                <Button onClick={() => setPreview(item)}>固定版を見る</Button>
                {openFor(item.id)
                  ? <Badge tone={stateTone[openFor(item.id)!.state]}>{stateLabel[openFor(item.id)!.state]}</Badge>
                  : canSubmit ? <Button icon={Send} disabled={pending !== ''} onClick={() => { setApplyTo(item); setReason('') }}>審査を申請</Button>
                    : <Badge tone="neutral">審査対象外</Badge>}
              </td>
            </tr>})}
          </tbody></table></div> : <div className="panel-body"><Notice>この調査にはアーカイブがありません。</Notice></div>}
        </Panel>
      </div>
      <aside className="side-stack">
        <Panel title="申請と審査の流れ" icon={ClipboardCheck}><div className="panel-body">
          <ol>
            <li>最新の実行の所見を確認して報告をアーカイブする。実行結果のみの記録は申請できない。</li>
            <li>出典・原文がそろった固定版だけに申請理由を付けて提出する（進行中・承認済みの申請があると 409）。</li>
            <li>審査者が承認または差し戻しを記録する。</li>
          </ol>
          <Notice>承認を記録しても、正式なナレッジベースへの反映はこの段階では行いません。反映は別の明示的な処理として後で接続します。</Notice>
          <Notice tone="gold">調査画面では最新の報告を Markdown で出力できます。この画面からはアーカイブした固定版を JSON で保存できます。</Notice>
          <LinkButton to="/local-runs">ローカル調査を開く</LinkButton>
        </div></Panel>
      </aside>
    </div>
    {applyTo && <Modal title="ナレッジ登録を申請" close={() => setApplyTo(undefined)} actions={
      <Button tone="primary" disabled={pending !== '' || !reason.trim()} onClick={apply}>申請を提出</Button>
    }>
      <p>{runTitle(applyTo.runId)} のアーカイブ revision {applyTo.revision} を審査に提出します。</p>
      <Field label="申請理由" hint="2,000 文字以内"><textarea rows={4} autoFocus value={reason} onChange={event => setReason(event.target.value)}/></Field>
      <Notice>申請はアーカイブごとに 1 件です。進行中または承認済みの申請があるアーカイブには追加できません。</Notice>
    </Modal>}
    {preview && <Modal title="アーカイブの確認" close={() => setPreview(undefined)}>
      {report ? <ArchivePreview projectId={projectId} archive={preview} report={report}/> : <Notice tone="red">固定版の報告を表示できません。</Notice>}
    </Modal>}
    {review && <Modal title="ナレッジ登録申請の審査" close={() => setReview(undefined)} actions={review.state === 'submitted' && <>
      <Button disabled={pending !== '' || !activeArchive} onClick={() => decide('returned')}>差し戻す</Button>
      <Button tone="primary" disabled={pending !== '' || !canApprove} onClick={() => decide('approved')}>承認を記録</Button>
    </>}>
      <p>{runTitle(review.runId)} ／ アーカイブ {review.archiveId} ／ 申請 #{review.id}</p>
      <p>{review.reason}</p>
      {reviewError ? <><Notice tone="red">{reviewError}</Notice><Button onClick={() => setRetryReview(value => value + 1)}>再試行</Button></>
        : !activeArchive ? <p role="status">審査対象の固定版を読み込み中…</p>
        : report ? <ArchivePreview projectId={projectId} archive={activeArchive} report={report}/>
        : <Notice tone="red">固定版の報告を表示できません。現在の Run で代用せず、差し戻してください。</Notice>}
      {review.state === 'submitted'
        ? <Field label="審査コメント" hint="2,000 文字以内。省略できます。"><textarea rows={4} value={comment} onChange={event => setComment(event.target.value)}/></Field>
        : <p>{stateLabel[review.state]} ／ {review.reviewerId ?? '—'} ／ {review.decisionComment ?? '—'}</p>}
      <Notice>承認を記録しても正式なナレッジベースへは反映しません。審査済みの申請は再審査できません。</Notice>
    </Modal>}
  </>
}
