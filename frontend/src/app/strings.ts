import type {
  ErrorCode,
  ExecutionFailureCode,
  ExecutionResultKind,
  ExecutionStatus,
  ImpactState,
  ReviewState,
  RunEventKind,
} from '../api/schemas'

export const modeLabels = {
  demo: { badge: 'デモモード', environment: 'デモ環境', source: 'ローカルデータ' },
  product: { badge: '本番モード', environment: '本番環境', source: 'API 接続' },
} as const

export const modeGate = {
  title: 'この画面は API 接続が必要です',
  body: 'デモモードではローカル調査とローカル資料の画面は実 API に接続しません。デモデータで代用せず、接続先の API から取得した結果だけを表示します。',
  toProduct: '本番モードで開く',
  toDemo: 'デモモードで開く',
  hint: 'モードは URL の ?mode=product または ?mode=demo、環境変数 VITE_MIWATASHI_MODE で切り替えます。',
} as const

export const demoScreenNotice = 'この画面のデータはデモ（ブラウザー内）です。実 API に接続しているのはローカル調査・ローカル資料・エンジン設計・Skill／MCP／Agent Studio・プラグイン市場と利用許可・メンバー・業務プロファイル・レビューと申請・Evals のみです。'

export const apiErrorMessages: Record<ErrorCode, string> = {
  invalid_input: '入力内容を確認してください。',
  payload_limit: '送信する内容が大きすぎます。内容を短くして再試行してください。',
  session_required: 'セッションが必要です。画面を再読み込みしてください。',
  permission_denied: 'この操作を行う権限がありません。',
  not_found: '対象が見つかりません。プロジェクトや選択内容を確認してください。',
  revision_conflict: '所見が更新されました。最新の内容を確認してください。',
  request_conflict: '同じリクエストで異なる内容が送信されました。内容を変更して再試行してください。',
  execution_active: 'この調査には実行中の調査があります。終了を待つか、停止してから実行してください。',
  execution_terminal: 'この実行は既に終了しています。',
  finding_confirmed: '確認済みの所見は修正できません。',
  invalid_transition: '現在の状態ではこの操作はできません。',
  evidence_required: '所見の内容または根拠の条件を満たしていません。',
  stale_validation: '検証結果が古くなっています。再検証してください。',
  external_call_failed: '外部呼び出しに失敗しました。',
  runtime_unconfigured: '実行先が設定されていません。管理者に確認してください。',
  knowledge_unconfigured: 'ナレッジ接続が設定されていません。',
  storage_failed: '保存処理に失敗しました。',
}

export const apiErrorHints: Partial<Record<ErrorCode, string>> = {
  revision_conflict: '入力中の下書きは保持しています。最新の所見を読み直しました。内容を確認して、もう一度保存してください。',
  finding_confirmed: '確認済みの所見は変更できません。修正が必要な場合は新しい実行を作成してください。',
  evidence_required: '影響あり・影響なしの判定には根拠が必要です。未確認の判定では未確認事項が必要です。',
}

export const apiErrorFallback = {
  network: 'API に接続できません。API の起動状態とネットワークを確認してください。',
  contract: 'API の応答が契約と一致しません。API の版を確認してください。',
  status: {
    400: '入力内容を確認してください。',
    401: 'セッションが必要です。画面を再読み込みしてください。',
    403: 'この操作を行う権限がありません。',
    404: '対象が見つかりません。',
    409: '内容が競合しました。最新の内容を確認してください。',
    422: '条件を満たしていません。入力内容と根拠を確認してください。',
    503: '実行先またはナレッジ接続が未設定です。',
    500: '保存処理に失敗しました。',
  } as Record<number, string>,
  unknownStatus: 'API がエラーを返しました。',
}

export const eventKindLabels: Record<RunEventKind, string> = {
  'run.created': '調査を作成',
  'run.note_added': 'メモを追加',
  'run.evidence_added': '根拠を追加',
  'execution.queued': '実行を受け付け',
  'execution.started': '実行を開始',
  'execution.progress': '実行の経過',
  'execution.cancel_requested': '停止を要求',
  'execution.finished': '実行が終了',
  'finding.proposed': '所見案を提案',
  'finding.updated': '所見を修訂',
  'finding.confirmed': '所見を確認',
  'run.context_registered': '調査コンテキストを登録',
  'run.candidate_updated': '影響候補を更新',
  'run.assessment_updated': '業務影響の判定を更新',
  'run.report_generated': 'レポートを作成',
  'run.archived': '調査をアーカイブ',
  'run.review_submitted': 'ナレッジ登録を申請',
  'run.review_decided': '申請を審査',
}

