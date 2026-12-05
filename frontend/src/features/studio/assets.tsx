import { useState } from 'react'
import { ArrowLeft, Bot, Braces, CloudUpload, CodeXml, FilePlus, FileText, FlaskConical, FolderTree, GitCompare, Layers3, Play, Plug, Plus, Save, WandSparkles, Zap } from 'lucide-react'
import { authoring, validate } from '../../demo/adapters'
import { uid } from '../../domain/model'
import type { Asset, AssetDraft, AssetKind, ToolDefinition } from '../../domain/model'
import { newDraft } from '../../demo/fixtures'
import { go, href, useStore } from '../../app/store'
import { Badge, Button, Diff, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, SearchBox, Tabs, download } from '../../ui/components'

const base = (kind: AssetKind) => ({ skill: '/skills', mcp: '/mcp', agent: '/agents' })[kind]
const display = (kind: AssetKind) => ({ skill: 'Skill', mcp: 'MCP', agent: 'Agent' })[kind]
const assetIcon = (kind: AssetKind) => ({ skill: Zap, mcp: Plug, agent: Bot })[kind]
export function AssetList({ kind }: { kind: AssetKind }) {
  const { state, project, setState } = useStore()
  const [search, setSearch] = useState('')
  const [status, setStatus] = useState('')
  const [create, setCreate] = useState<Asset['mode']>()
  const [name, setName] = useState('')
  const [summary, setSummary] = useState('')
  const [objective, setObjective] = useState('')
  const [file, setFile] = useState<File>()
  const [error, setError] = useState('')
  const items = state.assets.filter(item => item.kind === kind && item.projectId === project.id && `${item.draft.name} ${item.draft.summary}`.toLowerCase().includes(search.toLowerCase()) && (!status || (status === 'published') === !!item.versions.length))
  const label = display(kind)
  function open(mode: Asset['mode']) { setCreate(mode); setName(''); setSummary(''); setObjective(''); setFile(undefined); setError('') }
  async function add() {
    if (!create || !name.trim()) return
    let draft = { ...newDraft(kind, create), name: name.trim(), summary: summary.trim() || objective.trim() }
    if (objective.trim() && create === 'author') draft = authoring.propose(kind, draft, objective).draft
    if (file) {
      if (file.size > 256 * 1024) { setError('256 KB 以下のテキストファイルを選択してください。'); return }
      try { draft.files[kind === 'mcp' ? `src/${file.name}` : kind === 'agent' ? 'AGENT.md' : 'SKILL.md'] = await file.text() }
      catch { setError('ファイルを読み込めませんでした。'); return }
    }
    const asset: Asset = { id: uid(), kind, projectId: project.id, mode: create, draft, versions: [] }
    setState(old => ({ ...old, assets: [asset, ...old.assets] }))
    setCreate(undefined)
    go(`${base(kind)}/${asset.id}/edit`)
  }
  return <>
    <PageHeader title={`${label} Studio`} description={kind === 'mcp' ? '調査に使う MCP サービスとツールを作成し、接続設定を管理します。' : kind === 'agent' ? '調査の指示、モデル、利用する Skill／MCP の版を定義して Agent を作成します。' : '調査に使う Skill の作成、検証、バージョン管理を行います。'}
      actions={<>{kind === 'mcp' && <Button icon={Plug} onClick={() => open('connection')}>既存サービスを追加</Button>}<Button tone="primary" icon={Plus} onClick={() => open('author')}>{kind === 'mcp' ? '新規 MCP サービス' : `新規 ${label}`}</Button></>}/>
    <div className="page-grid management-layout">
      <Panel title={kind === 'mcp' ? 'MCP サービス一覧' : `${label} 一覧`} icon={assetIcon(kind)} action={<Badge tone="gold">デモ</Badge>}>
        <div className="toolbar"><SearchBox label={`${label} を検索`} value={search} onChange={setSearch}/><select aria-label="公開状況" value={status} onChange={event => setStatus(event.target.value)}><option value="">すべての状態</option><option value="draft">下書きのみ</option><option value="published">公開済み</option></select></div>
        {items.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>名前 / 概要</th><th>状態</th><th>公開版</th><th>操作</th></tr></thead><tbody>{items.map(item => <tr key={item.id}><td><a className="table-link" href={href(`${base(kind)}/${item.id}/edit`)}>{item.draft.name}</a><small className="block muted">{item.draft.summary || '概要未記入'}</small></td><td><Badge tone={item.versions.length ? 'green' : 'gold'}>{item.versions.length ? '公開済み・デモ' : '下書き'}</Badge></td><td>{item.versions.length ? `v${item.versions.at(-1)?.number}` : '—'}</td><td><LinkButton to={`${base(kind)}/${item.id}/edit`}>{item.mode === 'connection' ? '接続設定' : '編集'}</LinkButton></td></tr>)}</tbody></table></div> : <Empty title={`該当する ${label} がありません`}/>}
      </Panel>
      <aside className="side-stack"><Panel title="利用範囲" icon={Layers3}><dl className="key-values"><dt>プロジェクト</dt><dd>{project.name}</dd><dt>配置先</dt><dd>ローカルデモ</dd></dl><div className="panel-footer"><LinkButton to="/engines">エンジンの参照を確認</LinkButton></div></Panel>
        <Panel title={kind === 'mcp' ? '接続と試行' : '検証と公開'} icon={FlaskConical}><div className="panel-body"><p>{kind === 'mcp' ? '接続先は参照名で記録します。試行では固定の応答を使用します。' : '下書きのファイルを編集し、形式を確認できます。公開した版はエンジンから選択できます。'}</p><Badge tone="gold">すべてデモ</Badge></div></Panel></aside>
    </div>
    {create && <Modal title={create === 'connection' ? '既存サービスの接続設定を追加' : `${label} を作成`} close={() => setCreate(undefined)} actions={<Button disabled={!name.trim()} tone="primary" onClick={() => void add()}>下書きを作成（デモ）</Button>}>
      <Field label="名前"><input autoFocus value={name} onChange={event => setName(event.target.value)}/></Field><Field label="概要"><textarea rows={3} value={summary} onChange={event => setSummary(event.target.value)}/></Field>
      {create === 'author' && <Field label="AI に伝える要件（任意）" hint="デモでは入力を基にテンプレートから下書きを生成します。"><textarea rows={3} value={objective} onChange={event => setObjective(event.target.value)} placeholder="例：設計書を読み、変更の影響と根拠をまとめる"/></Field>}
      {create === 'author' && <Field label="テキストファイルを取り込む（任意）" hint={kind === 'mcp' ? 'src/ の編集ファイルとして取り込みます。' : kind === 'agent' ? 'AGENT.md として取り込みます。' : 'SKILL.md として取り込みます。'}><input type="file" accept={kind !== 'mcp' ? '.md,.txt' : '.rs,.ts,.py,.txt'} onChange={event => setFile(event.target.files?.[0])}/></Field>}
      {error && <Notice tone="red">{error}</Notice>}
    </Modal>}
  </>
}

