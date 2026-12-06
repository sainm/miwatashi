import { useCallback, useEffect, useState } from 'react'
import { BookOpen, Database, FilePlus, RefreshCw, Search } from 'lucide-react'
import { addRunEvidence, importLocalSource, listLocalSources, listRuns, searchLocalSources } from '../../api/client'
import { describeApiError } from '../../api/errors'
import type { LocalSource, Run, SearchHit } from '../../api/schemas'
import { ModeGate } from '../../app/mode-gate'
import { isProductMode } from '../../app/mode'
import { useRoute } from '../../app/store'
import { formatDateTime, localKnowledgeText } from '../../app/strings'
import { ExternalKnowledge } from './external-knowledge'
import { SourceVersionDiff } from './source-version-diff'
import { Badge, Button, Empty, Field, LinkButton, Notice, PageHeader, Panel, SearchBox } from '../../ui/components'

export function LocalKnowledge({ projectId, explorer = false }: { projectId?: string; explorer?: boolean }) {
  const { query: route } = useRoute()
  const [runs, setRuns] = useState<Run[]>([])
  const [runId, setRunId] = useState(Number(route.get('run')) || 0)
  const [attaching, setAttaching] = useState(false)
  const [attached, setAttached] = useState<string[]>([])
  const [sources, setSources] = useState<LocalSource[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [token, setToken] = useState(0)
  const [name, setName] = useState('')
  const [content, setContent] = useState('')
  const [pending, setPending] = useState(false)
  const [readingFile, setReadingFile] = useState(false)
  const [notice, setNotice] = useState('')
  const [formError, setFormError] = useState('')
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<SearchHit[]>([])
  const [truncated, setTruncated] = useState(false)
  const [searched, setSearched] = useState(false)
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState('')

  useEffect(() => {
    if (!isProductMode || !projectId) return
    const controller = new AbortController()
    setLoading(true)
    setError('')
    listLocalSources(projectId, controller.signal)
      .then(result => { if (!controller.signal.aborted) setSources(result) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
      .finally(() => { if (!controller.signal.aborted) setLoading(false) })
    return () => controller.abort()
  }, [projectId, token])

  useEffect(() => {
    if (!projectId || !explorer) return
    const controller = new AbortController()
    listRuns(projectId, controller.signal).then(result => {
      if (!controller.signal.aborted) setRuns(result)
    }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    return () => controller.abort()
  }, [projectId, explorer])

  async function useAsEvidence(hit: SearchHit) {
    if (!projectId || !runs.some(run => run.id === runId) || attaching) return
    setAttaching(true)
    setSearchError('')
    try {
      await addRunEvidence(projectId, runId, { sourceId: hit.source.id, line: hit.source.line })
      setAttached(previous => [...previous, `${runId}:${hit.source.id}:${hit.source.line}`])
    } catch (cause) {
      setSearchError(describeApiError(cause))
    } finally {
      setAttaching(false)
    }
  }

  const search = useCallback(async () => {
    const term = query.trim()
    if (!projectId || !term || searching) return
    setSearching(true)
    setSearchError('')
    try {
      const result = await searchLocalSources(projectId, term)
      setHits(result.hits)
      setTruncated(result.truncated)
      setSearched(true)
    } catch (cause) {
      setSearchError(describeApiError(cause))
    } finally {
      setSearching(false)
    }
  }, [projectId, query, searching])

  async function submit() {
    if (!projectId || pending || readingFile || !name.trim() || !content) return
    setPending(true)
    setFormError('')
    try {
      const result = await importLocalSource({ projectId: projectId, name: name.trim(), content })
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
    setNotice('')
    setName('')
    setContent('')
    if (file.size > 256 * 1024) {
      setFormError(localKnowledgeText.fileTooLarge)
      return
    }
    setReadingFile(true)
    try {
      // Preserve decoded source text and reject damaged encoding instead of substituting characters.
      const source = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer())
      if (source.includes('\0')) throw new Error('not text')
      setContent(source)
      setName(file.name)
    } catch {
      setFormError(localKnowledgeText.fileError)
    } finally {
      setReadingFile(false)
    }
  }

  if (!isProductMode) return <ModeGate title={localKnowledgeText.title} description={localKnowledgeText.description} path="/local-knowledge"/>

  if (!projectId) return <Empty title="プロジェクトを選択してください。"/>

  return <>
    <PageHeader title={explorer ? 'ナレッジ探索' : localKnowledgeText.title} description={localKnowledgeText.description} actions={<Button icon={RefreshCw} disabled={loading} onClick={() => setToken(current => current + 1)}>{localKnowledgeText.reload}</Button>}/>
    {explorer && <ExternalKnowledge key={projectId} projectId={projectId} runs={runs} runId={runId} onRunChange={setRunId}/>}
    <div className="page-grid management-layout">
      <div className="side-stack">
        <Panel title={localKnowledgeText.listTitle} icon={Database} action={<Badge tone="blue">{sources.length} {localKnowledgeText.count}</Badge>}>
          {loading ? <div className="panel-body" role="status">{localKnowledgeText.loading}</div>
            : error ? <div className="panel-body"><Notice tone="red">{error}</Notice><Button icon={RefreshCw} onClick={() => setToken(current => current + 1)}>{localKnowledgeText.retry}</Button></div>
            : sources.length ? <div className="table-scroll"><table className="data-table"><thead><tr><th>{localKnowledgeText.name}</th><th>{localKnowledgeText.importedAt}</th></tr></thead>
              <tbody>{sources.map(source => <tr key={source.id}><td>{source.name}</td><td>{formatDateTime(source.importedAt)}</td></tr>)}</tbody></table></div>
            : <Empty title={localKnowledgeText.emptyTitle}>{localKnowledgeText.emptyBody}</Empty>}
        </Panel>
        {explorer && <SourceVersionDiff key={projectId} projectId={projectId} sources={sources}
          runId={runs.some(run => run.id === runId) ? runId : undefined}/>}
        <Panel title={localKnowledgeText.searchTitle} icon={Search}>
          {explorer && <div className="panel-body"><Field label="根拠を追加する調査"><select value={runId || ''} onChange={event => setRunId(Number(event.target.value))}>
            <option value="">調査を選択</option>{runs.map(run => <option value={run.id} key={run.id}>{run.title}</option>)}
          </select></Field>{runs.some(run => run.id === runId) && <LinkButton to={`/investigations/${runId}`}>選択した調査を開く</LinkButton>}</div>}
          <div className="toolbar"><SearchBox label={localKnowledgeText.searchLabel} value={query} onChange={setQuery} placeholder={localKnowledgeText.searchHint}/><Button icon={Search} disabled={!query.trim() || searching} onClick={() => void search()}>{localKnowledgeText.searchAction}</Button></div>
          {searchError && <div className="panel-body"><Notice tone="red">{searchError}</Notice></div>}
          {searched && !searchError && (hits.length ? <div className="table-scroll"><table className="data-table mini"><thead><tr><th>{localKnowledgeText.name}</th><th>{localKnowledgeText.line}</th><th>{localKnowledgeText.text}</th>{explorer && <th>根拠</th>}</tr></thead>
            <tbody>{hits.map(hit => {
              const added = attached.includes(`${runId}:${hit.source.id}:${hit.source.line}`)
              return <tr key={`${hit.source.id}-${hit.source.line}`}><td>{hit.source.name}</td><td>{hit.source.line}</td><td>{hit.text}</td>
                {explorer && <td><Button disabled={added || attaching || !runs.some(run => run.id === runId)} onClick={() => void useAsEvidence(hit)}>{added ? '追加済み' : '根拠に追加'}</Button></td>}
              </tr>
            })}</tbody></table></div>
            : <Empty title={localKnowledgeText.noHits}/>)}
          {truncated && <div className="panel-footer"><Notice>{localKnowledgeText.truncated}</Notice></div>}
        </Panel>
      </div>
      <Panel title={localKnowledgeText.importTitle} icon={FilePlus}>
        <div className="form-rows">
          <Field label={localKnowledgeText.file} hint={localKnowledgeText.nameHint}><input type="file" disabled={pending || readingFile} accept=".txt,.md,.diff,.patch,.csv,.java,.jsp,.jspx,.sql" onChange={event => {
            const file = event.currentTarget.files?.[0]
            event.currentTarget.value = ''
            if (file) void readFile(file)
          }}/></Field>
          <Field label={localKnowledgeText.name}><input value={name} disabled={readingFile || pending} onChange={event => setName(event.target.value)}/></Field>
          <Field label={localKnowledgeText.content} hint={localKnowledgeText.contentHint}><textarea rows={12} disabled={readingFile || pending} value={content} onChange={event => setContent(event.target.value)}/></Field>
          {formError && <Notice tone="red">{formError}</Notice>}
          {notice && <Notice tone="green">{notice}</Notice>}
          <Button tone="primary" icon={FilePlus} disabled={pending || readingFile || !name.trim() || !content} onClick={() => void submit()}>{localKnowledgeText.importAction}</Button>
          <LinkButton to="/local-runs" icon={BookOpen}>{localKnowledgeText.backToRuns}</LinkButton>
        </div>
      </Panel>
    </div>
  </>
}
