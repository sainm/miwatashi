import { useEffect, useRef, useState } from 'react'
import { Database, Search } from 'lucide-react'
import { listKnowledgeConnections, listKnowledgeSnapshots, searchExternalKnowledge } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { ExternalKnowledgeSearch } from '../../api/schemas'
import { ExternalGraph } from './external-graph'
import { Badge, Button, Empty, Field, Notice, Panel } from '../../ui/components'

type Connections = Awaited<ReturnType<typeof listKnowledgeConnections>>
type Snapshots = Awaited<ReturnType<typeof listKnowledgeSnapshots>>

const unavailable: Record<string, string> = {
  mcp_unconfigured: 'この接続の MCP アダプターが設定されていません。',
  mcp_unavailable: '接続先から検索結果を取得できませんでした。',
  mcp_timeout: '検索が制限時間内に完了しませんでした。',
  mcp_invalid_response: '応答形式または応答のスナップショットを確認できませんでした。',
  mcp_busy: '接続先が混み合っています。少し待ってから再検索してください。',
}

export function ExternalKnowledge({ projectId }: { projectId: string }) {
  const [connections, setConnections] = useState<Connections | null>(null)
  const [connectionId, setConnectionId] = useState(0)
  const [error, setError] = useState('')
  useEffect(() => {
    const controller = new AbortController()
    listKnowledgeConnections(projectId, controller.signal)
      .then(data => { if (!controller.signal.aborted) setConnections(data.filter(item => item.kind === 'external_kb')) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId])
  return <Panel title="外部ナレッジ検索" icon={Database} action={<Badge tone="blue">読み取り専用</Badge>}>
    <div className="panel-body">
      {error ? <Notice tone="red">{error}</Notice>
        : connections === null ? <p role="status">接続を読み込んでいます…</p>
        : !connections.length ? <Empty title="外部ナレッジ接続が登録されていません"/>
        : <Field label="ナレッジ接続"><select value={connectionId || ''} onChange={event => setConnectionId(Number(event.target.value))}>
            <option value="">接続を選択</option>
            {connections.map(item => <option value={item.id} key={item.id}>{item.displayName}</option>)}
          </select></Field>}
      {!!connectionId && <SnapshotSearch key={connectionId} projectId={projectId} connectionId={connectionId}/>}
    </div>
  </Panel>
}

function SnapshotSearch({ projectId, connectionId }: { projectId: string; connectionId: number }) {
  const [snapshots, setSnapshots] = useState<Snapshots | null>(null)
  const [snapshotId, setSnapshotId] = useState(0)
  const [query, setQuery] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [searchError, setSearchError] = useState('')
  const [result, setResult] = useState<{ query: string; response: ExternalKnowledgeSearch }>()
  const inFlight = useRef<AbortController | null>(null)
  useEffect(() => {
    const controller = new AbortController()
    listKnowledgeSnapshots(projectId, connectionId, controller.signal)
      .then(data => { if (!controller.signal.aborted) setSnapshots(data) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => { controller.abort(); inFlight.current?.abort() }
  }, [projectId, connectionId])

  function resetResult() {
    inFlight.current?.abort()
    setResult(undefined)
    setSearchError('')
    setLoading(false)
  }

  async function search() {
    const term = query.trim()
    const selected = snapshots?.find(item => item.id === snapshotId)
    if (!term || !selected || loading) return
    resetResult()
    const controller = new AbortController()
    inFlight.current = controller
    setLoading(true)
    try {
      const response = await searchExternalKnowledge(projectId, connectionId, selected.id, term, controller.signal)
      if (!controller.signal.aborted) {
        if (response.snapshotId !== selected.id || response.snapshotKey !== selected.snapshotKey) {
          setSearchError('選択したスナップショットと応答が一致しません。')
        } else setResult({ query: term, response })
      }
    } catch (cause) {
      if (!controller.signal.aborted) setSearchError(describeApiError(cause))
    } finally {
      if (!controller.signal.aborted) setLoading(false)
    }
  }

  if (error) return <Notice tone="red">{error}</Notice>
  if (snapshots === null) return <p role="status">スナップショットを読み込んでいます…</p>
  if (!snapshots.length) return <Empty title="この接続には登録済みのスナップショットがありません"/>
  return <>
    <form className="form-rows" onSubmit={event => { event.preventDefault(); void search() }}>
      <Field label="検索対象のスナップショット"><select value={snapshotId || ''} onChange={event => { resetResult(); setSnapshotId(Number(event.target.value)) }}>
        <option value="">対象版を選択</option>
        {snapshots.map(item => <option key={item.id} value={item.id}>{item.snapshotKey}</option>)}
      </select></Field>
      <Field label="外部ナレッジの検索語"><input value={query} maxLength={500} onChange={event => { resetResult(); setQuery(event.target.value) }}/></Field>
      <Button type="submit" icon={Search} disabled={!snapshotId || !query.trim() || loading}>{loading ? '検索中…' : '外部ナレッジを検索'}</Button>
    </form>
    {searchError && <Notice tone="red">{searchError}</Notice>}
    {result && <section aria-label="外部ナレッジの検索結果">
      <p>検索対象：{result.response.snapshotKey} ／ 検索語：{result.query}</p>
      {result.response.state === 'source_unavailable'
        ? <Notice tone="red">取得不可：{unavailable[result.response.unavailableReason ?? ''] ?? '接続先の結果を確認できませんでした。'}</Notice>
        : result.response.state === 'no_match'
          ? <Notice>検索は完了しましたが、選択した版では 0 件でした。</Notice>
          : <div className="table-scroll"><table className="data-table mini">
            <thead><tr><th>資料</th><th>出典位置</th><th>抜粋</th></tr></thead>
            <tbody>{result.response.hits.map((hit, index) => <tr key={`${hit.sourceId}:${hit.locator}:${index}`}><td>{hit.title}<small className="block">{hit.sourceId}</small></td><td>{hit.locator}</td><td>{hit.excerpt}</td></tr>)}</tbody>
          </table></div>}
      {result.response.state === 'matched' && <ExternalGraph
        projectId={projectId} connectionId={connectionId} snapshotId={result.response.snapshotId}
        snapshotKey={result.response.snapshotKey} sources={result.response.hits}/>}
    </section>}
  </>
}
