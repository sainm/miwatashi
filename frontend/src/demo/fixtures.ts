import type { Asset, AssetDraft, EngineConfig, Plugin, Project, Source, Relation, State } from '../domain/model'

export const projects: Project[] = [
  { id: 'cis', name: 'CIS / Java Web', type: 'Web アプリ（Java）', kb: 'CIS ナレッジ（デモ）', snapshots: [
    { id: 'cis-r30', label: 'Release 3.0', branch: 'release' }, { id: 'cis-p31', label: 'Preview 3.1', branch: 'preview' }, { id: 'cis-c31', label: 'Current 3.1', branch: 'current' }],
    snapshotId: 'cis-r30', engineId: 'cis-engine', summary: '画面仕様、Java 実装、ファイル間の関係を横断して変更の影響を調査するサンプルプロジェクト。' },
  { id: 'crm', name: 'CRM / Batch', type: 'バッチ処理', kb: 'CRM ナレッジ（デモ）', snapshots: [
    { id: 'crm-r21', label: 'Release 2.1', branch: 'release' }, { id: 'crm-p22', label: 'Preview 2.2', branch: 'preview' }],
    snapshotId: 'crm-r21', engineId: 'batch-engine', summary: '夜間バッチと復旧手順のサンプルプロジェクト。' }
]

export const cisSources: Source[] = [
  { id: 'screen', name: '顧客入力画面', kind: '画面', locator: 'L18–27', path: 'web/customer/input.jsp', excerpt: '<html:form action="/customer/edit">\n  <html:text property="customerCode" />\n  <html:errors property="customerCode" />\n</html:form>', previous: '<html:form action="/customer/edit">\n  <html:text property="customerCode" />\n</html:form>', note: '入力項目とエラー表示の関連を示す画面サンプル。' },
  { id: 'design', name: '入力チェック設計書', kind: '設計書', locator: '入力仕様!B12:F16', path: 'design/画面仕様_XXX4110G.xlsx', excerpt: '入力項目　顧客コード\n必須チェックを実施する。\n共通チェックは CommonValidation を利用する。', previous: '入力項目　顧客コード\n必須チェックを実施する。', note: '顧客コードのチェック項目。共通バリデーションへの参照を確認できます。' },
  { id: 'check', name: 'InputCheckUtil.java', kind: 'Java', locator: 'L41–45', path: 'src/check/InputCheckUtil.java', excerpt: 'final class InputCheckUtil {\n    boolean check(Input input) {\n        return CommonValidation.validate(input);\n    }\n}', previous: 'final class InputCheckUtil {\n    boolean check(Input input) {\n        return input.hasCustomerCode();\n    }\n}', note: '画面入力から呼び出される共通チェック処理。' },
  { id: 'action', name: 'CustomerEditAction.java', kind: 'Java', locator: 'L62–66', path: 'src/action/CustomerEditAction.java', excerpt: 'if (!inputCheck.check(form)) {\n    return showInputErrors(form);\n}\nreturn customerBLogic.execute(form);', previous: 'return customerBLogic.execute(form);', note: '確認結果に応じて画面に戻るか、業務ロジックへ進みます。' },
  { id: 'shared', name: 'CommonValidation.java', kind: '共通部品', locator: 'L28–32', path: 'src/common/CommonValidation.java', excerpt: 'static boolean validate(Input input) {\n    return input.hasCustomerCode() && input.hasValidLength();\n}', previous: 'static boolean validate(Input input) {\n    return input.hasCustomerCode();\n}', note: '複数画面で利用される検証処理。利用画面の網羅性は未確認です。' },
  { id: 'db', name: 'T_CUSTOMER', kind: 'DB', locator: '項目一覧!A3:D5', path: 'design/顧客テーブル定義.xlsx', excerpt: 'CUSTOMER_CODE   VARCHAR(16)   NOT NULL\nCUSTOMER_NAME   VARCHAR(80)   NOT NULL', previous: 'CUSTOMER_CODE   VARCHAR(16)   NOT NULL', note: 'サンプルの顧客マスタ定義。動的 SQL の実際の参照先は未確認です。' },
  { id: 'blogic', name: 'CustomerBLogic.java', kind: 'Java', locator: 'L31–34', path: 'src/blogic/CustomerBLogic.java', excerpt: 'return customerDataFunc.read(form.customerCode());', previous: 'return customerDataFunc.read(form.customerCode());', note: '顧客照会のサンプル業務ロジック。' },
  { id: 'datafunc', name: 'CustomerDataFunc.java', kind: 'Java', locator: 'L11–16', path: 'src/datafunc/CustomerDataFunc.java', excerpt: 'return customerDbAccess.findByCode(customerCode);', previous: 'return customerDbAccess.findByCode(customerCode);', note: '業務ロジックとデータアクセスの中継。' },
  { id: 'dbaccess', name: 'CustomerDBAccess.java', kind: 'Java', locator: 'L41–45', path: 'src/dbaccess/CustomerDBAccess.java', excerpt: 'return commonJdbc.query(statementKey, customerCode);', previous: 'return commonJdbc.query(statementKey, customerCode);', note: '共通 JDBC を呼び出す実装。動的 SQL のテーブル解決は要確認。' }
]
export const crmSources: Source[] = [
  { id: 'job', name: '顧客同期ジョブ', kind: '共通部品', locator: '手順!A7:C10', path: 'jobs/customer-sync.yml', excerpt: 'job: customer-sync\nresume: checkpoint\nowner: batch-team', previous: 'job: customer-sync\nresume: manual', note: '夜間ジョブネットのサンプル。実運用時刻は未提示です。' },
  { id: 'recovery', name: 'バッチ復旧手順書', kind: '設計書', locator: '復旧!B8:D10', path: 'design/バッチ復旧手順.xlsx', excerpt: '再起動前に最後のチェックポイントを確認。\n外部連携の再送は担当者が判断する。', previous: '再起動前に最新ログを確認。', note: '再実行の判断と外部連携の確認手順。' },
  { id: 'checkpoint', name: 'SYNC_CHECKPOINT', kind: 'DB', locator: '定義!A4:C5', path: 'design/SYNC_CHECKPOINT.xlsx', excerpt: 'JOB_ID   VARCHAR(48)\nLAST_OFFSET   BIGINT', previous: 'JOB_ID   VARCHAR(48)', note: '再開位置を保持するサンプル定義。' }
]
export const cisRelations: Relation[] = [
  { from: 'design', to: 'screen', kind: '仕様' }, { from: 'screen', to: 'action', kind: '実装' },
  { from: 'action', to: 'check', kind: '呼出' }, { from: 'check', to: 'shared', kind: '利用' },
  { from: 'action', to: 'blogic', kind: '呼出' }, { from: 'blogic', to: 'datafunc', kind: '呼出' },
  { from: 'datafunc', to: 'dbaccess', kind: '呼出' }, { from: 'dbaccess', to: 'db', kind: '論理参照' }
]
export const crmRelations: Relation[] = [{ from: 'recovery', to: 'job', kind: '仕様' }, { from: 'job', to: 'checkpoint', kind: '利用' }]

