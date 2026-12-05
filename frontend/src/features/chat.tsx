import { useEffect, useRef, useState } from 'react'
import { ArrowRight, ArrowUp, BookOpen, ClipboardList, Clock3, Compass, Database, FileText, Folder, History, Layers3, Link2, MessageSquare, PanelRightClose, PanelRightOpen, Plus, ScanSearch, UserRound, Zap } from 'lucide-react'
import { createLibrary, defineComponent, Renderer } from '@openuidev/react-lang'
import { TextContent } from '@openuidev/react-ui/TextContent'
import '@openuidev/react-ui/styles/index.css'
import { z } from 'zod/v4'
import { LocalPoc } from '../demo/codex-poc-view'
import { conversation, knowledge, makeRun } from '../demo/adapters'
import { snapshotLabel, statusTone, uid } from '../domain/model'
import { go, href, useRoute, useStore } from '../app/store'
import { Badge, Button, Empty, IconButton, Jump, LinkButton, Modal, PageHeader, Panel } from '../ui/components'

const RunPreview = defineComponent({
  name: 'RunPreview',
  description: 'Renders the stored investigation from a Run identifier. Content is derived from platform records.',
  props: z.object({ runId: z.string().regex(/^INV-\d+$/) }),
  component: ({ props }) => {
    const { state, project } = useStore()
    const run = state.runs.find(item => item.id === props.runId && item.context.projectId === project.id)
    if (!run) return null
    const graph = knowledge.graph(run.context)
    return <div className="embedded-run">
      <div className="summary-band">
        <div className="summary-name"><ScanSearch size={19}/><strong>調査サマリ</strong></div>
        <div className="summary-values"><Badge tone="blue">影響候補 {run.candidates.length} 件</Badge><Badge tone="green">根拠 {run.evidence.length} 件</Badge><Badge tone={statusTone(run.status)}>{run.status}</Badge></div>
        <code>{run.id}</code>
      </div>
      <section className="transcript-block">
        <h3><ClipboardList size={17}/>調査計画</h3>
        <ol className="inline-plan">{run.tasks.map((task, index) => <li key={task.id}><span>{index + 1}</span><div>{task.title}</div><Badge tone={statusTone(task.status)}>{task.status}</Badge></li>)}</ol>
      </section>
      {!!run.candidates.length && <section className="transcript-block">
        <h3><Layers3 size={17}/>主な影響候補</h3>
        <table className="data-table mini"><thead><tr><th>対象</th><th>種別</th><th>判定</th></tr></thead>
          <tbody>{run.candidates.slice(0, 3).map(candidate => {
            const source = graph.sources.find(item => item.id === candidate.sourceId)
            return <tr key={candidate.sourceId}><td>{source?.name ?? candidate.sourceId}</td><td>{source?.kind ?? '—'}</td><td><Badge tone={statusTone(candidate.impact)}>{candidate.impact}</Badge></td></tr>
          })}</tbody></table>
      </section>}
      <div className="transcript-actions"><LinkButton to={`/investigations/${run.id}`} icon={ArrowRight} primary>調査ワークスペースを開く</LinkButton><LinkButton to={`/explore?run=${run.id}`} icon={Compass}>根拠を探索</LinkButton></div>
    </div>
  },
})
const library = createLibrary({ components: [RunPreview], root: 'RunPreview' })
const starterPrompts = ['画面の入力チェック変更の影響範囲を調査する', '設計書の差分から影響を調査する', '停電後の復旧条件を調査する']

