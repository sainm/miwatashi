# ローカル調査実行（Execution）

Run に対して調査実行を一件作成し、ワーカーが資料版を固定して所見案と根拠を保存する。実行の状態、根拠、所見、確認は PostgreSQL に保存し、経過は SSE で配信する。実行先は環境変数で選ぶ。

## 1. 保存

| テーブル | 内容 |
|---|---|
| `run_executions` | `id`、`run_id`、`request_id`、`request_spec_json`、`status`、`mode`、`adapter`、`adapter_version`、`result_kind`、`failure_code`、`queued_at`、`started_at`、`cancel_requested_at`、`finished_at`。`(run_id,request_id)` が一意、未終端状態は `(run_id)` の部分一意 |
| `execution_sources` | PK `(execution_id,source_id)`。受付時に固定した資料版 |
| `run_findings` | `id`、`run_id`、`execution_id`、`target_json`、`impact_state`、`rationale`、`open_questions_json`、`review_state`、`revision`、`confirmed_at`、`confirm_request_id` |
| `finding_evidence` | PK `(finding_id,evidence_sequence)`。`(run_id,finding_id)` と `(run_id,evidence_sequence)` の複合外部キーで Run 所属を保証 |
| `run_events` | 003 で `payload_json` と実行・所見の種別を追加 |

マイグレーションは `backend/migrations/003_run_execution.sql`。`run_events` の制約変更は `ALTER TABLE` で行い、既存行を保持する。

## 2. HTTP

| 操作 | 入力 | 正常時 | ドメインエラー |
|---|---|---|---|
| POST `/api/runs/{runId}/executions` | query `projectId`、`{requestId,sourceIds?}` | 202 作成、同じ内容の再送は 200 | 400、404、409 `request_conflict`／`execution_active`、503 `runtime_unconfigured` |
| GET `/api/runs/{runId}/executions` | query `projectId` | 200、新しい実行から降順 | 400、404 |
| GET `/api/runs/{runId}/executions/{executionId}` | query `projectId` | 200、Execution と所見配列 | 400、404 |
| POST `/api/runs/{runId}/executions/{executionId}/cancel` | query `projectId` | 202 停止処理中、待ち行列の停止と終端後の再送は 200 | 400、404、409 `execution_terminal` |
| PATCH `/api/runs/{runId}/findings/{findingId}` | query `projectId`、`{revision,rationale,impactState,target,openQuestions,evidenceSequences}` | 200、更新後の所見 | 400、404、409 `revision_conflict`／`finding_confirmed`、422 `evidence_required` |
| POST `/api/runs/{runId}/findings/{findingId}/confirm` | query `projectId`、`{revision,requestId}` | 200、同一要求の再送も 200 | 400、404、409、422 |

`sourceIds` 省略は受付時点の最新版、明示した配列は指定版のみ、空配列は資料なしの入力。昇順で正規化し重複は一件にまとめ、上限は 32 件。`evidenceSequences` も重複をまとめて検証する。

## 3. 状態と結果

- 状態は `queued`、`running`、`cancel_requested`、`succeeded`、`failed`、`cancelled`。
- `resultKind` は `findings_proposed`、`source_unavailable`、`no_match`、`insufficient_evidence`。
- `failureCode` は `engine_unavailable`、`engine_timeout`、`engine_interrupted`、`engine_invalid_output`、`storage_failed`。
- 完了保存は `status='running'` のときに限る。停止要求が先に確定した場合、後着の完了は所見も根拠も保存しない。
- 起動時に `running` を `failed`／`engine_interrupted`、`cancel_requested` を `cancelled` として確定し、`queued` は再開する。
- 同一 Run の未終端実行は一件。ワーカーは `queued_at,id` の順で一件ずつ取得する。

## 4. イベント

| `kind` | `payload` |
|---|---|
| `execution.queued` | `{executionId,mode}` |
| `execution.started` | `{executionId}` |
| `execution.progress` | `{executionId,stage,message}` |
| `execution.cancel_requested` | `{executionId}` |
| `execution.finished` | `{executionId,status,resultKind?,failureCode?,examinedScopes?,openQuestions?}` |
| `finding.proposed` | `{executionId,findingId,revision}` |
| `finding.updated`、`finding.confirmed` | `{findingId,revision}` |

正常結果は根拠イベント、所見イベント、実行終端イベントを一トランザクションで確定する。根拠の原文はサーバー側で資料版から再取得し、固定していない資料や存在しない行は `engine_invalid_output` で終端する。

## 5. 実行先

| 環境変数 | 値 |
|---|---|
| `MIWATASHI_EXECUTION_ADAPTER` | `codex`、`fixture`、`fixture-failures`。未設定では実行を受け付けない |
| `MIWATASHI_CODEX_BIN` | Codex CLI の実行ファイル。既定は `codex` |
| `MIWATASHI_CODEX_HOME` | 子の `CODEX_HOME`。利用中の設定と分離して実行するときに使う |
| `MIWATASHI_CODEX_MODEL` | `thread/start` に渡すモデル。未設定なら Codex の既定 |
| `MIWATASHI_CODEX_TIMEOUT_SECS` | 1 回の実行の上限秒。既定は 300 |
| `MIWATASHI_FIXTURE_FAILURE` | `fixture-failures` のシナリオ（`unavailable`、`timeout`、`interrupted`、`invalid_output`、`unauthorized_source`、`over_limit`） |

