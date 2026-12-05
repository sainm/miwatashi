import { listAssetReleases, listAssets } from '../../api/client'
import type { Asset, AssetRelease, MarketPackage, MarketRelease } from '../../api/schemas'

/** 市場のカテゴリ。パッケージ作成時の候補であり、検索の `category` は完全一致。 */
export const marketCategories = ['調査・分析', '設計・探索', 'テスト・検証']

/** パッケージ作成時に選べる要求能力の候補。 */
export const permissionChoices = ['ナレッジの読み取り', 'Graph パスの参照', '調査下書きへの候補追加', '確定済み調査の読み取り']

const text = (value: unknown) => (typeof value === 'string' ? value : '')

export const strings = (value: unknown) =>
  Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : []

/** 配布版の `content` は `{ name, category, semver, draft }`。 */
export function releaseContent(release: MarketRelease) {
  const content = release.content
  const draft = content.draft && typeof content.draft === 'object' && !Array.isArray(content.draft)
    ? (content.draft as Record<string, unknown>)
    : {}
  return {
    name: text(content.name) || '名称未設定',
    category: text(content.category) || '未分類',
    semver: text(content.semver) || '—',
    summary: text(draft.summary) || '概要未記入',
    permissions: strings(draft.permissions),
    draft,
  }
}

/** パッケージ草案から取り出す表示用の値。 */
export function packageContent(item: MarketPackage) {
  return {
    summary: text(item.draft.summary) || '概要未記入',
    permissions: strings(item.draft.permissions),
    assets: Array.isArray(item.draft.assets)
      ? item.draft.assets.filter((entry): entry is Record<string, unknown> =>
        !!entry && typeof entry === 'object' && !Array.isArray(entry))
      : [],
  }
}

/** 申請に足りない項目を画面側で先に示す。サーバーの検査と同じ条件。 */
export function packageProblems(item: { summary: string; permissions: string[]; assets: unknown[] }): string[] {
  const problems: string[] = []
  if (!item.summary.trim()) problems.push('summary を指定してください。')
  if (item.summary.length > 2000) problems.push('summary は 2000 文字以内で指定してください。')
  if (!item.assets.length) problems.push('収録する公開版を 1 件以上指定してください。')
  if (item.assets.length > 100) problems.push('収録する公開版は 100 件以内で指定してください。')
  if (item.permissions.length > 100) problems.push('permissions は 100 件以内で指定してください。')
  if (item.permissions.some(permission => !permission.trim() || permission.length > 200)) {
    problems.push('permissions の各項目は 1～200 文字の文字列で指定してください。')
  }
  return problems
}

export type AssetOption = { asset: Asset; releases: AssetRelease[] }

/** パッケージに収録できる、公開版を持つ資産だけを返す。 */
export async function loadAssetOptions(projectId: string, signal: AbortSignal): Promise<AssetOption[]> {
  const assets = await listAssets(projectId, undefined, signal)
  const options = await Promise.all(assets.map(async asset => ({
    asset,
    releases: await listAssetReleases(projectId, asset.id, signal),
  })))
  return options.filter(option => option.releases.length > 0)
}

export const assetLabel = (asset: Asset) =>
  (typeof asset.draft.name === 'string' && asset.draft.name) || asset.name
