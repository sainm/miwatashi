import { useState } from 'react'
import { BookOpen, Database, Folder, GitCompare, Layers3, Plus, Puzzle, Settings2, Users } from 'lucide-react'
import { snapshotLabel, uid } from '../../domain/model'
import { plugins } from '../../demo/fixtures'
import { go, useStore } from '../../app/store'
import { Badge, Button, Empty, Field, LinkButton, Modal, PageHeader, Panel, SearchBox, Tabs } from '../../ui/components'

export function Projects() {
  const { state, project, engine, selectProject, updateProject, setState, notify } = useStore()
  const [search, setSearch] = useState('')
  const [editing, setEditing] = useState<'create' | 'update'>()
  const [draft, setDraft] = useState(project)
  const rows = state.projects.filter(item => item.name.toLowerCase().includes(search.toLowerCase()))
  const grants = state.grants.filter(grant => grant.projectId === project.id)
  const catalog = [...plugins, ...state.market.filter(item => item.state === '公開済み').map(item => item.plugin)]
  function newProject() {
    const id = uid()
    setDraft({ id, name: '', type: 'Web アプリ（Java）', kb: '独立ナレッジ（デモ）', snapshots: [{ id: `${id}-release`, label: 'Release デモ', branch: 'release' }, { id: `${id}-preview`, label: 'Preview デモ', branch: 'preview' }], snapshotId: `${id}-release`, engineId: state.engines[0].id, summary: '' })
    setEditing('create')
  }
  function save() {
    if (!draft.name.trim() || !draft.kb.trim()) return
    if (editing === 'create') setState(old => ({ ...old, projects: [...old.projects, draft], projectId: draft.id }))
    else updateProject(draft)
    setEditing(undefined)
    notify('プロジェクト設定を保存しました（デモ）')
  }
  return <>
    <PageHeader title="プロジェクト／プラグイン管理" description="プロジェクトに割り当てるナレッジ、エンジン、業務機能を管理します。" actions={<Button tone="primary" icon={Plus} onClick={newProject}>新規プロジェクト</Button>}/>
    <Tabs label="管理カテゴリ" items={[{ id: 'projects', label: 'プロジェクト', icon: Folder }, { id: 'plugins', label: 'プラグイン', icon: Puzzle }]} current="projects" onChange={tab => { if (tab === 'plugins') go('/plugins') }}/>
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title={`プロジェクト一覧（${rows.length} 件）`} icon={Folder} action={<Badge tone="gold">デモ</Badge>}>
          <div className="toolbar"><SearchBox label="プロジェクト名で検索" value={search} onChange={setSearch}/></div>
          {rows.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>プロジェクト名</th><th>システム種別</th><th>ナレッジ</th><th>エンジン</th></tr></thead><tbody>{rows.map(item => {
            const assigned = state.engines.find(candidate => candidate.id === item.engineId)
            return <tr className={item.id === project.id ? 'active-row' : ''} key={item.id}><td><button className="plain table-link" aria-pressed={item.id === project.id} onClick={() => selectProject(item.id)}><Folder size={16}/>{item.name}</button></td><td>{item.type}</td><td>{snapshotLabel(item, item.snapshotId)}</td><td>{assigned?.name} {assigned?.active}</td></tr>
          })}</tbody></table></div> : <Empty title="該当するプロジェクトはありません"/>}
        </Panel>
        <Panel title={project.name} icon={Folder} action={<Button icon={Settings2} onClick={() => { setDraft(project); setEditing('update') }}>プロジェクト設定を編集</Button>}>
          <dl className="key-values project-values"><dt>概要</dt><dd>{project.summary || '概要未記入'}</dd><dt>システム種別</dt><dd>{project.type}</dd><dt><Database size={15}/>独立ナレッジ</dt><dd>{project.kb}</dd><dt>スナップショット</dt><dd>{snapshotLabel(project, project.snapshotId)}</dd><dt><Layers3 size={15}/>割り当てエンジン</dt><dd>{engine.name} {engine.active}</dd></dl>
          <div className="panel-footer"><LinkButton to="/explore" icon={BookOpen}>ナレッジを探索</LinkButton></div>
        </Panel>
      </div>
      <aside className="side-stack">
        <Panel title="割り当て済みプラグイン" icon={Puzzle}>{grants.length ? grants.map(grant => <div className="side-record" key={grant.pluginId}><span><strong>{catalog.find(item => item.id === grant.pluginId)?.name}</strong><small>v{grant.version}</small></span><Badge tone={grant.enabled ? 'green' : 'neutral'}>{grant.enabled ? '有効・デモ' : '無効・デモ'}</Badge></div>) : <Empty title="割り当てはありません"/>}<div className="panel-footer"><LinkButton to="/plugins">プラグイン一覧</LinkButton></div></Panel>
        <Panel title="プロジェクトメンバー" icon={Users}><div className="side-record"><span className="avatar"><Users size={15}/></span><span><strong>{state.settings.user}</strong><small>ローカルデモユーザー</small></span><Badge tone="blue">管理者・デモ</Badge></div></Panel>
        <Panel title="ナレッジのブランチ" icon={GitCompare}>{project.snapshots.map(item => <div className="side-record" key={item.id}><span><strong>{item.label}</strong><small>{item.id === project.snapshotId ? '選択中' : '切替可能'}</small></span><Badge>{item.branch}</Badge></div>)}</Panel>
      </aside>
    </div>
    {editing && <Modal title={editing === 'create' ? '新規プロジェクト' : 'プロジェクト設定'} close={() => setEditing(undefined)} actions={<Button tone="primary" disabled={!draft.name.trim() || !draft.kb.trim()} onClick={save}>保存（デモ）</Button>}>
      <Field label="プロジェクト名"><input value={draft.name} onChange={event => setDraft({ ...draft, name: event.target.value })}/></Field>
      <Field label="システム種別"><select value={draft.type} onChange={event => setDraft({ ...draft, type: event.target.value })}><option>Web アプリ（Java）</option><option>バッチ処理</option><option>その他</option></select></Field>
      <Field label="概要"><textarea rows={2} value={draft.summary} onChange={event => setDraft({ ...draft, summary: event.target.value })}/></Field>
      <Field label="独立ナレッジの参照名" hint="ローカルのデモ参照名です。既存の調査は開始時のナレッジを保持します。"><input value={draft.kb} onChange={event => setDraft({ ...draft, kb: event.target.value })}/></Field>
      <Field label="利用するスナップショット"><select value={draft.snapshotId} onChange={event => setDraft({ ...draft, snapshotId: event.target.value })}>{draft.snapshots.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}</select></Field>
      <Field label="割り当てエンジン"><select value={draft.engineId} onChange={event => setDraft({ ...draft, engineId: event.target.value })}>{state.engines.map(item => <option key={item.id} value={item.id}>{item.name} {item.active}</option>)}</select></Field>
    </Modal>}
  </>
}
