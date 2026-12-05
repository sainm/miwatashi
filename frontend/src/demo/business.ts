import type { Run } from '../domain/model'
import type { BusinessDomain, ProcessAssessment } from '../domain/business'

const domains: BusinessDomain[] = [
  {
    id: 'customer', projectId: 'cis', name: '顧客情報管理', summary: '顧客情報を入力し、確認・登録する業務領域。',
    processes: [
      { id: 'entry', name: '顧客情報の入力', stage: '受付入力', actor: '窓口担当', sourceIds: ['screen', 'design', 'check'], expected: '入力エラー時の案内と再入力の流れを確認する。' },
      { id: 'confirm', name: '入力結果の確認', stage: '登録前確認', actor: '窓口担当', sourceIds: ['action', 'design'], expected: '確認画面へ進める条件と差し戻し条件を確認する。' },
      { id: 'record', name: '顧客情報の参照・登録', stage: '確認後処理', actor: '顧客情報担当', sourceIds: ['blogic', 'datafunc', 'dbaccess', 'db'], expected: '参照・登録の条件および照合の変化を確認する。' },
    ],
  },
  {
    id: 'shared-rules', projectId: 'cis', name: '共通業務基盤', summary: '複数の画面・業務で用いる入力規則を扱う領域。',
    processes: [
      { id: 'validation', name: '共通入力規則の適用', stage: '入力検証', actor: '共通部品担当', sourceIds: ['design', 'check', 'shared'], expected: '利用画面に同じ規則が適用されるかを確認する。' },
      { id: 'followup', name: '利用先への変更連絡', stage: '運用引き継ぎ', actor: '業務運用担当', sourceIds: [], expected: '関係業務、連絡先、適用開始時期を業務側で確認する。' },
    ],
  },
  {
    id: 'sync', projectId: 'crm', name: '顧客データ連携', summary: '夜間同期、再送と復旧時の連携処理を扱う領域。',
    processes: [
      { id: 'transfer', name: '夜間同期の実行', stage: 'データ同期', actor: 'バッチ運用担当', sourceIds: ['job', 'checkpoint'], expected: '同期の対象と再実行の単位を確認する。' },
      { id: 'recover', name: '障害後の同期再開', stage: '復旧・再送', actor: '運用責任者', sourceIds: ['recovery', 'job', 'checkpoint'], expected: '停止時刻と最終チェックポイントを確認する。' },
      { id: 'handover', name: '外部連携先との再送調整', stage: '業務連絡', actor: '連携窓口', sourceIds: [], expected: '先方の受信状態と再送可否を確認する。' },
    ],
  },
]

export const businessDomains = (projectId: string) => domains.filter(item => item.projectId === projectId)

export function businessScope(projectId: string, scenario: Run['scenario'], selectedId?: string): ProcessAssessment[] {
  const selected = businessDomains(projectId).find(item => item.id === selectedId)
  const matched = selected ? [selected]
    : projectId === 'cis' && scenario === 'check' ? businessDomains(projectId)
      : projectId === 'crm' && scenario === 'recovery' ? businessDomains(projectId) : []
  return matched.flatMap(item => item.processes.map(process => ({
    domainId: item.id, processId: process.id, impact: '未確認', statement: process.expected,
    unknown: process.sourceIds.length ? '' : 'この業務工程にひも付く資料がまだありません。', evidenceIds: [],
  })))
}

export function businessAssessments(run: Run): ProcessAssessment[] {
  if (run.businessImpact) return run.businessImpact
  const rows = businessScope(run.context.projectId, run.scenario)
  if (run.id !== 'INV-0102' || run.context.projectId !== 'cis') return rows
  return rows.map(row => {
    if (row.processId === 'entry') return {
      ...row, impact: '影響あり', statement: '入力条件の変更で、窓口担当へのエラー案内と再入力条件が変わる。',
      unknown: '実運用の案内文と周知対象は未確認。', evidenceIds: ['screen', 'design'],
    }
    if (row.processId === 'validation') return {
      ...row, impact: '可能性あり', statement: '共通入力規則の変更は、別の業務で同じ検証部品を使う工程にも及ぶ可能性がある。',
      unknown: '共通部品を利用する全業務と適用条件は未確認。', evidenceIds: ['design', 'check'],
    }
    return row
  })
}

