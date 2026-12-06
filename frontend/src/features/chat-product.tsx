import { useEffect, useRef, useState } from 'react'
import { ArrowUp, ClipboardList, MessageSquare, Plus, ScanSearch } from 'lucide-react'
import { createLibrary, defineComponent, Renderer } from '@openuidev/react-lang'
import { TextContent } from '@openuidev/react-ui/TextContent'
import '@openuidev/react-ui/styles/index.css'
import { z } from 'zod/v4'
import { createMessage, createThread, getExecution, getInvestigationPlan, getRun, listExecutions, listMessages, listThreads } from '../api/client'
import { newRequestId } from '../api/config'
import { describeApiError } from '../api/errors'
import type { ExecutionDetail, InvestigationPlan, Message, Run, RunEvent, Thread } from '../api/schemas'
import { subscribeRunEvents } from '../api/events'
import { RunPresentation, readLocalSearch, readRuntimeBudget } from './investigation/run-presentation'
import { readSupplementEvent } from './investigation/supplement-progress'
import { readPlanRanking, readUnresolved } from './investigation/plan-ranking'
import { go, useRoute } from '../app/store'
import { Badge, Button, Empty, LinkButton, Notice, PageHeader, Panel } from '../ui/components'

const RunSummary = defineComponent({
  name: 'RunSummary',
  description: 'Links to a persisted investigation in the current project.',
  props: z.object({ projectId: z.string(), runId: z.number().int().positive(), threadId: z.number().int().positive() }),
  component: ({ props: { projectId, runId, threadId } }) => {
    const [run, setRun] = useState<Run | null>(null)
    const [plan, setPlan] = useState<InvestigationPlan>()
    const [detail, setDetail] = useState<ExecutionDetail>()
    const [evidence, setEvidence] = useState<RunEvent[]>([])
    const [planEvents, setPlanEvents] = useState<RunEvent[]>([])
    const [error, setError] = useState('')
    useEffect(() => {
      const controller = new AbortController()
      setPlanEvents([])
      let timer: number | undefined
      let request = 0
      function refresh() {
        const sequence = ++request
        Promise.all([
          getRun(projectId, runId, controller.signal),
          getInvestigationPlan(projectId, runId, controller.signal),
          listExecutions(projectId, runId, controller.signal),
        ]).then(async ([record, nextPlan, executions]) => {
          const latest = executions[0]
          const next = latest && await getExecution(projectId, runId, latest.id, controller.signal)
          if (!controller.signal.aborted && sequence === request) {
            setRun(record)
            setPlan(nextPlan)
            setDetail(next)
            setError('')
          }
        }).catch(cause => { if (!controller.signal.aborted && sequence === request) setError(describeApiError(cause)) })
      }
      refresh()
      const stop = subscribeRunEvents({ projectId, runId, onState: () => {}, onEvent: event => {
        if (event.kind === 'run.evidence_added') {
          setEvidence(current => [event, ...current.filter(item => item.sequence !== event.sequence)].slice(0, 15))
        }
        if (readRuntimeBudget(event) || readLocalSearch(event) || readSupplementEvent(event) || readPlanRanking(event) || readUnresolved(event)) {
          setPlanEvents(current => [...current.filter(item => item.sequence !== event.sequence), event]
            .sort((left, right) => left.sequence - right.sequence).slice(-100))
        }
        if (!['run.context_registered', 'execution.queued', 'execution.started', 'execution.finished', 'finding.updated', 'finding.confirmed'].includes(event.kind)) return
        window.clearTimeout(timer)
        timer = window.setTimeout(refresh, 300)
      } })
      return () => {
        controller.abort()
        window.clearTimeout(timer)
        stop()
      }
    }, [projectId, runId])
    return <section className="embedded-run">
      <div className="summary-band"><div className="summary-name"><ClipboardList size={18}/><strong>{run?.title ?? '影響調査'}</strong></div><code>Run #{runId}</code></div>
      {error && <Notice tone="red">{error}</Notice>}
      {run && <TextContent>{run.objective}</TextContent>}
      {run && <RunPresentation section="briefing" plan={plan} findings={detail?.findings} execution={detail?.execution} evidence={evidence} supplementEvents={planEvents} rankingEvents={planEvents}/>}
      <div className="transcript-actions"><LinkButton to={`/investigations/${runId}?thread=${threadId}`} icon={ScanSearch}>調査ワークスペースを開く</LinkButton></div>
    </section>
  },
})
const library = createLibrary({ components: [RunSummary], root: 'RunSummary' })