`codex` は Codex App Server を子プロセスとして起動し、`initialize` → `thread/start` → `turn/start` を JSON-RPC で送る。出力は JSON Schema で制約し、受け取った所見は資料版と行番号で照合する。照合できない出典、根拠のない所見、上限超過は `engine_invalid_output` になる。`codex` は `mode='connected'` で、公開済みの Engine 版がない project では実行を受け付けない。実行に使う版は project 設定の `engineReleaseId` を優先し、未設定なら最新の公開版を使う。固定応答アダプターは契約確認用で、製品実行経路には入らない。

## 6. 検証

| 項目 | 結果 |
|---|---|
| Rust テスト | 20 件合格。資料版の固定、根拠の検証、停止と復旧、revision 競合、Codex 出力の照合を確認 |
| API 実測 | 202／200／409、404、422、503、4 種類の `resultKind`、SSE の実行・所見イベントを確認 |
| 画面 | 製品モード（`?mode=product`）の `#/local-runs` から実行・所見を操作できる。報告とアーカイブの画面は次段階 |
| 実ランタイム | Codex App Server との接続と進捗保存まで確認。モデル推論は未検証（認証が `403 unsupported_country_region_territory` を返す） |


## 固定資料の観点別検索

「エンジン設計」→「調査戦略」で「選択したローカル資料を調査観点ごとに検索」（公開構成の `localSearch: true`）を有効にして公開します。対象 Run でその公開版を使用し、「実行と所見」で取り込み済みの資料版を選んで実行します。Codex 接続モード向けです。既存の公開版では設定を追加しない限り、従来どおりです。

- 実行が固定したローカル資料版だけを対象に、調査の問いと調査計画の先頭 16 観点を別々に検索します。検索は英数字の識別子と日本語の文字列一致であり、意味検索ではありません。
- 各問い・観点の一致行数と上位 3 行（原文の行番号）を保存します。同じ行はモデル入力で重複させず、選択行以外は出典として引用できません。外部引用を明示的に追加した場合は、従来の照合済み外部引用の許可が別途適用されます。本機能が外部検索を行うことはありません。
- 一致行、正常 0 件、資料未選択、取得不可、上限で除外した行・観点を区別します。0 件は指定語がその範囲で見つからなかっただけで、対象が存在しないことや業務影響がないことを示しません。行が長すぎる場合は切り詰めて根拠にせず、対象外として記録します。
- 「実行と所見」および Chat の Run 要約から、実行ごとの検索結果を再表示できます。検索の候補行と、実際に所見に使われた出典は別です。

「識別子を優先・前後の行を添付」を選んだ公開版では、英数字の大文字小文字やアンダースコア表記の差も照合します（例：`CHECK_RULE` と `checkRule`）。一致行に前後各 1 行を予算内で添付し、検索結果では一致行と文脈行を別に記録します。資料版の範囲を広げず、文字列から業務上の意味や因果関係を推定する機能ではありません。設定がない旧公開版は従来のキーワード検索のままです。


## 実行制限と中断

公開 Engine の「調査戦略」で `budget.timeoutSeconds`（1～3600 秒、運用側の上限以下）と `budget.maxModelTurns`（1～3 回、未指定は 3 回）を設定できます。時間枠は Codex アダプター開始から資料読み込み、ローカル検索、モデル応答まで共通です。キュー待ち、アダプター前の外部接続準備、結果保存は含みません。モデル呼出回数には順位付け、本調査、補足を合計し、失敗した呼出も含みます。

枠が 1 回なら順位付けを省いて本調査を優先します。補足まで枠が残らず、初回の有効な結果がある場合は捨てません。本調査中に時間切れなら成功扱いにせず、観点の残りを確認できるように実行制限の記録を残します。ローカル検索の実行中に停止や期限に達した場合は未完了の検索結果をモデルに渡しません。最大調査ステップ数は計画の観点予算、Graph 探索深度は別の設定です。ローカル検索は Graph を直接探索しません。

## 同名資料の固定版を比較

「ナレッジ探索」の「ローカル資料の版差分」で、同名のテキスト資料から二つの版を選びます。差分の行を Run に追加すると、比較用テキストではなくサーバーから読み直した元の資料版・行番号・原文が保存されます。第 3 版を取り込んでも既存の引用は変わりません。引用済みの旧版を「実行と所見」で必要に応じて選択すると、その版を調査入力に固定できます。旧版は自動選択されません。

比較は行単位です。変更行は最大 160 件までプレビューし、上限を超えた分は省略数を表示します。計算が大きくなる場合は両端の一致を除いた範囲を置換ブロックとして扱い、詳細な対応が未計算であることを明示します。


外部 Snapshot の根拠を渡す調査では、外部引用をデータとして扱い、実行ツールを抑制する設定で起動します。接続済み MCP が有効になっていないことを確認し、想定外のツール項目を検出した場合は調査結果を保存しません。これは Codex が公開するすべての組込みツールの消去や、運用ホスト全体の分離を保証するものではありません。実バイナリと合成推論応答の組合せは [製品モード受入手順](PRODUCT_ACCEPTANCE_ja.md) を参照してください。
