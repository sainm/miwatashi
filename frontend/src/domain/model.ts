import type { ProcessAssessment } from './business'

export type Snapshot = { id: string; label: string; branch: 'current' | 'preview' | 'release' }
export type Project = { id: string; name: string; type: string; kb: string; snapshots: Snapshot[]; snapshotId: string; engineId: string; summary: string }
export type Context = { projectId: string; snapshotId: string; kb: string; engineId: string; engineVersion: string; refs: AssetRef[]; pluginIds: string[] }
export type SourceKind = '画面' | 'Java' | '設計書' | 'DB' | '共通部品'
export type Source = { id: string; name: string; kind: SourceKind; locator: string; path: string; excerpt: string; previous: string; note: string }
export type Evidence = Source & { context: Pick<Context, 'projectId' | 'snapshotId' | 'kb'> }
export type Relation = { from: string; to: string; kind: string }
export type TaskStatus = '確認済み' | '確認中' | '待機' | '取消'
export type Task = { id: string; title: string; note: string; status: TaskStatus }
export type Impact = '影響あり' | '可能性あり' | '未確認' | '影響なし'
export type Candidate = { sourceId: string; impact: Impact; reason: string }
export type Run = { id: string; threadId?: string; context: Context; objective: string; inputRef?: string; scenario: 'check' | 'diff' | 'recovery' | 'open'; status: '調査中' | '確定済み' | 'アーカイブ済み'; tasks: Task[]; candidates: Candidate[]; evidence: Evidence[]; conclusion: string; unresolved: string; businessImpact?: ProcessAssessment[]; history: { label: string; time: string; before?: string }[] }
export type Message = { id: string; role: 'user' | 'assistant'; text: string; runId?: string }
export type Thread = { id: string; projectId: string; title: string; messages: Message[] }
export type AssetRef = { id: string; version: number }
export type EngineConfig = { objective: string; layers: string; relations: string; dynamic: boolean; replan: boolean; steps: number; depth: number; viewpoints: string[]; evidence: string; completion: string; refs: AssetRef[] }
export type Engine = { id: string; name: string; active: string; versions: { id: string; config: EngineConfig }[]; draft: EngineConfig; validated?: string }
export type AssetKind = 'skill' | 'mcp' | 'agent'
export type FileMap = Record<string, string>
export type ToolDefinition = { name: string; description: string; input: string; output: string }
export type AssetDraft = { name: string; summary: string; files: FileMap; tools: ToolDefinition[]; endpoint: string; transport: string; agent?: { model: string; maxSteps: number; refs: AssetRef[] } }
export type Asset = { id: string; projectId: string; kind: AssetKind; mode: 'author' | 'connection'; draft: AssetDraft; versions: { number: number; data: AssetDraft }[]; validated?: string; trial?: string }
export type Plugin = { id: string; name: string; category: string; summary: string; permissions: string[]; dependencies: string[]; publisher: string; version: string }
export type MarketPackage = {
  plugin: Plugin; projectId: string; entries: { id: string; version: number; name: string; kind: AssetKind }[];
  state: '下書き' | '審査待ち' | '公開済み' | '差戻し'; comment: string;
}
export type Grant = { projectId: string; pluginId: string; enabled: boolean; version: string; permissions: string[] }
export type Submission = { id: string; runId: string; projectId: string; title: string; rationale: string; status: '審査待ち' | '承認済み' | '差戻し'; comment: string }
export type Settings = { provider: string; model: string; credentialRef: string; user: string; memory: boolean; compact: boolean }
export type State = { projectId: string; projects: Project[]; engines: Engine[]; threads: Thread[]; runs: Run[]; assets: Asset[]; grants: Grant[]; market: MarketPackage[]; submissions: Submission[]; settings: Settings; counter: number }
export const uid = () => crypto.randomUUID()
export const historyEntry = (label: string, before?: string) => ({ label, time: new Date().toISOString(), before })
export const activeConfig = (engine: Engine) => engine.versions.find(version => version.id === engine.active)?.config
export function projectContext(state: State, project: Project): Context {
  const engine = state.engines.find(item => item.id === project.engineId)
  return { projectId: project.id, snapshotId: project.snapshotId, kb: project.kb, engineId: project.engineId, engineVersion: engine?.active ?? '未設定',
    refs: engine ? activeConfig(engine)?.refs.filter(ref => state.assets.some(asset => asset.id === ref.id && asset.projectId === project.id)) ?? [] : [],
    pluginIds: state.grants.filter(grant => grant.projectId === project.id && grant.enabled).map(grant => grant.pluginId) }
}
export const sameSourceContext = (a: Evidence['context'], b: Evidence['context']) =>
  a.projectId === b.projectId && a.snapshotId === b.snapshotId && a.kb === b.kb
export const snapshotLabel = (project: Project, id: string) => project.snapshots.find(item => item.id === id)?.label ?? id
export const statusTone = (status: string) => ['確認済み','確定済み','公開済み','影響あり','承認済み','有効'].includes(status) ? 'green' : ['調査中','確認中','検証済み','審査待ち'].includes(status) ? 'blue' : ['未確認','可能性あり','下書き','差戻し'].includes(status) ? 'gold' : 'neutral'