export const executionStatusLabels: Record<ExecutionStatus, string> = {
  queued: '待機中',
  running: '実行中',
  cancel_requested: '停止処理中',
  succeeded: '完了',
  failed: '失敗',
  cancelled: '停止済み',
}

export const executionModeLabels: Record<'fixture' | 'connected', string> = {
  fixture: '固定応答（デモ実行）',
  connected: '実ランタイム接続',
}

export const executionResultLabels: Record<ExecutionResultKind, string> = {
  findings_proposed: '所見案あり',
  source_unavailable: '資料なし',
  no_match: '該当なし',
  insufficient_evidence: '根拠不足',
}

export const executionFailureLabels: Record<ExecutionFailureCode, string> = {
  engine_unavailable: '実行先を利用できません',
  engine_timeout: '実行が時間内に完了しませんでした',
  engine_interrupted: '実行が中断されました',
  plugin_unauthorized: '市場資産の利用許可が無効です',
  engine_asset_unsupported: '公開資産をこのランタイムで実行できません',
  engine_quality_runtime_changed: '実行環境が公開時と異なります。再評価と再公開が必要です',
  engine_mcp_opt_in_required: 'この Engine では読み取り専用 MCP の利用を選択してください',
  engine_mcp_unconfigured: 'この Engine 版の MCP は設定または許可されていません',
  engine_mcp_unavailable: 'MCP から応答を取得できませんでした',
  engine_mcp_invalid_data: 'MCP の入出力が固定スキーマに一致しません',
  engine_invalid_output: '実行結果が不正です',
  storage_failed: '保存処理に失敗しました',
}

export const impactLabels: Record<ImpactState, string> = {
  impact: '影響あり',
  no_impact: '影響なし',
  unknown: '未確認',
  not_examined: '未調査',
}

export const reviewStateLabels: Record<ReviewState, string> = {
  draft: '下書き',
  confirmed: '確認済み',
}

export const targetKindLabels: Record<string, string> = {
  business_process: '業務工程',
  screen: '画面',
  code: 'コード',
  document: '文書',
  table: 'テーブル',
  rule: 'ルール',
}

