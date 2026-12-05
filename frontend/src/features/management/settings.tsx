import { useState } from 'react'
import { Check, Plug, Save, Settings2, ShieldCheck } from 'lucide-react'
import { knowledge } from '../../demo/adapters'
import { snapshotLabel } from '../../domain/model'
import type { Settings as SettingsData } from '../../domain/model'
import { useStore } from '../../app/store'
import { Badge, Button, Field, LinkButton, Notice, PageHeader, Panel, Tabs } from '../../ui/components'

export function Settings() {
  const { state, project, context, setState, notify } = useStore()
  const [draft, setDraft] = useState<SettingsData>(state.settings)
  const [tab, setTab] = useState('model')
  const [test, setTest] = useState('')
  function update(change: Partial<SettingsData>) { setDraft({ ...draft, ...change }); setTest('') }
  return <>
    <PageHeader title="設定" description="デモのモデル構成、接続設定、ユーザーと表示の設定を管理します。" actions={<Button tone="primary" icon={Save} disabled={!draft.user.trim() || !draft.model.trim()} onClick={() => {
      setState(old => ({ ...old, settings: draft })); notify('設定を保存しました（デモ）')
    }}>設定を保存</Button>}/>
    <Tabs label="設定カテゴリ" items={[{ id: 'model', label: 'モデル' }, { id: 'connections', label: '接続' }, { id: 'account', label: 'ユーザー・表示' }]} current={tab} onChange={setTab}/>
    <div className="page-grid management-layout">
      <Panel title={tab === 'model' ? 'モデル設定' : tab === 'connections' ? '接続の構成' : 'ユーザー・表示設定'} icon={Settings2} action={<Badge tone="gold">デモ</Badge>}>
        <div className="form-rows">
          {tab === 'model' && <><Field label="プロバイダー"><select value={draft.provider} onChange={event => update({ provider: event.target.value })}><option>ローカルデモ</option><option>Azure Foundry（構成デモ）</option><option>Codex App Server（構成デモ）</option></select></Field><Field label="デプロイまたはモデルの名前"><input value={draft.model} onChange={event => update({ model: event.target.value })}/></Field><Field label="認証情報の参照名" hint="参照用のラベルです。実際の認証情報は入力しないでください。"><input value={draft.credentialRef} onChange={event => update({ credentialRef: event.target.value })} placeholder="demo-model-profile"/></Field></>}
          {tab === 'connections' && <>
            <dl className="key-values"><dt>ナレッジの参照</dt><dd>{project.kb}</dd><dt>スナップショット</dt><dd>{snapshotLabel(project, context.snapshotId)}</dd><dt>Graph 資料</dt><dd>{knowledge.graph(context).sources.length} 件（デモ）</dd></dl>
            <div className="actions"><Button icon={Plug} onClick={() => setTest(knowledge.graph(context).sources.length ? 'ローカルのサンプル資料を読み込めました。外部接続は未設定です。' : 'このプロジェクトにはローカルのサンプル資料がありません。')}>接続構成を確認（デモ）</Button><LinkButton to="/mcp">MCP Studio を開く</LinkButton></div>{test && <Notice>{test}</Notice>}
          </>}
          {tab === 'account' && <><Field label="表示名"><input value={draft.user} onChange={event => update({ user: event.target.value })}/></Field><label className="check-inline"><input type="checkbox" checked={draft.memory} onChange={event => update({ memory: event.target.checked })}/>個人メモリの設定を有効化（設定値のみ保存）</label><label className="check-inline"><input type="checkbox" checked={draft.compact} onChange={event => update({ compact: event.target.checked })}/>コンパクト表示</label></>}
        </div>
      </Panel>
      <aside><Panel title="実行環境" icon={ShieldCheck}><div className="panel-body"><Notice>ローカルデモ用のアダプターで動作しています。</Notice><p>モデル設定は後続の連携設計用のサンプルです。会話・構成・審査は使用中のブラウザーに保存されます。</p><span className="check-inline"><Check size={16}/>外部接続なし</span></div></Panel></aside>
    </div>
  </>
}
