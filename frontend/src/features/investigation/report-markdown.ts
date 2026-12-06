import type { RunArchive, RunReport } from '../../api/schemas'
import { executionResultLabels, executionStatusLabels, impactLabels, reviewStateLabels } from '../../app/strings'
import { evidenceLabel } from './evidence-label'
import { candidateLabel } from './workflow-product'

const escape = (value: string) => value.replace(/([\\`*_{}\[\]()#+.!|<>-])/g, '\\$1')
const inline = (value: string) => escape(value.replace(/[\r\n]+/g, ' '))
const quote = (value: string) => value.split(/\r?\n/).map(line => '> ' + escape(line))

export function reportExecutionLabel(report: RunReport): string {
  const execution = report.execution
  if (!execution) return '対象実行を記録していない旧版'
  const state = execution.resultKind ? executionResultLabels[execution.resultKind] : executionStatusLabels[execution.status]
  return `実行 #${execution.id} ／ ${state}`
}

export function runReportMarkdown(report: RunReport, archive?: RunArchive): string {
  const lines = [`# 調査 Run ${report.runId}`, '', reportExecutionLabel(report), '']
  if (archive) lines.push(`固定アーカイブ #${archive.id} ／ 版 ${archive.revision} ／ SHA-256: ${archive.contentHash}`, '')
  if (report.generatedAt) lines.push(`作成日時：${report.generatedAt}`, '')
  const execution = report.execution
  if (execution) {
    lines.push(`- Engine 版：${execution.engineReleaseId ?? 'なし'} ／ プロファイル版：${execution.profileVersionId ?? 'なし'}`,
      `- 実行先：${inline(execution.adapter)} ／ ${inline(execution.adapterVersion)}`,
      `- ローカル資料版：${execution.sourceIds.map(id => '#' + id).join('、') || 'なし'} ／ 指定 Snapshot：${execution.externalSnapshotId ?? 'なし'}`)
    if (execution.failureCode) lines.push(`- 失敗理由：${inline(execution.failureCode)}`)
    for (const scope of execution.details?.examinedScopes ?? []) lines.push(`- 実際に確認した範囲：${inline(scope)}`)
    for (const question of execution.details?.openQuestions ?? []) lines.push(`- 未確認：${inline(question)}`)
    lines.push('')
  }
  lines.push(...quote(report.objective), '')
  if (report.outcomeOnly) lines.push('対象実行の結果のみ。影響の有無は確定しておらず、知識登録審査には使用できません。', '')
  const evidence = new Map(report.evidence?.map(item => [item.sequence, item]))
  for (const finding of report.findings) {
    lines.push(`## ${inline(finding.target.label)}`, '', impactLabels[finding.impactState] + ' / ' + reviewStateLabels[finding.reviewState],
      '', ...quote(finding.rationale), '')
    for (const sequence of finding.evidenceSequences) {
      const item = evidence.get(sequence)
      const addedAfterScope = item?.source && execution && !execution.sourceIds.includes(item.source.id)
      lines.push(`- ${item ? inline(evidenceLabel(item)) : `根拠 #${sequence}（この版に本文なし）`}${addedAfterScope ? '（追加根拠・実行入力外）' : ''}`, '')
      if (item?.text != null) lines.push(...quote(item.text), '')
    }
    for (const question of finding.openQuestions) lines.push(`- 未確認: ${inline(question)}`)
    lines.push('')
  }
  if (report.candidates.length) lines.push('## 影響候補（確認用）', '', '以下は Run 全体の作業記録で、対象実行の確定所見ではありません。', '')
  for (const item of report.candidates) {
    lines.push(`- #${item.id} ${inline(candidateLabel(item))}：${impactLabels[item.impactState]}`, '', ...quote(item.rationale), '')
  }
  if (report.assessments.length) lines.push('## 工程評価（確認用）', '', '以下は Run 全体の作業記録で、対象実行の確定所見ではありません。', '')
  for (const item of report.assessments) {
    lines.push(`### ${inline(item.processKey)}`, '', impactLabels[item.state],
      ...(item.candidateId ? [`関連候補 #${item.candidateId}`] : []), '', ...quote(item.note), '')
  }
  if (report.externalEvidence.length) lines.push('## 対象実行に固定した外部ナレッジ', '')
  for (const item of report.externalEvidence) {
    lines.push(`### Snapshot #${item.snapshotId} ／ ${inline(item.snapshotKey)}`, '',
      `- ${item.verifiedSourceId ? '接続先で再確認済み：' + inline(item.verifiedSourceId) : '手動引用（未検証）'}`,
      `- 位置：${inline(item.locator)}`, `- SHA-256：${item.contentHash}`, '', ...quote(item.excerpt), '')
  }
  return lines.join('\n')
}
