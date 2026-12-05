import { useState } from 'react'
import { ClipboardCheck, Folder, Puzzle, Settings2, ShieldCheck } from 'lucide-react'
import type { Plugin } from '../../domain/model'
import { plugins } from '../../demo/fixtures'
import { go, useRoute, useStore } from '../../app/store'
import { MarketPublishing, marketCategories } from './market-publishing'
import { Badge, Button, Empty, LinkButton, Modal, Notice, PageHeader, Panel, SearchBox, Tabs } from '../../ui/components'

export function Plugins({ market = false }: { market?: boolean }) {
  const { state, project, setState, notify } = useStore()
  const { query } = useRoute()
  const marketTab = query.get('view') === 'publish' ? 'publish' : 'catalog'
  const [category, setCategory] = useState('')
  const catalog = [...plugins, ...state.market.filter(item => item.state === '公開済み').map(item => item.plugin)]
  const [search, setSearch] = useState('')
  const [installed, setInstalled] = useState(false)
  const [selected, setSelected] = useState<Plugin>()
  const [approval, setApproval] = useState<'install' | 'remove'>()
  const [allow, setAllow] = useState(false)
  const grantFor = (id: string) => state.grants.find(grant => grant.pluginId === id && grant.projectId === project.id)
  const grant = selected && grantFor(selected.id)
  const items = catalog.filter(plugin => (!category || plugin.category === category) && (!installed || grantFor(plugin.id)) && `${plugin.name} ${plugin.summary} ${plugin.category}`.toLowerCase().includes(search.toLowerCase()))
  function change(action: 'install' | 'remove' | 'toggle') {
    if (!selected || (action === 'install' && !allow)) return
    setState(old => {
      const unrelated = old.grants.filter(item => item.projectId !== project.id || item.pluginId !== selected.id)
      if (action === 'remove') return { ...old, grants: unrelated }
      if (action === 'toggle' && grant) return { ...old, grants: [...unrelated, { ...grant, enabled: !grant.enabled }] }
      return { ...old, grants: [...unrelated, { projectId: project.id, pluginId: selected.id, version: selected.version, permissions: selected.permissions, enabled: true }] }
    })
    setApproval(undefined)
    notify('プラグインの利用設定を更新しました（デモ）')
  }
  return <>
    <PageHeader title={market ? 'プラグイン市場' : 'プラグイン'} description={market
      ? '公開済みのパッケージを探し、プロジェクトで利用する機能を選びます。'
      : 'プロジェクトに導入した機能と権限を管理します。'}
      actions={market ? <LinkButton to="/plugins" icon={Settings2}>導入状況を管理</LinkButton> : <LinkButton to="/market" icon={Puzzle} primary>市場を開く</LinkButton>}/>
    {market ? <Tabs label="市場メニュー" items={[{ id: 'catalog', label: 'パッケージを探す', icon: Puzzle }, { id: 'publish', label: '出品管理', icon: ClipboardCheck }]} current={marketTab} onChange={tab => go(tab === 'publish' ? '/market?view=publish' : '/market')}/> :
      <Tabs label="管理カテゴリ" items={[{ id: 'projects', label: 'プロジェクト', icon: Folder }, { id: 'plugins', label: 'プラグイン', icon: Puzzle }]} current="plugins" onChange={tab => { if (tab === 'projects') go('/projects') }}/>}
    {market && marketTab === 'publish' ? <MarketPublishing key={project.id}/> : <div className="page-grid management-layout">
      <Panel title={market ? `公開パッケージ（${items.length} 件）` : 'プラグインカタログ'} icon={Puzzle} action={<Badge tone="gold">社内市場のデモ</Badge>}>
        <div className="toolbar"><SearchBox label="プラグインを検索" value={search} onChange={setSearch}/>
          {market && <select aria-label="市場カテゴリ" value={category} onChange={event => setCategory(event.target.value)}><option value="">すべてのカテゴリ</option>{marketCategories.map(item => <option key={item}>{item}</option>)}</select>}
          <label className="check-inline"><input type="checkbox" checked={installed} onChange={event => setInstalled(event.target.checked)}/>導入済みのみ</label></div>
        {items.length ? items.map(plugin => {
          const permission = grantFor(plugin.id)
          return <div className="plugin-row" key={plugin.id}><span className="source-avatar"><Puzzle size={20}/></span><div><strong>{plugin.name}</strong><p>{plugin.summary}</p><div className="actions"><Badge tone="blue">{plugin.category}</Badge>{market && <Badge>v{plugin.version}</Badge>}<Badge>{permission ? permission.enabled ? '有効・デモ' : '無効・デモ' : '未導入'}</Badge></div></div><Button onClick={() => { setApproval(undefined); setAllow(false); setSelected(plugin) }}>詳細を見る</Button></div>
        }) : <Empty title="該当するプラグインがありません"/>}
      </Panel>
      <aside className="side-stack"><Panel title="適用先" icon={ShieldCheck}><dl className="key-values"><dt>プロジェクト</dt><dd>{project.name}</dd><dt>導入の範囲</dt><dd>このプロジェクトのみ</dd></dl><div className="panel-body">権限を確認して導入します。停止やアンインストールもここから行えます。</div></Panel></aside>
    </div>}
    {selected && <Modal title={selected.name} close={() => setSelected(undefined)} actions={approval ? <Button tone={approval === 'remove' ? 'danger' : 'primary'} disabled={approval === 'install' && !allow} onClick={() => change(approval)}>{approval === 'install' ? '許可して導入（デモ）' : 'アンインストール（デモ）'}</Button> : grant ? <>
        <Button onClick={() => change('toggle')}>{grant.enabled ? '無効化' : '有効化'}（デモ）</Button><Button tone="danger" onClick={() => setApproval('remove')}>アンインストール</Button>
      </> : <Button tone="primary" onClick={() => setApproval('install')}>導入と権限を確認</Button>}>
      <p>{selected.summary}</p><dl className="key-values"><dt>公開元</dt><dd>{selected.publisher}</dd><dt>バージョン</dt><dd>v{grant?.version ?? selected.version}</dd><dt>収録内容・依存</dt><dd>{selected.dependencies.join('、') || 'なし'}</dd></dl>
      <h3>要求する権限</h3><ul>{selected.permissions.map(permission => <li key={permission}>{permission}</li>)}</ul>
      {approval === 'install' && <label className="check-inline"><input type="checkbox" checked={allow} onChange={event => setAllow(event.target.checked)}/>{project.name} でこの権限を許可する（デモ）</label>}
      {approval === 'remove' && <Notice>{project.name} の許可を取り消します。</Notice>}
    </Modal>}
  </>
}