export function Chat() {
  const { project, context, engine, state, setState } = useStore()
  const { query } = useRoute()
  const showPoc = import.meta.env.DEV && import.meta.env.MODE === 'poc' && query.has('poc')
  const inProject = state.threads.filter(thread => thread.projectId === project.id)
  const requested = query.get('thread')
  const thread = requested === 'new' ? undefined : inProject.find(item => item.id === requested) ?? inProject[0]
  const [input, setInput] = useState('')
  const [showContext, setShowContext] = useState(true)
  const [showHistory, setShowHistory] = useState(false)
  const [stream, setStream] = useState<{ id: string; limit: number; size: number }>()
  const tail = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!stream || stream.limit >= stream.size) return
    const timer = window.setTimeout(() => setStream({ ...stream, limit: stream.limit + 9 }), 30)
    return () => window.clearTimeout(timer)
  }, [stream])

  function send(text: string, startInvestigation = false) {
    const value = text.trim()
    if (!value) return
    const threadId = thread?.id ?? uid()
    const messageId = uid()
    const intent = startInvestigation ? conversation.classify(value) : 'answer'
    const reply = conversation.reply(value, context, intent)
    setState(old => {
      const run = !startInvestigation ? undefined : makeRun(old.counter, context, value, threadId)
      const messages = [...(old.threads.find(item => item.id === threadId)?.messages ?? []),
        { id: uid(), role: 'user' as const, text: value }, { id: messageId, role: 'assistant' as const, text: reply, runId: run?.id }]
      return { ...old, counter: old.counter + (run ? 1 : 0), runs: run ? [run, ...old.runs] : old.runs,
        threads: [{ id: threadId, projectId: project.id, title: thread?.title ?? value.slice(0, 28), messages }, ...old.threads.filter(item => item.id !== threadId)] }
    })
    setStream({ id: messageId, limit: 0, size: reply.length })
    setInput('')
    if (!thread) go(`/chat?thread=${threadId}`)
    window.setTimeout(() => tail.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }), 140)
  }

  if (showPoc) return <LocalPoc/>
  const recent = state.runs.filter(run => run.context.projectId === project.id).slice(0, 3)
  return <>
    <PageHeader title="AI 調査チャット" description="プロジェクトのナレッジを参照し、質問から調査を始めます。" actions={<>
      <Button icon={History} onClick={() => setShowHistory(true)}>履歴</Button><LinkButton to="/chat?thread=new" icon={Plus} primary>新しいチャット</LinkButton>
      <IconButton icon={showContext ? PanelRightClose : PanelRightOpen} label={showContext ? 'コンテキストを閉じる' : 'コンテキストを表示'} onClick={() => setShowContext(!showContext)}/>
    </>}/>
    <div className={`chat-layout page-grid ${showContext ? '' : 'full'}`}>
      <Panel className="chat-main">
        <div className="conversation-bar"><div><MessageSquare size={16}/><strong>{thread?.title ?? '新しいチャット'}</strong></div><Badge tone="gold">サンプル会話</Badge></div>
        <div className="transcript">
          {!thread && <div className="chat-landing"><span className="chat-avatar assistant"><Layers3 size={23}/></span><h2>どのような調査を始めますか？</h2><p>日常の質問、設計書の差分調査、ファイル間の関係を確認できます。</p><div className="prompt-buttons">{starterPrompts.map(prompt => <Button key={prompt} onClick={() => setInput(prompt)}>{prompt}<ArrowRight size={15}/></Button>)}</div></div>}
          {thread?.messages.map(message => {
            const showing = stream?.id === message.id && stream.limit < stream.size
            return <article className={`message ${message.role}`} key={message.id}>
              <span className={`chat-avatar ${message.role}`}>{message.role === 'user' ? <UserRound size={16}/> : <Layers3 size={17}/>}</span>
              <div className="message-body"><div className="message-by">{message.role === 'user' ? 'あなた' : '調査アシスタント'}{message.role === 'assistant' && <small>デモ応答</small>}</div>
                {message.role === 'user' ? <div className="user-bubble">{message.text}</div> : <TextContent className="assistant-text">{showing ? message.text.slice(0, stream.limit) : message.text}{showing && <span className="typing">▍</span>}</TextContent>}
                {message.runId && !showing && <Renderer response={`root = RunPreview(${JSON.stringify(message.runId)})`} library={library} isStreaming={false}/>}
              </div>
            </article>
          })}
          <div ref={tail}/>
        </div>
        <form className="composer-area" onSubmit={event => { event.preventDefault(); send(input) }}>
          <div className="composer"><textarea aria-label="メッセージ" rows={2} placeholder="調査したいこと、確認したい資料を入力…" value={input} onChange={event => setInput(event.target.value)} onKeyDown={event => {
            if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); send(input) }
          }}/><div className="composer-footer"><Button disabled={!input.trim()} onClick={() => send(input, true)}>調査を開始</Button>{stream && stream.limit < stream.size && <Button onClick={() => setStream({ ...stream, limit: stream.size })}>表示を完了</Button>}<Button type="submit" aria-label="送信" tone="primary" icon={ArrowUp} disabled={!input.trim()}/></div></div>
          <small>応答と調査結果はローカルのサンプルです。</small>
        </form>
      </Panel>
      {showContext && <aside className="side-stack">
        <Panel title="現在のコンテキスト" icon={Layers3} action={<Badge tone="gold">デモ</Badge>}>
          <dl className="key-values"><dt><Folder size={15}/>プロジェクト</dt><dd>{project.name}</dd><dt><Database size={15}/>ナレッジ</dt><dd>{snapshotLabel(project, context.snapshotId)}</dd><dt><Layers3 size={15}/>エンジン</dt><dd>{engine.name} {context.engineVersion}</dd></dl>
          <Jump to="/projects">プロジェクトの設定</Jump>
        </Panel>
        <Panel title="関連ショートカット" icon={Link2}><div className="jump-list">
          <Jump to="/investigations?new=1" icon={ScanSearch}>新しい調査を開始</Jump><Jump to="/explore" icon={Compass}>関連設計を探索</Jump><Jump to="/investigations" icon={ClipboardList}>調査結果の一覧を開く</Jump>
        </div></Panel>
        <Panel title="最近の調査" icon={Clock3} action={<a className="muted-link" href={href('/investigations')}>一覧へ</a>}>
          {recent.length ? recent.map(run => <a href={href(`/investigations/${run.id}`)} className="side-record" key={run.id}><FileText size={16}/><span><strong>{run.objective}</strong><small>{run.id}</small></span><Badge tone={statusTone(run.status)}>{run.status}</Badge></a>) : <Empty title="調査履歴はありません"/>}
        </Panel>
        <Panel title="エンジンの参照先" icon={Zap} action={<a className="muted-link" href={href('/engines')}>詳細</a>}>
          {context.refs.length ? context.refs.map(ref => {
            const asset = state.assets.find(item => item.id === ref.id)
            return asset && <a className="side-record" href={href(`/${{ skill: 'skills', mcp: 'mcp', agent: 'agents' }[asset.kind]}/${asset.id}/edit`)} key={ref.id}><Badge tone={asset.kind === 'skill' ? 'blue' : 'violet'}>{{ skill: 'Skill', mcp: 'MCP', agent: 'Agent' }[asset.kind]}</Badge><span><strong>{asset.versions.find(version => version.number === ref.version)?.data.name}</strong></span><small>v{ref.version}</small></a>
          }) : <Empty title="参照設定がありません"/>}
        </Panel>
      </aside>}
    </div>
    {showHistory && <Modal title="チャット履歴" close={() => setShowHistory(false)}>{inProject.length ? inProject.map(item => <div key={item.id} onClick={() => setShowHistory(false)}><Jump to={`/chat?thread=${item.id}`} icon={MessageSquare}>{item.title}</Jump></div>) : <Empty title="会話はまだありません"><BookOpen size={16}/></Empty>}</Modal>}
  </>
}
