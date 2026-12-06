import { useEffect, useState } from 'react'
import { History } from 'lucide-react'
import { addRunEvidence, compareLocalSourceVersions, listLocalSourceVersions } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { LocalSource, LocalSourceDiff } from '../../api/schemas'
import { formatDateTime } from '../../app/strings'
import { ChangeReviewChecklist } from './change-review'
import { Button, Field, LinkButton, Notice, Panel } from '../../ui/components'

type Pair = { beforeId: number; afterId: number }
type Response = Awaited<ReturnType<typeof listLocalSourceVersions>>
type Row = LocalSourceDiff['diff']['rows'][number]

export function SourceVersionDiff({ projectId, sources, runId }: {
  projectId: string; sources: LocalSource[]; runId?: number
}) {
  const [name, setName] = useState('')
  const [versions, setVersions] = useState<Response>()
  const [chosen, setChosen] = useState<Pair>({ beforeId: 0, afterId: 0 })
  const [requested, setRequested] = useState<Pair>()
  const [result, setResult] = useState<LocalSourceDiff>()
  const [historyError, setHistoryError] = useState('')
  const [compareError, setCompareError] = useState('')
  const [attachError, setAttachError] = useState('')
  const [loading, setLoading] = useState(false)
  const [comparing, setComparing] = useState(false)
  const [attaching, setAttaching] = useState(false)
  const [attached, setAttached] = useState<string[]>([])
  const anchor = sources.find(source => source.name === name)?.id

  useEffect(() => {
    if (!anchor) return
    const controller = new AbortController()
    setLoading(true)
    setHistoryError('')
    listLocalSourceVersions(projectId, anchor, controller.signal).then(data => {
      if (controller.signal.aborted) return
      setVersions(data)
      const present = (id: number) => data.versions.some(item => item.id === id)
      setChosen(previous => present(previous.beforeId) && present(previous.afterId) ? previous : {
        beforeId: data.versions[1]?.id ?? 0, afterId: data.versions[0]?.id ?? 0,
      })
    }).catch(error => {
      if (!controller.signal.aborted) setHistoryError(describeApiError(error))
    }).finally(() => {
      if (!controller.signal.aborted) setLoading(false)
    })
    return () => controller.abort()
  }, [projectId, anchor])

  useEffect(() => {
    if (!requested) return
    const controller = new AbortController()
    setComparing(true)
    setCompareError('')
    compareLocalSourceVersions(projectId, requested.beforeId, requested.afterId, controller.signal).then(data => {
      if (!controller.signal.aborted) setResult(data)
    }).catch(error => {
      if (!controller.signal.aborted) setCompareError(describeApiError(error))
    }).finally(() => {
      if (!controller.signal.aborted) setComparing(false)
    })
    return () => controller.abort()
  }, [projectId, requested])

  function resetComparison() {
    setRequested(undefined)
    setResult(undefined)
    setComparing(false)
    setCompareError('')
    setAttachError('')
  }

  async function add(row: Row) {
    if (!runId || attaching) return
    setAttaching(true)
    setAttachError('')
    try {
      await addRunEvidence(projectId, runId, { sourceId: row.sourceId, line: row.line })
      setAttached(previous => [...previous, `${runId}:${row.sourceId}:${row.line}`])
    } catch (error) {
      setAttachError(describeApiError(error))
    } finally {
      setAttaching(false)
    }
  }

  const option = (version: LocalSource) => <option key={version.id} value={version.id}>
    版 #{version.id} ／ {formatDateTime(version.importedAt)}
  </option>

  return <>
  <Panel title="ローカル資料の版差分" icon={History}>
    <section aria-label="ローカル資料の版差分" className="form-rows">
      <Field label="比較する資料名"><select value={name} disabled={attaching} onChange={event => {
        resetComparison()
        setName(event.target.value)
        setVersions(undefined)
        setChosen({ beforeId: 0, afterId: 0 })
        setHistoryError('')
        setLoading(false)
      }}>
        <option value="">資料を選択</option>
        {sources.map(source => <option key={source.id} value={source.name}>{source.name}</option>)}
      </select></Field>

      {loading && <p role="status">資料の版を取得中…</p>}
      {historyError && <Notice tone="red">{historyError}</Notice>}
      {versions?.truncated && <Notice tone="gold">最新 100 版を表示しています。</Notice>}
      {versions && versions.versions.length < 2 && <Notice>比較するには同じ名前で異なる内容の資料を取り込んでください。</Notice>}
      {versions && versions.versions.length >= 2 && <>
        <div className="form-line">
          {(['beforeId', 'afterId'] as const).map(key => <Field key={key} label={key === 'beforeId' ? '比較元の版' : '比較先の版'}>
            <select value={chosen[key] || ''} disabled={attaching} onChange={event => {
              resetComparison()
              setChosen(previous => ({ ...previous, [key]: Number(event.target.value) }))
            }}>{versions.versions.map(option)}</select>
          </Field>)}
        </div>
        <Button disabled={loading || comparing || attaching || chosen.beforeId === chosen.afterId || !chosen.beforeId || !chosen.afterId}
          onClick={() => { setResult(undefined); setRequested({ ...chosen }) }}>差分を表示</Button>
      </>}
      {comparing && <p role="status">固定した資料の差分を計算中…</p>}
      {compareError && <Notice tone="red">{compareError}</Notice>}
      {attachError && <Notice tone="red">{attachError}</Notice>}
      {result && <>
        <p><strong>{result.before.name}</strong> ／ 版 #{result.before.id} → 版 #{result.after.id}</p>
        {result.diff.algorithm === 'replacement_block' && <Notice tone="gold">比較範囲が大きいため、一致を推定せず変更範囲を置換ブロックとして表示しています。</Notice>}
        <div role="status">追加 {result.diff.additions} 行 ／ 削除 {result.diff.removals} 行</div>
        {result.diff.omittedRows > 0 && <Notice tone="gold">表示上限により {result.diff.omittedRows} 行を省略しています。</Notice>}
        {!result.diff.rows.length ? <Notice>行単位の差分はありません。</Notice> : <>
          <Notice>根拠に追加するのは画面の要約ではなく、選んだ版の元の行です。{runId ? '' : '下の「根拠を追加する調査」から調査を選択してください。'}</Notice>
          {!!runId && <LinkButton to={`/investigations/${runId}`}>根拠を追加する調査を開く</LinkButton>}
          <div className="table-scroll"><table className="data-table mini" aria-label="版差分の変更行">
            <thead><tr><th>変更</th><th>資料版と行</th><th>原文</th><th>根拠</th></tr></thead>
            <tbody>{result.diff.rows.map(row => {
              const added = attached.includes(`${runId}:${row.sourceId}:${row.line}`)
              return <tr key={`${row.sourceId}:${row.line}`}>
                <td><strong>{row.kind === 'removed' ? '削除' : '追加'}</strong></td>
                <td>版 #{row.sourceId} ／ L{row.line}</td>
                <td><code style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{row.text || '（空行）'}</code>
                  {row.clipped && <small className="block">長い行の先頭を表示しています。</small>}
                </td>
                <td><Button disabled={!runId || added || attaching} onClick={() => void add(row)}>
                  {added ? '追加済み' : '根拠に追加'}
                </Button></td>
              </tr>
            })}</tbody>
          </table></div>
        </>}
      </>}
    </section>
  </Panel>
  {runId && result?.diff.rows.length ? <ChangeReviewChecklist key={`${projectId}:${runId}:${result.before.id}:${result.after.id}`}
    projectId={projectId} runId={runId} result={result}/> : null}
  </>
}