export function ChatProduct({ projectId }: { projectId: string }) {
  const { query } = useRoute()
  const requested = query.get('thread')
  const [threads, setThreads] = useState<Thread[]>([])
  const [messages, setMessages] = useState<Message[]>([])
  const [loadedThread, setLoadedThread] = useState<number>()
  const current = requested === 'new' ? undefined : requested
    ? threads.find(thread => String(thread.id) === requested)
    : threads[0]
  const threadId = current?.id
  const [input, setInput] = useState('')
  const [busy, setBusy] = useState(false)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [reload, setReload] = useState(0)
  const submitted = useRef<{ text: string; mode: 'question' | 'investigation'; requestId: string; threadRequest: string; thread?: Thread } | null>(null)

  useEffect(() => {
    const controller = new AbortController()
    listThreads(projectId, controller.signal)
      .then(result => { if (!controller.signal.aborted) setThreads(result) })
      .catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
      .finally(() => { if (!controller.signal.aborted) setLoading(false) })
    return () => controller.abort()
  }, [projectId, reload])

  useEffect(() => {
    if (!threadId) return
    const controller = new AbortController()
    let timer: number | undefined
    function poll() {
      if (!threadId) return
      listMessages(projectId, threadId, controller.signal).then(next => {
        if (controller.signal.aborted) return
        setMessages(next)
        setLoadedThread(threadId)
        if (next.some(message => message.status === 'queued' || message.status === 'running')) {
          timer = window.setTimeout(poll, 1000)
        }
      }).catch(cause => { if (!controller.signal.aborted) setError(describeApiError(cause)) })
    }
    poll()
    return () => {
      controller.abort()
      window.clearTimeout(timer)
    }
  }, [projectId, threadId, reload])

  async function submit(mode: 'question' | 'investigation') {
    const text = input.trim()
    if (!text || busy || loading) return
    let retry = submitted.current
    if (!retry || retry.text !== text || retry.mode !== mode || (current && retry.thread?.id !== current.id)) {
      retry = { text, mode, requestId: newRequestId(), threadRequest: newRequestId(), thread: current }
      submitted.current = retry
    }
    setError('')
    setBusy(true)
    try {
      const thread = retry.thread ?? await createThread(projectId, Array.from(text).slice(0, 80).join(''), retry.threadRequest)
      retry.thread = thread
      await createMessage(projectId, thread.id, { text, mode, requestId: retry.requestId })
      submitted.current = null
      setInput('')
      setThreads(previous => [thread, ...previous.filter(item => item.id !== thread.id)])
      go(`/chat?thread=${thread.id}`)
      setReload(value => value + 1)
    } catch (cause) {
      setError(describeApiError(cause))
    } finally {
      setBusy(false)
    }
  }

  return <>
    <PageHeader title="AI 調査チャット" description="プロジェクトの会話を保存します。調査は明示的に開始できます。" actions={<Button icon={Plus} disabled={busy} onClick={() => {
      submitted.current = null
      setInput('')
      setError('')
      go('/chat?thread=new')
    }}>新しいチャット</Button>}/>
    <div className="chat-layout page-grid">
      <Panel className="chat-main">
        <div className="conversation-bar"><div><MessageSquare size={17}/><strong>{current?.title ?? '新しいチャット'}</strong></div></div>
        {error && <div className="panel-body"><Notice tone="red">{error}</Notice><Button onClick={() => setReload(value => value + 1)}>再読み込み</Button></div>}
        <div className="transcript" aria-live="polite">
          {loading || (threadId && loadedThread !== threadId) ? <p role="status">読み込み中…</p>
            : !threadId || !messages.length ? <Empty title="メッセージを入力してください。"/>
              : messages.map(message => <article className={`message ${message.role}`} key={message.id}>
                <div className="message-body">
                  <div className="message-by">{message.role === 'user' ? 'あなた' : '調査アシスタント'}</div>
                  {message.role === 'user' ? <div className="user-bubble">{message.text}</div>
                    : message.status === 'failed' ? <Notice tone="red">{message.text}</Notice>
                      : message.status === 'completed' ? <TextContent className="assistant-text">{message.text}</TextContent>
                        : <Badge tone="blue">応答を生成中</Badge>}
                  {message.runIds.map(runId => <Renderer key={runId} response={`root = RunSummary(${JSON.stringify(projectId)}, ${runId}, ${threadId})`} library={library} isStreaming={false}/>)}
                </div>
              </article>)}
        </div>
        <form className="composer-area" onSubmit={event => { event.preventDefault(); void submit('question') }}>
          <div className="composer"><textarea aria-label="メッセージ" rows={2} maxLength={4000} value={input} onChange={event => setInput(event.target.value)} onKeyDown={event => {
            if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault()
              void submit('question')
            }
          }}/>
            <div className="composer-footer">
              <Button icon={ScanSearch} disabled={busy || loading || !input.trim()} onClick={() => void submit('investigation')}>調査を開始</Button>
              <Button type="submit" aria-label="送信" icon={ArrowUp} tone="primary" disabled={busy || loading || !input.trim()}/>
            </div>
          </div>
        </form>
      </Panel>
      <Panel title="会話履歴" icon={MessageSquare}>
        {threads.map(thread => <div key={thread.id} className="side-record">
          <Button disabled={busy || thread.id === threadId} onClick={() => {
            submitted.current = null
            setInput('')
            setError('')
            go(`/chat?thread=${thread.id}`)
          }}>{thread.title}</Button>
        </div>)}
      </Panel>
    </div>
  </>
}
