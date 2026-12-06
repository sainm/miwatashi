import { createContext, useContext, type ReactNode } from 'react'
import { createLibrary, defineComponent, Renderer } from '@openuidev/react-lang'
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from '@openuidev/react-ui/Accordion'
import { Steps, StepsItem } from '@openuidev/react-ui/Steps'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@openuidev/react-ui/Table'
import { Tag } from '@openuidev/react-ui/Tag'
import { TextCallout } from '@openuidev/react-ui/TextCallout'
import '@openuidev/react-ui/styles/index.css'
import { z } from 'zod/v4'
import { executionEventPayloadSchema, type Execution, type Finding, type InvestigationPlan, type RunEvent } from '../../api/schemas'
import { executionStatusLabels, impactLabels, reviewStateLabels, targetKindLabels } from '../../app/strings'
import { EvidenceContextButton, type EvidenceScope } from './evidence-context'
import { evidenceLabel } from './evidence-label'
import { readSupplementEvent, supplementFor } from './supplement-progress'
import { planRankFor, unresolvedFor } from './plan-ranking'
import { Empty } from '../../ui/components'

type Section = 'plan' | 'findings' | 'evidence' | 'briefing' | 'supplement' | 'rankedPlan' | 'unresolved' | 'localSearch' | 'runtimeBudget'
type Presentation = {
  plan?: InvestigationPlan
  execution?: Execution
  findings?: Finding[]
  evidence?: RunEvent[]
  evidenceScope?: EvidenceScope
  supplementEvents?: RunEvent[]
  rankingEvents?: RunEvent[]
  renderFinding?: (finding: Finding) => ReactNode
}
const dataContext = createContext<Presentation>({})

function Plan({ plan }: { plan?: InvestigationPlan }) {
  if (!plan) return <p role="status">調査計画を読み込み中…</p>
  return <>
    <div className="investigation-tags">
      {plan.engineReleaseId && <Tag variant="info" text={`Engine release ${plan.engineReleaseId}`}/>}
      {plan.profileVersionId && <Tag variant="info" text={`業務プロファイル版 ${plan.profileVersionId}`}/>}
      {plan.knowledgeConnectionId && <Tag text={`ナレッジ参照 ${plan.knowledgeConnectionId}`}/>}
    </div>
    {plan.tasks.length ? <Steps>
      {plan.tasks.map((task, index) => <StepsItem key={`${task.kind}:${task.domainId}:${task.processId}:${index}`}
        title={task.label} details={task.kind === 'business_process' ? task.domainName : 'エンジンの調査観点'}/>)}
    </Steps> : <TextCallout variant="neutral" title="計画に使う業務工程・調査観点がありません" description="プロジェクトで業務プロファイル版やエンジン公開版を選択できます。"/>}
  </>
}

function Findings({ findings, plan, renderFinding }: Presentation) {
  if (!findings?.length) return <Empty title="この実行に所見はありません。"/>
  return <Accordion type="multiple" variant="clear">
    {findings.map(finding => {
      const { domainId, processId, kind, label } = finding.target
      const process = plan?.tasks.find(task => task.domainId === domainId && task.processId === processId && task.kind === 'business_process')
      const area = process?.domainName ?? domainId
      return <AccordionItem key={finding.id} value={String(finding.id)}>
        <AccordionTrigger text={<span className="investigation-finding-title">
          <strong>{label}</strong><small>{area ? `${area} ／ ${process?.label ?? processId ?? ''}` : targetKindLabels[kind] ?? kind}</small>
          <Tag size="sm" variant={finding.impactState === 'impact' ? 'warning' : 'neutral'} text={impactLabels[finding.impactState]}/>
          <Tag size="sm" variant={finding.reviewState === 'confirmed' ? 'success' : 'info'} text={reviewStateLabels[finding.reviewState]}/>
        </span>}/>
        <AccordionContent>{renderFinding ? renderFinding(finding) : <div className="panel-body">
          <p className="note-block">{finding.rationale}</p>
          {finding.openQuestions.length > 0 && <ul>{finding.openQuestions.map((question, index) => <li key={index}>{question}</li>)}</ul>}
          <p className="muted">根拠 {finding.evidenceSequences.length} 件</p>
        </div>}</AccordionContent>
      </AccordionItem>
    })}
  </Accordion>
}

