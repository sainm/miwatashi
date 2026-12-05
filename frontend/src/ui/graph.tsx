import { useId, useRef, useState } from 'react'
import type { PointerEvent } from 'react'
import { Maximize, Minus, Plus } from 'lucide-react'
import type { Relation, Source } from '../domain/model'
import { Empty, IconButton, SourceIcon } from './components'

const positions: Record<string, [number, number]> = {
  design: [51, 15], screen: [51, 42], action: [25, 66], check: [23, 28], shared: [23, 88], db: [78, 88], blogic: [78, 43], datafunc: [78, 58], dbaccess: [78, 73],
  recovery: [50, 20], job: [29, 55], checkpoint: [73, 67],
}
const compactPoints: Record<string, [number, number]> = { design: [26, 19], screen: [27, 45], action: [27, 72], check: [73, 32], shared: [73, 63], db: [73, 85], blogic: [73, 84] }
const shortNames: Record<string, string> = { action: 'EditAction.java', shared: 'CommonValidation', db: 'T_CUSTOMER', blogic: 'CustomerBLogic' }
const palette: Record<Source['kind'], string> = { 画面: 'screen-node', Java: 'java-node', 設計書: 'doc-node', DB: 'db-node', 共通部品: 'shared-node' }

export function Graph({ sources, relations, selected, onSelect, compact = false }: {
  sources: Source[]; relations: Relation[]; selected: string; onSelect: (id: string) => void; compact?: boolean
}) {
  const markerId = useId()
  const [zoom, setZoom] = useState(1)
  const [overrides, setOverrides] = useState<Record<string, [number, number]>>({})
  const moving = useRef<{ id: string; x: number; y: number; start: [number, number] } | null>(null)
  const canvas = useRef<HTMLDivElement>(null)
  const nodes = compact ? sources.filter(item => !['datafunc', 'dbaccess', 'db'].includes(item.id) || item.id === selected) : sources
  const point = (id: string): [number, number] => overrides[id] ?? (compact ? compactPoints[id] : undefined) ?? positions[id] ?? [50, 50]
  const edges = relations.filter(item => nodes.some(node => node.id === item.from) && nodes.some(node => node.id === item.to))
  function start(event: PointerEvent<HTMLButtonElement>, id: string) {
    onSelect(id)
    if (compact || event.button !== 0) return
    event.currentTarget.setPointerCapture(event.pointerId)
    moving.current = { id, x: event.clientX, y: event.clientY, start: point(id) }
  }
  function move(event: PointerEvent<HTMLButtonElement>) {
    const drag = moving.current
    const size = canvas.current?.getBoundingClientRect()
    if (!drag || !size) return
    const x = Math.max(14, Math.min(86, drag.start[0] + (event.clientX - drag.x) / size.width * 100))
    const y = Math.max(10, Math.min(90, drag.start[1] + (event.clientY - drag.y) / size.height * 100))
    setOverrides(old => ({ ...old, [drag.id]: [x, y] }))
  }
  if (!nodes.length) return <Empty title="グラフに表示するノードがありません">絞り込み条件を変更してください。</Empty>
  return <div className={`graph ${compact ? 'graph-small' : ''}`}>
    <div className="graph-scroll"><div ref={canvas} className="graph-canvas" style={{ width: `${100 * zoom}%`, height: `${100 * zoom}%` }}>
      <svg className="graph-lines" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        <defs><marker id={markerId} viewBox="0 0 10 10" refX="7" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse"><path d="M 0 0 L 10 5 L 0 10 z" fill="#7385a2"/></marker></defs>
        {edges.map(edge => {
          const [x1, y1] = point(edge.from), [x2, y2] = point(edge.to)
          const vertical = Math.abs(x1 - x2) < 8
          const insetX = vertical ? 0 : 10
          const insetY = vertical ? (compact ? 8 : 5.5) : 0
          const ax = x1 + Math.sign(x2 - x1) * insetX, bx = x2 - Math.sign(x2 - x1) * insetX
          const ay = y1 + Math.sign(y2 - y1) * insetY, by = y2 - Math.sign(y2 - y1) * insetY
          const active = edge.from === selected || edge.to === selected
          return <path key={edge.from + edge.to + edge.kind} className={active ? 'edge-active' : ''} d={`M ${ax} ${ay} C ${(ax + bx) / 2} ${ay}, ${(ax + bx) / 2} ${by}, ${bx} ${by}`} vectorEffect="non-scaling-stroke" markerEnd={`url(#${markerId})`}/>
        })}
      </svg>
      {!compact && edges.map(edge => {
        const [x1, y1] = point(edge.from), [x2, y2] = point(edge.to)
        return <span key={edge.from + edge.to + edge.kind} className="edge-label" style={{ left: `${(x1 + x2) / 2}%`, top: `${(y1 + y2) / 2}%` }}>{edge.kind}</span>
      })}
      {nodes.map(node => {
        const [x, y] = point(node.id)
        return <button key={node.id} type="button" className={`graph-node ${palette[node.kind]} ${selected === node.id ? 'picked' : ''}`}
          style={{ left: `${x}%`, top: `${y}%` }} aria-label={`ノード ${node.name}`} aria-pressed={selected === node.id}
          onClick={() => onSelect(node.id)} onPointerDown={event => start(event, node.id)} onPointerMove={move} onPointerUp={() => { moving.current = null }} onPointerCancel={() => { moving.current = null }}>
          <SourceIcon kind={node.kind} size={compact ? 14 : 18}/><span><strong>{compact ? shortNames[node.id] ?? node.name : node.name}</strong>{!compact && <small>{node.kind}</small>}</span>
        </button>
      })}
    </div></div>
    {!compact && <div className="graph-controls"><IconButton icon={Plus} label="拡大" onClick={() => setZoom(value => Math.min(2, value + 0.25))}/><IconButton icon={Minus} label="縮小" onClick={() => setZoom(value => Math.max(0.75, value - 0.25))}/><IconButton icon={Maximize} label="配置と倍率をリセット" onClick={() => { setZoom(1); setOverrides({}) }}/></div>}
  </div>
}
