import { useEffect, useRef, useState } from 'react'
import { listKnowledgeSnapshots, searchExternalKnowledge } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { RunExternalEvidence } from '../../api/schemas'
import { Badge, Button, Field, Notice } from '../../ui/components'
import { assessSavedQuote, compareSearchHits, normalizeComparisonSide } from './snapshot-comparison-model'
import type { ComparisonSide, SnapshotPin } from './snapshot-comparison-model'

type StoredSearch = {
  executionId: number;
  snapshotId: number;
  snapshotKey: string;
  state: 'matched' | 'partial' | 'no_match' | 'source_unavailable';
  hitCount: number | null;
  pinnedCount: number;
}

type Props = {
  projectId: string; runId: number; connectionId?: number; baselineId?: number; objective: string;
  evidence?: RunExternalEvidence[]; evidenceError?: string; storedSearch?: StoredSearch;
}
type Comparison = { query: string; before: SnapshotPin; after: SnapshotPin; left: ComparisonSide; right: ComparisonSide }

const rowLabels = {
  same: '抜粋が一致', changed: '抜粋が変化', only_before: '基準版の検索結果のみ',
  only_after: '比較版の検索結果のみ', conflict: '同一出典の抜粋が不一致', unavailable: '片方の取得不可・差分未確認',
}
const quoteLabels = {
  same: '保存済みの抜粋と一致', changed: '同じ出典位置で抜粋が異なる・要再確認',
  not_returned: 'この検索では再取得できず・要再確認', unavailable: '取得不可・未確認',
  unverified: '出典未検証・照合対象外', conflict: '同一出典の抜粋が不一致・要再確認',
}

function sideStatus(side: ComparisonSide) {
  if (side.state === 'unavailable') return `取得不可：${side.reason}`
  if (side.state === 'no_match') return '検索成功・0 件'
  if (side.state === 'partial') return `一部取得・${side.hits.length} 件／未確認 ${side.gaps.length} 件`
  return `検索成功・${side.hits.length} 件`
}

function savedStatus(stored: StoredSearch) {
  if (stored.state === 'source_unavailable') return '取得不可'
  if (stored.state === 'partial') return `一部取得・${stored.hitCount ?? '—'} 件`
  return `検索成功・${stored.hitCount ?? '—'} 件`
}

function Result({ comparison, evidence, evidenceError }: {
  comparison: Comparison; evidence?: RunExternalEvidence[]; evidenceError?: string;
}) {
  const { before, after, left, right } = comparison
  const rows = compareSearchHits(left, right)
  const quoteCell = (item: RunExternalEvidence, side: ComparisonSide, pin: SnapshotPin) => {
    const status = assessSavedQuote(item, side)
    return <td>{quoteLabels[status]}{status === 'same' && item.snapshotId !== pin.id && <small className="block">今回の検索結果との一致。保存された引用は元の版のままです。</small>}</td>
  }
  return <section className="side-stack" aria-label="Snapshot の比較結果">
    <p>共通検索語：{comparison.query}</p>
    <ul>
      <li>基準版：{before.snapshotKey} ／ #{before.id} ／ {sideStatus(left)}</li>
      <li>比較版：{after.snapshotKey} ／ #{after.id} ／ {sideStatus(right)}</li>
    </ul>
    {(left.state === 'unavailable' || right.state === 'unavailable') && <Notice>取得できない版があるため、検索結果の差分は確定できません。取得できた版のみ表示します。</Notice>}
    <p className="muted">各版の検索結果は最大 20 件です。検索に出なかった資料は削除や不存在を意味しません。出典位置の移動は追跡しません。</p>
    {!!rows.length && <div className="table-scroll"><table className="data-table mini" aria-label="2 版の検索結果の差分">
      <thead><tr><th>資料 ID・出典位置</th><th>基準版の抜粋</th><th>比較版の抜粋</th><th>照合結果</th></tr></thead>
      <tbody>{rows.map(row => <tr key={JSON.stringify([row.sourceId, row.locator])}>
        <th scope="row">{row.sourceId}<small className="block">{row.locator}</small></th>
        <td>{row.before.length ? row.before.map(hit => <p key={hit.excerpt}>{hit.excerpt}</p>) : left.state === 'unavailable' ? '取得不可' : left.state === 'partial' ? '一部取得・未確認' : '検索結果なし'}</td>
        <td>{row.after.length ? row.after.map(hit => <p key={hit.excerpt}>{hit.excerpt}</p>) : right.state === 'unavailable' ? '取得不可' : right.state === 'partial' ? '一部取得・未確認' : '検索結果なし'}</td>
        <td>{rowLabels[row.state]}</td>
      </tr>)}</tbody>
    </table></div>}
    <h4>元の Run に保存された外部引用との照合</h4>
    {evidenceError ? <Notice tone="red">保存済みの外部引用を取得できませんでした：{evidenceError}</Notice>
      : !evidence ? <p role="status">保存済みの外部引用を読み込んでいます…</p>
        : !evidence.length ? <p className="muted">保存済みの外部引用はありません。</p>
          : <div className="table-scroll"><table className="data-table mini" aria-label="保存済み引用の照合">
            <thead><tr><th>元の引用（保存版）</th><th>基準版の検索結果</th><th>比較版の検索結果</th></tr></thead>
            <tbody>{evidence.map(item => <tr key={item.id}>
              <th scope="row">{item.locator} ／ {item.snapshotKey} #{item.snapshotId}<small className="block">{item.excerpt}</small></th>
              {quoteCell(item, left, before)}
              {quoteCell(item, right, after)}
            </tr>)}</tbody>
          </table></div>}
  </section>
}

