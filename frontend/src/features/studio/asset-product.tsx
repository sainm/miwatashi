import { useEffect, useMemo, useState } from 'react'
import { ArrowLeft, Bot, Braces, CloudUpload, CodeXml, FileText, FlaskConical, FolderTree, GitCompare, Play, Plug, Plus, RefreshCw, Save, Trash2, WandSparkles, Zap } from 'lucide-react'
import {
  createAsset,
  getAsset,
  getAssetSuggestion,
  listAssetReleases,
  listAssets,
  patchAsset,
  publishAssetRelease,
  suggestAsset,
  trialAsset,
  validateAsset,
} from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { Asset, AssetKind, AssetRelease, AssetSuggestion, AssetTrial, AssetValidation } from '../../api/schemas'
import { useProductProjects } from '../../app/product-projects'
import { go, href } from '../../app/store'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Diff, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, Tabs } from '../../ui/components'

type ToolRow = { name: string; description: string; input: string; output: string; readOnly?: boolean }
type RefRow = { id: number; version: number }
type AgentConfig = { model: string; maxSteps: number; refs: RefRow[] }
type RefOption = { asset: Asset; releases: AssetRelease[] }

const base = (kind: AssetKind) => ({ skill: '/skills', mcp: '/mcp', agent: '/agents' })[kind]
const display = (kind: AssetKind) => ({ skill: 'Skill', mcp: 'MCP', agent: 'Agent' })[kind]
const assetIcon = (kind: AssetKind) => ({ skill: Zap, mcp: Plug, agent: Bot })[kind]
const description = (kind: AssetKind) => kind === 'mcp'
  ? 'MCP サービスの Tool スキーマと実装を編集し、検証と隔離試行の記録を API で行います。'
  : kind === 'agent'
    ? 'Agent の指示、モデル、利用する公開版を編集し、検証と隔離試行の記録を API で行います。'
    : 'Skill の指示と補足ファイルを編集し、検証と隔離試行の記録を API で行います。'
const emptySchema = '{"type":"object","properties":{}}'

const text = (value: unknown) => (typeof value === 'string' ? value : '')
const texts = (value: unknown) => (Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [])
const numbers = (value: unknown) => (Array.isArray(value) ? value.filter((item): item is number => typeof item === 'number') : [])
const count = (value: unknown) => (typeof value === 'number' && Number.isFinite(value) ? value : 1)

function filesOf(draft: Record<string, unknown>): Record<string, string> {
  const files = draft.files
  if (!files || typeof files !== 'object' || Array.isArray(files)) return {}
  const entries = Object.entries(files as Record<string, unknown>).filter(([, content]) => typeof content === 'string')
  return Object.fromEntries(entries) as Record<string, string>
}

function toolsOf(draft: Record<string, unknown>): ToolRow[] {
  const tools = draft.tools
  if (!Array.isArray(tools)) return []
  return tools.filter((item): item is Record<string, unknown> => !!item && typeof item === 'object' && !Array.isArray(item))
    .map(item => ({ name: text(item.name), description: text(item.description), input: text(item.input), output: text(item.output), readOnly: item.readOnly === true }))
}

function agentOf(draft: Record<string, unknown>): AgentConfig {
  const agent = draft.agent
  const config = agent && typeof agent === 'object' && !Array.isArray(agent) ? (agent as Record<string, unknown>) : {}
  const refs = Array.isArray(config.refs) ? config.refs : []
  return {
    model: text(config.model),
    maxSteps: count(config.maxSteps),
    refs: refs
      .filter((item): item is Record<string, unknown> => !!item && typeof item === 'object' && !Array.isArray(item))
      .map(item => ({ id: Number(item.id), version: Number(item.version) }))
      .filter(ref => Number.isInteger(ref.id) && Number.isInteger(ref.version) && ref.id > 0 && ref.version > 0),
  }
}

/** 隔離試行の起動宣言。未宣言なら command は空文字。 */
type RuntimeConfig = { command: string; args: string }

function runtimeOf(draft: Record<string, unknown>): RuntimeConfig {
  const runtime = draft.runtime
  const config = runtime && typeof runtime === 'object' && !Array.isArray(runtime) ? (runtime as Record<string, unknown>) : {}
  const args = Array.isArray(config.args) ? config.args.filter((item): item is string => typeof item === 'string') : []
  return { command: text(config.command), args: args.join(' ') }
}

