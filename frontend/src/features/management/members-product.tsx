import { Fragment, useEffect, useState } from 'react'
import { RefreshCw, ShieldCheck, UserMinus, UserPlus, Users } from 'lucide-react'
import { addProjectMember, listProjectMembers, revokeProjectRole } from '../../api/client'
import { newRequestId } from '../../api/config'
import { describeApiError } from '../../api/errors'
import type { ProjectMember, Role } from '../../api/schemas'
import { isProductMode } from '../../app/mode'
import { ModeGate } from '../../app/mode-gate'
import { loadProductProjects, useProductProjects } from '../../app/product-projects'
import { Badge, Button, Empty, Field, Modal, Notice, PageHeader, Panel } from '../../ui/components'

const roles: { value: Role; label: string; note: string }[] = [
  { value: 'reader', label: 'reader（閲覧）', note: 'Run・資料・資産の閲覧のみ。実行や作成はできない。' },
  { value: 'investigator', label: 'investigator（調査）', note: '調査の実行と所見の記録ができる。公開や審査はできない。' },
  { value: 'author', label: 'author（作成）', note: '制作資産・市場パッケージ・プロファイルを作成できる。' },
  { value: 'reviewer', label: 'reviewer（審査）', note: '市場申請とナレッジ申請を審査できる。' },
  { value: 'admin', label: 'admin（管理）', note: 'メンバー・利用許可・プロジェクト設定を含むすべての操作。' },
]
const roleLabel = (role: Role) => roles.find(item => item.value === role)?.label ?? role
const roleTone: Record<Role, string> = { reader: 'neutral', investigator: 'blue', author: 'gold', reviewer: 'blue', admin: 'green' }

const title = 'メンバー'
const description = 'プロジェクトに参加する利用者と役割を管理します。役割はプロジェクト単位です。'

