import { useEffect, useState } from 'react'
import { FileText, Plus, RefreshCw, Upload } from 'lucide-react'
import {
  createProfile,
  createProfileVersion,
  getProjectSettings,
  listProfiles,
  listProfileVersions,
  updateProjectSettings,
} from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { Profile, ProfileVersion, ProjectSettings } from '../../api/schemas'
import { isProductMode } from '../../app/mode'
import { ModeGate } from '../../app/mode-gate'
import { useProductProjects } from '../../app/product-projects'
import { formatDateTime } from '../../app/strings'
import { Badge, Button, Empty, Field, Modal, Notice, PageHeader, Panel } from '../../ui/components'

const title = '業務プロファイル'
const description = '調査で参照する業務上の知識を版として積み上げ、プロジェクト設定から使う版を指定します。'
const starter = JSON.stringify({
  summary: '',
  domains: [
    { id: 'intake', name: '受付', processes: [
      { id: 'validate', name: '受付内容の確認', keywords: ['入力チェック'] },
    ] },
  ],
  glossary: [],
}, null, 2)

/** JSON を解析し、オブジェクトでなければ理由を返す。サーバーは content がオブジェクトでなければ 400 を返す。 */
function parseContent(text: string): { content?: Record<string, unknown>; problem?: string } {
  if (!text.trim()) return { problem: 'content を入力してください。' }
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch (cause) {
    return { problem: `JSON として解析できません: ${(cause as Error).message}` }
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return { problem: 'content はオブジェクトで指定してください。' }
  if (JSON.stringify(parsed).length > 262_144) return { problem: 'content は 256 KiB 以下にしてください。' }
  return { content: parsed as Record<string, unknown> }
}

export function ProfilesProduct() {
  const product = useProductProjects()
  const projectId = product.projectId
  const [profiles, setProfiles] = useState<Profile[]>([])
  const [settings, setSettings] = useState<ProjectSettings | null>(null)
  const [versions, setVersions] = useState<ProfileVersion[]>([])
  const [selected, setSelected] = useState<Profile>()
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [dialog, setDialog] = useState<'create' | 'version'>()
  const [key, setKey] = useState('')
  const [name, setName] = useState('')
  const [body, setBody] = useState(starter)

  useEffect(() => {
    if (!isProductMode || !projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const [list, current] = await Promise.all([
          listProfiles(projectId, controller.signal),
          getProjectSettings(projectId, controller.signal),
        ])
        if (controller.signal.aborted) return
        setProfiles(list)
        setSettings(current)
        setSelected(current => list.find(item => item.id === current?.id) ?? list[0])
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => {
    if (!isProductMode || !projectId || !selected) { setVersions([]); return }
    const controller = new AbortController()
    void (async () => {
      try {
        const list = await listProfileVersions(projectId, selected.id, controller.signal)
        if (!controller.signal.aborted) setVersions(list)
      } catch (cause) {
        if (!controller.signal.aborted) setActionError(describeApiError(cause))
      }
    })()
    return () => controller.abort()
  }, [projectId, selected, token])

  useEffect(() => { setNotice(''); setActionError('') }, [projectId])

  if (!isProductMode) return <ModeGate title={title} description={description} path="/profiles"/>

  const header = <PageHeader title={title} description={description} actions={<>
    <Button icon={RefreshCw} disabled={loading || pending !== ''} onClick={() => setToken(current => current + 1)}>再読み込み</Button>
    <Button icon={Plus} tone="primary" disabled={pending !== '' || !projectId} onClick={() => { setKey(''); setName(''); setDialog('create') }}>プロファイルを作成</Button>
  </>}/>

  if (!projectId) {
    return <>
      <PageHeader title={title} description={description}/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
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

  function create() {
    if (!projectId || !key.trim() || !name.trim()) return
    void run('create', async () => {
      const result = await createProfile(projectId, { key: key.trim(), name: name.trim() })
      setDialog(undefined)
      setNotice(result.created
        ? `プロファイル「${result.data.name}」を作成しました。`
        : `同じ内容のプロファイル「${result.data.name}」が既にあります。`)
      setToken(current => current + 1)
    })
  }

  function publish() {
    if (!projectId || !selected) return
    const check = parseContent(body)
    if (!check.content) { setActionError(check.problem ?? 'content を確認してください。'); return }
    void run('version', async () => {
      const result = await createProfileVersion(projectId, selected.id, { content: check.content! })
      setDialog(undefined)
      setNotice(`「${selected.name}」の version ${result.data.versionNo} を公開しました。`)
      setToken(current => current + 1)
    })
  }

  function bind(version: ProfileVersion | null) {
    if (!projectId || !settings) return
    void run('bind', async () => {
      const updated = await updateProjectSettings(projectId, {
        revision: settings.revision,
        profileVersionId: version ? version.id : null,
      })
      setSettings(updated)
      setNotice(version
        ? `プロジェクト設定に使う版を version ${version.versionNo} にしました。`
        : 'プロジェクト設定から業務プロファイルの指定を外しました。')
    })
  }

  const contentCheck = parseContent(body)
  const activeVersionId = settings?.profileVersionId ?? null

  return <>
    {header}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title={`プロファイル（${profiles.length} 件）`} icon={FileText}>
          {loading ? <div className="panel-body" role="status">読み込み中…</div>
            : error ? <div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div>
            : profiles.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>key / 名前</th><th>最新版</th><th>操作</th></tr></thead><tbody>
              {profiles.map(item => <tr className={item.id === selected?.id ? 'active-row' : ''} key={item.id}>
                <td><strong>{item.name}</strong><small className="block muted">{item.key}</small></td>
                <td>{item.latestVersionId ? <Badge tone="green">公開済み</Badge> : <Badge tone="neutral">版なし</Badge>}</td>
                <td><Button onClick={() => setSelected(item)}>版を管理</Button></td>
              </tr>)}
            </tbody></table></div>
            : <Empty title="プロファイルがありません">「プロファイルを作成」から key と名前を指定して作成してください。</Empty>}
        </Panel>
        {selected && <Panel title={`${selected.name} の版`} icon={Upload} action={<Button icon={Plus} disabled={pending !== ''} onClick={() => { setBody(starter); setDialog('version') }}>新しい版を公開</Button>}>
          {versions.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>版</th><th>内容ハッシュ</th><th>公開日時</th><th>プロジェクト設定</th></tr></thead><tbody>
            {versions.map(version => <tr key={version.id}>
              <td><strong>version {version.versionNo}</strong>{version.id === activeVersionId && <Badge tone="green">使用中</Badge>}</td>
              <td><code className="mono">{version.contentHash.slice(0, 12)}…</code></td>
              <td><small className="muted">{formatDateTime(version.publishedAt)}</small></td>
              <td>
                {version.id === activeVersionId
                  ? <Button disabled={pending !== ''} onClick={() => bind(null)}>指定を外す</Button>
                  : <Button disabled={pending !== ''} onClick={() => bind(version)}>この版を使う</Button>}
              </td>
            </tr>)}
          </tbody></table></div> : <div className="panel-body"><Notice>まだ版がありません。JSON オブジェクトの内容を公開してください。</Notice></div>}
        </Panel>}
      </div>
      <aside className="side-stack">
        <Panel title="プロジェクト設定" icon={FileText}><div className="panel-body">
          <dl className="key-values">
            <dt>プロジェクト</dt><dd>{projectId}</dd>
            <dt>使う業務プロファイル版</dt><dd>{activeVersionId ? `版 ID ${activeVersionId}` : '指定なし'}</dd>
            <dt>設定 revision</dt><dd><code>{settings?.revision ?? '—'}</code></dd>
          </dl>
          <Notice>設定の変更はプロジェクト管理者のみです。受付時に版が固定されるため、後から指定を替えても既存の調査は変わりません。</Notice>
          <small className="muted">更新日時 {formatDateTime(settings?.updatedAt)}</small>
        </div></Panel>
      </aside>
    </div>
    {dialog === 'create' && <Modal title="プロファイルを作成" close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={pending !== '' || !key.trim() || !name.trim()} onClick={create}>作成</Button>}>
      <Field label="key" hint="1〜100 文字。プロジェクト内で一意です。"><input autoFocus value={key} onChange={event => setKey(event.target.value)} placeholder="例：receipt"/></Field>
      <Field label="名前" hint="160 文字以内"><input value={name} onChange={event => setName(event.target.value)} placeholder="例：受付業務"/></Field>
      <Notice>同じ key のプロファイルは作成できません（409）。</Notice>
    </Modal>}
    {dialog === 'version' && selected && <Modal title={`${selected.name} の新しい版を公開`} close={() => setDialog(undefined)} actions={<Button tone="primary" disabled={pending !== '' || !contentCheck.content} onClick={publish}>公開</Button>}>
      <Field label="内容（JSON オブジェクト）" hint="256 KiB 以下。版は上書きできません。">
        <textarea className="mono" rows={12} spellCheck={false} value={body} onChange={event => setBody(event.target.value)}/>
      </Field>
      {contentCheck.problem && <Notice tone="red">{contentCheck.problem}</Notice>}
      <Notice>公開すると version 番号が採番され、内容とハッシュが固定されます。プロジェクト設定で使う版を選ぶと、新規の調査から参照されます。</Notice>
    </Modal>}
  </>
}
