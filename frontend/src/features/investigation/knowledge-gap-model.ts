import type { ExternalKnowledgeGraph, ExternalKnowledgeSearch } from '../../api/schemas'

export type GapScope = {
  projectId: string
  connectionId: number
  snapshotId: number
  snapshotKey: string
}
type Pair = { from: string; to: string }
type Unavailable = { error: string }
type SearchOutcome = ('matched' | 'partial' | 'no_match' | 'source_unavailable')
type Quote = { sourceId: string; locator: string; excerpt: string }
type GapStatus = 'supported' | 'not_found' | 'unavailable' | 'conflicting'

export const gapLabels: Record<GapStatus, string> = {
  supported: '根拠あり',
  not_found: '該当なし',
  unavailable: '取得・確認できず',
  conflicting: '出典が不一致',
}

export const searchLabels: Record<SearchOutcome, string> = {
  matched: '検索成功・命中',
  partial: '検索結果を一部取得',
  no_match: '検索成功・0 件',
  source_unavailable: '検索結果の取得不可',
}

type GapRow = Pair & {
  status: GapStatus
  reasons: string[]
  next: string
  quotes: Quote[]
}

export type GapReport = GapScope & {
  query: string
  checkedAt: string
  search: { state: SearchOutcome; hitCount: number | null; reason?: string }
  rows: GapRow[]
}

export function inSnapshot(scope: GapScope, data: { snapshotId: number; snapshotKey: string }): boolean {
  return data.snapshotId === scope.snapshotId && data.snapshotKey === scope.snapshotKey
}

function sameLocation(left: Quote, right: Quote) {
  return left.sourceId === right.sourceId && left.locator === right.locator
}

function checkLink(pair: Pair, trace: ExternalKnowledgeGraph | Unavailable, observations: Quote[]): GapRow {
  if ('error' in trace || trace.state === 'source_unavailable') {
    return { ...pair, status: 'unavailable', reasons: ['error' in trace ? trace.error : (trace.unavailableReason ?? '接続先の応答なし')],
      next: '接続状態・対象版を確かめて再調査', quotes: [] }
  }
  const matching = trace.edges.filter(edge => edge.from === pair.from && edge.to === pair.to)
  const quotes = matching.map(({ evidenceSourceId, locator, excerpt }) => ({ sourceId: evidenceSourceId, locator, excerpt }))
  if (!quotes.length) {
    if (trace.state === 'partial') {
      const reasons = trace.gaps.map(gap => `${gap.sourceId}：${gap.reason}`)
      if (trace.truncated) reasons.push('探索の応答上限に達したため全件を確認できません。')
      return { ...pair, status: 'unavailable', reasons, next: '欠けた資料・取得範囲を確認して再調査', quotes }
    }
    return { ...pair, status: 'not_found', reasons: ['指定した版・起点の直接関係は返りませんでした。全資料での不存在ではありません。'],
      next: '参照記述・設計資料・登録された関係を確認', quotes }
  }
  const alternatives = [...quotes, ...observations]
  const inconsistent = alternatives.filter(item =>
    quotes.some(quote => sameLocation(quote, item) && quote.excerpt !== item.excerpt))
  if (inconsistent.length) {
    const comparison = new Map([...quotes, ...inconsistent].map(item => [JSON.stringify(item), item]))
    return { ...pair, status: 'conflicting', reasons: ['同じ版・資料 ID・出典位置で抜粋が一致しません。意味の矛盾を判定したわけではありません。'],
      next: '該当箇所の原文と接続先の索引を照合', quotes: [...comparison.values()] }
  }
  return { ...pair, status: 'supported', reasons: ['指定した版の直接関係に出典があります。'],
    next: '必要に応じて原文を確認', quotes: [...new Map(quotes.map(item => [JSON.stringify(item), item])).values()] }
}

export function makeGapReport(
  scope: GapScope, query: string, found: ExternalKnowledgeSearch | Unavailable,
  links: { pair: Pair; trace: ExternalKnowledgeGraph | Unavailable }[],
): GapReport {
  const search: GapReport['search'] = 'error' in found
    ? { state: 'source_unavailable', hitCount: null, reason: found.error }
    : { state: found.state, hitCount: found.state === 'source_unavailable' ? null : found.hits.length,
      reason: found.unavailableReason ?? found.sourceGaps?.map(gap => `${gap.sourceId}：${gap.reason}`).join('／') }
  const observations: Quote[] = [
    ...('error' in found ? [] : found.hits),
    ...links.flatMap(({ trace }) => 'error' in trace ? [] : trace.edges.map(({ evidenceSourceId, locator, excerpt }) =>
      ({ sourceId: evidenceSourceId, locator, excerpt }))),
  ]
  return {
    ...scope, query, checkedAt: new Date().toISOString(), search,
    rows: links.map(({ pair, trace }) => checkLink(pair, trace, observations)),
  }
}

// Treat IDs, excerpts and search terms as data in exported Markdown, not markup.
const cell = (value: string) => value.replace(/[\r\n]+/g, ' ')
  .replace(/[&<>]/g, char => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[char] ?? char)
  .replace(/[\\|\x60*_\[\]()]/g, char => '\\' + char)

export function gapReportMarkdown(report: GapReport): string {
  const confirmed = report.rows.filter(row => row.status === 'supported').length
  const quoteLines = report.rows.flatMap((row, index) => row.quotes.map(quote =>
    `- #${index + 1} ${cell(quote.sourceId)} ／ ${cell(quote.locator)}：${cell(quote.excerpt)}`))
  return [
    '# ナレッジの不足チェック',
    '',
    `- 対象: ${cell(report.projectId)} ／ 接続 #${report.connectionId} ／ Snapshot ${cell(report.snapshotKey)} (#${report.snapshotId})`,
    `- 検索語: ${cell(report.query)}`,
    `- 確認日時 (UTC): ${report.checkedAt}`,
    `- 資料検索: ${searchLabels[report.search.state]}${report.search.hitCount === null ? '' : ` (${report.search.hitCount} 件)`}${report.search.reason ? ` ／ ${cell(report.search.reason)}` : ''}`,
    `- 根拠付きの関係: ${confirmed} / ${report.rows.length}`,
    '',
    '| # | 期待する関係 | 判定 | 確認内容 | 次に見るもの |',
    '|---|---|---|---|---|',
    ...report.rows.map((row, i) => `| ${i + 1} | ${cell(row.from)} → ${cell(row.to)} | ${gapLabels[row.status]} | ${cell(row.reasons.join(' ／ '))} | ${cell(row.next)} |`),
    ...(quoteLines.length ? ['', '## 出典と比較した抜粋', '', ...quoteLines] : []),
    '',
    '指定した Snapshot と関係だけの確認です。知識全体の網羅率や業務影響の承認を示しません。',
    '',
  ].join('\n')
}
