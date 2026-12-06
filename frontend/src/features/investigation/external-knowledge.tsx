import type { ReactNode } from 'react'
import { useEffect, useRef, useState } from 'react'
import { Database, Search } from 'lucide-react'
import { attachExternalEvidence, listKnowledgeConnections, listKnowledgeSnapshots, searchExternalKnowledge } from '../../api/client'
import type { ExternalEvidenceLookup } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { ExternalKnowledgeSearch, Run } from '../../api/schemas'
import { ExternalGraph } from './external-graph'
import { KnowledgeGapPanel } from './knowledge-gap-panel'
import { Badge, Button, Empty, Field, LinkButton, Notice, Panel } from '../../ui/components'

type Connections = Awaited<ReturnType<typeof listKnowledgeConnections>>
type Snapshots = Awaited<ReturnType<typeof listKnowledgeSnapshots>>

const unavailable: Record<string, string> = {
  mcp_unconfigured: 'この接続の MCP アダプターが設定されていません。',
  mcp_unavailable: '接続先から検索結果を取得できませんでした。',
  mcp_timeout: '検索が制限時間内に完了しませんでした。',
  mcp_invalid_response: '応答形式または応答のスナップショットを確認できませんでした。',
  mcp_busy: '接続先が混み合っています。少し待ってから再検索してください。',
}

type RunSelection = { runs: Run[]; runId: number; onRunChange: (id: number) => void }
export type EvidenceAction = (quote: { sourceId: string; locator: string; excerpt: string }, lookup: ExternalEvidenceLookup) => ReactNode

export function ExternalKnowledge({ projectId, runs, runId, onRunChange }: { projectId: string } & RunSelection) {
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
  return <Panel title="外部ナレッジ検索" icon={Database} action={<Badge tone="blue">接続先は読み取り専用</Badge>}>
    <div className="panel-body">
      {error ? <Notice tone="red">{error}</Notice>
        : connections === null ? <p role="status">接続を読み込んでいます…</p>
        : !connections.length ? <Empty title="外部ナレッジ接続が登録されていません"/>
        : <Field label="ナレッジ接続"><select value={connectionId || ''} onChange={event => setConnectionId(Number(event.target.value))}>
            <option value="">接続を選択</option>
            {connections.map(item => <option value={item.id} key={item.id}>{item.displayName}</option>)}
          </select></Field>}
      {!!connectionId && <>
        <Field label="外部根拠を追加する調査" hint="調査に固定された接続を使用します。最初に追加した根拠の版が固定されます。接続先への書き込みは行いません。">
          <select value={runs.some(run => run.id === runId) ? runId : ''} onChange={event => onRunChange(Number(event.target.value))}>
            <option value="">追加先を選択（任意）</option>
            {runs.map(run => <option value={run.id} key={run.id}>Run {run.id}：{run.title}</option>)}
          </select>
        </Field>
        <SnapshotSearch key={connectionId} projectId={projectId} connectionId={connectionId} runId={runs.some(run => run.id === runId) ? runId : 0}/>
      </>}
    </div>
  </Panel>
}

function SnapshotSearch({ projectId, connectionId, runId }: { projectId: string; connectionId: number; runId: number }) {
  const [snapshots, setSnapshots] = useState<Snapshots | null>(null)
  const [snapshotId, setSnapshotId] = useState(0)
  const [query, setQuery] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [searchError, setSearchError] = useState('')
  const [saveStatus, setSaveStatus] = useState<{ runId: number; snapshotId: number; error?: string }>()
  const [saved, setSaved] = useState<Set<string>>(() => new Set())
  const [saving, setSaving] = useState(false)
  const saveLock = useRef(false)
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

  const evidenceAction: EvidenceAction = (quote, lookup) => {
    const scope = { runId, snapshotId }
    const key = JSON.stringify([runId, snapshotId, quote])
    const added = saved.has(key)
    return <Button disabled={!runId || saving || added} onClick={async () => {
      if (!runId || saveLock.current) return
      saveLock.current = true
      setSaving(true)
      setSaveStatus(undefined)
      try {
        await attachExternalEvidence(projectId, runId, {
          snapshotId, locator: quote.locator, excerpt: quote.excerpt,
          verification: { connectionId, sourceId: quote.sourceId, lookup },
        })
        setSaved(previous => new Set([...previous, key]))
        setSaveStatus(scope)
      } catch (cause) {
        setSaveStatus({ ...scope, error: describeApiError(cause) })
      } finally {
        saveLock.current = false
        setSaving(false)
      }
    }}>{added ? '追加済み' : '外部根拠を追加'}</Button>
  }

  if (error) return <Notice tone="red">{error}</Notice>
  if (snapshots === null) return <p role="status">スナップショットを読み込んでいます…</p>
  if (!snapshots.length) return <Empty title="この接続には登録済みのスナップショットがありません"/>
  const chosen = snapshots.find(item => item.id === snapshotId)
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
    {chosen && <KnowledgeGapPanel key={JSON.stringify([projectId, connectionId, chosen.id])} initialQuery={query}
      suggestions={result?.response.snapshotId === chosen.id ? result.response.hits : []}
      scope={{ projectId, connectionId, snapshotId: chosen.id, snapshotKey: chosen.snapshotKey }}/>}
    {saveStatus?.runId === runId && saveStatus.snapshotId === snapshotId && (saveStatus.error
      ? <Notice tone="red">{saveStatus.error}</Notice>
      : <Notice tone="green">Run {runId} に外部根拠を追加しました。 <LinkButton to={`/investigations/${runId}`}>追加先の調査を開く</LinkButton></Notice>)}
    {result && <section aria-label="外部ナレッジの検索結果">
      <p>検索対象：{result.response.snapshotKey} ／ 検索語：{result.query}</p>
      {result.response.state === 'source_unavailable'
        ? <Notice tone="red">取得不可：{unavailable[result.response.unavailableReason ?? ''] ?? '接続先の結果を確認できませんでした。'}</Notice>
        : result.response.state === 'no_match'
          ? <Notice>検索は完了しましたが、選択した版では 0 件でした。</Notice>
          : <div className="table-scroll"><table className="data-table mini">
            <thead><tr><th>資料</th><th>出典位置</th><th>抜粋</th><th>調査に保存</th></tr></thead>
            <tbody>{result.response.hits.map((hit, index) => <tr key={`${hit.sourceId}:${hit.locator}:${index}`}><td>{hit.title}<small className="block">{hit.sourceId}</small></td><td>{hit.locator}</td><td>{hit.excerpt}</td><td>{evidenceAction({ sourceId: hit.sourceId, locator: hit.locator, excerpt: hit.excerpt }, { kind: 'search', query: result.query })}</td></tr>)}</tbody>
          </table></div>}
      {result.response.state === 'partial' && <Notice tone="gold">
        一部取得・未確認：{(result.response.sourceGaps ?? []).map(item => item.sourceId).join('、')}
      </Notice>}
      {(result.response.state === 'matched' || result.response.state === 'partial') && result.response.hits.length > 0 && <ExternalGraph
        projectId={projectId} connectionId={connectionId} snapshotId={result.response.snapshotId}
        snapshotKey={result.response.snapshotKey} sources={result.response.hits} evidenceAction={evidenceAction}/>}
    </section>}
  </>
}
