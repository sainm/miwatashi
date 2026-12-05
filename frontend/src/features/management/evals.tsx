import { useState } from 'react'
import { ClipboardCheck, Database, FlaskConical, Layers3, Play } from 'lucide-react'
import { conversation, makeRun, validate } from '../../demo/adapters'
import { snapshotLabel } from '../../domain/model'
import type { Engine, projectContext } from '../../domain/model'
import { useStore } from '../../app/store'
import { Badge, Button, Field, LinkButton, Notice, PageHeader, Panel } from '../../ui/components'

const evalCases = [
  { id: 'check', title: '入力チェック変更', question: '画面の入力チェックの変更影響を調査', expect: '対象画面の候補、設計書の位置、共通部品の未確認', caseKind: 'check', validFor: 'cis' },
  { id: 'diff', title: '設計書の差分', question: '設計書の差分から影響を調査', expect: '比較版の指定を求める、候補保留', caseKind: 'diff', validFor: '' },
  { id: 'recovery', title: '停電後の復旧', question: '停電後の復旧条件を調査', expect: '停止時刻、未完了処理、再送条件の確認', caseKind: 'recovery', validFor: '' },
  { id: 'answer', title: '通常の質問', question: 'ナレッジのスナップショットとは何ですか', expect: 'チャットで応答', caseKind: 'answer', validFor: '' }
]
type Case = typeof evalCases[number]
function evaluate(testCase: Case, engine: Engine, versionId: string, context: ReturnType<typeof projectContext>) {
  const config = engine.versions.find(item => item.id === versionId)?.config
  if (!config) return ['比較対象の構成がありません。']
  const failures = validate.engine(config)
  const kind = conversation.classify(testCase.question)
  if (kind !== testCase.caseKind) failures.push('チャットの分類が期待値と異なります。')
  if (kind === 'answer') return failures
  const run = makeRun(1, { ...context, engineVersion: versionId, refs: config.refs }, testCase.question)
  if (run.tasks.length > config.steps) failures.push('計画タスク数が構成の上限を超えています。')
  if (kind === 'check' && (!run.evidence.find(item => item.id === 'design' && item.locator) || !run.candidates.find(item => item.sourceId === 'shared' && item.impact === '未確認'))) failures.push('設計書の位置または共通部品の未確認判定がありません。')
  if (kind === 'diff' && (run.candidates.length > 0 || !run.tasks.some(item => item.title.includes('差分')))) failures.push('差分の確認タスクまたは保留判定がありません。')
  if (kind === 'recovery' && !['停止時刻', '未完了処理', '再送条件'].every(term => run.tasks.some(item => item.title.includes(term)))) failures.push('復旧時の必須タスクが不足しています。')
  return failures
}
export function Evals() {
  const { engine, project, context } = useStore()
  const cases = evalCases.filter(item => !item.validFor || item.validFor === project.id)
  const [base, setBase] = useState('')
  const [compare, setCompare] = useState('')
  const [result, setResult] = useState<{ projectId: string; engineId: string; snapshotId: string; older: string; newer: string; rows: { test: Case; oldResult: string[]; newResult: string[] }[] }>()
  const a = engine.versions.some(version => version.id === base) ? base : engine.versions[0].id
  const b = engine.versions.some(version => version.id === compare) ? compare : engine.active
  const current = result?.projectId === project.id && result.engineId === engine.id && result.snapshotId === context.snapshotId ? result : undefined
  return <>
    <PageHeader title="調査品質評価" description="標準ケースを同一ナレッジで評価し、エンジン版の違いを確認します。" actions={<Button tone="primary" icon={Play} onClick={() => setResult({
      projectId: project.id, engineId: engine.id, snapshotId: context.snapshotId, older: a, newer: b,
      rows: cases.map(test => ({ test, oldResult: evaluate(test, engine, a, context), newResult: evaluate(test, engine, b, context) }))
    })}>評価を実行（デモ）</Button>}/>
    <div className="context-strip"><span><Layers3 size={16}/>{engine.name}</span><span><Database size={16}/>{snapshotLabel(project, context.snapshotId)}</span><Badge tone="gold">サンプル評価</Badge></div>
    <div className="page-grid management-layout">
      <Panel title={current ? 'ケース別の結果' : '標準ケース'} icon={ClipboardCheck}>
        <div className="table-scroll"><table className="data-table"><thead><tr><th>標準ケース</th><th>期待する振る舞い</th><th>{current?.older ?? '基準版'}</th><th>{current?.newer ?? '比較版'}</th></tr></thead><tbody>{cases.map(test => {
          const row = current?.rows.find(item => item.test.id === test.id)
          return <tr key={test.id}><td><strong>{test.title}</strong></td><td>{test.expect}</td>{[row?.oldResult, row?.newResult].map((outcome, index) => <td key={index}>{outcome ? <><Badge tone={outcome.length ? 'gold' : 'green'}>{outcome.length ? '要確認' : '合格'}</Badge>{outcome.map(reason => <small className="block" key={reason}>{reason}</small>)}</> : '—'}</td>)}</tr>
        })}</tbody></table></div>
      </Panel>
      <aside className="side-stack"><Panel title="評価の条件" icon={FlaskConical}><div className="form-rows"><Field label="基準版"><select value={a} onChange={event => { setBase(event.target.value); setResult(undefined) }}>{engine.versions.map(item => <option key={item.id}>{item.id}</option>)}</select></Field><Field label="比較版"><select value={b} onChange={event => { setCompare(event.target.value); setResult(undefined) }}>{engine.versions.map(item => <option key={item.id}>{item.id}</option>)}</select></Field><Notice>ローカルの固定ケースで照合します。実データの精度・網羅率の測定は未実施です。</Notice><LinkButton to="/engines" icon={Layers3}>エンジン設計を開く</LinkButton></div></Panel></aside>
    </div>
  </>
}
