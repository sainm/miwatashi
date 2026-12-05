import { useCallback, useEffect, useState } from 'react'
import { BookOpen, Database, FilePlus, RefreshCw, Search } from 'lucide-react'
import { importLocalSource, listLocalSources, searchLocalSources } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { LocalSource, SearchHit } from '../../api/schemas'
import { ModeGate } from '../../app/mode-gate'
import { isProductMode } from '../../app/mode'
import { useStore } from '../../app/store'
import { formatDateTime, localKnowledgeText } from '../../app/strings'
import { Badge, Button, Empty, Field, LinkButton, Notice, PageHeader, Panel, SearchBox } from '../../ui/components'

export function LocalKnowledge() {
  const { project } = useStore()
  const [sources, setSources] = useState<LocalSource[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [name, setName] = useState('')
  const [content, setContent] = useState('')
  const [pending, setPending] = useState(false)
  const [notice, setNotice] = useState('')
  const [formError, setFormError] = useState('')
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<SearchHit[]>([])
  const [truncated, setTruncated] = useState(false)
  const [searched, setSearched] = useState(false)
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState('')

  useEffect(() => {
    if (!isProductMode) return
    const controller = new AbortController()
    setLoading(true)
    setError('')
    listLocalSources(project.id, controller.signal)
      .then(result => { if (!controller.signal.aborted) setSources(result) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
      .finally(() => { if (!controller.signal.aborted) setLoading(false) })
    return () => controller.abort()
  }, [project.id, token])

  const search = useCallback(async () => {
    const term = query.trim()
    if (!term || searching) return
    setSearching(true)
    setSearchError('')
    try {
      const result = await searchLocalSources(project.id, term)
      setHits(result.hits)
      setTruncated(result.truncated)
      setSearched(true)
    } catch (cause) {
      setSearchError(describeApiError(cause))
    } finally {
      setSearching(false)
    }
  }, [project.id, query, searching])

  async function submit() {
    if (pending || !name.trim() || !content) return
    setPending(true)
    setFormError('')
    try {
      const result = await importLocalSource({ projectId: project.id, name: name.trim(), content })
      setNotice(result.created ? localKnowledgeText.imported : localKnowledgeText.unchanged)
      setName('')
      setContent('')
      setToken(current => current + 1)
    } catch (cause) {
      setFormError(describeApiError(cause))
    } finally {
      setPending(false)
    }
  }

  async function readFile(file: File) {
    setFormError('')
    try {
      setContent(await file.text())
      setName(file.name)
    } catch {
      setFormError(localKnowledgeText.fileError)
    }
  }

  if (!isProductMode) return <ModeGate title={localKnowledgeText.title} description={localKnowledgeText.description} path="/local-knowledge"/>

  return <>
    <PageHeader title={localKnowledgeText.title} description={localKnowledgeText.description} actions={<Button icon={RefreshCw} disabled={loading} onClick={() => setToken(current => current + 1)}>{localKnowledgeText.reload}</Button>}/>
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title={localKnowledgeText.listTitle} icon={Database} action={<Badge tone="blue">{sources.length} {localKnowledgeText.count}</Badge>}>
          {loading ? <div className="panel-body" role="status">{localKnowledgeText.loading}</div>
            : error ? <div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>{localKnowledgeText.retry}</Button></div>
            : sources.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>{localKnowledgeText.name}</th><th>{localKnowledgeText.importedAt}</th></tr></thead>
              <tbody>{sources.map(source => <tr key={source.id}><td>{source.name}</td><td>{formatDateTime(source.importedAt)}</td></tr>)}</tbody></table></div>
            : <Empty title={localKnowledgeText.emptyTitle}>{localKnowledgeText.emptyBody}</Empty>}
        </Panel>
        <Panel title={localKnowledgeText.searchTitle} icon={Search}>
          <div className="toolbar"><SearchBox label={localKnowledgeText.searchLabel} value={query} onChange={setQuery} placeholder={localKnowledgeText.searchHint}/><Button icon={Search} disabled={!query.trim() || searching} onClick={() => void search()}>{localKnowledgeText.searchAction}</Button></div>
          {searchError && <div className="panel-body"><Notice tone="red">{searchError}</Notice></div>}
          {searched && !searchError && (hits.length ? <div className="table-scroll"><table className="data-table mini"><thead><tr><th>{localKnowledgeText.name}</th><th>{localKnowledgeText.line}</th><th>{localKnowledgeText.text}</th></tr></thead>
            <tbody>{hits.map(hit => <tr key={`${hit.source.id}-${hit.source.line}`}><td>{hit.source.name}</td><td>{hit.source.line}</td><td>{hit.text}</td></tr>)}</tbody></table></div>
            : <Empty title={localKnowledgeText.noHits}/>)}
          {truncated && <div className="panel-footer"><Notice>{localKnowledgeText.truncated}</Notice></div>}
        </Panel>
      </div>
      <Panel title={localKnowledgeText.importTitle} icon={FilePlus}>
        <div className="form-rows">
          <Field label={localKnowledgeText.file} hint={localKnowledgeText.nameHint}><input type="file" accept=".txt,.md,.diff,.patch,.csv,.java,.sql" onChange={event => { const file = event.target.files?.[0]; if (file) void readFile(file) }}/></Field>
          <Field label={localKnowledgeText.name}><input value={name} onChange={event => setName(event.target.value)}/></Field>
          <Field label={localKnowledgeText.content} hint={localKnowledgeText.contentHint}><textarea rows={12} value={content} onChange={event => setContent(event.target.value)}/></Field>
          {formError && <Notice tone="red">{formError}</Notice>}
          {notice && <Notice tone="green">{notice}</Notice>}
          <Button tone="primary" icon={FilePlus} disabled={pending || !name.trim() || !content} onClick={() => void submit()}>{localKnowledgeText.importAction}</Button>
          <LinkButton to="/local-runs" icon={BookOpen}>{localKnowledgeText.backToRuns}</LinkButton>
        </div>
      </Panel>
    </div>
  </>
}