function Evidence({ evidence, evidenceScope }: Pick<Presentation, 'evidence' | 'evidenceScope'>) {
  if (!evidence?.length) return <p className="muted">根拠はまだありません。</p>
  return <div className="table-scroll"><Table>
    <TableHeader><TableRow><TableHead>資料と位置</TableHead><TableHead>抜粋</TableHead></TableRow></TableHeader>
    <TableBody>{evidence.map(event => <TableRow key={event.sequence}>
      <TableCell>{evidenceLabel(event)}{evidenceScope && <div><EvidenceContextButton event={event} scope={evidenceScope}/></div>}</TableCell>
      <TableCell>{event.text}</TableCell>
    </TableRow>)}</TableBody>
  </Table></div>
}

function Supplement({ execution, supplementEvents }: Presentation) {
  const progress = supplementFor(execution, supplementEvents)
  if (!progress) return null
  const started = readSupplementEvent(progress.started)
  const outcome = progress.outcome && readSupplementEvent(progress.outcome)
  if (!started) return null
  const finalized = execution?.status === 'succeeded'
  const interrupted = execution?.status === 'cancelled' || execution?.status === 'failed'
  return <div className="side-stack">
    <Steps>
      <StepsItem title="補足調査の理由" details={started.message}/>
    </Steps>
    {outcome && <TextCallout
      variant={outcome.stage === 'replan_adopted' && finalized ? 'success' : 'neutral'}
      title={outcome.stage === 'replan_adopted' ? '追加根拠を確認' : '追加結果は不採用'}
      description={outcome.message}/>}
    {interrupted ? <TextCallout variant="neutral" title="実行は未完了" description="記録は途中経過です。補足調査の所見は確定していません。"/>
      : !outcome && <TextCallout variant="neutral" title={finalized ? '補足結果の記録なし' : '補足調査の結果待ち'}/>}
  </div>
}

const rankLabels = {
  plan_rank_started: '調査順序を確認中',
  plan_rank_applied: '動的な順序を採用',
  plan_rank_fallback: '固定順序に戻した',
  plan_rank_skipped: '固定計画を使用',
} as const

const checkEvidenceLabels = {
  document: '文書', run_log: '実行ログ', configuration: '設定', owner_confirmation: '担当者の確認',
} as const

function Unresolved({ execution, rankingEvents }: Presentation) {
  const questions = unresolvedFor(execution, rankingEvents)
  if (!questions.length) return null
  return <Steps>{questions.map((question, index) => <StepsItem key={index} title={question} details="未確認"/>)}</Steps>
}

function RankedPlan({ execution, rankingEvents }: Presentation) {
  const ranking = planRankFor(execution, rankingEvents)
  if (!ranking) return null
  const interrupted = execution?.status === 'cancelled' || execution?.status === 'failed'
  return <div className="side-stack">
    <TextCallout variant="neutral" title={interrupted && ranking.stage === 'plan_rank_started' ? '順位付けは未完了'
      : ranking.stage === 'plan_rank_applied' && !ranking.taskOrder?.length ? '固定工程なし' : rankLabels[ranking.stage]}
      description={ranking.message}/>
    {!!ranking.taskOrder?.length && <Steps>{ranking.taskOrder.map((label, index) => <StepsItem key={index} title={label} details=""/>)}</Steps>}
    {!!ranking.proposedChecks?.length && <section aria-label="臨時の確認候補">
      <h3>臨時の確認候補（根拠未確認）</h3>
      <Steps>{ranking.proposedChecks.map(item => <StepsItem key={item.question}
        title={item.question} details={`確認に必要：${checkEvidenceLabels[item.evidenceNeeded]}`}/>)}</Steps>
    </section>}
    <p className="muted">調査の優先順と確認候補です。各工程の調査完了や影響判定を示すものではありません。</p>
  </div>
}

const searchStateLabels = {
  matched: '一致する行あり', no_match: '検索成功・一致 0 件', not_selected: '資料の選択なし',
  limited: '検索範囲に制限あり', source_unavailable: '資料の取得不可',
} as const