/** SKILL.md／AGENT.md の frontmatter に入れる名前。英小文字・数字・ハイフンだけにする。 */
function slug(name: string, fallback: string): string {
  const value = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '')
  return value || fallback
}

function blankDraft(kind: AssetKind, name: string): Record<string, unknown> {
  if (kind === 'skill') {
    return {
      name,
      summary: '',
      files: { 'SKILL.md': `---\nname: ${slug(name, 'new-skill')}\ndescription: \n---\n\n# ${name}\n` },
    }
  }
  if (kind === 'mcp') {
    return {
      name,
      summary: '',
      mode: 'author',
      tools: [{ name: 'searchDocuments', description: '', input: emptySchema, output: emptySchema }],
      files: { 'src/index.ts': '// 実装\n' },
    }
  }
  return {
    name,
    summary: '',
    agent: { model: 'codex', maxSteps: 12, refs: [] },
    files: { 'AGENT.md': `---\nname: ${slug(name, 'new-agent')}\ndescription: \n---\n\n# ${name}\n` },
  }
}

function validPath(path: string): boolean {
  return path.length > 0
    && path.length <= 200
    && !path.startsWith('/')
    && !path.includes('\\')
    && !/[\u0000-\u001f]/.test(path)
    && !path.split('/').some(segment => segment.length === 0 || segment === '.' || segment === '..')
}

async function loadRefOptions(projectId: string, signal: AbortSignal): Promise<RefOption[]> {
  const all = await listAssets(projectId, undefined, signal)
  const candidates = all.filter(item => item.kind !== 'agent')
  const options = await Promise.all(candidates.map(async asset => ({
    asset,
    releases: await listAssetReleases(projectId, asset.id, signal),
  })))
  return options.filter(option => option.releases.length > 0)
}

