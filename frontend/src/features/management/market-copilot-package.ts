import { parseDocument } from 'yaml'
import type { AssetKind, AssetRelease, MarketRelease } from '../../api/schemas'
import { releaseContent } from './market-shared'

const pluginSchema = 'https://agent-plugins.org/schemas/1.0.0/plugin.schema.json'
const semver = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(?:(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/
const assetName = /^[a-z0-9]+(?:-[a-z0-9]+)*$/
const reservedSegment = /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/
const hash = /^[a-f0-9]{64}$/
const utf8 = new TextEncoder()

export type BundleAsset = Pick<AssetRelease, 'id' | 'assetId' | 'releaseNo' | 'contentHash' | 'content' | 'dependencyIds'> & { kind: AssetKind }
export type BundleFile = { path: string; content: string }

export function pinnedAssetRefs(release: MarketRelease) {
  const rows = releaseContent(release).draft.assets
  if (!Array.isArray(rows) || !rows.length || rows.length > 100 || rows.length !== release.assetVersionIds.length
      || new Set(release.assetVersionIds).size !== rows.length
      || release.assetVersionIds.some(id => !Number.isSafeInteger(id) || id < 1)) {
    throw new Error('市場の固定版と収録資産を照合できません。')
  }
  const refs = rows.map(row => {
    const { assetId, releaseNo } = (row ?? {}) as { assetId?: unknown; releaseNo?: unknown }
    if (typeof assetId !== 'number' || !Number.isSafeInteger(assetId) || assetId < 1
        || typeof releaseNo !== 'number' || !Number.isSafeInteger(releaseNo) || releaseNo < 1) {
      throw new Error('市場の固定版と収録資産を照合できません。')
    }
    return { assetId, releaseNo }
  })
  if (new Set(refs.map(ref => ref.assetId)).size !== refs.length) {
    throw new Error('同じ資産の複数バージョンは同梱できません。')
  }
  return refs
}

function descriptor(asset: BundleAsset) {
  const path = asset.kind === 'skill' ? 'SKILL.md' : 'AGENT.md'
  const files = asset.content.files
  if (!files || typeof files !== 'object' || Array.isArray(files) ||
      Object.keys(files).length !== 1 || !(path in files)) {
    throw new Error(`公開版 ${asset.id}：${path} だけの資産を出力できます。追加ファイルやスクリプトは同梱できません。`)
  }
  const value = (files as Record<string, unknown>)[path]
  if (typeof value !== 'string' || utf8.encode(value).byteLength > 256 * 1024 || value.includes('\0')) {
    throw new Error(`公開版 ${asset.id}：${path} は 256 KiB 以下のテキストにしてください。`)
  }
  const match = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)([\s\S]*)$/.exec(value)
  if (!match || !match[2].trim()) throw new Error(`公開版 ${asset.id}：${path} に frontmatter と本文が必要です。`)
  const parsed = parseDocument(match[1])
  if (parsed.errors.length || parsed.warnings.length) throw new Error(`公開版 ${asset.id}：${path} の YAML が無効です。`)
  const fields: unknown = parsed.toJS({ maxAliasCount: 0, mapAsMap: true })
  const name = fields instanceof Map ? fields.get('name') as unknown : null
  const description = fields instanceof Map ? fields.get('description') as unknown : null
  if (typeof name !== 'string' || name.length > 64 || !assetName.test(name) || reservedSegment.test(name)
      || typeof description !== 'string' || !description.trim() || description.length > 1024
      || /[\u0000-\u0008\u000b\u000c\u000e-\u001f]/.test(description)) {
    throw new Error(`公開版 ${asset.id}：有効な英小文字の name と説明が必要です。`)
  }
  return { name, description: description.trim(), body: match[2] }
}

export function makeCopilotPackage(release: MarketRelease, assets: BundleAsset[]) {
  const refs = pinnedAssetRefs(release)
  if (!Number.isSafeInteger(release.id) || release.id < 1 || !Number.isSafeInteger(release.packageId) || release.packageId < 1
      || !Number.isSafeInteger(release.releaseNo) || release.releaseNo < 1 || !hash.test(release.contentHash)
      || assets.length !== refs.length || new Set(assets.map(asset => asset.id)).size !== refs.length
      || refs.some(ref => !assets.some(asset => asset.assetId === ref.assetId && asset.releaseNo === ref.releaseNo))
      || assets.some(asset => !release.assetVersionIds.includes(asset.id) || !hash.test(asset.contentHash))) {
    throw new Error('市場の配布版に収録された公開版と一致しません。')
  }
  if (assets.some(asset => asset.kind !== 'skill' && asset.kind !== 'agent')) {
    throw new Error('MCP を含むパッケージは Copilot 用に出力できません。Skill と Agent のみ対応します。')
  }

  const entries = assets.map(asset => ({ asset, ...descriptor(asset) })).sort((a, b) => a.asset.id - b.asset.id)
  const nameBySkillId = new Map(entries.filter(entry => entry.asset.kind === 'skill').map(entry => [entry.asset.id, entry.name]))
  const seen = new Set<string>()
  const manifestName = `miwatashi-p${release.packageId}`
  const root = `${manifestName}-r${release.releaseNo}`
  const content = releaseContent(release)
  if (content.semver.length > 120 || !semver.test(content.semver)) {
    throw new Error('Copilot 用に出力するには配布版のバージョンが SemVer 形式である必要があります。')
  }
  const files: BundleFile[] = [{
    path: 'plugin.json',
    content: JSON.stringify({ $schema: pluginSchema, name: manifestName, description: 'Miwatashi の審査済み Skill / Agent', version: content.semver }, null, 2) + '\n',
  }]

  for (const { asset, name, description, body } of entries) {
    const key = `${asset.kind}:${name}`
    if (seen.has(key)) throw new Error('同じ名前の Skill または Agent が複数あります。')
    seen.add(key)
    // Miwatashi の権限・設定は持ち込まない。固定版と照合できない依存も持ち込まない。
    const deps = asset.dependencyIds
    if (deps.some(id => !nameBySkillId.has(id)) || (asset.kind === 'skill' && deps.length)) {
      throw new Error(`公開版 ${asset.id}：収録されていない Skill や未対応の依存があります。`)
    }
    const frontmatter = [`name: ${JSON.stringify(name)}`, `description: ${JSON.stringify(description)}`]
    if (asset.kind === 'agent') {
      frontmatter.push('target: github-copilot', 'tools: ["read", "search"]', 'strict-tools-list: true', 'disable-model-invocation: true')
      if (deps.length) frontmatter.push(`skills: ${JSON.stringify(deps.map(id => nameBySkillId.get(id)))}`)
    }
    files.push({
      path: asset.kind === 'skill' ? `skills/${name}/SKILL.md` : `com.github.copilot/agents/${name}.agent.md`,
      content: `---\n${frontmatter.join('\n')}\n---\n${body}`,
    })
  }
  files.push({
    path: 'README.md',
    content: [
      '# Miwatashi — Copilot Agent Plugin',
      '',
      `Miwatashi 市場の配布版 ${release.id}（release ${release.releaseNo} / ${content.semver}）`,
      `市場の配布版ハッシュ: ${release.contentHash}`,
      '',
      '含まれる資産の固定版と原本ハッシュ:',
      ...entries.map(({ asset, name }) => `- ${asset.kind} ${name}: 公開版 ${asset.id} (v${asset.releaseNo}), ${asset.contentHash}`),
      '',
      '1. ZIP を解凍し、内容と配布元を確認します。',
      '2. VS Code で GitHub Copilot を選び、コマンドパレットの「Chat: Install Plugin from Source」で plugin.json があるフォルダーを指定します。',
      '3. Agent Customizations で確認し、新しい Copilot セッションで利用します。',
      '',
      'これは VSIX ではありません。MCP・フック・実行スクリプト・接続設定や認証フィールドはコピーしません。本文に機密が含まれていないか確認してください。',
      'Agent のツール定義は読み取り・検索に置き換え、Miwatashi のモデル・権限は継承しません。利用時は Copilot の設定と承認が適用されます。',
      '本文の指示は実行前に確認してください。Miwatashi で許可を撤回しても、このオフラインコピーは削除されません。',
      '',
    ].join('\n'),
  })
  return {
    root,
    files,
    archive: zipStored(files.map(file => ({ ...file, path: `${root}/${file.path}` }))),
  }
}

const crcTable = Uint32Array.from({ length: 256 }, (_, i) => {
  let value = i
  for (let bit = 0; bit < 8; bit++) value = (value >>> 1) ^ ((value & 1) ? 0xedb88320 : 0)
  return value
})

/** ZIP の非圧縮形式。入力ファイル名は固定または検証済みの ASCII。 */
function zipStored(files: BundleFile[]) {
  const pieces = files.map(file => ({ name: utf8.encode(file.path), data: utf8.encode(file.content) }))
  const localSize = pieces.reduce((sum, entry) => sum + 30 + entry.name.length + entry.data.length, 0)
  const directorySize = pieces.reduce((sum, entry) => sum + 46 + entry.name.length, 0)
  if (localSize + directorySize > 4 * 1024 * 1024) throw new Error('プラグイン ZIP は 4 MiB 以下にしてください。')
  const archive = new Uint8Array(localSize + directorySize + 22)
  const view = new DataView(archive.buffer)
  const u16 = (at: number, value: number) => view.setUint16(at, value, true)
  const u32 = (at: number, value: number) => view.setUint32(at, value, true)
  let local = 0
  let central = localSize
  for (const { name, data } of pieces) {
    let crc = 0xffffffff
    for (const byte of data) crc = (crc >>> 8) ^ crcTable[(crc ^ byte) & 0xff]
    crc = (crc ^ 0xffffffff) >>> 0

    u32(local, 0x04034b50) // local header
    u16(local + 4, 20)
    u16(local + 12, 0x21) // DOS date 1980-01-01, deterministic.
    u32(local + 14, crc)
    u32(local + 18, data.length)
    u32(local + 22, data.length)
    u16(local + 26, name.length)
    archive.set(name, local + 30)
    archive.set(data, local + 30 + name.length)

    u32(central, 0x02014b50) // central directory entry
    u16(central + 4, 20)
    u16(central + 6, 20)
    u16(central + 14, 0x21)
    u32(central + 16, crc)
    u32(central + 20, data.length)
    u32(central + 24, data.length)
    u16(central + 28, name.length)
    u32(central + 42, local)
    archive.set(name, central + 46)

    local += 30 + name.length + data.length
    central += 46 + name.length
  }
  u32(central, 0x06054b50) // end of central directory
  u16(central + 8, files.length)
  u16(central + 10, files.length)
  u32(central + 12, directorySize)
  u32(central + 16, localSize)
  return archive
}