export function readLocalSearch(event: RunEvent) {
  if (event.kind !== 'execution.progress') return undefined
  const { data } = executionEventPayloadSchema.safeParse(event.payload)
  return data?.stage === 'local_search' && data.localSearch
    ? { executionId: data.executionId, trace: data.localSearch } : undefined
}

export function localSearchFor(execution?: Execution, events?: RunEvent[]) {
  if (!execution || !events) return undefined
  for (const event of events) {
    const search = readLocalSearch(event)
    if (search?.executionId === execution.id) return search.trace
  }
}

function LocalSearch({ execution, rankingEvents }: Presentation) {
  const trace = localSearchFor(execution, rankingEvents)
  if (!trace) return null
  const sourceName = (id: number) => trace.sources.find(source => source.sourceId === id)?.name ?? '資料版'
  return <section aria-label="ローカル資料の自動検索結果" className="side-stack">
    <TextCallout variant="neutral" title={searchStateLabels[trace.state]}
      description="選択した固定版だけを検索しました。キーワードの一致は業務影響の確定を意味しません。"/>
    {trace.sourceIds.length > 0 && <div><strong>検索対象の資料版</strong>
      <ul>{trace.sourceIds.map(id => <li key={id}>{sourceName(id)} ／ 版 #{id}</li>)}</ul>
    </div>}
    {trace.queries.length > 0 && <div className="table-scroll"><Table>
      <TableHeader><TableRow><TableHead>問い・調査観点</TableHead><TableHead>一致行数</TableHead><TableHead>調査入力に選んだ行</TableHead></TableRow></TableHeader>
      <TableBody>{trace.queries.map((query, index) => <TableRow key={index}>
        <TableCell>{query.label}</TableCell><TableCell>{query.matchCount} 件</TableCell>
        <TableCell>{query.hits.length ? <ul>{query.hits.map(hit => <li key={`${hit.sourceId}:${hit.line}`}>
          {sourceName(hit.sourceId)} L{hit.line} ／ 版 #{hit.sourceId}
        </li>)}</ul> : '—'}</TableCell>
      </TableRow>)}</TableBody>
    </Table></div>}
    {!!trace.contextHits?.length && <details><summary>一致行の前後に付けた行</summary>
      <ul>{trace.contextHits.map(hit => <li key={`${hit.sourceId}:${hit.line}`}>{sourceName(hit.sourceId)} L{hit.line} ／ 版 #{hit.sourceId}</li>)}</ul>
    </details>}
    {(trace.skippedTasks > 0 || trace.skippedLines > 0) && <p>上限で除外：観点 {trace.skippedTasks} 件、資料行 {trace.skippedLines} 件</p>}
  </section>
}

const budgetPhaseLabels = {
  prepare: '実行上限の確定', plan: '調査計画', load_sources: '固定資料の読み込み', ranking: '動的順位付け',
  local_search: 'ローカル資料の検索', investigation: '本調査', supplement: '補足調査', finish: '調査処理の終了',
} as const

export function readRuntimeBudget(event: RunEvent) {
  if (event.kind !== 'execution.progress') return undefined
  const { data } = executionEventPayloadSchema.safeParse(event.payload)
  return data?.stage === 'runtime_budget' && data.runtimeBudget && data.message
    ? { executionId: data.executionId, limits: data.runtimeBudget, message: data.message, sequence: event.sequence }
    : undefined
}

export function runtimeBudgetFor(execution?: Execution, events?: RunEvent[]) {
  return execution && events ? events.map(readRuntimeBudget)
    .filter((item): item is NonNullable<ReturnType<typeof readRuntimeBudget>> => item != null && item.executionId === execution.id) : []
}

function RuntimeBudget({ execution, rankingEvents }: Presentation) {
  const records = runtimeBudgetFor(execution, rankingEvents)
  const latest = records.at(-1)?.limits
  if (!latest) return null
  return <section aria-label="調査エンジンの実行制限" className="side-stack">
    <p>時間上限：{latest.timeoutSeconds} 秒 ／ モデル呼出の試行：{latest.attemptedModelTurns}/{latest.maxModelTurns} 回</p>
    <Steps>{records.filter(record => record.limits.reason !== 'configured').map(record => <StepsItem
      key={record.sequence} title={budgetPhaseLabels[record.limits.phase]} details={record.message}/>)}</Steps>
    {records.filter(record => record.limits.taskLabels.length > 0 &&
      (record.limits.reason === 'timeout' || record.limits.reason === 'task_limit'
        || (record.limits.phase === 'supplement' && record.limits.reason === 'model_turn_limit'))).map(record =>
      <details key={record.sequence}><summary>{budgetPhaseLabels[record.limits.phase]}：上限の影響を受けた観点</summary>
        <ul>{record.limits.taskLabels.map((label, index) => <li key={index}>{label}</li>)}</ul>
      </details>
    )}
  </section>
}

const RunView = defineComponent({
  name: 'RunView',
  description: 'Shows the selected section of the stored investigation and its review state.',
  props: z.object({ section: z.enum(['plan', 'findings', 'evidence', 'briefing', 'supplement', 'rankedPlan', 'unresolved', 'localSearch', 'runtimeBudget']) }),
  component: ({ props }) => {
    const data = useContext(dataContext)
    switch (props.section) {
      case 'plan': return <Plan plan={data.plan}/>
      case 'findings': return <Findings {...data}/>
      case 'runtimeBudget': return <RuntimeBudget {...data}/>
      case 'localSearch': return <LocalSearch {...data}/>
      case 'unresolved': return <Unresolved {...data}/>
      case 'rankedPlan': return <RankedPlan {...data}/>
      case 'supplement': return <Supplement {...data}/>
      case 'evidence': return <Evidence evidence={data.evidence} evidenceScope={data.evidenceScope}/>
      case 'briefing': return <>
        {data.execution && <div className="investigation-tags">
          <Tag variant="info" text={executionStatusLabels[data.execution.status]}/>
          <Tag text={`所見 ${data.findings?.length ?? 0} 件`}/>
        </div>}
        <Accordion type="multiple" variant="clear">
          <AccordionItem value="plan"><AccordionTrigger text="調査計画"/><AccordionContent><Plan plan={data.plan}/></AccordionContent></AccordionItem>
          {planRankFor(data.execution, data.rankingEvents) && <AccordionItem value="rankedPlan"><AccordionTrigger text="実行時の調査順序"/><AccordionContent><RankedPlan {...data}/></AccordionContent></AccordionItem>}
          {runtimeBudgetFor(data.execution, data.rankingEvents).length > 0 && <AccordionItem value="runtimeBudget"><AccordionTrigger text="調査エンジンの実行制限"/><AccordionContent><RuntimeBudget {...data}/></AccordionContent></AccordionItem>}
          {localSearchFor(data.execution, data.rankingEvents) && <AccordionItem value="localSearch"><AccordionTrigger text="ローカル資料の自動検索"/><AccordionContent><LocalSearch {...data}/></AccordionContent></AccordionItem>}
          {unresolvedFor(data.execution, data.rankingEvents).length > 0 && <AccordionItem value="unresolved"><AccordionTrigger text="実行後の未確認事項"/><AccordionContent><Unresolved {...data}/></AccordionContent></AccordionItem>}
          {supplementFor(data.execution, data.supplementEvents) && <AccordionItem value="supplement"><AccordionTrigger text="補足調査"/><AccordionContent><Supplement {...data}/></AccordionContent></AccordionItem>}
          {data.execution && <AccordionItem value="findings"><AccordionTrigger text="影響所見"/><AccordionContent><Findings {...data}/></AccordionContent></AccordionItem>}
          {!!data.evidence?.length && <AccordionItem value="evidence"><AccordionTrigger text="最近の根拠"/><AccordionContent><Evidence evidence={data.evidence} evidenceScope={data.evidenceScope}/></AccordionContent></AccordionItem>}
        </Accordion>
      </>
    }
  },
})
const library = createLibrary({ components: [RunView], root: 'RunView' })

export function RunPresentation({ section, ...data }: Presentation & { section: Section }) {
  return <div className="investigation-presentation"><dataContext.Provider value={data}>
    <Renderer library={library} response={`root = RunView(${JSON.stringify(section)})`} isStreaming={false}/>
  </dataContext.Provider></div>
}
