import { parse } from 'yaml'
import { businessScope } from './business'
import { historyEntry, uid } from '../domain/model'
import type { Asset, Context, EngineConfig, Evidence, Relation, Run, Source } from '../domain/model'
import { cisRelations, cisSources, crmRelations, crmSources, summary } from './fixtures'

export interface KnowledgeAdapter {
  graph(context: Evidence['context']): { sources: Source[]; relations: Relation[] }
  evidence(context: Evidence['context'], id: string): Evidence | undefined
}

export interface ConversationAdapter {
  classify(input: string): Run['scenario'] | 'answer'
  reply(input: string, context: Context, situation: Run['scenario'] | 'answer'): string
}

export const knowledge: KnowledgeAdapter = {
  graph(context) {
    const cis = context.projectId === 'cis' && /^cis-/.test(context.snapshotId)
    const crm = context.projectId === 'crm' && /^crm-/.test(context.snapshotId)
    const fixtures = cis ? cisSources : crm ? crmSources : []
    const preview = context.snapshotId.includes('-p') || context.snapshotId.includes('-c')
    return {
      sources: fixtures.map(source => preview ? {
        ...source, previous: source.excerpt, excerpt: source.excerpt + (source.id === 'design' ? '\n追加候補：全角文字入力時の扱いを確認する。' : '')
      } : source),
      relations: cis ? cisRelations : crm ? crmRelations : [],
    }
  },
  evidence(context, id) {
    const source = this.graph(context).sources.find(item => item.id === id)
    if (!source) return undefined
    return { ...source, context: { projectId: context.projectId, snapshotId: context.snapshotId, kb: context.kb } }
  },
}

export const conversation: ConversationAdapter = {
  classify(input) {
    if (/影響|調査|比較|差分|停電|障害|影響範囲/.test(input)) {
      if (/停電|障害|復旧/.test(input)) return 'recovery'
      if (/差分|比較/.test(input)) return 'diff'
      if (/チェック|バリデーション/.test(input)) return 'check'
      return 'open'
    }
    return 'answer'
  },
  reply(input, context, situation) {
    if (situation === 'check' && context.projectId === 'cis') return summary
    if (situation === 'diff') return '選択中の構成で差分調査の下書きを作成しました。比較する版と対象資料を調査計画で確定してください。'
    if (situation === 'recovery') return '復旧調査の下書きを作成しました。停止時刻、対象サービス、未完了処理と再開条件を確認してください。'
    if (situation === 'open' || situation === 'check') return '選択中のプロジェクトで調査を開始しました。目的と対象を調査計画で確認してください。'
    if (/スナップショット|バージョン|ナレッジ/.test(input)) return `この会話では ${context.snapshotId} を参照できます。ナレッジ探索から、同じスナップショットの資料と関連ファイルを確認できます。`
    return 'デモのチャットです。資料やファイルの確認は「ナレッジ探索」から行えます。変更の影響や差分を質問すると、調査の下書きを作成できます。'
  },
}

export function makeRun(counter: number, context: Context, input: string, threadId?: string, evidence?: Evidence, inputRef?: string, domainId?: string): Run {
  const intent = conversation.classify(input)
  const scenario = intent === 'answer' ? 'open' : intent
  const isCheck = scenario === 'check' && context.projectId === 'cis'
  const tasks = scenario === 'recovery' ? ['停止時刻と対象の確認', '未完了処理と再開条件の確認', '外部連携の再送条件の確認']
    : scenario === 'diff' ? ['変更前後の版と差分ファイルの確認', '関連する設計・実装の確認', '変更の波及と根拠の整理']
      : isCheck ? ['変更条件と画面仕様の照合', '共通チェックの呼び出し元の確認', '波及範囲と未確認項目の整理']
        : ['調査の目的と対象を確認', '関連資料と対象ファイルを確認', '判定と未確認項目を整理']
  const first = isCheck ? knowledge.evidence(context, 'design') : undefined
  return {
    id: `INV-${String(counter).padStart(4, '0')}`, threadId, context, objective: input, inputRef, scenario,
    status: '調査中', businessImpact: businessScope(context.projectId, scenario, domainId), tasks: tasks.map((title, i) => ({ id: uid(), title, note: '', status: i === 0 ? '確認中' : '待機' })),
    candidates: isCheck ? ['screen', 'check', 'shared'].map(sourceId => ({ sourceId, impact: '未確認', reason: '資料と変更条件の照合が必要。' })) : [],
    evidence: [first, evidence].filter((item, i, all): item is Evidence => !!item && all.findIndex(other => other?.id === item.id) === i),
    conclusion: '', unresolved: '', history: [historyEntry('調査を作成（デモ）')],
  }
}

