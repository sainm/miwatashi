import type { ExternalKnowledgeSearch, ExternalSourceGap, RunExternalEvidence } from '../../api/schemas'

export type SnapshotPin = { id: number; snapshotKey: string }
type Hit = ExternalKnowledgeSearch['hits'][number]
type SearchFailure = { state: 'unavailable'; reason: string }
export type ComparisonSide = SearchFailure | { state: 'no_match' | 'matched'; hits: Hit[] } | { state: 'partial'; hits: Hit[]; gaps: ExternalSourceGap[] }

const unavailableReasons: Record<string, string> = {
  mcp_unconfigured: 'MCP アダプターが設定されていません。',
  mcp_unavailable: '接続先から取得できませんでした。',
  mcp_timeout: '取得の制限時間を超えました。',
  mcp_invalid_response: '応答形式または対象版が一致しません。',
  mcp_busy: '接続先が混み合っています。時間をおいて再比較してください。',
}

export function normalizeComparisonSide(pin: SnapshotPin, response: ExternalKnowledgeSearch): ComparisonSide {
  if (response.snapshotId !== pin.id || response.snapshotKey !== pin.snapshotKey) {
    return { state: 'unavailable', reason: '応答が選択した固定版と一致しません。' }
  }
  if (response.state === 'source_unavailable') {
    return { state: 'unavailable', reason: unavailableReasons[response.unavailableReason ?? ''] ?? '接続先の応答を確認できません。' }
  }
  if (response.state === 'partial') return { state: 'partial', hits: response.hits, gaps: response.sourceGaps ?? [] }
  return { state: response.state, hits: response.hits }
}

function locatorKey(sourceId: string, locator: string) {
  return JSON.stringify([sourceId, locator])
}

export type ComparisonRow = {
  sourceId: string; locator: string; before: Hit[]; after: Hit[];
  state: 'same' | 'changed' | 'only_before' | 'only_after' | 'conflict' | 'unavailable';
}

export function compareSearchHits(before: ComparisonSide, after: ComparisonSide): ComparisonRow[] {
  const pairs = new Map<string, Omit<ComparisonRow, 'state'>>()
  const collect = (side: ComparisonSide, field: 'before' | 'after') => {
    if (side.state === 'unavailable') return
    for (const hit of side.hits) {
      const { sourceId, locator } = hit
      const key = locatorKey(sourceId, locator)
      const pair = pairs.get(key) ?? { sourceId, locator, before: [], after: [] }
      if (!pair[field].some(item => item.excerpt === hit.excerpt)) pair[field].push(hit)
      pairs.set(key, pair)
    }
  }
  collect(before, 'before')
  collect(after, 'after')
  return [...pairs.values()].map(pair => ({
    ...pair,
    state: pair.before.length > 1 || pair.after.length > 1 ? 'conflict'
      : before.state === 'unavailable' || after.state === 'unavailable' ||
          (before.state === 'partial' && !pair.before.length) || (after.state === 'partial' && !pair.after.length) ? 'unavailable'
        : !pair.before.length ? 'only_after'
          : !pair.after.length ? 'only_before'
            : pair.before[0].excerpt === pair.after[0].excerpt ? 'same' : 'changed',
  }))
}

export function assessSavedQuote(item: RunExternalEvidence, side: ComparisonSide) {
  if (!item.verifiedSourceId) return 'unverified'
  if (side.state === 'unavailable' || (side.state === 'partial' && side.gaps.some(gap => gap.sourceId === item.verifiedSourceId))) return 'unavailable'
  const excerpts = new Set(side.hits
    .filter(hit => hit.sourceId === item.verifiedSourceId && hit.locator === item.locator)
    .map(hit => hit.excerpt))
  if (excerpts.size > 1) return 'conflict'
  if (excerpts.has(item.excerpt)) return 'same'
  return excerpts.size ? 'changed' : 'not_returned'
}
