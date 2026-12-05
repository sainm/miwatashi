import { createContext, useContext, type ReactNode } from 'react'
import { createLibrary, defineComponent, Renderer } from '@openuidev/react-lang'
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from '@openuidev/react-ui/Accordion'
import { Steps, StepsItem } from '@openuidev/react-ui/Steps'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@openuidev/react-ui/Table'
import { Tag } from '@openuidev/react-ui/Tag'
import { TextCallout } from '@openuidev/react-ui/TextCallout'
import '@openuidev/react-ui/styles/index.css'
import { z } from 'zod/v4'
import type { Execution, Finding, InvestigationPlan, RunEvent } from '../../api/schemas'
import { executionStatusLabels, impactLabels, reviewStateLabels, targetKindLabels } from '../../app/strings'
import { evidenceLabel } from './evidence-label'
import { readSupplementEvent, supplementFor } from './supplement-progress'
import { Empty } from '../../ui/components'

type Section = 'plan' | 'findings' | 'evidence' | 'briefing' | 'supplement'
type Presentation = {
  plan?: InvestigationPlan
  execution?: Execution
  findings?: Finding[]
  evidence?: RunEvent[]
  supplementEvents?: RunEvent[]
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

function Evidence({ evidence }: { evidence?: RunEvent[] }) {
  if (!evidence?.length) return <p className="muted">根拠はまだありません。</p>
  return <div className="table-scroll"><Table>
    <TableHeader><TableRow><TableHead>資料と位置</TableHead><TableHead>抜粋</TableHead></TableRow></TableHeader>
    <TableBody>{evidence.map(event => <TableRow key={event.sequence}>
      <TableCell>{evidenceLabel(event)}</TableCell><TableCell>{event.text}</TableCell>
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

const RunView = defineComponent({
  name: 'RunView',
  description: 'Shows the selected section of the stored investigation and its review state.',
  props: z.object({ section: z.enum(['plan', 'findings', 'evidence', 'briefing', 'supplement']) }),
  component: ({ props }) => {
    const data = useContext(dataContext)
    switch (props.section) {
      case 'plan': return <Plan plan={data.plan}/>
      case 'findings': return <Findings {...data}/>
      case 'supplement': return <Supplement {...data}/>
      case 'evidence': return <Evidence evidence={data.evidence}/>
      case 'briefing': return <>
        {data.execution && <div className="investigation-tags">
          <Tag variant="info" text={executionStatusLabels[data.execution.status]}/>
          <Tag text={`所見 ${data.findings?.length ?? 0} 件`}/>
        </div>}
        <Accordion type="multiple" variant="clear">
          <AccordionItem value="plan"><AccordionTrigger text="調査計画"/><AccordionContent><Plan plan={data.plan}/></AccordionContent></AccordionItem>
          {supplementFor(data.execution, data.supplementEvents) && <AccordionItem value="supplement"><AccordionTrigger text="補足調査"/><AccordionContent><Supplement {...data}/></AccordionContent></AccordionItem>}
          {data.execution && <AccordionItem value="findings"><AccordionTrigger text="影響所見"/><AccordionContent><Findings {...data}/></AccordionContent></AccordionItem>}
          {!!data.evidence?.length && <AccordionItem value="evidence"><AccordionTrigger text="最近の根拠"/><AccordionContent><Evidence evidence={data.evidence}/></AccordionContent></AccordionItem>}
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