function isObject(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value)
}

function objectSchema(source: string) {
  const data: unknown = JSON.parse(source)
  if (!isObject(data) || data.type !== 'object' || !isObject(data.properties)) {
    throw new Error('type が object の JSON Schema と properties を指定してください。')
  }
  if ('required' in data && (!Array.isArray(data.required) || data.required.some(key => typeof key !== 'string' || !Object.hasOwn(data.properties as object, key)))) {
    throw new Error('required は properties に存在する項目の配列にしてください。')
  }
  return data
}

export interface StudioValidationAdapter {
  engine(draft: EngineConfig): string[]
  asset(asset: Asset): string[]
  trial(asset: Asset, toolName: string, input: string): string
}

export const validate: StudioValidationAdapter = {
  engine(draft) {
    const errors: string[] = []
    if (!draft.objective.trim()) errors.push('調査目的を入力してください。')
    if (!draft.layers.trim() || !draft.relations.trim()) errors.push('レイヤーと関係種別を入力してください。')
    if (![draft.steps, draft.depth].every(n => Number.isInteger(n) && n >= 1 && n <= 100)) errors.push('調査上限と探索深度は 1〜100 を指定してください。')
    if (!draft.viewpoints.length) errors.push('調査観点を一つ以上追加してください。')
    if (!draft.evidence.trim() || !draft.completion.trim()) errors.push('根拠ルールと完了条件を入力してください。')
    return errors
  },
  asset(asset) {
    const draft = asset.draft
    const errors: string[] = []
    if (!draft.name.trim() || !draft.summary.trim()) errors.push('名前と概要を入力してください。')
    if (asset.kind === 'skill' || asset.kind === 'agent') {
      const descriptor = asset.kind === 'agent' ? 'AGENT.md' : 'SKILL.md'
      try {
        const frontmatter = draft.files[descriptor]?.match(/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/)
        const meta: unknown = frontmatter ? parse(frontmatter[1]) : undefined
        if (!isObject(meta) || typeof meta.name !== 'string' || !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(meta.name) || typeof meta.description !== 'string' || !meta.description.trim()) throw new Error()
      } catch {
        errors.push(`${descriptor} の先頭に有効な name（英小文字・数字・ハイフン）と description を記述してください。`)
      }
    if (asset.kind === 'agent' && (!draft.agent?.model.trim() || !Number.isInteger(draft.agent.maxSteps) || draft.agent.maxSteps < 1 || draft.agent.maxSteps > 100)) errors.push('モデル名と最大ステップ数（1〜100）を入力してください。')
    } else if (asset.mode === 'connection') {
      if (!draft.endpoint.trim()) errors.push('接続先の参照名を入力してください。')
    } else {
      if (!draft.tools.length || new Set(draft.tools.map(tool => tool.name)).size !== draft.tools.length) errors.push('重複しない Tool を一つ以上定義してください。')
      for (const tool of draft.tools) {
        if (!/^[a-zA-Z][\w.-]*$/.test(tool.name) || !tool.description.trim()) errors.push('Tool の名前と説明を指定してください。')
        try { objectSchema(tool.input); objectSchema(tool.output) }
        catch { errors.push(`${tool.name || 'Tool'} の入出力スキーマを確認してください。`) }
      }
      if (!Object.entries(draft.files).some(([path, value]) => path.startsWith('src/') && value.trim())) errors.push('src/ に実装ファイルを追加してください。')
    }
    return errors
  },
  trial(asset, toolName, input) {
    if (asset.mode === 'connection') return JSON.stringify({ mode: 'demo', reference: asset.draft.endpoint, transport: asset.draft.transport, networkUsed: false }, null, 2)
    if (asset.kind === 'skill' || asset.kind === 'agent') {
      if (!input.trim()) throw new Error('ケースの入力を記入してください。')
      return JSON.stringify({ mode: 'demo', case: input, preview: asset.draft.files[asset.kind === 'agent' ? 'AGENT.md' : 'SKILL.md']?.split(/\r?\n/).find(line => line.startsWith('# ')) ?? '調査の下書き', assetVersions: asset.draft.agent?.refs ?? [], codeExecuted: false }, null, 2)
    }
    const tool = asset.draft.tools.find(item => item.name === toolName)
    if (!tool) throw new Error('試す Tool を選択してください。')
    const data: unknown = JSON.parse(input)
    if (!isObject(data)) throw new Error('リクエストは JSON オブジェクトを指定してください。')
    const schema = objectSchema(tool.input)
    const missing = (Array.isArray(schema.required) ? schema.required : []).filter(key => !Object.hasOwn(data, key))
    if (missing.length) throw new Error(`必須項目が不足しています。${missing.join('、')}`)
    const objectProperties = schema.properties as Record<string, unknown>
    for (const [key, value] of Object.entries(data)) {
      const property = objectProperties[key]
      if (!isObject(property) || typeof property.type !== 'string') continue
      const actual = Array.isArray(value) ? 'array' : value === null ? 'null' : typeof value
      if (property.type === 'integer' ? !Number.isInteger(value) : property.type !== actual) throw new Error(`${key} の型は ${property.type} を指定してください。`)
    }
    return JSON.stringify({ mode: 'demo', tool: tool.name, received: data, fixtureResponse: { matches: [] }, codeExecuted: false, networkUsed: false }, null, 2)
  },
}