export function AssetEditor({ id, kind }: { id: string; kind: AssetKind }) {
  const { state, project } = useStore()
  const asset = state.assets.find(item => item.id === id && item.kind === kind && item.projectId === project.id)
  if (!asset) return <><PageHeader title={`${display(kind)} の作成・編集`} description="プロジェクト内の編集ファイルを開きます。"/><Empty title="このプロジェクトに対象はありません"><LinkButton to={base(kind)}>一覧へ</LinkButton></Empty></>
  return <Editor asset={asset}/>
}

function Editor({ asset }: { asset: Asset }) {
  const { state, project, setState, notify } = useStore()
  const { draft, kind } = asset
  const connection = asset.mode === 'connection'
  const [tab, setTab] = useState(connection ? 'metadata' : kind === 'mcp' ? 'schema' : 'file')
  const [path, setPath] = useState(Object.keys(draft.files)[0] ?? '')
  const [toolIndex, setToolIndex] = useState(0)
  const [dialog, setDialog] = useState<'file' | 'publish' | 'restore'>()
  const [restore, setRestore] = useState(0)
  const [newPath, setNewPath] = useState('')
  const [prompt, setPrompt] = useState('')
  const [test, setTest] = useState(kind !== 'mcp' ? '入力チェックの変更を確認する' : '{"query":"入力チェック"}')
  const [result, setResult] = useState('')
  const [errors, setErrors] = useState<string[]>([])
  const text = draft.files[path] ?? ''
  const fingerprint = JSON.stringify(draft)
  const verified = asset.validated === fingerprint
  const tested = asset.trial === fingerprint
  const latest = asset.versions.at(-1)
  const next = (latest?.number ?? 0) + 1
  const changed = JSON.stringify(latest?.data) !== fingerprint
  const currentTool = draft.tools[toolIndex]
  const label = display(kind)

  function store(change: Partial<Asset>) {
    setState(old => ({ ...old, assets: old.assets.map(item => item.id === asset.id ? { ...item, ...change } : item) }))
  }
  function edit(change: Partial<AssetDraft>) {
    store({ draft: { ...draft, ...change }, validated: undefined, trial: undefined })
    setResult('')
    setErrors([])
  }
  function changeTool(change: Partial<ToolDefinition>) {
    edit({ tools: draft.tools.map((item, index) => index === toolIndex ? { ...item, ...change } : item) })
  }
  const linkedAssets = state.assets.filter(item => item.projectId === project.id && item.kind !== 'agent' && item.versions.length)

  function check() {
    const problems = validate.asset(asset)
    if (draft.agent?.refs.some(ref => !linkedAssets.some(item => item.id === ref.id && item.versions.some(version => version.number === ref.version)))) {
      problems.push('参照する Skill／MCP の公開版を確認してください。')
    }
    return problems
  }
  function validation() {
    const problems = check()
    setErrors(problems)
    store({ validated: problems.length ? undefined : fingerprint })
    if (!problems.length) notify('下書きの形式検証に合格しました（デモ）')
  }
  function tryRun() {
    const problems = check()
    if (problems.length) { setErrors(problems); setResult(''); return }
    try {
      setResult(validate.trial(asset, currentTool?.name ?? '', test))
      setErrors([])
      store({ validated: fingerprint, trial: fingerprint })
    } catch (error) {
      setResult('')
      setErrors([error instanceof SyntaxError ? 'リクエストの JSON を確認してください。' : (error as Error).message])
      store({ trial: undefined })
    }
  }
  function makeSuggestion() {
    if (!prompt.trim()) return
    const suggestion = authoring.propose(kind, draft, prompt)
    edit(suggestion.draft)
    setPath(suggestion.file)
    setTab('file')
    setToolIndex(0)
    notify('入力内容を下書きテンプレートに反映しました（デモ）')
  }
  const tabs = [
    ...(kind === 'mcp' && !connection ? [{ id: 'schema', label: 'Tool スキーマ', icon: Braces }] : []),
    ...(!connection ? [{ id: 'file', label: kind === 'mcp' ? 'コード編集' : 'ファイル編集', icon: CodeXml }] : []),
    { id: 'metadata', label: connection ? '接続設定' : kind === 'agent' ? '実行設定' : '基本情報' }, { id: 'diff', label: '差分・公開版', icon: GitCompare },
  ]
  return <>
    <PageHeader title={connection ? 'MCP 接続設定' : `${label} の作成・編集`} description={kind === 'mcp' ? 'Tool の入出力と実装を定義し、サンプルリクエストで確認します。' : kind === 'agent' ? '指示、モデル設定、利用能力を編集し、サンプルケースで検証します。' : 'Skill の指示と補足ファイルを編集し、試行と公開を行います。'}
      actions={<LinkButton to={base(kind)} icon={ArrowLeft}>{label} 一覧</LinkButton>}/>
    <div className="context-strip"><span><strong>{draft.name}</strong></span><span><Layers3 size={16}/>{project.name}</span><Badge tone={changed ? 'gold' : 'green'}>{changed ? '下書き' : `公開済み v${latest?.number}`}・デモ</Badge></div>
    <div className={`editor-layout ${connection ? 'connection-editor' : ''}`}>
      {!connection && <aside className="side-stack"><Panel title="ファイル" icon={FolderTree} action={<Button icon={Plus} aria-label="ファイルを追加" onClick={() => { setNewPath(''); setErrors([]); setDialog('file') }}/>}>
        {Object.keys(draft.files).map(item => <button type="button" key={item} className={`file-row ${item === path && tab === 'file' ? 'active-row' : ''}`} onClick={() => { setPath(item); setTab('file') }}><FileText size={15}/><span>{item}</span></button>)}
      </Panel>
      {kind === 'mcp' && <Panel title="Tools" icon={Braces} action={<Button icon={Plus} aria-label="Tool を追加" onClick={() => {
        const item = newDraft('mcp').tools[0]
        edit({ tools: [...draft.tools, { ...item, name: `tool_${draft.tools.length + 1}` }] }); setToolIndex(draft.tools.length); setTab('schema')
      }}/>}>{draft.tools.map((item, index) => <button className={`file-row ${index === toolIndex && tab === 'schema' ? 'active-row' : ''}`} key={index} onClick={() => { setToolIndex(index); setTab('schema') }}><Braces size={15}/><span>{item.name || '名称未入力'}</span></button>)}</Panel>}</aside>}
      <div className="side-stack editor-center">
        <Tabs label="制作タブ" items={tabs} current={tab} onChange={setTab}/>
        {tab === 'file' && <Panel title={path || 'ファイル編集'} icon={CodeXml} action={path && <Button onClick={() => download(path.split('/').at(-1)!, text)}>ダウンロード</Button>}>
          {path ? <><div className="editor-surface"><div className="editor-gutter" aria-hidden>{Array.from({ length: Math.max(20, text.split('\n').length) }, (_, i) => <span key={i}>{i + 1}</span>)}</div><textarea spellCheck={false} aria-label="ファイルの内容" value={text} onChange={event => edit({ files: { ...draft.files, [path]: event.target.value } })} onScroll={event => { const gutter = event.currentTarget.previousElementSibling; if (gutter) gutter.scrollTop = event.currentTarget.scrollTop }}/></div>
            <div className="editor-status"><span>{path.endsWith('.md') ? 'Markdown' : path.endsWith('.rs') ? 'Rust' : 'テキスト'}</span><span>{text.split('\n').length} 行 · UTF-8</span></div></> : <Empty title="編集するファイルを追加してください"/>}
        </Panel>}
        {tab === 'schema' && <Panel title="Tool の定義" icon={Braces}>
          {currentTool ? <div className="form-rows"><Field label="Tool 名"><input value={currentTool.name} onChange={event => changeTool({ name: event.target.value })}/></Field><Field label="Tool の説明"><input value={currentTool.description} onChange={event => changeTool({ description: event.target.value })}/></Field>
            <Field label="入力 JSON Schema"><textarea className="mono" rows={6} aria-label="入力 JSON Schema" spellCheck={false} value={currentTool.input} onChange={event => changeTool({ input: event.target.value })}/></Field>
            <Field label="出力 JSON Schema"><textarea className="mono" rows={5} aria-label="出力 JSON Schema" spellCheck={false} value={currentTool.output} onChange={event => changeTool({ output: event.target.value })}/></Field>
          </div> : <Empty title="Tool を追加してください"/>}
        </Panel>}
        {tab === 'metadata' && <Panel title={connection ? '既存サービスの参照' : kind === 'agent' ? 'Agent の実行設定' : '基本情報'} icon={FileText}><div className="form-rows">
          <Field label="名前"><input value={draft.name} onChange={event => edit({ name: event.target.value })}/></Field><Field label="概要"><textarea rows={4} value={draft.summary} onChange={event => edit({ summary: event.target.value })}/></Field>
          {draft.agent && <AgentConfig config={draft.agent} assets={linkedAssets} onChange={config => edit({ agent: config })}/>}
          {kind === 'mcp' && <Field label="トランスポート（デモ）"><select value={draft.transport} onChange={event => edit({ transport: event.target.value })}><option value="stdio">stdio</option><option value="http">Streamable HTTP</option></select></Field>}
          {connection && <Field label="接続先の参照名" hint="実 URL や認証情報は入力不要です。"><input placeholder="demo-docs-endpoint" value={draft.endpoint} onChange={event => edit({ endpoint: event.target.value })}/></Field>}
        </div></Panel>}
        {tab === 'diff' && <><Panel title="編集内容の差分" icon={GitCompare}><div className="panel-body"><Diff before={latest ? JSON.stringify(latest.data, null, 2) : ''} after={JSON.stringify(draft, null, 2)}/></div></Panel><Panel title="公開版" icon={CloudUpload}>{asset.versions.length ? asset.versions.slice().reverse().map(version => <div key={version.number} className="side-record"><strong>v{version.number} · {version.data.name}</strong><Button onClick={() => { setRestore(version.number); setDialog('restore') }}>下書きに復元</Button></div>) : <Empty title="公開版はありません"/>}</Panel></>}
      </div>
      <aside className="side-stack editor-side">
        {!connection && <Panel title="AI 制作アシスタント" icon={WandSparkles} action={<Badge tone="gold">デモ</Badge>}>
          <div className="panel-body"><Field label={kind === 'mcp' ? '実装したい処理' : `${label} に依頼する内容`}><textarea rows={3} value={prompt} onChange={event => setPrompt(event.target.value)} placeholder="例：画面仕様から確認観点を抽出する"/></Field><Button icon={WandSparkles} disabled={!prompt.trim()} onClick={makeSuggestion}>下書きに反映（デモ）</Button></div>
        </Panel>}
        <Panel title={connection ? '接続プレビュー' : kind === 'mcp' ? '隔離試行' : 'ケース試行'} icon={FlaskConical} action={<Badge tone="gold">デモ</Badge>}>
          <div className="panel-body">
            {!connection && kind === 'mcp' && <Field label="試す Tool"><select value={toolIndex} onChange={event => { setToolIndex(Number(event.target.value)); setResult('') }}>{draft.tools.map((item, index) => <option key={index} value={index}>{item.name}</option>)}</select></Field>}
            {!connection && <Field label={kind === 'mcp' ? 'リクエスト JSON' : 'テストケース'}><textarea className={kind === 'mcp' ? 'mono' : ''} rows={3} value={test} onChange={event => { setTest(event.target.value); setResult(''); store({ trial: undefined }) }}/></Field>}
            <Button icon={Play} onClick={tryRun}>{connection ? '接続設定を確認（デモ）' : '試行する（デモ）'}</Button>
            {result && <pre className="code soft-code" aria-label="試行の応答">{result}</pre>}
            {errors.length ? <Notice tone="red">{errors.map((error, i) => <div key={i}>{error}</div>)}</Notice> : verified && <Notice tone="green">{tested ? 'サンプルの応答を確認しました。' : '形式検証に合格しました。'}（デモ）</Notice>}
          </div>
        </Panel>
      </aside>
    </div>
    <div className="page-actions"><Button icon={Save} onClick={() => notify('下書きはこのブラウザーに保存されています（デモ）')}>下書きを保存</Button><Button icon={FlaskConical} onClick={validation}>検証を実行（デモ）</Button><Button icon={CloudUpload} tone="primary" disabled={!verified || !changed || (kind !== 'skill' && !tested)} onClick={() => setDialog('publish')}>公開候補を確認</Button></div>
    {dialog === 'file' && <Modal title="編集ファイルを追加" close={() => { setErrors([]); setDialog(undefined) }} actions={<Button tone="primary" disabled={!newPath.trim()} onClick={() => {
      const nextPath = newPath.trim()
      if (nextPath.startsWith('/') || nextPath.split('/').some(part => !part || part === '.' || part === '..') || /[\\:\x00-\x1f]/.test(nextPath) || Object.hasOwn(draft.files, nextPath)) { setErrors(['未使用の相対パスを入力してください。']); return }
      edit({ files: { ...draft.files, [nextPath]: '' } }); setPath(nextPath); setTab('file'); setDialog(undefined)
    }}>ファイルを作成</Button>}><Field label="ファイルパス"><input value={newPath} onChange={event => setNewPath(event.target.value)} placeholder={kind === 'mcp' ? 'src/tool.rs' : 'references/追加資料.md'}/></Field>{errors.length > 0 && <Notice tone="red">{errors[0]}</Notice>}</Modal>}
    {dialog === 'publish' && <Modal title={`${label} を公開（デモ）`} close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!verified || (kind !== 'skill' && !tested)} onClick={() => {
      store({ versions: [...asset.versions, { number: next, data: structuredClone(draft) }] }); setDialog(undefined); notify(`v${next} を公開しました（デモ）`)
    }}>確認して公開（デモ）</Button>}><p>{draft.name} v{next} を {project.name} のエンジン設計で選択できるようにします。</p><Notice>公開版はブラウザー内に作成されます。</Notice></Modal>}
    {dialog === 'restore' && <Modal title="公開版を下書きに復元" close={() => setDialog(undefined)} actions={<Button tone="primary" onClick={() => {
      const version = asset.versions.find(item => item.number === restore)
      if (version) { edit(structuredClone(version.data)); setPath(Object.keys(version.data.files)[0] ?? ''); setToolIndex(0) }
      setDialog(undefined)
    }}>復元（デモ）</Button>}><p>v{restore} の内容で現在の下書きを置き換えます。</p></Modal>}
  </>
}

