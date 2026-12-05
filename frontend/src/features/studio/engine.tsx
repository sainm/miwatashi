import { useState } from 'react'
import { ArrowLeft, Check, CloudUpload, CodeXml, FlaskConical, GitCompare, Layers3, ListChecks, Plus, Save, ShieldCheck, SlidersHorizontal, Target, Trash2, WandSparkles } from 'lucide-react'
import { stringify } from 'yaml'
import { validate } from '../../demo/adapters'
import { activeConfig } from '../../domain/model'
import type { AssetKind, Engine, EngineConfig } from '../../domain/model'
import { go, useStore } from '../../app/store'
import { Badge, Button, Diff, Empty, Field, LinkButton, Modal, Notice, PageHeader, Panel, Tabs, download } from '../../ui/components'

const sections = [
  { id: 'model', label: 'プロジェクトモデル', icon: Layers3 }, { id: 'strategy', label: '調査戦略', icon: Target }, { id: 'viewpoints', label: '調査観点', icon: ListChecks },
  { id: 'evidence', label: '根拠ポリシー', icon: ShieldCheck }, { id: 'finish', label: '完了条件', icon: Check },
]
const schemaView = (config: EngineConfig) => stringify(config, { lineWidth: 45 })
export function EngineStudio({ id, compare }: { id?: string; compare: boolean }) {
  const { state, engine: bound } = useStore()
  const engine = id ? state.engines.find(item => item.id === id) : bound
  if (!engine) return <><PageHeader title="調査エンジン設計スタジオ" description="プロジェクトに適用する調査構成を管理します。"/><Empty title="エンジンが見つかりません"><LinkButton to="/engines">エンジン設計へ</LinkButton></Empty></>
  return <EngineEditor key={engine.id} engine={engine} compare={compare}/>
}
function EngineEditor({ engine, compare }: { engine: Engine; compare: boolean }) {
  const { state, project, setState, notify } = useStore()
  const [tab, setTab] = useState('strategy')
  const [errors, setErrors] = useState<string[]>([])
  const [dialog, setDialog] = useState<'publish' | 'rollback' | 'assist'>()
  const [rollback, setRollback] = useState('')
  const [baseline, setBaseline] = useState('')
  const [prompt, setPrompt] = useState('')
  const [viewpoint, setViewpoint] = useState('')
  const draft = engine.draft
  const yaml = schemaView(draft)
  const validated = engine.validated === yaml
  const assets = state.assets.filter(item => item.projectId === project.id && item.versions.length)
  const active = activeConfig(engine)
  function store(change: Partial<Engine>) {
    setState(old => ({ ...old, engines: old.engines.map(item => item.id === engine.id ? { ...item, ...change } : item) }))
  }
  function edit(change: Partial<EngineConfig>) {
    store({ draft: { ...draft, ...change }, validated: undefined })
    setErrors([])
  }
  function checkDraft() {
    const problems = validate.engine(draft)
    if (draft.refs.some(ref => !state.assets.find(asset => asset.id === ref.id && asset.versions.some(version => version.number === ref.version)))) problems.push('存在する公開版の Skill／MCP／Agent を選択してください。')
    setErrors(problems)
    store({ validated: problems.length ? undefined : yaml })
    if (!problems.length) notify('構成のローカル検証に合格しました（デモ）')
  }
  const latest = engine.versions.reduce((max, version) => {
    const parts = version.id.slice(1).split('.').map(Number)
    return parts[0] * 100 + parts[1] > max ? parts[0] * 100 + parts[1] : max
  }, 0)
  const next = `v${Math.floor((latest + 1) / 100)}.${(latest + 1) % 100}`
  const edited = yaml !== (active ? schemaView(active) : '')
  const refs = (kind: AssetKind) => assets.filter(item => item.kind === kind)

  return <>
    <PageHeader title="調査エンジン設計スタジオ" description="プロジェクトの構造、調査戦略、根拠と完了の条件を構成します。" actions={compare ? <LinkButton to={`/engines/${engine.id}`} icon={ArrowLeft}>設計に戻る</LinkButton> : <LinkButton to={`/engines/${engine.id}/versions`} icon={GitCompare}>バージョン比較</LinkButton>}/>
    <div className="context-strip"><span><Layers3 size={16}/><strong>{engine.name}</strong></span><span>プロジェクト {project.name}</span><span>有効版 <code>{engine.active}</code></span><Badge tone={edited ? 'gold' : 'blue'}>{edited ? '変更あり' : '有効版と同じ構成'}</Badge></div>
    {compare ? <div className="page-grid engine-layout">
      <Panel title="構成の差分" icon={GitCompare}><div className="panel-body">
        <Field label="比較元の公開版"><select value={baseline || engine.active} onChange={event => setBaseline(event.target.value)}>{engine.versions.map(version => <option key={version.id}>{version.id}</option>)}</select></Field>
        <Diff before={schemaView(engine.versions.find(item => item.id === (baseline || engine.active))?.config ?? draft)} after={yaml}/>
      </div></Panel>
      <Panel title="公開版の履歴" icon={CloudUpload} action={<Badge tone="gold">デモ</Badge>}>{[...engine.versions].reverse().map(version => <div key={version.id} className="side-record"><strong>{version.id}</strong>{version.id === engine.active ? <Badge tone="green">有効</Badge> : <Button onClick={() => { setRollback(version.id); setDialog('rollback') }}>有効版に戻す</Button>}</div>)}</Panel>
    </div> : <div className="page-grid engine-layout">
      <div className="side-stack">
        <Tabs label="構成セクション" current={tab} onChange={setTab} items={sections}/>
        <Panel title={sections.find(item => item.id === tab)?.label} icon={sections.find(item => item.id === tab)?.icon} action={tab === 'strategy' && <Button icon={WandSparkles} onClick={() => { setPrompt(''); setDialog('assist') }}>下書き支援</Button>}>
          <div className="form-rows">
            {tab === 'model' && <><Field label="システムのレイヤー"><input value={draft.layers} onChange={event => edit({ layers: event.target.value })}/></Field><Field label="Graph の関係種別"><input value={draft.relations} onChange={event => edit({ relations: event.target.value })}/></Field><Notice>関連は文書・ファイル単位で扱います。</Notice></>}
            {tab === 'strategy' && <>
              <Field label="調査の目的"><textarea rows={3} value={draft.objective} onChange={event => edit({ objective: event.target.value })}/></Field>
              <div className="asset-refs"><h3>利用可能な能力（公開済み Skill／MCP／Agent）</h3>
                {(['skill', 'mcp', 'agent'] as const).map(kind => <div className="ref-group" key={kind}><Badge tone={kind === 'skill' ? 'blue' : 'violet'}>{{ skill: 'Skill', mcp: 'MCP', agent: 'Agent' }[kind]}</Badge>
                  {refs(kind).length ? refs(kind).map(asset => {
                    const picked = draft.refs.find(ref => ref.id === asset.id)
                    return <label className="ref-option" key={asset.id}><span>{asset.versions.at(-1)?.data.name}</span><select aria-label={`${asset.draft.name} の参照版`} value={picked?.version ?? ''} onChange={event => {
                      const updated = draft.refs.filter(ref => ref.id !== asset.id)
                      edit({ refs: event.target.value ? [...updated, { id: asset.id, version: Number(event.target.value) }] : updated })
                    }}><option value="">未参照</option>{asset.versions.map(version => <option key={version.number} value={version.number}>v{version.number}</option>)}</select></label>
                  }) : <small className="muted">このプロジェクトに公開版がありません。</small>}
                </div>)}
              </div>
              <div className="form-line"><label><input type="checkbox" checked={draft.dynamic} onChange={event => edit({ dynamic: event.target.checked })}/>動的な調査計画を有効化</label><label><input type="checkbox" checked={draft.replan} onChange={event => edit({ replan: event.target.checked })}/>調査中の計画修正を許可</label></div>
              <div className="form-line"><Field label="最大調査ステップ数"><input type="number" min="1" max="100" value={draft.steps} onChange={event => edit({ steps: Number(event.target.value) })}/></Field><Field label="最大探索深度"><input type="number" min="1" max="100" value={draft.depth} onChange={event => edit({ depth: Number(event.target.value) })}/></Field></div>
            </>}
            {tab === 'viewpoints' && <>
              {draft.viewpoints.map((item, index) => <div className="editable-row" key={index}><Badge tone="blue">{index + 1}</Badge><input aria-label={`調査観点 ${index + 1}`} value={item} onChange={event => edit({ viewpoints: draft.viewpoints.map((value, i) => i === index ? event.target.value : value) })}/><Button icon={Trash2} aria-label={`調査観点 ${index + 1} を削除`} onClick={() => edit({ viewpoints: draft.viewpoints.filter((_, i) => i !== index) })}/></div>)}
              <div className="editable-row"><input aria-label="追加する観点" placeholder="調査観点を追加…" value={viewpoint} onChange={event => setViewpoint(event.target.value)}/><Button icon={Plus} disabled={!viewpoint.trim()} onClick={() => { edit({ viewpoints: [...draft.viewpoints, viewpoint.trim()] }); setViewpoint('') }}>追加</Button></div>
            </>}
            {tab === 'evidence' && <Field label="根拠の要件"><textarea rows={7} value={draft.evidence} onChange={event => edit({ evidence: event.target.value })}/></Field>}
            {tab === 'finish' && <Field label="調査の完了条件"><textarea rows={7} value={draft.completion} onChange={event => edit({ completion: event.target.value })}/></Field>}
          </div>
        </Panel>
        {tab === 'strategy' && <Panel title="調査観点" icon={ListChecks} action={<Button onClick={() => setTab('viewpoints')}>観点を編集</Button>}><ol className="engine-viewpoints">{draft.viewpoints.map((name, index) => <li key={index}><Badge tone="blue">{index + 1}</Badge>{name}</li>)}</ol></Panel>}
      </div>
      <aside className="side-stack">
        <Panel title="構成プレビュー" icon={CodeXml} action={<Button onClick={() => download(`${engine.id}.yaml`, yaml)}>YAML</Button>}><pre className="code numbered">{yaml.split('\n').map((line, index) => <span key={index}><i>{index + 1}</i>{line}{'\n'}</span>)}</pre></Panel>
        <Panel title="検証結果" icon={FlaskConical}><div className="panel-body">{errors.length ? <Notice tone="red">{errors.map((error, index) => <div key={index}>{error}</div>)}</Notice>
          : validated ? <Notice tone="green">構成の形式検証に合格しました（デモ）。</Notice> : <Notice>下書きを検証すると、模擬公開を行えます。</Notice>}</div></Panel>
      </aside>
    </div>}
    {!compare && <div className="page-actions"><Button icon={Save} onClick={() => notify('下書きはこのブラウザーに保存されています（デモ）')}>下書きを保存</Button><Button icon={FlaskConical} onClick={checkDraft}>検証を実行（デモ）</Button><Button icon={CloudUpload} tone="primary" disabled={!validated || !edited} onClick={() => setDialog('publish')}>公開候補を確認</Button></div>}
    {dialog === 'publish' && <Modal title="エンジン構成を公開（デモ）" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!validated} onClick={() => {
      store({ active: next, versions: [...engine.versions, { id: next, config: structuredClone(draft) }] })
      setDialog(undefined); notify(`${next} を公開しました（デモ）`)
    }}>確認して公開（デモ）</Button>}><p>{engine.name} {next} を、このエンジンを利用するプロジェクトの新規調査に適用します。各調査の版は開始時に固定されます。</p><Diff before={active ? schemaView(active) : ''} after={yaml}/></Modal>}
    {dialog === 'rollback' && <Modal title="有効版を変更（デモ）" close={() => setDialog(undefined)} actions={<Button tone="primary" onClick={() => { store({ active: rollback }); setDialog(undefined); notify('有効版を変更しました（デモ）') }}>有効版を変更</Button>}><p>{engine.name} の有効版を {rollback} に戻します。新規調査から適用します。</p></Modal>}
    {dialog === 'assist' && <Modal title="調査戦略の下書き支援（デモ）" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={!prompt.trim()} onClick={() => { edit({ objective: `${prompt.trim()}。該当する根拠と未確認事項を整理する。` }); setDialog(undefined) }}>目的の下書きに反映</Button>}><Field label="追加したい調査目的"><textarea rows={4} value={prompt} onChange={event => setPrompt(event.target.value)}/></Field><Notice>入力内容をローカルのテンプレートに反映します。</Notice></Modal>}
  </>
}
