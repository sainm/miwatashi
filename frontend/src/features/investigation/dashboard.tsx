import { ArrowRight, BookOpen, ClipboardCheck, ClipboardList, Compass, GitBranch, Layers3, Plus, ScanSearch } from 'lucide-react'
import { knowledge } from '../../demo/adapters'
import { businessAssessments, businessDomains } from '../../demo/business'
import { snapshotLabel, statusTone } from '../../domain/model'
import { href, useStore } from '../../app/store'
import { Badge, Empty, LinkButton, PageHeader, Panel } from '../../ui/components'

export function Dashboard() {
  const { context, project, state, engine } = useStore()
  const runs = state.runs.filter(run => run.context.projectId === project.id)
  const active = runs.filter(run => run.status === '調査中')
  const approvals = state.submissions.filter(item => item.projectId === project.id && item.status === '審査待ち')
  const areas = businessDomains(project.id)
  const graph = knowledge.graph(context)
  const scope = runs.flatMap(run => businessAssessments(run))
  const missing = areas.flatMap(area => area.processes).filter(process => !graph.sources.some(source => process.sourceIds.includes(source.id)))
  return <>
    <PageHeader title="プロジェクトダッシュボード" description="業務領域ごとの調査状況、確認待ちの判断、ナレッジの不足を確認します。" actions={<>
      <LinkButton to="/chat" icon={ScanSearch}>チャットを開く</LinkButton>
      <LinkButton to="/investigations?new=1" icon={Plus} primary>新しい調査</LinkButton>
    </>}/>
    <div className="context-strip"><span><Layers3 size={16}/><strong>{project.name}</strong></span><span>{project.kb} ／ {snapshotLabel(project, context.snapshotId)}</span><span>{engine.name} {context.engineVersion}</span><Badge tone="gold">デモ集計</Badge></div>
    <section className="panel dashboard-metrics" aria-label="プロジェクトの件数">
      <a href={href('/investigations')}><span><ScanSearch size={17}/>対応中の調査</span><strong>{active.length} <small>件</small></strong><ArrowRight size={16}/></a>
      <a href={href('/investigations')}><span><GitBranch size={17}/>未確認の業務影響判定</span><strong>{scope.filter(item => item.impact === '未確認').length} <small>件</small></strong><ArrowRight size={16}/></a>
      <a href={href('/explore')}><span><BookOpen size={17}/>資料が未紐付けの工程</span><strong>{missing.length} <small>件</small></strong><ArrowRight size={16}/></a>
      <a href={href('/reviews')}><span><ClipboardCheck size={17}/>ナレッジ審査待ち</span><strong>{approvals.length} <small>件</small></strong><ArrowRight size={16}/></a>
    </section>
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title="業務領域" icon={GitBranch} action={<Badge tone="gold">サンプル業務モデル</Badge>}>
          {areas.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>領域 / 対象業務</th><th>工程</th><th>状態</th><th>操作</th></tr></thead><tbody>
            {areas.map(area => {
              const items = scope.filter(item => item.domainId === area.id)
              const pending = items.filter(item => item.impact === '未確認' || item.impact === '可能性あり').length
              return <tr key={area.id}>
                <td><a className="table-link" href={href(`/explore?domain=${area.id}`)}>{area.name}</a><small className="block muted">{area.summary}</small></td>
                <td>{area.processes.length} 工程</td><td><Badge tone={pending ? 'gold' : 'neutral'}>{items.length ? `未確定 ${pending} 件` : '調査未着手'}</Badge></td>
                <td><LinkButton to={`/investigations?new=1&domain=${area.id}`}>この領域を調査</LinkButton></td>
              </tr>
            })}
          </tbody></table></div> : <Empty title="業務領域は未設定です">プロジェクトに紐付くモデルが登録されると表示されます。</Empty>}
        </Panel>
        <Panel title="最近の調査" icon={ClipboardList} action={<a className="muted-link" href={href('/investigations')}>すべて表示</a>}>
          {runs.length ? runs.slice(0, 5).map(run => <a className="side-record" key={run.id} href={href(`/investigations/${run.id}`)}><ScanSearch size={16}/><span><strong>{run.objective}</strong><small>{run.id} ・ {snapshotLabel(project, run.context.snapshotId)}</small></span><Badge tone={statusTone(run.status)}>{run.status}</Badge></a>) : <Empty title="調査履歴はありません"/>}
        </Panel>
      </div>
      <aside className="side-stack">
        <Panel title="ナレッジの不足" icon={Compass} action={<Badge tone="gold">現在の版</Badge>}>
          {missing.length ? missing.map(process => <a className="side-record" key={process.id} href={href(`/explore?domain=${areas.find(area => area.processes.includes(process))?.id ?? ''}`)}><BookOpen size={16}/><span><strong>{process.name}</strong><small>{process.actor} ・ 資料未紐付け</small></span><ArrowRight size={15}/></a>) : <Empty title="今回のモデルに資料未紐付けの工程はありません"/>}
        </Panel>
        <Panel title="確認待ち" icon={ClipboardCheck}>
          {active.length ? active.slice(0, 3).map(run => <a className="side-record" key={run.id} href={href(`/investigations/${run.id}?view=business`)}><GitBranch size={16}/><span><strong>{run.id} ・ 業務影響を確認</strong><small>{run.unresolved || '担当者、根拠、未確認事項を見直す。'}</small></span><ArrowRight size={15}/></a>) : <Empty title="確認待ちの調査はありません"/>}
        </Panel>
      </aside>
    </div>
  </>
}
