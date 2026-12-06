import { lazy, Suspense, useEffect, useMemo, useState } from 'react'
import { createRoot } from 'react-dom/client'
import {
  Activity, BookOpen, Bot, Box, ChevronDown, ChevronRight, ChevronsUpDown, CircleHelp, ClipboardCheck, ClipboardList, Compass, Database, FileText, FlaskConical, Folder, Home,
  Layers3, Menu, MessageSquare, PanelLeftClose, PanelLeftOpen, Plug, Puzzle, ScanSearch, Settings2, Store, UserRound, Users, X, Zap,
} from 'lucide-react'
import '@fontsource-variable/noto-sans-jp'
import './style.css'
import { Provider, go, href, useRoute, useStore } from './store'
import { appMode, isProductMode } from './mode'
import { loadProductProjects, selectProductProject, useProductProjects } from './product-projects'
import { modeLabels } from './strings'
import { Badge, Empty, IconButton, LinkButton, Modal, Notice, PageHeader } from '../ui/components'
const Chat = lazy(async () => ({ default: (await import('../features/chat')).Chat }))
import { Investigations, Investigation, Reviews } from '../features/investigation/workbench'
import { LocalKnowledge } from '../features/investigation/local-knowledge'
import { Explorer, SourceDetail } from '../features/knowledge-explorer'
import { EngineStudio } from '../features/studio/engine'
import { EngineStudioProduct } from '../features/studio/engine-product'
import { AssetList, AssetEditor } from '../features/studio/assets'
import { AssetStudioProduct } from '../features/studio/asset-product'
import { Projects } from '../features/management/projects'
import { Plugins } from '../features/management/plugins'
import { MarketProduct } from '../features/management/market-product'
import { GrantsProduct } from '../features/management/grants-product'
import { MembersProduct } from '../features/management/members-product'
import { ProfilesProduct } from '../features/management/profiles-product'
import { ReviewsProduct } from '../features/management/reviews-product'
import { Evals } from '../features/management/evals'
import { EvalsProduct } from '../features/management/evals-product'
import { Settings } from '../features/management/settings'
import { Dashboard } from '../features/investigation/dashboard'
import { ApiStatus } from './api-status'
import { getPreferences } from '../api/client'
import { ProductDashboard } from '../features/investigation/dashboard-product'
import { ProductProjects, ProductSettings } from '../features/management/workspace-settings'

const LocalRuns = lazy(() => import('../features/investigation/local-runs').then(module => ({ default: module.LocalRuns })))
const LocalRunDetail = lazy(() => import('../features/investigation/local-runs').then(module => ({ default: module.LocalRunDetail })))
const ChatProduct = lazy(() => import('../features/chat-product').then(module => ({ default: module.ChatProduct })))