export function SnapshotComparison({ projectId, runId, connectionId, baselineId, objective, evidence, evidenceError, storedSearch }: Props) {
  const [open, setOpen] = useState(false)
  const [snapshots, setSnapshots] = useState<Awaited<ReturnType<typeof listKnowledgeSnapshots>>>()
  const [listError, setListError] = useState('')
  const [pickedBefore, setPickedBefore] = useState<number>()
  const [afterId, setAfterId] = useState(0)
  const [query, setQuery] = useState(() => Array.from(objective.trim()).slice(0, 500).join(''))
  const [result, setResult] = useState<Comparison>()
  const [searching, setSearching] = useState(false)
  const pending = useRef<AbortController | null>(null)
  useEffect(() => {
    if (!open || !connectionId) return
    const controller = new AbortController()
    setSnapshots(undefined)
    setListError('')
    listKnowledgeSnapshots(projectId, connectionId, controller.signal)
      .then(data => { if (!controller.signal.aborted) setSnapshots(data) })
      .catch(cause => { if (!controller.signal.aborted) setListError(describeApiError(cause)) })
    return () => { controller.abort(); pending.current?.abort() }
  }, [open, projectId, connectionId])

  function invalidate() {
    pending.current?.abort()
    pending.current = null
    setSearching(false)
    setResult(undefined)
  }

  const defaultBeforeId = baselineId ?? evidence?.[0]?.snapshotId
  const before = snapshots?.find(item => item.id === (pickedBefore ?? defaultBeforeId))
  const after = snapshots?.find(item => item.id === afterId)
  const term = query.trim()
  async function compare() {
    if (!connectionId || !before || !after || before.id === after.id || !term || pending.current) return
    setResult(undefined)
    setSearching(true)
    const controller = new AbortController()
    pending.current = controller
    const read = async (pin: SnapshotPin): Promise<ComparisonSide> => {
      try {
        return normalizeComparisonSide(pin, await searchExternalKnowledge(projectId, connectionId, pin.id, term, controller.signal))
      } catch (cause) {
        return { state: 'unavailable', reason: describeApiError(cause) }
      }
    }
    try {
      const left = await read(before)
      if (controller.signal.aborted) return
      const right = await read(after)
      if (!controller.signal.aborted) setResult({ query: term, before, after, left, right })
    } finally {
      if (pending.current === controller) {
        pending.current = null
        setSearching(false)
      }
    }
  }

  return <section aria-label="Run の Snapshot 比較" className="side-stack">
    <h3>Run の Snapshot 比較 <Badge>読み取り専用</Badge></h3>
    <p className="muted">Run {runId} の外部根拠を別の固定版と照合します。エンジンは再実行せず、所見と保存済み引用は変更しません。</p>
    {storedSearch && <p>元の実行 #{storedSearch.executionId} の検索記録：{storedSearch.snapshotKey} ／ #{storedSearch.snapshotId} ／ {savedStatus(storedSearch)} ／ 保存対象 {storedSearch.pinnedCount} 件</p>}
    {!connectionId ? <Notice>外部ナレッジ接続がこの Run に固定されていないため、比較できません。</Notice>
      : !open ? <Button onClick={() => setOpen(true)}>Snapshot 比較を開く</Button>
        : listError ? <><Notice tone="red">比較対象の版を取得できませんでした：{listError}</Notice><Button onClick={() => setOpen(false)}>閉じる</Button></>
          : !snapshots ? <p role="status">比較対象の版を読み込んでいます…</p>
            : snapshots.length < 2 ? <><Notice>比較に必要な固定版が 2 件そろっていません。</Notice><Button onClick={() => setOpen(false)}>閉じる</Button></>
              : <>
                <form className="form-rows" onSubmit={event => { event.preventDefault(); void compare() }}>
                  <Field label="基準 Snapshot"><select value={before?.id ?? ''} onChange={event => { invalidate(); setPickedBefore(Number(event.target.value)) }}>
                    <option value="">基準版を選択</option>
                    {snapshots.map(item => <option key={item.id} value={item.id}>{item.snapshotKey} ／ #{item.id}</option>)}
                  </select></Field>
                  <Field label="比較 Snapshot"><select value={afterId || ''} onChange={event => { invalidate(); setAfterId(Number(event.target.value)) }}>
                    <option value="">比較版を選択</option>
                    {snapshots.filter(item => item.id !== before?.id || item.id === afterId).map(item => <option key={item.id} value={item.id}>{item.snapshotKey} ／ #{item.id}</option>)}
                  </select></Field>
                  <Field label="2 版で共通の検索語" hint="比較を実行すると、この検索語だけを Run に固定された外部接続に送信します。">
                    <input value={query} maxLength={500} onChange={event => { invalidate(); setQuery(event.target.value) }}/>
                  </Field>
                  {before && before.id === afterId && <Notice>異なる 2 版を選んでください。</Notice>}
                  <Button type="submit" disabled={!before || !after || before.id === after.id || !term || searching}>{searching ? '比較中…' : '固定した 2 版を比較'}</Button>
                  <Button onClick={() => { invalidate(); setOpen(false) }}>閉じる</Button>
                </form>
                {result && <Result comparison={result} evidence={evidence} evidenceError={evidenceError}/>}
              </>}
  </section>
}
