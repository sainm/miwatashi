import { useEffect, useId, useRef, useState } from 'react'
import { ClipboardList, Download } from 'lucide-react'
import { searchExternalKnowledge, traceExternalKnowledge } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { ExternalKnowledgeSearch } from '../../api/schemas'
import { Badge, Button, Field, Notice } from '../../ui/components'
import { gapLabels, gapReportMarkdown, inSnapshot, makeGapReport, searchLabels } from './knowledge-gap-model'
import type { GapReport, GapScope } from './knowledge-gap-model'

const tones = { supported: 'green', not_found: 'neutral', unavailable: 'gold', conflicting: 'red' }
const sourceLabels = ['画面資料のソース ID', 'Java 資料のソース ID', 'DB 定義のソース ID']

export function KnowledgeGapPanel({ scope, initialQuery = '', suggestions = [] }: {
  scope: GapScope; initialQuery?: string; suggestions?: ExternalKnowledgeSearch['hits'];
}) {
  const title = useId()
  const hints = useId()
  const [query, setQuery] = useState(initialQuery)
  const [sources, setSources] = useState(['', '', ''])
  const [report, setReport] = useState<GapReport>()
  const [pending, setPending] = useState(false)
  const active = useRef<AbortController | null>(null)
  useEffect(() => () => active.current?.abort(), [])
  const term = query.trim()
  const ids = sources.map(value => value.trim())
  const repeated = ids.every(Boolean) && new Set(ids).size !== ids.length
  const ready = !!term && ids.every(Boolean) && !repeated
  const confirmed = report?.rows.filter(row => row.status === 'supported').length ?? 0

  function reset() {
    active.current?.abort()
    active.current = null
    setPending(false)
    setReport(undefined)
  }

  async function check() {
    if (!ready || pending || active.current) return
    const controller = new AbortController()
    active.current = controller
    setPending(true)
    setReport(undefined)
    const signal = controller.signal
    const { projectId, connectionId, snapshotId } = scope
    const found = searchExternalKnowledge(projectId, connectionId, snapshotId, term, signal)
      .then(value => inSnapshot(scope, value) ? value : { error: '指定した Snapshot と検索応答が一致しません。' })
      .catch(cause => ({ error: describeApiError(cause) }))
    const linkChecks = ids.slice(0, -1).map(async (from, index) => {
      const pair = { from, to: ids[index + 1] }
      try {
        const result = await traceExternalKnowledge(projectId, connectionId, snapshotId,
          { sourceId: from, direction: 'outgoing', depth: 1 }, signal)
        return { pair, trace: inSnapshot(scope, result) && result.sourceId === from && result.direction === 'outgoing' && result.depth === 1
          ? result : { error: '指定した Snapshot、起点または探索範囲と応答が一致しません。' } }
      } catch (cause) {
        return { pair, trace: { error: describeApiError(cause) } }
      }
    })
    const [searchResult, links] = await Promise.all([found, Promise.all(linkChecks)])
    if (signal.aborted) return
    active.current = null
    setReport(makeGapReport(scope, term, searchResult, links))
    setPending(false)
  }

  function download() {
    if (!report) return
    const url = URL.createObjectURL(new Blob([gapReportMarkdown(report)], { type: 'text/markdown;charset=utf-8' }))
    const link = document.createElement('a')
    link.href = url
    link.download = `miwatashi-knowledge-gaps-${report.snapshotId}.md`
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  return <section aria-labelledby={title}>
    <h3 id={title}>ナレッジの不足チェック</h3>
    <p>固定 Snapshot で、画面 → Java → DB の各関係に出典があるか個別に確認します。資料 ID は検索結果から選ぶか入力できます。確認結果は正式ナレッジには保存しません。</p>
    <form className="form-rows" onSubmit={event => { event.preventDefault(); void check() }}>
      <Field label="不足チェックの検索語">
        <input value={query} maxLength={500} placeholder="例：入力チェック" onChange={event => { reset(); setQuery(event.target.value) }}/>
      </Field>
      <datalist id={hints}>
        {[...new Map(suggestions.map(hit => [hit.sourceId, hit.title])).entries()]
          .map(([id, label]) => <option key={id} value={id}>{label}</option>)}
      </datalist>
      {sourceLabels.map((label, i) => <Field label={label} key={label}>
        <input maxLength={200} list={hints} value={sources[i]} onChange={event => {
          reset()
          setSources(values => values.map((value, at) => at === i ? event.target.value : value))
        }} />
      </Field>)}
      {repeated && <Notice tone="gold">各資料には異なるソース ID を指定してください。</Notice>}
      <Button type="submit" icon={ClipboardList} disabled={!ready || pending}>{pending ? '確認中…' : '不足を確認'}</Button>
    </form>
    {report && <section aria-label="ナレッジの不足チェック結果" aria-live="polite">
      <p>固定版：{report.snapshotKey} ／ 根拠付きの関係 {confirmed} / {report.rows.length}</p>
      <p>資料検索：{searchLabels[report.search.state]}{report.search.hitCount !== null && ` (${report.search.hitCount} 件)`}
        {report.search.reason && ` ／ ${report.search.reason}`}</p>
      <div className="table-scroll"><table className="data-table mini">
        <thead><tr><th>期待する関係</th><th>判定</th><th>確認内容・出典</th><th>次に見るもの</th></tr></thead>
        <tbody>{report.rows.map(row => <tr key={JSON.stringify([row.from, row.to])}>
          <td>{row.from} → {row.to}</td><td><Badge tone={tones[row.status]}>{gapLabels[row.status]}</Badge></td>
          <td>{row.reasons.map((reason, index) => <p key={index}>{reason}</p>)}
            {row.quotes.map((quote, index) => <details key={index}>
              <summary>{quote.sourceId} ／ {quote.locator}</summary><p>{quote.excerpt}</p>
            </details>)}</td>
          <td>{row.next}</td>
        </tr>)}</tbody>
      </table></div>
      <p className="muted">この版・この関係のみの確認です。知識全体の網羅率や業務影響の承認を示しません。</p>
      <Button icon={Download} onClick={download}>不足リストを Markdown で保存</Button>
    </section>}
  </section>
}
