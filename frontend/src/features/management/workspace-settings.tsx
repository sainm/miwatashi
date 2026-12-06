import { useEffect, useRef, useState } from 'react'
import { Save } from 'lucide-react'
import { createProject, getPreferences, getProjectSettings, listEngineReleases, listEngines, listKnowledgeConnections, listKnowledgeSnapshots, listProfiles, listProfileVersions, updatePreferences, updateProject, updateProjectSettings } from '../../api/client'
import { newRequestId } from '../../api/config'
import { describeApiError } from '../../api/errors'
import type { Preferences } from '../../api/schemas'
import { loadProductProjects, selectProductProject, useProductProjects } from '../../app/product-projects'
import { ApiStatus } from '../../app/api-status'
import { Badge, Button, Field, LinkButton, Notice, PageHeader, Panel } from '../../ui/components'

export function ProductSettings({ onDensity }: { onDensity: (density: Preferences['density']) => void }) {
  const [settings, setSettings] = useState<Preferences>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [saved, setSaved] = useState(false)
  const [reload, setReload] = useState(0)

  useEffect(() => {
    const controller = new AbortController()
    getPreferences(controller.signal)
      .then(setSettings)
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [reload])

  async function save() {
    if (!settings || busy) return
    setBusy(true)
    setError('')
    setSaved(false)
    try {
      const updated = await updatePreferences({ ...settings, displayName: settings.displayName?.trim() || null })
      setSettings(updated)
      onDensity(updated.density)
      setSaved(true)
    } catch (cause) {
      setError(describeApiError(cause))
    } finally {
      setBusy(false)
    }
  }

  return <>
    <PageHeader title="設定" description="個人設定とローカル API の接続状態を確認します。" actions={<ApiStatus/>}/>
    <Panel title="個人設定">
      <div className="form-rows">
        {error && <Notice tone="red">{error} <Button onClick={() => setReload(value => value + 1)}>再読み込み</Button></Notice>}
        {saved && <Notice tone="green">設定を保存しました。</Notice>}
        {settings && <>
          <Field label="表示名"><input value={settings.displayName ?? ''} maxLength={160} onChange={event => setSettings({ ...settings, displayName: event.target.value })}/></Field>
          <Field label="表示密度"><select value={settings.density} onChange={event => setSettings({ ...settings, density: event.target.value === 'compact' ? 'compact' : 'comfortable' })}><option value="comfortable">標準</option><option value="compact">コンパクト</option></select></Field>
          <Button icon={Save} disabled={busy} onClick={() => void save()}>設定を保存</Button>
        </>}
      </div>
    </Panel>
    <Panel title="接続"><div className="panel-body"><LinkButton to="/projects">プロジェクトの接続設定</LinkButton></div></Panel>
  </>
}

async function loadBindings(projectId: string, signal: AbortSignal) {
  const [settings, engines, profiles, connections] = await Promise.all([
    getProjectSettings(projectId, signal), listEngines(projectId, signal), listProfiles(projectId, signal), listKnowledgeConnections(projectId, signal),
  ])
  const [engineReleases, profileVersions] = await Promise.all([
    Promise.all(engines.map(async engine => (await listEngineReleases(projectId, engine.id, signal)).filter(release => !release.candidate).map(release => ({
      id: release.id, label: `${engine.name} / release ${release.releaseNo}`,
    })))),
    Promise.all(profiles.map(async profile => (await listProfileVersions(projectId, profile.id, signal)).map(version => ({
      id: version.id, label: `${profile.name} / v${version.versionNo}`,
    })))),
  ])
  return { settings, engines: engineReleases.flat(), profiles: profileVersions.flat(), connections }
}

export function ProductProjects() {
  const projects = useProductProjects()
  const selected = projects.projects.find(project => project.id === projects.projectId)
  const projectId = selected?.id
  const [bindings, setBindings] = useState<Awaited<ReturnType<typeof loadBindings>>>()
  const [displayName, setDisplayName] = useState('')
  const [key, setKey] = useState('')
  const [name, setName] = useState('')
  const [snapshots, setSnapshots] = useState<Awaited<ReturnType<typeof listKnowledgeSnapshots>>>([])
  const [error, setError] = useState('')
  const [saved, setSaved] = useState('')
  const [busy, setBusy] = useState(false)
  const [reload, setReload] = useState(0)
  const creation = useRef<{ key: string; name: string; requestId: string } | undefined>(undefined)

  useEffect(() => {
    setDisplayName(selected?.displayName ?? '')
  }, [selected])

  useEffect(() => {
    setBindings(undefined)
    if (!projectId) return
    const controller = new AbortController()
    loadBindings(projectId, controller.signal).then(setBindings)
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, reload])

  const connectionId = bindings?.settings.knowledgeConnectionId
  useEffect(() => {
    setSnapshots([])
    if (!projectId || !connectionId) return
    const controller = new AbortController()
    listKnowledgeSnapshots(projectId, connectionId, controller.signal).then(setSnapshots)
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, connectionId])

  async function write(action: () => Promise<void>) {
    if (busy) return
    setError('')
    setSaved('')
    setBusy(true)
    try {
      await action()
    } catch (cause) {
      setError(describeApiError(cause))
    } finally {
      setBusy(false)
    }
  }

  function create() {
    void write(async () => {
      if (creation.current?.key !== key || creation.current.name !== name) {
        creation.current = { key, name, requestId: newRequestId() }
      }
      const project = await createProject({ projectId: key.trim(), displayName: name.trim(), requestId: creation.current.requestId })
      creation.current = undefined
      await loadProductProjects()
      selectProductProject(project.id)
      setKey('')
      setName('')
      setSaved('プロジェクトを作成しました。')
    })
  }

  function saveName() {
    if (!selected) return
    void write(async () => {
      await updateProject(selected.id, { displayName: displayName.trim(), revision: selected.revision })
      await loadProductProjects()
      setSaved('プロジェクト名を保存しました。')
    })
  }

  function saveBindings() {
    if (!projectId || !bindings) return
    void write(async () => {
      const { revision, engineReleaseId, profileVersionId, knowledgeConnectionId } = bindings.settings
      const updated = await updateProjectSettings(projectId, { revision, engineReleaseId, profileVersionId, knowledgeConnectionId })
      setBindings({ ...bindings, settings: updated })
      setSaved('関連付けを保存しました。')
    })
  }

  const admin = selected?.roles.includes('admin')
  type Binding = 'engineReleaseId' | 'profileVersionId' | 'knowledgeConnectionId'
  function binding(field: Binding, label: string, options: { id: number; label: string }[]) {
    if (!bindings) return null
    return <Field label={label}><select disabled={!admin || busy} value={bindings.settings[field] ?? ''} onChange={event =>
      setBindings({ ...bindings, settings: { ...bindings.settings, [field]: Number(event.target.value) || null } })
    }><option value="">未指定</option>{options.map(option => <option key={option.id} value={option.id}>{option.label}</option>)}</select></Field>
  }

  return <>
    <PageHeader title="プロジェクト" description="調査に使う公開版、業務プロファイル、ナレッジ参照を設定します。"/>
    {(error || projects.error) && <Notice tone="red">{error || projects.error} <Button onClick={() => { setError(''); void loadProductProjects(); setReload(value => value + 1) }}>再読み込み</Button></Notice>}
    {saved && <Notice tone="green">{saved}</Notice>}
    <div className="page-grid management-layout">
      <div className="side-stack">
        {selected && <Panel title={selected.displayName} action={<Badge tone="blue">{selected.id}</Badge>}>
          <div className="form-rows">
            <Field label="プロジェクト名"><input disabled={!admin || busy} value={displayName} maxLength={160} onChange={event => setDisplayName(event.target.value)}/></Field>
            <Button icon={Save} disabled={!admin || busy || !displayName.trim() || displayName.trim() === selected.displayName} onClick={saveName}>名前を保存</Button>
            {bindings && <>
              {binding('engineReleaseId', 'エンジン公開版', bindings.engines)}
              {binding('profileVersionId', '業務プロファイル版', bindings.profiles)}
              {binding('knowledgeConnectionId', 'ナレッジ参照', bindings.connections.map(item => ({ id: item.id, label: `${item.displayName} (${item.state})` })))}
              <Field label="登録済みのナレッジ版">{snapshots.length ? <ul>{snapshots.map(item => <li key={item.id}>{item.snapshotKey}</li>)}</ul> : <p>登録済みの版はありません。</p>}</Field>
              <Button icon={Save} disabled={!admin || busy} onClick={saveBindings}>関連付けを保存</Button>
            </>}
          </div>
        </Panel>}
      </div>
      <Panel title="プロジェクトを作成"><div className="form-rows">
        <Field label="プロジェクト ID"><input value={key} maxLength={100} onChange={event => setKey(event.target.value)}/></Field>
        <Field label="表示名"><input value={name} maxLength={160} onChange={event => setName(event.target.value)}/></Field>
        <Button tone="primary" disabled={busy || !/^[a-zA-Z0-9_-]+$/.test(key.trim()) || !name.trim()} onClick={create}>作成</Button>
      </div></Panel>
    </div>
  </>
}