export const localRunsText = {
  listTitle: 'ローカル調査',
  listDescription: '実 API に保存された調査 Run の一覧です。件名と目的から新しい調査を作成できます。',
  create: '新しい調査',
  createTitle: '新しい調査を作成',
  createAction: '調査を作成',
  created: '調査を作成しました。',
  replayed: '同じ内容の調査が既に作成されています。既存の調査を表示します。',
  refresh: '最新表示',
  reload: '再読み込み',
  retry: '再試行',
  loading: '読み込み中…',
  emptyTitle: 'このプロジェクトに調査がありません',
  emptyBody: '「新しい調査」から件名と目的を入力して作成してください。',
  searchLabel: '調査を検索',
  columns: { title: '件名', objective: '目的', created: '作成日時' },
  form: { title: '件名', objective: '目的', titleHint: '160 文字以内', objectiveHint: '4,000 文字以内' },
  detailDescription: '調査の目的、メモ、根拠、実行と所見を同じ Run に時系列で記録します。',
  backToList: '調査一覧',
  notFoundTitle: 'このプロジェクトに該当する調査がありません',
  notFoundBody: '調査 ID とプロジェクトを確認してください。',
  tabs: { overview: '調査と資料', execution: '実行と所見', history: '履歴' },
  notes: { title: 'メモ', action: 'メモを追加', label: 'メモ', placeholder: '確認した内容、判断の理由、未確認事項など', empty: 'メモはまだありません。', added: 'メモを追加しました。' },
  sources: {
    title: '資料と根拠',
    search: '原文を検索',
    searchAction: '検索',
    searchPlaceholder: '検索語（1〜120 文字）',
    hits: '検索結果',
    noHits: '一致する行がありません。',
    truncated: '表示は 40 行で打ち切っています。検索語を絞ってください。',
    addEvidence: '根拠に追加',
    added: '追加済み',
    evidence: '根拠',
    evidenceEmpty: '根拠はまだありません。',
    importedAt: '取り込み日時',
    openKnowledge: '資料の管理を開く',
    sourceCount: '資料版',
  },
  executions: {
    title: '調査実行',
    start: '調査を実行',
    starting: '実行を受け付けました。',
    cancel: '停止',
    cancelling: '停止を要求しました。',
    select: '所見を表示',
    selected: '表示中',
    empty: '実行はまだありません。',
    sources: '実行対象の資料',
    sourcesHint: 'すべて選択すると受付時点の最新版を使います。1 件も選択しない場合は資料なしで実行します。',
    status: '状態',
    mode: '実行先',
    result: '結果',
    failure: '失敗区分',
    queuedAt: '受付',
    startedAt: '開始',
    finishedAt: '終了',
    adapter: 'アダプター',
    pinnedSources: '固定した資料版',
    noSources: '資料なし',
  },
  findings: {
    title: '所見',
    empty: 'この実行には所見がありません。',
    edit: '所見を編集',
    confirm: '所見を確認',
    confirmed: '所見を確認しました。',
    updated: '所見を保存しました。',
    reloadLatest: '最新の内容を読み直す',
    revision: 'リビジョン',
    target: '対象',
    impact: '判定',
    rationale: '理由',
    openQuestions: '未確認事項',
    evidence: '根拠',
    reviewState: '確認状態',
    confirmedAt: '確認日時',
    roles: '担当',
    domain: '業務領域',
    process: '業務工程',
    kind: '対象種別',
    label: '対象名',
    editTitle: '所見を編集',
    save: '保存',
    confirmTitle: '所見を確認',
    confirmBody: '確認すると所見は修正できなくなります。根拠と未確認事項を確認してください。',
    confirmAction: '確認して確定',
    noEvidence: '根拠が未選択です。',
    questionsHint: '1 行に 1 件、最大 10 件、各 400 文字以内',
    rationaleHint: '2,000 文字以内',
    draftKept: '入力中の下書きは保持しています。',
  },
  history: {
    title: '履歴',
    empty: '履歴はまだありません。',
    stream: '経過の配信',
    streamStates: { connecting: '接続中', open: '受信中', reconnecting: '再接続中', failed: '配信を停止しました', closed: '停止' },
    sequence: '連番',
    replay: '受信済みの履歴を再送しています。',
  },
  projectLabel: 'プロジェクト',
  count: '件',
  line: '行目',
  backgroundError: '最新の情報の取得に失敗しました。',
} as const

export const localKnowledgeText = {
  title: 'ローカル資料',
  description: '実 API に保存された資料版の一覧です。取り込みと原文検索ができます。',
  listTitle: '資料版',
  importTitle: '資料を取り込む',
  importAction: '取り込む',
  imported: '資料を取り込みました。',
  unchanged: '同じ内容の資料が既に登録されています。既存の版を表示します。',
  name: '資料名',
  nameHint: '拡張子は txt、md、diff、patch、csv、java、jsp、jspx、sql',
  content: '本文',
  contentHint: 'UTF-8、1 件 256 KiB まで',
  file: 'ファイルから読み込む',
  fileError: 'ファイルを読み込めませんでした。UTF-8 のテキストにしてから選択してください。',
  fileTooLarge: '資料は 256 KiB 以下にしてください。',
  emptyTitle: 'このプロジェクトに資料がありません',
  emptyBody: '「資料を取り込む」から名前と本文を入力して登録してください。',
  importedAt: '取り込み日時',
  searchTitle: '原文検索',
  searchLabel: '検索語',
  searchAction: '検索',
  searchHint: '1〜120 文字。大文字・小文字は区別しません。',
  noHits: '一致する行がありません。',
  truncated: '表示は 40 行で打ち切っています。検索語を絞ってください。',
  hits: '検索結果',
  text: '原文',
  line: '行',
  quote: 'この行を引用できる調査を開く',
  backToRuns: 'ローカル調査を開く',
  sourceCount: '資料版',
  reload: '再読み込み',
  retry: '再試行',
  loading: '読み込み中…',
  count: '件',
} as const

export const formatDateTime = (value: string | null | undefined): string =>
  value ? new Date(value).toLocaleString('ja-JP', { dateStyle: 'medium', timeStyle: 'short' }) : '—'
