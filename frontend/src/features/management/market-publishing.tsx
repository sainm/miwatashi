import { useState } from 'react'
import { ClipboardCheck, PackagePlus, Send, Store } from 'lucide-react'
import { statusTone, uid } from '../../domain/model'
import type { MarketPackage } from '../../domain/model'
import { useStore } from '../../app/store'
import { Badge, Button, Empty, Field, Modal, Notice, Panel } from '../../ui/components'

export const marketCategories = ['調査・分析', '設計・探索', 'テスト・検証']
const permissions = ['ナレッジの読み取り', 'Graph パスの参照', '調査下書きへの候補追加', '確定済み調査の読み取り']

export function MarketPublishing() {
  const { state, project, setState, notify } = useStore()
  const [draft, setDraft] = useState<MarketPackage>()
  const [review, setReview] = useState<MarketPackage>()
  const [comment, setComment] = useState('')
  const available = state.assets.filter(asset => asset.projectId === project.id && asset.versions.length)
  const packages = state.market.filter(item => item.projectId === project.id)
  const newPackage = () => setDraft({
    plugin: { id: uid(), name: '', category: marketCategories[0], summary: '', version: '1.0.0', permissions: [], dependencies: [], publisher: project.name },
    projectId: project.id, entries: [], state: '下書き', comment: '',
  })
  function persist(item: MarketPackage) {
    setState(old => ({ ...old, market: [item, ...old.market.filter(listing => listing.plugin.id !== item.plugin.id)] }))
  }
  function save(next: '下書き' | '審査待ち') {
    if (!draft) return
    persist({ ...draft, state: next, comment: '', plugin: { ...draft.plugin, dependencies: draft.entries.map(entry => `${entry.name} v${entry.version}`) } })
    setDraft(undefined)
    notify(next === '審査待ち' ? '出品を審査に提出しました（デモ）' : '出品の下書きを保存しました（デモ）')
  }
  const usableName = !!draft?.plugin.name.trim()
  const validRelease = usableName && !!draft?.plugin.summary.trim() && !!draft?.entries.length && /^\d+\.\d+\.\d+$/.test(draft.plugin.version)
  return <>
    <Panel title="このプロジェクトの出品" icon={Store} action={<Button tone="primary" icon={PackagePlus} onClick={newPackage}>パッケージを作成</Button>}>
      {packages.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>パッケージ</th><th>収録内容</th><th>出品状況</th><th>操作</th></tr></thead><tbody>
        {packages.map(item => <tr key={item.plugin.id}><td><strong>{item.plugin.name}</strong><small className="block">v{item.plugin.version}</small></td><td>{item.entries.map(entry => `${entry.name} v${entry.version}`).join('、') || '未設定'}</td><td><Badge tone={statusTone(item.state)}>{item.state}・デモ</Badge>{item.comment && <small className="block">{item.comment}</small>}</td><td>
          {item.state === '審査待ち' && <Button icon={ClipboardCheck} onClick={() => { setReview(item); setComment('') }}>出品を審査</Button>}
          {['下書き', '差戻し'].includes(item.state) && <Button onClick={() => setDraft(item)}>下書きを開く</Button>}
        </td></tr>)}
      </tbody></table></div> : <Empty title="出品はありません">公開済みの Skill・MCP・Agent を選んでパッケージにまとめます。</Empty>}
    </Panel>
    {draft && <Modal title="市場に出品するパッケージ" close={() => setDraft(undefined)} actions={<><Button disabled={!usableName} onClick={() => save('下書き')}>下書きを保存（デモ）</Button><Button tone="primary" icon={Send} disabled={!validRelease} onClick={() => save('審査待ち')}>審査に提出（デモ）</Button></>}>
      <div className="form-line"><Field label="パッケージ名"><input value={draft.plugin.name} onChange={event => setDraft({ ...draft, plugin: { ...draft.plugin, name: event.target.value } })}/></Field><Field label="バージョン"><input value={draft.plugin.version} onChange={event => setDraft({ ...draft, plugin: { ...draft.plugin, version: event.target.value } })}/></Field></div>
      <Field label="カテゴリ"><select value={draft.plugin.category} onChange={event => setDraft({ ...draft, plugin: { ...draft.plugin, category: event.target.value } })}>{marketCategories.map(item => <option key={item}>{item}</option>)}</select></Field>
      <Field label="パッケージの説明"><textarea rows={3} value={draft.plugin.summary} onChange={event => setDraft({ ...draft, plugin: { ...draft.plugin, summary: event.target.value } })}/></Field>
      <div><h3>収録する公開版</h3>{available.length ? available.map(asset => <Field key={asset.id} label={`${asset.draft.name} の収録版`}><select value={draft.entries.find(entry => entry.id === asset.id)?.version ?? ''} onChange={event => {
        const entries = draft.entries.filter(entry => entry.id !== asset.id)
        const version = asset.versions.find(item => item.number === Number(event.target.value))
        setDraft({ ...draft, entries: version ? [...entries, { id: asset.id, version: version.number, name: version.data.name, kind: asset.kind }] : entries })
      }}><option value="">収録しない</option>{asset.versions.map(version => <option key={version.number} value={version.number}>v{version.number}</option>)}</select></Field>) : <Notice>先に Skill、MCP または Agent のデモ版を公開してください。</Notice>}</div>
      <div><h3>要求する権限</h3>{permissions.map(permission => <label className="filter-row" key={permission}><input type="checkbox" checked={draft.plugin.permissions.includes(permission)} onChange={event => setDraft({ ...draft, plugin: {
        ...draft.plugin, permissions: event.target.checked ? [...draft.plugin.permissions, permission] : draft.plugin.permissions.filter(item => item !== permission)
      } })}/>{permission}</label>)}</div>
    </Modal>}
    {review && <Modal title="市場への出品を審査（デモ）" close={() => setReview(undefined)} actions={<>
      <Button disabled={!comment.trim()} onClick={() => { persist({ ...review, state: '差戻し', comment }); setReview(undefined); notify('出品を差し戻しました（デモ）') }}>差戻し</Button>
      <Button tone="primary" disabled={!comment.trim()} onClick={() => { persist({ ...review, state: '公開済み', comment }); setReview(undefined); notify('市場に公開しました（デモ）') }}>承認して市場に公開</Button>
    </>}>
      <p>{review.plugin.name} v{review.plugin.version} ／ {review.entries.map(item => `${item.kind} · ${item.name} v${item.version}`).join('、')}</p>
      <Notice>承認後、このブラウザーのデモ市場に表示されます。</Notice>
      <Field label="審査コメント"><textarea rows={3} value={comment} onChange={event => setComment(event.target.value)}/></Field>
    </Modal>}
  </>
}