export function newDraft(kind: Asset['kind'], mode: Asset['mode'] = 'author'): AssetDraft {
  return {
    name: '', summary: '', transport: 'stdio', endpoint: '',
    agent: kind === 'agent' ? { model: 'fixture-v1', maxSteps: 12, refs: [] } : undefined,
    files: kind === 'agent' ? {
      'AGENT.md': '---\nname: investigation-agent\ndescription: 調査の下書きを作成する。\n---\n\n# 調査 Agent\n\n## 役割\n\n調査の目的と根拠をまとめる。\n\n## 実行ルール\n\n根拠の位置と未確認事項を明示する。\n',
      'cases/review.md': '# 確認ケース\n\n- 根拠不足の場合は未確認として記録する。\n',
    } : kind === 'skill' ? { 'SKILL.md': '---\nname: investigation-skill\ndescription: 調査根拠を整理する。\n---\n\n# 調査スキル\n\n根拠と未確認項目を記録する。\n', 'references/観点.md': '# 確認観点\n\n- ソースの版と位置を確認する。\n' } : mode === 'connection' ? {} : {
      'README.md': '# 調査用 MCP デモ\n\nこのファイルはサンプルです。', 'src/lib.rs': 'pub fn lookup(query: &str) -> String {\n    format!("sample: {query}")\n}\n' },
    tools: kind === 'mcp' && mode === 'author' ? [{ name: 'lookup_source', description: 'デモ資料の参照', input: '{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}', output: '{"type":"object","properties":{"matches":{"type":"array"}}}' }] : [],
  }
}

export const plugins: Plugin[] = [
  { id: 'impact', name: '影響分析', category: '調査・分析', summary: '設計書、実装、参照関係から変更の波及を確認するためのプロジェクト用パッケージ。', permissions: ['ナレッジの読み取り', '調査下書きへの候補追加'], dependencies: ['影響範囲分析 Skill'], publisher: '調査プラットフォーム（デモ）', version: '1.2.0' },
  { id: 'design-explore', name: '設計探索', category: '設計・探索', summary: '画面仕様、ソースコード、ファイル間の関係を一緒に参照します。', permissions: ['ナレッジの読み取り', 'Graph パスの参照'], dependencies: ['ソース参照 MCP'], publisher: '調査プラットフォーム（デモ）', version: '1.0.0' },
  { id: 'test-plan', name: 'テスト観点', category: 'テスト・検証', summary: '調査結果に対応するテスト観点の下書きを整理します。', permissions: ['確定済み調査の読み取り'], dependencies: [], publisher: '品質ワークスペース（デモ）', version: '0.9.0' }
]