export function AssetStudioProduct({ kind, id }: { kind: AssetKind; id?: string }) {
  const product = useProductProjects()
  const projectId = product.projectId
  const [assets, setAssets] = useState<Asset[]>([])
  const [asset, setAsset] = useState<Asset | null>(null)
  const [draft, setDraft] = useState<Record<string, unknown>>({})
  const [releases, setReleases] = useState<AssetRelease[]>([])
  const [validation, setValidation] = useState<AssetValidation | null>(null)
  const [trial, setTrial] = useState<AssetTrial | null>(null)
  const [suggestion, setSuggestion] = useState<AssetSuggestion | null>(null)
  const [refOptions, setRefOptions] = useState<RefOption[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [tab, setTab] = useState(kind === 'mcp' ? 'schema' : 'file')
  const [path, setPath] = useState('')
  const [toolIndex, setToolIndex] = useState(0)
  const [dialog, setDialog] = useState<'create' | 'file' | 'publish'>()
  const [name, setName] = useState('')
  const [newPath, setNewPath] = useState('')
  const [instruction, setInstruction] = useState('')
  const [runtimeProfile, setRuntimeProfile] = useState(kind === 'mcp' ? 'isolated-worker' : 'codex-app-server')
  const [trialInput, setTrialInput] = useState('')
  const [includeTrialMcp, setIncludeTrialMcp] = useState(false)

  useEffect(() => {
    if (!projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        if (!id) {
          const list = await listAssets(projectId, kind, controller.signal)
          if (controller.signal.aborted) return
          setAssets(list)
          setAsset(null)
          setDraft({})
          setReleases([])
          setValidation(null)
          setTrial(null)
          setSuggestion(null)
          setRefOptions([])
          return
        }
        const detail = await getAsset(projectId, Number(id), controller.signal)
        if (controller.signal.aborted) return
        const [releaseList, options] = await Promise.all([
          listAssetReleases(projectId, detail.id, controller.signal),
          kind === 'agent' ? loadRefOptions(projectId, controller.signal) : Promise.resolve([] as RefOption[]),
        ])
        if (controller.signal.aborted) return
        setAsset(detail)
        setDraft(detail.draft)
        setReleases(releaseList)
        setRefOptions(options)
        // 検証・試行・草案生成の結果は取得 API がないため、再読み込みで捨てる。
        setValidation(null)
        setTrial(null)
        setSuggestion(null)
        setPath(Object.keys(filesOf(detail.draft))[0] ?? '')
        setToolIndex(0)
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, id, kind, token])

  // 対象が変わったときだけ操作結果の通知を捨てる。再読み込みでは保持する。
  useEffect(() => {
    setNotice('')
    setActionError('')
    setIncludeTrialMcp(false)
  }, [projectId, id])

  const dirty = useMemo(() => asset !== null && JSON.stringify(draft) !== JSON.stringify(asset.draft), [draft, asset])
  const validated = validation !== null && asset !== null && validation.revision === asset.revision && validation.result === 'passed'
  const trialPassed = trial !== null && asset !== null && validation !== null
    && trial.revision === asset.revision && trial.result === 'passed' && trial.contentHash === validation.contentHash
  const problems = texts(validation?.detail.problems)
  const dependencyIds = numbers(validation?.detail.dependencyIds)
  const files = filesOf(draft)
  const tools = toolsOf(draft)
  const agent = agentOf(draft)
  const hasMcpDependency = kind === 'agent' && agent.refs.some(ref =>
    refOptions.some(option => option.asset.id === ref.id && option.asset.kind === 'mcp'))
  const runtime = runtimeOf(draft)
  const connection = text(draft.mode) === 'connection'
  const currentTool = tools[toolIndex]
  const latestRelease = releases[0] ?? null
  const publishHint = dirty ? '下書きを保存してください。'
    : !validated ? 'この revision の検証に合格してください。'
    : !trialPassed ? '隔離試行が成功するまで公開できません。'
    : ''
  const canPublish = publishHint === ''
  const tabs = [
    ...(kind === 'mcp' && !connection ? [{ id: 'schema', label: 'Tool スキーマ', icon: Braces }] : []),
    { id: 'file', label: kind === 'mcp' ? 'コード編集' : 'ファイル編集', icon: CodeXml },
    { id: 'metadata', label: connection ? '接続設定' : kind === 'agent' ? '実行設定' : '基本情報', icon: FileText },
    { id: 'diff', label: '差分・公開版', icon: GitCompare },
  ]
  // モード切替で今のタブが消えた場合はファイル編集に戻す。
  const activeTab = tabs.some(item => item.id === tab) ? tab : 'file'

  function edit(change: Record<string, unknown>) {
    setDraft(current => ({ ...current, ...change }))
    setNotice('')
    setActionError('')
  }

  async function run(action: string, task: () => Promise<void>) {
    if (pending) return
    setPending(action)
    setActionError('')
    setNotice('')
    try {
      await task()
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPending('')
    }
  }

  function save() {
    if (!asset || !projectId) return
    void run('save', async () => {
      const updated = await patchAsset(projectId, asset.id, { revision: asset.revision, draft })
      setAsset(updated)
      setDraft(updated.draft)
      setAssets(list => list.map(item => (item.id === updated.id ? updated : item)))
      setNotice(`下書きを保存しました（revision ${updated.revision}）。公開するには再検証が必要です。`)
    })
  }

  function check() {
    if (!asset || !projectId) return
    void run('validate', async () => {
      const result = await validateAsset(projectId, asset.id, asset.revision)
      setValidation(result)
      setNotice(result.result === 'passed' ? '検証に合格しました。' : '検証に不合格です。問題を修正して再検証してください。')
    })
  }

  function runTrial() {
    if (!asset || !projectId) return
    const optedIn = hasMcpDependency && includeTrialMcp
    setIncludeTrialMcp(false)
    void run('trial', async () => {
      const result = await trialAsset(projectId, asset.id, {
        revision: asset.revision,
        runtimeProfile: runtimeProfile.trim(),
        input: trialInput.trim(),
        includeReadOnlyMcp: optedIn,
      })
      setTrial(result)
      const reason = text(result.detail.message) || text(result.detail.reason)
      setNotice(result.result === 'passed'
        ? 'この revision の試行に成功しました。検証結果とあわせて公開できます。'
        : result.result === 'blocked'
          ? `試行は実行されませんでした。${reason}`.trim()
          : '隔離試行に失敗しました。')
    })
  }

  const suggestionId = suggestion?.id
  const activeSuggestion = suggestion?.state === 'queued' || suggestion?.state === 'running'
  useEffect(() => {
    if (!projectId || !asset || !suggestionId || !activeSuggestion) return
    const controller = new AbortController()
    let timer: number | undefined
    const assetId = asset.id
    function poll() {
      if (!projectId || !suggestionId) return
      getAssetSuggestion(projectId, assetId, suggestionId, controller.signal).then(result => {
        if (controller.signal.aborted) return
        setSuggestion(result)
        if (result.state === 'queued' || result.state === 'running') timer = window.setTimeout(poll, 1000)
      }).catch(cause => { if (!controller.signal.aborted) setActionError(describeApiError(cause)) })
    }
    timer = window.setTimeout(poll, 1000)
    return () => {
      controller.abort()
      window.clearTimeout(timer)
    }
  }, [projectId, asset, suggestionId, activeSuggestion])

  function suggest() {
    if (!asset || !projectId || !instruction.trim()) return
    void run('suggest', async () => {
      const result = await suggestAsset(projectId, asset.id, { baseRevision: asset.revision, instruction: instruction.trim() })
      setSuggestion(result.data)
      setInstruction('')
      setNotice(result.data.state === 'failed'
        ? `草案生成に失敗しました（${result.data.failureCode ?? 'unknown'}）。`
        : '草案生成の依頼を受け付けました。')
    })
  }

  function publish() {
    if (!asset || !projectId) return
    void run('publish', async () => {
      const result = await publishAssetRelease(projectId, asset.id, { revision: asset.revision, dependencyIds })
      setDialog(undefined)
      setNotice(`release ${result.data.releaseNo} を公開しました。`)
      setToken(current => current + 1)
    })
  }

  function create() {
    if (!projectId || !name.trim()) return
    void run('create', async () => {
      const trimmed = name.trim()
      const result = await createAsset(projectId, { kind, name: trimmed, draft: blankDraft(kind, trimmed) })
      setDialog(undefined)
      setName('')
      go(`${base(kind)}/${result.data.id}`)
      setToken(current => current + 1)
    })
  }

  function addFile() {
    const target = newPath.trim()
    if (!validPath(target) || Object.hasOwn(files, target)) {
      setActionError('未使用の相対パスを入力してください。')
      return
    }
    edit({ files: { ...files, [target]: '' } })
    setPath(target)
    setTab('file')
    setNewPath('')
    setDialog(undefined)
  }

  function setRefs(refs: RefRow[]) {
    edit({ agent: { ...agent, refs } })
  }

  /** 起動宣言を更新する。コマンド未選択なら宣言なし（null）として送る。 */
  function setRuntime(command: string, argsText: string) {
    const args = argsText.split(/\s+/).filter(Boolean)
    edit({ runtime: command ? { command, args } : null })
  }

  function setTool(index: number, change: Partial<ToolRow>) {
    edit({ tools: tools.map((item, position) => (position === index ? { ...item, ...change } : item)) })
  }

  const header = <PageHeader title={`${display(kind)} Studio`} description={description(kind)} actions={<>
    {id && <LinkButton to={base(kind)} icon={ArrowLeft}>{display(kind)} 一覧</LinkButton>}
    <Button icon={RefreshCw} disabled={loading || pending !== ''} onClick={() => setToken(current => current + 1)}>再読み込み</Button>
    {!id && <Button icon={Plus} tone="primary" disabled={pending !== ''} onClick={() => { setName(''); setDialog('create') }}>{display(kind)} を作成</Button>}
  </>}/>

  const createDialog = dialog === 'create' ? <Modal title={`${display(kind)} を作成`} close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={pending !== '' || !name.trim()} onClick={create}>作成</Button>}>
    <Field label="名前"><input autoFocus value={name} onChange={event => setName(event.target.value)}/></Field>
    <Notice>空の下書きを作成します。名前と概要、必須ファイルを編集して検証すると公開候補になります。</Notice>
  </Modal> : null

  if (!projectId) {
    return <>
      <PageHeader title={`${display(kind)} Studio`} description={description(kind)}/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
  }
  if (loading) return <>{header}<div className="panel-body" role="status">読み込み中…</div></>
  if (error) return <>{header}<div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div></>

  if (!id) {
    return <>
      {header}
      {actionError && <Notice tone="red">{actionError}</Notice>}
      {notice && <Notice tone="green">{notice}</Notice>}
      <div className="page-grid management-layout">
        <Panel title={`${display(kind)} 一覧`} icon={assetIcon(kind)} action={<Badge tone="blue">{assets.length} 件</Badge>}>
          {assets.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>名前 / 概要</th><th>revision</th><th>公開版</th><th>更新日時</th><th>操作</th></tr></thead><tbody>
            {assets.map(item => <tr key={item.id}>
              <td><a className="table-link" href={href(`${base(kind)}/${item.id}`)} onClick={event => { event.preventDefault(); go(`${base(kind)}/${item.id}`) }}>{text(item.draft.name) || item.name}</a><small className="block muted">{text(item.draft.summary) || '概要未記入'}</small></td>
              <td><code>{item.revision}</code></td>
              <td><Badge tone={item.latestReleaseId ? 'green' : 'neutral'}>{item.latestReleaseId ? '公開済み' : '未公開'}</Badge></td>
              <td><small className="muted">{formatDateTime(item.updatedAt)}</small></td>
              <td><LinkButton to={`${base(kind)}/${item.id}`}>編集</LinkButton></td>
            </tr>)}
          </tbody></table></div> : <Empty title={`${display(kind)} がありません`}><Button icon={Plus} onClick={() => { setName(''); setDialog('create') }}>最初の {display(kind)} を作成</Button></Empty>}
        </Panel>
        <aside className="side-stack">
          <Panel title="公開の条件" icon={FlaskConical}><div className="panel-body">
            <p>公開には、同じ revision・同じ内容ハッシュでの検証合格と隔離試行の成功の両方が必要です。</p>
            <Notice>必要なモデル、隔離環境、読み取り専用接続が未設定の場合は試行できず、公開されません。</Notice>
          </div></Panel>
        </aside>
      </div>
      {createDialog}
    </>
  }

  if (!asset) {
    return <>
      {header}
      <Empty title="対象が見つかりません"><LinkButton to={base(kind)}>一覧へ</LinkButton></Empty>
    </>
  }

  const context = <div className="context-strip">
    <span>{(() => { const Icon = assetIcon(kind); return <Icon size={16}/> })()}<strong>{asset.name}</strong></span>
    <span>プロジェクト {projectId}</span>
    <span>revision <code>{asset.revision}</code></span>
    <span>公開版 <code>{latestRelease ? `release ${latestRelease.releaseNo}` : 'なし'}</code></span>
    <Badge tone={dirty ? 'gold' : 'blue'}>{dirty ? '未保存の変更あり' : '保存済み'}</Badge>
    <Badge tone={validated ? 'green' : 'neutral'}>{validated ? '検証済み' : '未検証'}</Badge>
    <Badge tone={trialPassed ? 'green' : trial ? 'gold' : 'neutral'}>{trialPassed ? '試行済み' : trial ? `試行 ${trial.result}` : '未試行'}</Badge>
  </div>

  return <>
    {header}
    {context}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="editor-layout">
      <aside className="side-stack">
        <Panel title="ファイル" icon={FolderTree} action={<Button icon={Plus} aria-label="ファイルを追加" onClick={() => { setNewPath(''); setDialog('file') }}/>}>
          {Object.keys(files).length ? Object.keys(files).map(item => <div className="editable-row" key={item}>
            <button type="button" className={`file-row ${item === path && activeTab === 'file' ? 'active-row' : ''}`} onClick={() => { setPath(item); setTab('file') }}><FileText size={15}/><span>{item}</span></button>
            <Button icon={Trash2} aria-label={`${item} を削除`} onClick={() => {
              const next = { ...files }
              delete next[item]
              edit({ files: next })
              if (path === item) setPath(Object.keys(next)[0] ?? '')
            }}/>
          </div>) : <div className="panel-body"><Notice>ファイルを追加してください。</Notice></div>}
        </Panel>
        {kind === 'mcp' && !connection && <Panel title="Tools" icon={Braces} action={<Button icon={Plus} aria-label="Tool を追加" onClick={() => {
          edit({ tools: [...tools, { name: `tool_${tools.length + 1}`, description: '', input: emptySchema, output: emptySchema }] })
          setToolIndex(tools.length)
          setTab('schema')
        }}/>}>
          {tools.length ? tools.map((item, index) => <button type="button" className={`file-row ${index === toolIndex && activeTab === 'schema' ? 'active-row' : ''}`} key={index} onClick={() => { setToolIndex(index); setTab('schema') }}><Braces size={15}/><span>{item.name || '名称未入力'}</span></button>) : <div className="panel-body"><Notice>Tool を追加してください。</Notice></div>}
        </Panel>}
      </aside>
      <div className="side-stack editor-center">
        <Tabs label="制作タブ" items={tabs} current={activeTab} onChange={setTab}/>
        {activeTab === 'file' && <Panel title={path || 'ファイル編集'} icon={CodeXml}>
          {path && Object.hasOwn(files, path) ? <div className="editor-surface">
            <div className="editor-gutter" aria-hidden>{Array.from({ length: Math.max(20, files[path].split('\n').length) }, (_, index) => <span key={index}>{index + 1}</span>)}</div>
            <textarea spellCheck={false} aria-label="ファイルの内容" value={files[path]} onChange={event => edit({ files: { ...files, [path]: event.target.value } })} onScroll={event => { const gutter = event.currentTarget.previousElementSibling; if (gutter) gutter.scrollTop = event.currentTarget.scrollTop }}/>
          </div> : <Empty title="編集するファイルを選択してください"/>}
        </Panel>}
        {activeTab === 'schema' && kind === 'mcp' && !connection && <Panel title="Tool の定義" icon={Braces}>
          {currentTool ? <div className="form-rows">
            <Field label="Tool 名"><input value={currentTool.name} onChange={event => setTool(toolIndex, { name: event.target.value })}/></Field>
            <Field label="Tool の説明"><input value={currentTool.description} onChange={event => setTool(toolIndex, { description: event.target.value })}/></Field>
            <Field label="調査用の読み取り専用 Tool" hint="正式調査では運用者が固定版を許可した場合だけ実行します。入出力は additionalProperties: false のフラットな object にしてください。">
              <input type="checkbox" checked={currentTool.readOnly === true} onChange={event => setTool(toolIndex, { readOnly: event.target.checked })}/>
            </Field>
            <Field label="入力 JSON Schema"><textarea className="mono" rows={6} aria-label="入力 JSON Schema" spellCheck={false} value={currentTool.input} onChange={event => setTool(toolIndex, { input: event.target.value })}/></Field>
            <Field label="出力 JSON Schema"><textarea className="mono" rows={5} aria-label="出力 JSON Schema" spellCheck={false} value={currentTool.output} onChange={event => setTool(toolIndex, { output: event.target.value })}/></Field>
            <Button icon={Trash2} onClick={() => { edit({ tools: tools.filter((_, index) => index !== toolIndex) }); setToolIndex(0) }}>この Tool を削除</Button>
          </div> : <Empty title="Tool を追加してください"/>}
        </Panel>}
        {activeTab === 'metadata' && <Panel title={connection ? '接続設定' : kind === 'agent' ? 'Agent の実行設定' : '基本情報'} icon={FileText}>
          <div className="form-rows">
            <Field label="名前（草案）" hint={`一覧に出す名前は作成時の「${asset.name}」です。`}><input value={text(draft.name)} onChange={event => edit({ name: event.target.value })}/></Field>
            <Field label="概要"><textarea rows={4} value={text(draft.summary)} onChange={event => edit({ summary: event.target.value })}/></Field>
            {kind === 'mcp' && <>
              <Field label="モード"><select value={connection ? 'connection' : 'author'} onChange={event => edit({ mode: event.target.value })}><option value="author">author（Tool と実装を定義）</option><option value="connection">connection（既存サービスを参照）</option></select></Field>
              {connection
                ? <Field label="接続先の参照名" hint="実 URL や認証情報は入力しません。"><input value={text(draft.endpoint)} onChange={event => edit({ endpoint: event.target.value })}/></Field>
                : <>
                  <Notice>author では重複しない Tool 名・説明・入出力 Schema と、src/ 配下の実装ファイルが必要です。</Notice>
                  <Field label="起動コマンド" hint="隔離試行で実際に起動するコマンド。宣言しないと試行は blocked になります。">
                    <select value={runtime.command} onChange={event => setRuntime(event.target.value, runtime.args)}>
                      <option value="">未宣言</option>
                      <option value="node">node</option>
                      <option value="python3">python3</option>
                    </select>
                  </Field>
                  <Field label="起動引数" hint="先頭は files にある起動ファイル。空白区切り。例：src/index.mjs --stdio">
                    <input value={runtime.args} onChange={event => setRuntime(runtime.command, event.target.value)} placeholder="src/index.mjs"/>
                  </Field>
                </>}
            </>}
            {kind === 'agent' && <>
              <Field label="モデル参照" hint="codex は接続先の既定モデル。別名を指定した場合は運用者の設定と一致する必要があります。"><input value={agent.model} onChange={event => edit({ agent: { ...agent, model: event.target.value } })}/></Field>
              <Field label="最大ステップ数" hint="調査の補足実行にも適用します。この接続では公開 Skill のみを読み込み、MCP は自動実行しません。"><input type="number" min={1} max={100} value={agent.maxSteps} onChange={event => edit({ agent: { ...agent, maxSteps: Number(event.target.value) } })}/></Field>
              <div className="asset-refs"><h3>利用する公開版</h3>
                {refOptions.length ? refOptions.map(option => <Field label={`${text(option.asset.draft.name) || option.asset.name} の利用版`} key={option.asset.id}>
                  <select value={agent.refs.find(ref => ref.id === option.asset.id)?.version ?? ''} onChange={event => {
                    const others = agent.refs.filter(ref => ref.id !== option.asset.id)
                    setRefs(event.target.value ? [...others, { id: option.asset.id, version: Number(event.target.value) }] : others)
                  }}>
                    <option value="">利用しない</option>
                    {option.releases.map(release => <option key={release.id} value={release.releaseNo}>v{release.releaseNo}</option>)}
                  </select>
                </Field>) : <Notice>選択できる公開版はありません。先に Skill または MCP を公開してください。</Notice>}
                {agent.refs.filter(ref => !refOptions.some(option => option.asset.id === ref.id)).map(ref => <div className="editable-row" key={`${ref.id}-${ref.version}`}>
                  <Badge tone="gold">未確認の参照</Badge>
                  <span>asset {ref.id} · v{ref.version}</span>
                  <Button icon={Trash2} aria-label={`asset ${ref.id} の参照を削除`} onClick={() => setRefs(agent.refs.filter(item => !(item.id === ref.id && item.version === ref.version)))}/>
                </div>)}
              </div>
            </>}
          </div>
        </Panel>}
        {activeTab === 'diff' && <>
          <Panel title="編集内容の差分" icon={GitCompare}><div className="panel-body">
            <Diff before={latestRelease ? JSON.stringify(latestRelease.content, null, 2) : ''} after={JSON.stringify(draft, null, 2)}/>
          </div></Panel>
          <Panel title="公開版" icon={CloudUpload}>
            {releases.length ? releases.map(release => <div key={release.id} className="side-record">
              <strong>release {release.releaseNo}</strong>
              <small className="muted">revision {release.revision} ／ {formatDateTime(release.publishedAt)}</small>
              {release.dependencyIds.length ? <small className="muted">依存版 {release.dependencyIds.join('、')}</small> : null}
              <Button onClick={() => { edit(release.content); setPath(Object.keys(filesOf(release.content))[0] ?? ''); setTab('file') }}>下書きに復元</Button>
            </div>) : <div className="panel-body"><Notice>まだ公開していません。</Notice></div>}
          </Panel>
        </>}
      </div>
      <aside className="side-stack editor-side">
        <Panel title="検証結果" icon={FlaskConical}><div className="panel-body">
          {validation && validation.revision !== asset.revision && <Notice tone="gold">検証結果は revision {validation.revision} のものです。現在の revision {asset.revision} で再検証してください。</Notice>}
          {problems.length ? <Notice tone="red">{problems.map((problem, index) => <div key={index}>{problem}</div>)}</Notice>
            : validated ? <Notice tone="green">revision {asset.revision} の検証に合格しました。</Notice>
            : <Notice>下書きを保存して検証すると、問題をここに表示します。</Notice>}
          {validation && <small className="muted">検証日時 {formatDateTime(validation.createdAt)} ／ hash {validation.contentHash.slice(0, 12)}…</small>}
          {dependencyIds.length > 0 && <small className="muted">依存する公開版 {dependencyIds.join('、')}</small>}
        </div></Panel>
        <Panel title="隔離試行" icon={Play}><div className="panel-body">
          <Field label="実行プロファイル"><input value={runtimeProfile} onChange={event => setRuntimeProfile(event.target.value)}/></Field>
          <Field label="テスト入力"><textarea rows={3} value={trialInput} onChange={event => setTrialInput(event.target.value)} placeholder="例：入力チェックの変更を確認する"/></Field>
          {hasMcpDependency && <label className="filter-row">
            <input type="checkbox" checked={includeTrialMcp} onChange={event => setIncludeTrialMcp(event.target.checked)}/>
            固定した読み取り専用 MCP にテスト入力を送って組合せを試行する
          </label>}
          <Button icon={Play} disabled={pending !== '' || dirty || !trialInput.trim() || !runtimeProfile.trim()} onClick={runTrial}>試行を記録</Button>
          {trial && <Notice tone={trial.result === 'passed' ? 'green' : trial.result === 'blocked' ? 'gold' : 'red'}>
            結果 {trial.result} ／ {text(trial.detail.message) || text(trial.detail.reason) || '詳細なし'}
            {trial.detail.trialMode === 'agent_readonly_mcp' && <div>組合せ試行 ／ MCP 版 {Number(trial.detail.mcpReleaseId) || '—'} ／ {text(trial.detail.mcpTool) || '—'}</div>}
            {trial.detail.trialMode === 'model_text' && <div>モデル試行（ツール利用なし）</div>}
            {trial.detail.trialMode === 'mcp_isolated' && <div>隔離ツール試行（MCP の実装）</div>}
            {text(trial.detail.answer) && <pre className="note-block">{text(trial.detail.answer)}</pre>}
            <div><small className="muted">{formatDateTime(trial.createdAt)} ／ hash {trial.contentHash.slice(0, 12)}…</small></div>
          </Notice>}
        </div></Panel>
        <Panel title="AI 草案生成" icon={WandSparkles}><div className="panel-body">
          <Field label="依頼する内容"><textarea rows={3} value={instruction} onChange={event => setInstruction(event.target.value)} placeholder="例：画面仕様から確認観点を抽出する"/></Field>
          <Button icon={WandSparkles} disabled={pending !== '' || dirty || !instruction.trim()} onClick={suggest}>草案生成を依頼</Button>
          {suggestion && <Notice tone={suggestion.state === 'succeeded' ? 'green' : 'gold'}>
            状態 {suggestion.state} ／ {suggestion.failureCode ?? '失敗コードなし'}
            <div><small className="muted">{formatDateTime(suggestion.createdAt)}</small></div>
            {suggestion.proposal && <>
              <details><summary>生成された草案を確認</summary><pre className="note-block">{JSON.stringify(suggestion.proposal, null, 2)}</pre></details>
              <Button disabled={dirty || suggestion.baseRevision !== asset.revision} onClick={() => {
                if (suggestion.proposal) edit(suggestion.proposal)
              }}>草案をエディターに反映</Button>
            </>}
          </Notice>}
        </div></Panel>
      </aside>
    </div>
    <div className="page-actions">
      <Button icon={Save} disabled={pending !== '' || !dirty} onClick={save}>下書きを保存</Button>
      <Button icon={FlaskConical} disabled={pending !== '' || dirty} onClick={check}>検証を実行</Button>
      <Button icon={CloudUpload} tone="primary" disabled={pending !== '' || !canPublish} onClick={() => setDialog('publish')}>公開候補を確認</Button>
    </div>
    {publishHint && <div className="panel-body"><Notice>{publishHint}</Notice></div>}
    {dialog === 'file' && <Modal title="編集ファイルを追加" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!newPath.trim()} onClick={addFile}>ファイルを作成</Button>}>
      <Field label="ファイルパス"><input value={newPath} onChange={event => setNewPath(event.target.value)} placeholder={kind === 'mcp' ? 'src/tool.ts' : 'references/追加資料.md'}/></Field>
      <Notice>相対パスで指定します。`..` と絶対パスは使えません。</Notice>
    </Modal>}
    {dialog === 'publish' && <Modal title={`${display(kind)} を公開`} close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={pending !== ''} onClick={publish}>確認して公開</Button>}>
      <p>{asset.name} の revision {asset.revision} を新しい公開版として記録します。公開した版は Engine の検証と市場の申請から参照できます。</p>
      {dependencyIds.length > 0 && <Notice>依存する公開版: {dependencyIds.join('、')}</Notice>}
      <Diff before={latestRelease ? JSON.stringify(latestRelease.content, null, 2) : ''} after={JSON.stringify(draft, null, 2)}/>
    </Modal>}
    {createDialog}
  </>
}