export function MembersProduct() {
  const product = useProductProjects()
  const projectId = product.projectId
  const canAdmin = !!product.projects.find(item => item.id === projectId)?.roles.includes('admin')
  const [members, setMembers] = useState<ProjectMember[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [pending, setPending] = useState('')
  const [actionError, setActionError] = useState('')
  const [notice, setNotice] = useState('')
  const [dialog, setDialog] = useState(false)
  const [revokeTarget, setRevokeTarget] = useState<{ member: ProjectMember; requestId: string }>()
  const [subjectId, setSubjectId] = useState('')
  const [role, setRole] = useState<Role>('reader')

  useEffect(() => {
    if (!isProductMode || !projectId) { setLoading(false); return }
    const controller = new AbortController()
    setLoading(true)
    setError('')
    void (async () => {
      try {
        const list = await listProjectMembers(projectId, controller.signal)
        if (!controller.signal.aborted) setMembers(list)
      } catch (cause) {
        if (!controller.signal.aborted) setError(describeApiError(cause))
      } finally {
        if (!controller.signal.aborted) setLoading(false)
      }
    })()
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => { setNotice(''); setActionError(''); setDialog(false); setRevokeTarget(undefined) }, [projectId])

  if (!isProductMode) return <ModeGate title={title} description={description} path="/members"/>

  const header = <PageHeader title={title} description={description} actions={<>
    <Button icon={RefreshCw} disabled={loading || pending !== ''} onClick={() => setToken(current => current + 1)}>再読み込み</Button>
    {canAdmin && <Button icon={UserPlus} tone="primary" disabled={pending !== '' || !projectId} onClick={() => { setSubjectId(''); setRole('reader'); setDialog(true) }}>メンバーを追加</Button>}
  </>}/>

  if (!projectId) {
    return <>
      <PageHeader title={title} description={description}/>
      <Empty title="プロジェクトがありません">ヘッダーでプロジェクトを選択するか、プロジェクトを作成してください。</Empty>
    </>
  }

  function add() {
    if (!canAdmin || !projectId || !subjectId.trim()) return
    void (async () => {
      if (pending) return
      setPending('add')
      setActionError('')
      setNotice('')
      try {
        const result = await addProjectMember(projectId, { subjectId: subjectId.trim(), role })
        setDialog(false)
        setNotice(result.created
          ? `${result.data.subjectId} に「${result.data.role}」を付与しました。`
          : `${result.data.subjectId} には既に「${result.data.role}」が付与されています。`)
        setToken(current => current + 1)
      } catch (cause) {
        setActionError(describeApiError(cause))
      } finally {
        setPending('')
      }
    })()
  }

  async function revoke() {
    if (!canAdmin || !projectId || !revokeTarget || revokeTarget.member.projectId !== projectId || pending) return
    const { member, requestId } = revokeTarget
    setPending('revoke')
    setActionError('')
    setNotice('')
    try {
      const record = await revokeProjectRole(projectId, { subjectId: member.subjectId, role: member.role, requestId })
      setRevokeTarget(undefined)
      setNotice(`${record.subjectId} の「${roleLabel(member.role)}」を取り消しました。`)
      setToken(value => value + 1)
      await loadProductProjects()
    } catch (cause) {
      setActionError(describeApiError(cause))
    } finally {
      setPending('')
    }
  }

  return <>
    {header}
    {actionError && <Notice tone="red">{actionError}</Notice>}
    {notice && <Notice tone="green">{notice}</Notice>}
    <div className="page-grid management-layout">
      <Panel title={`メンバー（${members.length} 件）`} icon={Users}>
        {loading ? <div className="panel-body" role="status">読み込み中…</div>
          : error ? <div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>再試行</Button></div>
          : members.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>利用者</th><th>役割</th>{canAdmin && <th>操作</th>}</tr></thead><tbody>
            {members.map(member => <tr key={`${member.subjectId}-${member.role}`}>
              <td><strong>{member.displayName || member.subjectId}</strong><small className="block muted">{member.subjectId}</small></td>
              <td><Badge tone={roleTone[member.role]}>{roleLabel(member.role)}</Badge></td>
              {canAdmin && <td><Button icon={UserMinus}
                disabled={pending !== '' || (member.role === 'admin' && members.filter(item => item.role === 'admin').length === 1)}
                onClick={() => { setActionError(''); setRevokeTarget({ member, requestId: newRequestId() }) }}>この役割を取り消す</Button></td>}
            </tr>)}
          </tbody></table></div>
          : <Empty title="メンバーがいません"/>}
      </Panel>
      <aside className="side-stack">
        <Panel title="役割" icon={ShieldCheck}><div className="panel-body">
          <dl className="key-values">
            {roles.map(item => <Fragment key={item.value}><dt>{item.value}</dt><dd>{item.note}</dd></Fragment>)}
          </dl>
          <Notice>契約に利用者を作成する操作がないため、存在しない利用者は追加できません（404）。同じ利用者へ別の役割を追加できます。最後の管理者の役割は取り消せません。</Notice>
        </div></Panel>
      </aside>
    </div>
    {revokeTarget && canAdmin && revokeTarget.member.projectId === projectId && <Modal title="役割の取り消し"
      close={() => { if (!pending) setRevokeTarget(undefined) }}
      actions={<Button tone="primary" disabled={pending !== ''} onClick={() => void revoke()}>役割を取り消す</Button>}>
      <p>{revokeTarget.member.subjectId} から「{roleLabel(revokeTarget.member.role)}」を取り消します。</p>
      <Notice tone="gold">ほかの役割は残ります。最後の役割を取り消すと、このプロジェクトにアクセスできなくなります。利用者アカウントは削除しません。</Notice>
      {actionError && <Notice tone="red">{actionError}</Notice>}
    </Modal>}
    {dialog && canAdmin && <Modal title="メンバーを追加" close={() => setDialog(false)} actions={<Button tone="primary" disabled={pending !== '' || !subjectId.trim()} onClick={add}>役割を付与</Button>}>
      <Field label="利用者 ID" hint="1〜100 文字。既に存在する利用者を指定してください。"><input autoFocus value={subjectId} onChange={event => setSubjectId(event.target.value)} placeholder="例：local-user"/></Field>
      <Field label="役割"><select value={role} onChange={event => setRole(event.target.value as Role)}>{roles.map(item => <option key={item.value} value={item.value}>{item.label}</option>)}</select></Field>
      <Notice>{roles.find(item => item.value === role)?.note}</Notice>
      <Notice tone="gold">同じ利用者・同じ役割の再付与は 409 になります。別の役割は追加できます。</Notice>
    </Modal>}
  </>
}