export const opening = '画面の入力チェックを変更した場合の影響範囲を調査してください。'
export const summary = '入力画面と検証処理を起点に、サンプルの設計書・実装・依存関係を照合しました。共通部品の利用先は追加確認が必要です。'
export function initialState(): State {
  const config: EngineConfig = { objective: '変更内容から直接影響と間接影響を整理し、根拠と未確認事項を記録する。', layers: 'JSP → Action → BLogic → DataFunc → DBAccess → DB', relations: '仕様, 実装, 呼出, 利用, 論理参照', dynamic: true, replan: true, steps: 12, depth: 6, viewpoints: ['画面仕様・画面遷移', '共通チェック・共通処理', 'DBアクセス・データ整合性', '他画面・他業務への波及'], evidence: '候補の判定には、同一スナップショットの出典と位置を必須とする。', completion: '主要な観点を確認し、未確認事項を明示する。', refs: [{ id: 'skill-sample', version: 1 }, { id: 'mcp-sample', version: 1 }] }
  const batch: EngineConfig = { ...config, layers: 'Jobnet → Job → Step → 外部連携', viewpoints: ['バッチ・外部連携','障害・復旧'], refs: [] }
  const sourceContext = { projectId: 'cis', snapshotId: 'cis-r30', kb: projects[0].kb }
  const skill = { ...newDraft('skill'), name: '影響範囲分析', summary: '変更条件を分解し、候補と根拠を整理する。' }
  const mcp = { ...newDraft('mcp'), name: 'ソース参照 MCP', summary: 'サンプル資料の位置を返す参照ツール。' }
  return structuredClone({
    projectId: 'cis', projects, counter: 103,
    engines: [
      { id: 'cis-engine', name: 'CIS Engine', active: 'v1.2', versions: [{ id: 'v1.1', config: { ...config, depth: 4 } }, { id: 'v1.2', config }], draft: config },
      { id: 'batch-engine', name: 'Batch Engine', active: 'v2.0', versions: [{ id: 'v2.0', config: batch }], draft: batch }
    ],
    threads: [{ id: 'thread-101', projectId: 'cis', title: '入力チェック変更の影響調査', messages: [
      { id: 'msg-1', role: 'user', text: opening }, { id: 'msg-2', role: 'assistant', text: summary, runId: 'INV-0102' }] }],
    runs: [{
      id: 'INV-0102', threadId: 'thread-101', context: { ...sourceContext, engineId: 'cis-engine', engineVersion: 'v1.2', refs: config.refs, pluginIds: ['impact'] },
      objective: opening, scenario: 'check', status: '調査中',
      tasks: [
        { id: 't1', title: '変更対象の特定', note: '画面仕様と変更条件を照合する', status: '確認済み' },
        { id: 't2', title: '影響候補の抽出', note: 'ファイル間の関係から波及をたどる', status: '確認中' },
        { id: 't3', title: '共通部品の利用先を確認', note: '関連画面の適用条件を調べる', status: '待機' },
        { id: 't4', title: '根拠と結論の整理', note: '未確認事項を明示してレビューする', status: '待機' }
      ],
      candidates: [
        { sourceId: 'screen', impact: '影響あり', reason: '入力チェックの起点となる画面。' },
        { sourceId: 'check', impact: '可能性あり', reason: '共通バリデーションを呼び出す。' },
        { sourceId: 'action', impact: '可能性あり', reason: '確認結果により画面遷移が分岐する。' },
        { sourceId: 'shared', impact: '未確認', reason: '変更条件の適用範囲と利用画面一覧を要確認。' },
        { sourceId: 'db', impact: '未確認', reason: '動的 SQL の実際のアクセス先が未確認。' }
      ], evidence: [cisSources[1], cisSources[2], cisSources[0]].map(source => ({ ...source, context: sourceContext })),
      conclusion: '入力チェックと画面のエラー表示を確認対象とする。共通バリデーションの利用画面は追加調査が必要。', unresolved: '共通部品の利用画面一覧と、動的 SQL の実参照先。',
      history: [{ label: 'サンプル調査を作成', time: '2026-12-04T01:24:00Z' }],
    }],
    assets: [
      { id: 'skill-sample', projectId: 'cis', kind: 'skill', mode: 'author', draft: skill, versions: [{ number: 1, data: skill }] },
      { id: 'mcp-sample', projectId: 'cis', kind: 'mcp', mode: 'author', draft: mcp, versions: [{ number: 1, data: mcp }] }
    ],
    grants: [{ projectId: 'cis', pluginId: 'impact', version: '1.2.0', permissions: plugins[0].permissions, enabled: true }],
    market: [], submissions: [], settings: { provider: 'ローカルデモ', model: 'fixture-v1', credentialRef: '', user: 'デモユーザー', memory: false, compact: false }
  })
}