function AgentConfig({ config, assets, onChange }: { config: NonNullable<AssetDraft['agent']>; assets: Asset[]; onChange: (config: NonNullable<AssetDraft['agent']>) => void }) {
  return <>
    <Field label="モデル参照（デモ）"><input value={config.model} onChange={event => onChange({ ...config, model: event.target.value })}/></Field>
    <Field label="最大ステップ数"><input type="number" min={1} max={100} value={config.maxSteps} onChange={event => onChange({ ...config, maxSteps: Number(event.target.value) })}/></Field>
    <div className="asset-refs"><h3>利用する Skill／MCP</h3>
    {assets.length ? assets.map(asset => <Field label={`${asset.draft.name} の利用版`} key={asset.id}><select value={config.refs.find(ref => ref.id === asset.id)?.version ?? ''} onChange={event => {
      const other = config.refs.filter(ref => ref.id !== asset.id)
      onChange({ ...config, refs: event.target.value ? [...other, { id: asset.id, version: Number(event.target.value) }] : other })
    }}><option value="">利用しない</option>{asset.versions.map(version => <option key={version.number} value={version.number}>v{version.number}</option>)}</select></Field>) : <Notice>選択できる公開版はありません。</Notice>}
    </div>
    <Notice>試行では指示と資産の版をサンプル出力に表示します。モデル接続やツール実行は未設定です。</Notice>
  </>
}
