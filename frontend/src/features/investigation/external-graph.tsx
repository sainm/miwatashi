import { useEffect, useId, useRef, useState } from 'react'
import { GitBranch } from 'lucide-react'
import { traceExternalKnowledge } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { ExternalKnowledgeGraph, ExternalKnowledgeSearch, KnowledgeGraphDirection } from '../../api/schemas'
import type { EvidenceAction } from './external-knowledge'
import { Button, Field, Notice } from '../../ui/components'

export function ExternalGraph({ projectId, connectionId, snapshotId, snapshotKey, sources, evidenceAction }: {
  projectId: string; connectionId: number; snapshotId: number; snapshotKey: string; sources: ExternalKnowledgeSearch['hits']; evidenceAction: EvidenceAction;
}) {
  const [start, setStart] = useState(sources[0]?.sourceId ?? '')
  const [direction, setDirection] = useState<KnowledgeGraphDirection>('outgoing')
  const [depth, setDepth] = useState(2)
  const [result, setResult] = useState<ExternalKnowledgeGraph>()
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const active = useRef<AbortController | null>(null)
  const titleId = useId()
  const selectable = [...new Map(sources.map(hit => [hit.sourceId, hit.title])).entries()]

  useEffect(() => () => active.current?.abort(), [])

  function clear() {
    active.current?.abort()
    setError('')
    setResult(undefined)
    setPending(false)
  }

  async function trace() {
    if (!start || pending) return
    clear()
    const controller = new AbortController()
    active.current = controller
    setPending(true)
    try {
      const response = await traceExternalKnowledge(projectId, connectionId, snapshotId, { sourceId: start, direction, depth }, controller.signal)
      if (controller.signal.aborted) return
      if (response.snapshotId !== snapshotId || response.snapshotKey !== snapshotKey || response.sourceId !== start
          || response.direction !== direction || response.depth !== depth) {
        setError('指定した固定版と探索範囲に応答が一致しません。')
      } else setResult(response)
    } catch (cause) {
      if (!controller.signal.aborted) setError(describeApiError(cause))
    } finally {
      if (!controller.signal.aborted) setPending(false)
    }
  }

  return <section aria-labelledby={titleId}>
    <h3 id={titleId}>外部ナレッジの関係探索</h3>
    <div className="toolbar">
      <Field label="探索の起点"><select value={start} onChange={event => { clear(); setStart(event.target.value) }}>
        {selectable.map(([id, title]) => <option value={id} key={id}>{title} ({id})</option>)}
      </select></Field>
      <Field label="関係の方向"><select value={direction} onChange={event => {
        const next = event.target.value
        if (next === 'incoming' || next === 'outgoing' || next === 'both') { clear(); setDirection(next) }
      }}>
        <option value="outgoing">下流</option><option value="incoming">上流</option><option value="both">双方向</option>
      </select></Field>
      <Field label="探索の深さ"><select value={depth} onChange={event => { clear(); setDepth(Number(event.target.value)) }}>
        {[1, 2, 3].map(item => <option key={item}>{item}</option>)}
      </select></Field>
      <Button icon={GitBranch} disabled={!start || pending} onClick={() => void trace()}>{pending ? '探索中…' : '関係を探索'}</Button>
    </div>
    {error && <Notice tone="red">{error}</Notice>}
    {result && <div aria-live="polite">
      <p>探索対象：{result.snapshotKey} ／ {result.sourceId} ／ 最大 {result.depth} 段</p>
      {result.state === 'source_unavailable' && <Notice tone="red">取得不可：この版の関係を取得できませんでした。</Notice>}
      {result.state === 'no_match' && <Notice>探索は完了しましたが、この範囲の関係は 0 件でした。</Notice>}
      {result.state === 'partial' && <Notice tone="gold">一部のみ確認：未確認の関係は結果に含みません。{result.truncated && ' 表示上限に達しました。'}</Notice>}
      {result.gaps.length > 0 && <ul>{result.gaps.map(({ sourceId, reason }, i) => <li key={`${sourceId}:${i}`}>{sourceId}：{reason}</li>)}</ul>}
      {result.edges.length > 0 && <>
        <GraphPreview data={result}/>
        <div className="table-scroll"><table className="data-table mini">
          <thead><tr><th>起点</th><th>関係</th><th>参照先</th><th>根拠</th><th>調査に保存</th></tr></thead>
          <tbody>{result.edges.map((edge, i) => <tr key={i}>
            <td>{edge.from}</td><td>{edge.relation}</td><td>{edge.to}</td>
            <td><details><summary>{edge.evidenceSourceId} ／ {edge.locator}</summary><p>{edge.excerpt}</p></details></td>
            <td>{evidenceAction({ sourceId: edge.evidenceSourceId, locator: edge.locator, excerpt: edge.excerpt }, {
              kind: 'graph', trace: { sourceId: result.sourceId, direction: result.direction, depth: result.depth },
            })}</td>
          </tr>)}</tbody>
        </table></div>
      </>}
    </div>}
  </section>
}

// A bounded graph overview; the adjacent table exposes the full edge and evidence details.
function GraphPreview({ data }: { data: ExternalKnowledgeGraph }) {
  const marker = useId()
  const positions = new Map<string, { x: number; y: number }>()
  const levels = [[data.sourceId]]
  const seen = new Set(levels[0])
  for (let level = 0; level < data.depth; level++) {
    const next: string[] = []
    for (const id of levels[level]) {
      for (const edge of data.edges) {
        const neighbors = [
          ...(data.direction !== 'incoming' && edge.from === id ? [edge.to] : []),
          ...(data.direction !== 'outgoing' && edge.to === id ? [edge.from] : []),
        ]
        for (const neighbor of neighbors) if (!seen.has(neighbor)) { seen.add(neighbor); next.push(neighbor) }
      }
    }
    levels.push(next)
  }
  levels.forEach((nodes, level) => nodes.forEach((id, row) => positions.set(id, { x: 90 + level * 190, y: 25 + row * 42 })))
  const width = (Math.max(1, ...levels.map((nodes, index) => nodes.length ? index + 1 : 0))) * 190
  const height = Math.max(80, Math.max(...levels.map(nodes => nodes.length)) * 42 + 10)
  return <div className="table-scroll">
    <svg role="img" aria-label="固定版の関係グラフ" viewBox={`0 0 ${width} ${height}`} width={width}>
      <defs><marker id={marker} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor"/></marker></defs>
      {data.edges.map((edge, i) => {
        const from = positions.get(edge.from), to = positions.get(edge.to)
        if (!from || !to) return null
        const same = from.x === to.x, sign = Math.sign(to.x - from.x)
        const path = same
          ? `M ${from.x + 72} ${from.y} Q ${from.x + 100} ${(from.y + to.y) / 2 - 15}, ${to.x + 72} ${to.y - (from.y === to.y ? 8 : 0)}`
          : `M ${from.x + sign * 72} ${from.y} L ${to.x - sign * 72} ${to.y}`
        return <path key={i} d={path} fill="none" stroke="currentColor" markerEnd={`url(#${marker})`}/>
      })}
      {[...positions].map(([id, { x, y }]) => <g key={id}>
        <title>{id}</title>
        <rect x={x - 70} y={y - 15} width="140" height="30" rx="5" fill="none" stroke="currentColor"/>
        <text x={x} y={y + 4} textAnchor="middle" fill="currentColor" fontSize="11">{id.length > 20 ? `${id.slice(0, 18)}…` : id}</text>
      </g>)}
    </svg>
  </div>
}
