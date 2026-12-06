import type { RunArchive, RunReport } from '../../api/schemas'
import { formatDateTime, impactLabels } from '../../app/strings'
import { Button, download, Notice } from '../../ui/components'
import { evidenceLabel } from '../investigation/evidence-label'

export function missingArchiveEvidence(report: RunReport): boolean {
  const saved = new Set(report.evidence?.filter(item => item.kind === 'run.evidence_added' && item.text).map(item => item.sequence))
  return report.findings.some(item => item.evidenceSequences.some(sequence => !saved.has(sequence)))
}

export function ArchivePreview({ archive, report }: { archive: RunArchive; report: RunReport }) {
  const evidence = new Map(report.evidence?.map(item => [item.sequence, item]))
  function exportArchive() {
    // Export exactly the stored report, never a live Run or a reloaded source.
    download(`miwatashi-run-${archive.runId}-archive-${archive.id}-v${archive.revision}.json`,
      JSON.stringify(archive, null, 2) + '\n', 'application/json;charset=utf-8')
  }
  return <section aria-label="固定版の報告" className="side-stack">
    <div>
      <h3>固定版の報告</h3>
      <p>Run {archive.runId} ／ アーカイブ {archive.id} ／ revision {archive.revision}</p>
      <p>{formatDateTime(archive.archivedAt)} ／ {archive.archivedBy ?? '—'}</p>
      <p className="note-block archive-hash">SHA-256: {archive.contentHash}</p>
      <Button onClick={exportArchive}>固定版 JSON を保存</Button>
    </div>
    {missingArchiveEvidence(report) && <Notice tone="gold">この版には参照した根拠の本文がすべて保存されていません。この版は承認せず、差し戻して新しい版を提出してください。</Notice>}
    <div>
      <h4>調査の問い</h4>
      <p className="note-block">{report.objective}</p>
    </div>
    <div>
      <h4>確認済みの所見</h4>
      {report.findings.map(item => <article key={item.id}>
        <h5>{item.target.label} ／ {impactLabels[item.impactState]}</h5>
        <p className="note-block">{item.rationale}</p>
        {item.openQuestions.length > 0 && <ul>{item.openQuestions.map((question, index) => <li key={index}>未確認：{question}</li>)}</ul>}
        {item.evidenceSequences.map(sequence => {
          const event = evidence.get(sequence)
          return <div key={sequence}>
            <strong>{event ? evidenceLabel(event) : `根拠 #${sequence}（この版に本文なし）`}</strong>
            {event?.text && <p className="note-block">{event.text}</p>}
          </div>
        })}
      </article>)}
    </div>
    {report.candidates.length > 0 && <div>
      <h4>影響候補（確認用）</h4>
      {report.candidates.map(item => <article key={item.id}>
        <strong>#{item.id} {typeof item.target.label === 'string' ? item.target.label : ''} ／ {impactLabels[item.impactState]}</strong>
        <p className="note-block">{item.rationale}</p>
      </article>)}
    </div>}
    {report.assessments.length > 0 && <div>
      <h4>工程評価（確認用）</h4>
      {report.assessments.map(item => <article key={item.id}>
        <strong>{item.processKey} ／ {impactLabels[item.state]}</strong>
        {item.candidateId && <p>関連候補 #{item.candidateId}</p>}
        <p className="note-block">{item.note}</p>
      </article>)}
    </div>}
    {report.externalEvidence.length > 0 && <div>
      <h4>添付された外部資料（所見との紐付けは上欄）</h4>
      {report.externalEvidence.map(item => <article key={item.id}>
        <strong>{item.snapshotKey} ／ {item.locator}</strong>
        <p>{item.verifiedSourceId ? `接続先で再確認：${item.verifiedSourceId}` : '手動引用（未検証）'}</p>
        <p className="note-block">{item.excerpt}</p>
      </article>)}
    </div>}
  </section>
}
