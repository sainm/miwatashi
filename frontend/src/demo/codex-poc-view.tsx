import { useState } from 'react'
import { ArrowLeft, BookOpen, GitBranch, Play } from 'lucide-react'
import { createLibrary, defineComponent, Renderer } from '@openuidev/react-lang'
import { z } from 'zod/v4'
import { Badge, Button, LinkButton, Notice, PageHeader, Panel } from '../ui/components'

const source = z.object({ sourceId: z.literal('design'), snapshotId: z.literal('cis-r30'), locator: z.string(), title: z.string(), excerpt: z.string() })
const outcome = z.object({ codexVersion: z.enum(['codex-cli 0.125.0', 'codex-cli 0.174.0']), threadId: z.string(), turnId: z.string(), text: z.string(),
  status: z.literal('completed'), evidence: source, turnCalledMcp: z.literal(true), threadRead: z.literal(true), demo: z.literal(true) })
const EvidencePreview = defineComponent({
  name: 'EvidencePreview', description: 'Read-only evidence returned by the synthetic MCP fixture.',
  props: z.object({ title: z.string(), locator: z.string(), excerpt: z.string(), snapshotId: z.string() }),
  component: ({ props }) => <Panel icon={BookOpen} title={props.title}><div className="panel-body"><p>{props.excerpt}</p><Badge tone="blue">{props.snapshotId}</Badge> <code>{props.locator}</code></div></Panel>,
})
const library = createLibrary({ components: [EvidencePreview], root: 'EvidencePreview' })

export function LocalPoc() {
  const [result, setResult] = useState<z.infer<typeof outcome>>()
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)

  async function run() {
    setError(''); setLoading(true); setResult(undefined)
    try {
      const response = await fetch('/poc/run', { method: 'POST', signal: AbortSignal.timeout(40_000) })
      if (!response.ok) throw new Error()
      setResult(outcome.parse(await response.json()))
    } catch {
      setError('ローカルの PoC に接続できないか、実行に失敗しました。ターミナルの実行結果を確認してください。')
    } finally { setLoading(false) }
  }

  return <>
    <PageHeader title="AI 調査チャット・技術 PoC" description="実際の Codex App Server を介して、固定のサンプル質問から MCP の根拠を表示します。" actions={<LinkButton to="/chat" icon={ArrowLeft}>チャットに戻る</LinkButton>}/>
    <div className="page-grid engine-layout">
      <div className="side-stack">
        <Panel title="固定のサンプル質問" icon={BookOpen} action={<Badge tone="gold">ローカルデモ</Badge>}>
          <div className="panel-body"><p>サンプルの入力チェック設計書を読み取り、根拠を確認してください。</p><Button tone="primary" icon={Play} disabled={loading} onClick={() => void run()}>Codex / MCP を試す</Button></div>
        </Panel>
        {loading && <Notice>ローカルの Codex と MCP を起動中です。</Notice>}
        {error && <Notice tone="red">{error}</Notice>}
        {result && <><Panel title="調査アシスタント・固定モデル応答" icon={BookOpen}><div className="panel-body">{result.text}</div></Panel>
          <Renderer response={`root = EvidencePreview(${[result.evidence.title, result.evidence.locator, result.evidence.excerpt, result.evidence.snapshotId].map(value => JSON.stringify(value)).join(', ')})`} library={library} isStreaming={false}/>
        </>}
      </div>
      <Panel title="実行の内訳" icon={GitBranch}>
        <div className="panel-body"><dl className="key-values"><dt>プラットフォーム</dt><dd>Rust / Axum</dd><dt>モデル</dt><dd>ローカルの Responses fixture</dd><dt>ナレッジ</dt><dd>合成資料の MCP</dd></dl>
          {result && <><Notice tone="green">Codex の turn が MCP を呼び出し、完了しました。</Notice><dl className="key-values"><dt>Codex</dt><dd>{result.codexVersion}</dd><dt>Thread</dt><dd>{result.threadId}</dd><dt>Turn</dt><dd>{result.turnId}</dd></dl></>}
        </div>
      </Panel>
    </div>
  </>
}