export interface AuthoringAdapter {
  propose(kind: Asset['kind'], draft: Asset['draft'], objective: string): { draft: Asset['draft']; file: string }
}

export const authoring: AuthoringAdapter = {
  propose(kind, draft, objective) {
    const goal = objective.trim().replace(/\s+/g, ' ')
    if (kind === 'mcp') {
      const caseKey = /画面/.test(goal) ? 'screen_id' : /資料|文書|ソース|根拠/.test(goal) ? 'source_id' : 'query'
      const name = `lookup_${caseKey.replace(/_id$/, '')}`
      const file = 'src/lib.rs'
      const code = `// ${goal}\n\n// Local draft. Add the real MCP transport and authorized adapter in a separate runtime.\npub fn ${name}(${caseKey}: &str) -> String {\n    format!("fixture: {${caseKey}}")\n}\n`
      const tool = {
        name, description: goal,
        input: JSON.stringify({ type: 'object', properties: { [caseKey]: { type: 'string' } }, required: [caseKey] }, null, 2),
        output: JSON.stringify({ type: 'object', properties: { matches: { type: 'array', items: { type: 'string' } } } }, null, 2),
      }
      return { file, draft: { ...draft, files: { ...draft.files, [file]: code }, tools: [tool, ...draft.tools.filter(item => item.name !== name && item.name !== 'lookup_source')] } }
    }
    const isAgent = kind === 'agent'
    const file = isAgent ? 'AGENT.md' : 'SKILL.md'
    const title = isAgent ? '調査 Agent' : '調査スキル'
    const body = isAgent
      ? '## 役割と判断\n\n依頼の目的、対象とナレッジ版を確認する。正式調査が必要な場合は候補と根拠を整理する。\n\n## 実行ルール\n\n1. 選択された Skill／MCP の公開版を参照する。\n2. 根拠の出典と位置を記録する。\n3. 不足している条件は未確認として人に提示する。\n4. レビューを依頼して終了する。\n'
      : '## 確認手順\n\n1. プロジェクトと版を確認する。\n2. 資料の出典と位置を記録する。\n3. 判明した項目と未確認項目を分ける。\n'
    const descriptor = `---\nname: investigation-${kind}\ndescription: ${JSON.stringify(goal)}\n---\n\n# ${title}\n\n## 目的\n\n${goal}\n\n${body}`
    return { file, draft: { ...draft, files: { ...draft.files, [file]: descriptor } } }
  },
}
