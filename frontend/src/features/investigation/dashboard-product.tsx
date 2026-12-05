import { useEffect, useState } from 'react'
import { ClipboardList, Folder, ScanSearch } from 'lucide-react'
import { getInvestigationDashboard, listProjectReviewSubmissions, listRuns } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { InvestigationDashboard, Run } from '../../api/schemas'
import { href } from '../../app/store'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Empty, LinkButton, Notice, PageHeader, Panel } from '../../ui/components'

export function ProductDashboard({ projectId, projectName }: { projectId: string; projectName: string }) {
  const [data, setData] = useState<{ runs: Run[]; waiting: number; dashboard: InvestigationDashboard }>()
  const [error, setError] = useState('')
  const [reload, setReload] = useState(0)
  useEffect(() => {
    setError('')
    const controller = new AbortController()
    Promise.all([listRuns(projectId, controller.signal), listProjectReviewSubmissions(projectId, 'submitted', controller.signal),
      getInvestigationDashboard(projectId, controller.signal)])
      .then(([runs, submitted, dashboard]) => { if (!controller.signal.aborted) setData({ runs, waiting: submitted.length, dashboard }) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, reload])
  return <>
    <PageHeader title="ダッシュボード" description={projectName} actions={<LinkButton to="/investigations?new=1" icon={ScanSearch} primary>新しい調査</LinkButton>}/>
    <div className="context-strip">
      <span><Folder size={16}/>{projectId}</span>
      {data && <><span>調査 {data.runs.length} 件</span><span>所見の確認待ち {data.dashboard.awaitingReview} 件</span><span>未確認事項 {data.dashboard.outstandingQuestions} 件</span><a href={href('/reviews')}>審査待ち {data.waiting} 件</a></>}
      <a href={href('/profiles')}>業務プロファイル</a>
    </div>
    {error ? <Notice tone="red">{error} <Button onClick={() => setReload(value => value + 1)}>再読み込み</Button></Notice> : !data && <p role="status">読み込み中…</p>}
    {data && <Panel title="業務領域・工程別の影響所見" icon={Folder} action={<Button onClick={() => setReload(value => value + 1)}>最新表示</Button>}>
      {data.dashboard.areas.length ? <div className="table-scroll"><table className="data-table">
        <thead><tr><th>領域</th><th>工程</th><th>所見</th><th>確認待ち</th><th>調査</th></tr></thead>
        <tbody>{data.dashboard.areas.map(area => <tr key={JSON.stringify([area.domainId, area.processId])}>
          <td>{area.domainId ?? '未分類'}</td><td>{area.processId ?? '未分類'}</td>
          <td>{area.findings}</td><td>{area.awaitingReview}</td>
          <td>{area.runIds.map(id => <div key={id}><a className="table-link" href={href(`/investigations/${id}?tab=execution`)}>{data.runs.find(run => run.id === id)?.title ?? `Run ${id}`}</a></div>)}</td>
        </tr>)}</tbody>
      </table></div> : <Empty title="集計対象の所見はまだありません。"/>}
    </Panel>}
    {data && <Panel title="最近の影響調査" icon={ClipboardList} action={<Badge tone="blue">{data.runs.length} 件</Badge>}>
      {data.runs.length ? <div className="table-scroll"><table className="data-table">
        <thead><tr><th>調査</th><th>目的</th><th>受付日時</th></tr></thead>
        <tbody>{data.runs.slice(0, 12).map(run => <tr key={run.id}>
          <td><a className="table-link" href={href(`/investigations/${run.id}`)}>{run.title}</a></td>
          <td>{run.objective}</td><td>{formatDateTime(run.createdAt)}</td>
        </tr>)}</tbody>
      </table></div> : <Empty title="調査はまだありません。"/>}
    </Panel>}
  </>
}
