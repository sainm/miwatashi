import { useEffect, useState } from 'react'
import { BookOpen } from 'lucide-react'
import { getEvidenceContext } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { EvidenceContext, RunEvent, RunExternalEvidence } from '../../api/schemas'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Modal, Notice } from '../../ui/components'
import { evidenceLabel, savedExternalCitation } from './evidence-label'

export type EvidenceScope = { projectId: string; runId: number; archiveId?: number }
type LocalReference = EvidenceScope & { sequence: number; source: NonNullable<RunEvent['source']>; excerpt: string }
type ExternalReference = Pick<RunExternalEvidence, 'snapshotKey' | 'verifiedSourceId' | 'locator' | 'excerpt'> & {
  snapshotId?: number; contentHash?: string;
}

function LocalContext({ reference }: { reference: LocalReference }) {
  const { projectId, runId, archiveId, sequence, source } = reference
  const [data, setData] = useState<EvidenceContext>()
  const [error, setError] = useState('')
  useEffect(() => {
    const controller = new AbortController()
    getEvidenceContext(projectId, runId, sequence, archiveId, controller.signal)
      .then(response => {
        if (controller.signal.aborted) return
        if (response.source.id !== source.id || response.anchorLine !== source.line ||
          !response.lines.some(line => line.line === source.line)) {
          setError('応答が保存された資料版・出典位置と一致しません。')
        } else {
          setData(response)
        }
      })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, runId, archiveId, sequence, source.id, source.line])

  return <>
    <p><strong>{source.name} L{source.line} ／ 資料版 #{source.id}</strong></p>
    <p className="muted">Run {runId} ／ 根拠 #{sequence}{archiveId ? ` ／ アーカイブ #${archiveId}` : ''}</p>
    <h3>保存された引用</h3>
    <p className="note-block">{reference.excerpt}</p>
    {error ? <Notice tone="red">前後の行を表示できません：{error}　別の資料版では代用しません。</Notice>
      : !data ? <p role="status">固定資料の前後の行を読み込んでいます…</p>
        : <>
          <p>資料取込：{formatDateTime(data.source.importedAt)} ／ 引用の前後を最大 5 行ずつ表示</p>
          {data.omittedBefore && <p className="muted">これより前の行は表示範囲外です。</p>}
          <div className="table-scroll"><table className="data-table mini" aria-label="固定した資料版の前後の行">
            <thead><tr><th scope="col">行</th><th scope="col">固定資料のテキスト</th></tr></thead>
            <tbody>{data.lines.map(line => <tr key={line.line} className={line.line === data.anchorLine ? 'active-row' : undefined}>
              <th scope="row">L{line.line}{line.line === data.anchorLine && <Badge tone="blue">引用行</Badge>}</th>
              <td><code style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{line.text}</code>{line.clipped && <small className="block">長い行のため一部を省略</small>}</td>
            </tr>)}</tbody>
          </table></div>
          {data.omittedAfter && <p className="muted">これより後の行は表示範囲外です。</p>}
        </>}
  </>
}

function ExternalContext({ reference }: { reference: ExternalReference }) {
  return <>
    <p><strong>Snapshot：{reference.snapshotKey}{reference.snapshotId ? ` ／ #${reference.snapshotId}` : ''}</strong></p>
    <p>出典位置：{reference.locator}</p>
    <p>{reference.verifiedSourceId ? `資料 ID：${reference.verifiedSourceId}` : '手動引用（未検証）'}</p>
    <h3>保存された引用</h3>
    <p className="note-block">{reference.excerpt}</p>
    {reference.contentHash && <p>SHA-256：<code>{reference.contentHash}</code></p>}
    <Notice>外部資料は保存した引用のみ表示します。原文全体・前後の行はこの画面から取得できません。接続先には照会しません。</Notice>
  </>
}

export function ExternalEvidenceContextButton({ evidence }: { evidence: ExternalReference }) {
  const [open, setOpen] = useState(false)
  return <>
    <Button icon={BookOpen} aria-label={`${evidence.locator} の固定資料を見る`} onClick={() => setOpen(true)}>固定資料を見る</Button>
    {open && <Modal title="根拠の固定資料" close={() => setOpen(false)}><ExternalContext reference={evidence}/></Modal>}
  </>
}

export function EvidenceContextButton({ event, scope }: { event: RunEvent; scope: EvidenceScope }) {
  const [open, setOpen] = useState(false)
  if (event.kind !== 'run.evidence_added' || typeof event.text !== 'string') return null
  if (!event.source) {
    const citation = savedExternalCitation(event)
    return citation ? <ExternalEvidenceContextButton evidence={{ ...citation, excerpt: event.text }}/> : null
  }
  return <>
    <Button icon={BookOpen} aria-label={`${evidenceLabel(event)} の固定資料を見る`} onClick={() => setOpen(true)}>固定資料を見る</Button>
    {open && <Modal title="根拠の固定資料" close={() => setOpen(false)}>
      <LocalContext key={JSON.stringify([scope.projectId, scope.runId, scope.archiveId, event.sequence])}
        reference={{ ...scope, sequence: event.sequence, source: event.source, excerpt: event.text }}/>
    </Modal>}
  </>
}