const groups = [
  { label: 'ワークスペース', links: [
    { path: '/dashboard', label: 'ダッシュボード', icon: Home }, { path: '/chat', label: 'チャット', icon: MessageSquare }, { path: '/investigations', label: '影響調査', icon: ScanSearch }, { path: '/explore', label: 'ナレッジ探索', icon: Compass },
  ] },
  { label: 'ローカル', links: [
    { path: '/local-runs', label: 'ローカル調査', icon: ClipboardList }, { path: '/local-knowledge', label: 'ローカル資料', icon: BookOpen },
  ] },
  { label: 'スタジオ', links: [
    { path: '/engines', label: 'エンジン設計', icon: Layers3 }, { path: '/skills', label: 'Skill Studio', icon: Zap }, { path: '/mcp', label: 'MCP Studio', icon: Plug }, { path: '/agents', label: 'Agent Studio', icon: Bot }, { path: '/evals', label: 'Evals', icon: FlaskConical },
  ] },
  { label: '管理', links: [
    { path: '/projects', label: 'プロジェクト', icon: Folder }, { path: '/members', label: 'メンバー', icon: Users }, { path: '/profiles', label: '業務プロファイル', icon: FileText }, { path: '/market', label: 'プラグイン市場', icon: Store }, { path: '/plugins', label: 'プラグイン', icon: Puzzle }, { path: '/reviews', label: 'レビュー・申請', icon: ClipboardCheck }, { path: '/settings', label: '設定', icon: Settings2 },
  ] }
]
const routes = groups.flatMap(group => group.links)
function screen(path: string, scope: { id: string; name: string } | undefined, setCompact: (compact: boolean) => void) {
  const [, section, id, mode] = path.split('/')
  if (isProductMode) {
    if (section === 'projects') return <ProductProjects/>
    if (section === 'settings') return <ProductSettings onDensity={density => setCompact(density === 'compact')}/>
    if (!scope) return <Empty title="プロジェクトを選択してください。"><LinkButton to="/projects">プロジェクトを開く</LinkButton></Empty>
    switch (section) {
      case 'dashboard': return <ProductDashboard key={scope.id} projectId={scope.id} projectName={scope.name}/>
      case 'chat': return <ChatProduct key={scope.id} projectId={scope.id}/>
      case 'investigations': return id
        ? <LocalRunDetail key={`${scope.id}:${id}`} id={id} project={scope} investigation/>
        : <LocalRuns key={scope.id} project={scope} investigation/>
      case 'local-runs': return id
        ? <LocalRunDetail key={`${scope.id}:${id}`} id={id} project={scope}/>
        : <LocalRuns key={scope.id} project={scope}/>
      case 'explore': return <LocalKnowledge key={scope.id} projectId={scope.id} explorer/>
      case 'local-knowledge': return <LocalKnowledge key={scope.id} projectId={scope.id}/>
    }
  }
  switch (section) {
    case 'dashboard': return <Dashboard/>
    case 'chat': return <Chat/>
    case 'investigations': return id ? <Investigation id={id}/> : <Investigations/>
    case 'local-runs': return <LocalRuns/>
    case 'local-knowledge': return <LocalKnowledge/>
    case 'explore': return id === 'source' && mode ? <SourceDetail id={mode}/> : <Explorer/>
    case 'engines': return isProductMode
      ? <EngineStudioProduct key={id ?? 'engine'} id={id} compare={mode === 'versions'}/>
      : <EngineStudio key={id ?? 'engine'} id={id} compare={mode === 'versions'}/>
    case 'skills': return isProductMode
      ? <AssetStudioProduct key={`skill-${id ?? 'list'}`} kind="skill" id={id}/>
      : id ? <AssetEditor id={id} key={id} kind="skill"/> : <AssetList kind="skill"/>
    case 'mcp': return isProductMode
      ? <AssetStudioProduct key={`mcp-${id ?? 'list'}`} kind="mcp" id={id}/>
      : id ? <AssetEditor id={id} key={id} kind="mcp"/> : <AssetList kind="mcp"/>
    case 'agents': return isProductMode
      ? <AssetStudioProduct key={`agent-${id ?? 'list'}`} kind="agent" id={id}/>
      : id ? <AssetEditor id={id} key={id} kind="agent"/> : <AssetList kind="agent"/>
    case 'projects': return <Projects/>
    case 'members': return <MembersProduct/>
    case 'profiles': return <ProfilesProduct/>
    case 'plugins': return isProductMode ? <GrantsProduct key="plugins-product"/> : <Plugins key="plugins"/>
    case 'market': return isProductMode ? <MarketProduct key="market-product"/> : <Plugins key="market" market/>
    case 'reviews': return isProductMode ? <ReviewsProduct key={scope?.id}/> : <Reviews/>
    case 'evals': return isProductMode ? <EvalsProduct/> : <Evals/>
    case 'settings': return <Settings/>
    default: return <><PageHeader title="ページが見つかりません" description="ナビゲーションから画面を選択してください。"/><Empty title="該当する画面がありません"><LinkButton to="/chat">チャットへ</LinkButton></Empty></>
  }
}
function AppShell() {
  const { path } = useRoute()
  const { project, state, selectProject, updateProject } = useStore()
  const product = useProductProjects()
  const [collapsed, setCollapsed] = useState(false)
  const [mobile, setMobile] = useState(false)
  const [help, setHelp] = useState(false)
  const [productCompact, setProductCompact] = useState(false)
  const selected = product.projects.find(item => item.id === product.projectId)
  const scope = useMemo(() => selected ? { id: selected.id, name: selected.displayName } : undefined, [selected])
  useEffect(() => {
    if (!isProductMode) return
    const controller = new AbortController()
    getPreferences(controller.signal).then(settings => {
      if (!controller.signal.aborted) setProductCompact(settings.density === 'compact')
    }).catch(() => {})
    return () => controller.abort()
  }, [])
  useEffect(() => { if (isProductMode) void loadProductProjects() }, [])
  const projectOptions = isProductMode ? product.projects.map(item => ({ id: item.id, name: item.displayName })) : state.projects
  const active = routes.find(link => path === link.path || path.startsWith(link.path + '/'))
  return <div className={`app ${collapsed ? 'collapsed' : ''} ${mobile ? 'nav-open' : ''} ${(isProductMode ? productCompact : state.settings.compact) ? 'compact' : ''}`}>
    <a className="skip-link" href="#page-content" onClick={event => { event.preventDefault(); document.getElementById('page-content')?.focus() }}>本文へ移動</a>
    {mobile && <button className="nav-overlay" aria-label="メニューを閉じる" onClick={() => setMobile(false)}/>}
    <aside className="sidebar">
      <a className="brand" href={href('/dashboard')} aria-label="Miwatashi ホーム" onClick={() => setMobile(false)}><span className="brand-mark"><i/><i/></span><span className="brand-text"><b>Miwatashi</b><small>PLATFORM</small></span></a>
      <div className="mobile-close"><IconButton icon={X} label="メニューを閉じる" onClick={() => setMobile(false)}/></div>
      <nav aria-label="メインナビゲーション">
        {groups.map(group => <div className="nav-group" key={group.label}><div className="nav-label">{group.label}</div>
          {group.links.map(({ path, label, icon: Icon }) => <a key={path} href={href(path)} className={active?.path === path ? 'active' : ''} aria-current={active?.path === path ? 'page' : undefined} title={label} onClick={() => setMobile(false)}><Icon size={18} aria-hidden/><span>{label}</span></a>)}
        </div>)}
      </nav>
      <div className="sidebar-footer">
        <div className="demo-info"><Activity size={16} aria-hidden/><span><b>{modeLabels[appMode].environment}</b><small>{modeLabels[appMode].source}</small></span></div>
        <button className="collapse-button" type="button" aria-label={collapsed ? 'サイドバーを展開' : 'サイドバーを折りたたむ'} onClick={() => setCollapsed(!collapsed)}>{collapsed ? <PanelLeftOpen size={17}/> : <PanelLeftClose size={17}/>}</button>
      </div>
    </aside>
    <div className="shell-body">
      <header className="topbar">
        <div className="mobile-menu"><IconButton icon={Menu} label="メニュー" onClick={() => setMobile(true)}/></div>
        <nav className="breadcrumb" aria-label="パンくず"><a href={href('/dashboard')} aria-label="ホーム"><Home size={15}/></a><ChevronRight size={13}/><span>{active?.label ?? 'ワークスペース'}</span></nav>
        <div className="top-selects">
          <label className="header-select"><span>プロジェクト</span><div><Folder size={15} aria-hidden/><select aria-label="現在のプロジェクト" value={isProductMode ? product.projectId ?? '' : project.id} onChange={event => { if (isProductMode) selectProductProject(event.target.value); else selectProject(event.target.value); go(active?.path ?? '/chat') }}>{projectOptions.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select><ChevronsUpDown size={13} aria-hidden/></div></label>
          {!isProductMode && <label className="header-select"><span>ナレッジ</span><div><Database size={15} aria-hidden/><select aria-label="現在のナレッジスナップショット" value={project.snapshotId} onChange={event => updateProject({ ...project, snapshotId: event.target.value })}>{project.snapshots.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}</select><ChevronDown size={13} aria-hidden/></div></label>}
        </div>
        <div className="top-actions">{isProductMode && <ApiStatus/>}<Badge tone={isProductMode ? 'blue' : 'gold'}>{modeLabels[appMode].badge}</Badge><IconButton icon={CircleHelp} label="ヘルプ" onClick={() => setHelp(true)}/><button className="avatar account" aria-label="ユーザー設定" onClick={() => go('/settings')}><UserRound size={16}/></button></div>
      </header>
      <main className="content" id="page-content" tabIndex={-1}>
        <Suspense fallback={<div className="panel-body" role="status">読み込み中…</div>}>{screen(path, scope, setProductCompact)}</Suspense>
      </main>
    </div>
    {help && <Modal title="このワークスペースについて" close={() => setHelp(false)}>
      {isProductMode ? <p>会話、調査、編集内容はローカル API に保存されます。接続状態は設定で確認できます。</p> : <>
        <p>サンプルデータを使って調査・探索・設計の操作を試せます。編集内容はこのブラウザーに保存されます。</p>
        <p><Box size={16}/> 接続、検証、公開、ナレッジ審査はデモです。</p>
      </>}
    </Modal>}
  </div>
}

createRoot(document.getElementById('root')!).render(<Provider><AppShell/></Provider>)
