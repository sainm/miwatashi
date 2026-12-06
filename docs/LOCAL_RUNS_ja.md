# ローカル調査（Run）

Run は調査一件の単位で、件名と目的だけから作成できる。メモ、出典付き引用、実行結果を同じ Run に時系列で残す。保存先は PostgreSQL、経過の配信は SSE。

## 1. 保存

| テーブル | 内容 |
|---|---|
| `runs` | `id`、`project_id`、`request_id`、`title`、`objective`、`created_at`。`(project_id,request_id)` が一意 |
| `run_events` | PK `(run_id,sequence)`。`kind`、`text`、`request_id`、`occurred_at`、`source_id`、`source_line`、`payload_json`。`(run_id,request_id)` が一意、資料付きイベントは `(run_id,source_id,source_line)` の部分一意 |
| `local_sources` | 取り込んだ資料版。[ローカル資料](LOCAL_KNOWLEDGE_ja.md) を参照 |
| `run_executions` ほか | 調査実行と所見。[ローカル調査実行](LOCAL_EXECUTIONS_ja.md) を参照 |

マイグレーションは `backend/migrations/001_runs.sql`、`002_local_sources.sql`、`003_run_execution.sql`、`004_projects_registry.sql`、`005_workflows.sql`。`Store::initialize` が `sqlx::migrate!` で順に適用し、適用済みは `_sqlx_migrations` で判定する。接続ごとに `lock_timeout` を 3 秒へ設定する。イベント連番は Run 行を `SELECT ... FOR UPDATE` でロックして採番し、コミット確定後に通知する。004 で `runs.project_id` と `local_sources.project_id` に `projects` への外部キーを追加し、既存 project は移行時に登録して `local-user` に admin を付与する。新規プロジェクトは設定で先に登録する。Run 作成と資料取り込みはプロジェクトや権限を自動登録・昇格しない。

## 2. HTTP

| 操作 | 入力 | 正常時 | ドメインエラー |
|---|---|---|---|
| GET `/api/health` | なし | 200、`{status,service,version}` | 接続不可 |
| GET `/api/runs` | query `projectId` | 200、Run 配列を ID 降順 | 400 |
| POST `/api/runs` | `{projectId,requestId,title,objective}` | 201 作成、同じ内容の再送は 200 | 400、409 |
| GET `/api/runs/{id}` | query `projectId` | 200、Run 本体 | 400、404 |
| POST `/api/runs/{id}/notes` | query `projectId`、`{requestId,text}` | 201 追加、再送は 200。イベント本体を返す | 400、404、409 |
| GET `/api/runs/{id}/events` | query `projectId`、任意 `after`。再接続時は `Last-Event-ID` を優先 | 200、`text/event-stream` | 400、404 |
| POST `/api/runs/{id}/evidence` | query `projectId`、`{sourceId,line}` | 201 追加、同一 Run／資料版／行の再送は 200 | 400、404 |

`projectId` と `requestId` は ASCII 英数字と `_`、`-` の 1〜100 バイト。Run ID、資料 ID、行番号は正の整数。件名は最大 160 文字、目的とメモは最大 4,000 文字。ドメインエラーは `{"error":"日本語の表示文言","code":"識別子"}` で、`code` は復旧操作を選ぶための値。

### プロジェクトの権限

閲覧・検索・出典表示・SSE はプロジェクトの閲覧権限、Run 作成・資料取り込み・メモ・実行と停止・所見編集と確認は調査担当の権限が必要です。管理者は調査操作を行えます。未登録・非所属のプロジェクトや別プロジェクトの対象は 404、所属しているが操作権限のない場合は 403 を返します。SSE は配信バッチごとに所属を再確認し、失効後は切断します。

現行のアプリはローカル開発主体 `local-user` を使います。この検査はアカウント認証ではなく、プロジェクト権限チェックの基線です。共有運用には別途、利用者の認証と主体の割り当てが必要です。

## 3. イベントと SSE

- 現行の種別は `run.created`（`text:null`）、`run.note_added`、`run.evidence_added`、および実行・所見の `execution.*`／`finding.*`（`payload` を持つ）。
- 1 フレームは `id:`（連番）、`event: run.event`、`data:`（JSON）。
- 1 回の取得は最大 128 件、15 秒間隔で keepalive。
- 通知チャネルは取得のきっかけに使うだけで、再接続の基準は DB の連番に置く。POST の応答と SSE の両方を連番で突き合わせて重複を除く。

## 4. 冪等性と競合

- 同じ `projectId` と `requestId` で同じ内容を送ると、作成済みの結果を 200 で返す。
- 同じ `requestId` で内容が変わると 409。
- 他プロジェクトの Run や資料を ID で指定すると 404。
- 引用は行が存在しない場合に 400。同じ Run／資料版／行の再送は 200。

## 5. 検証

| 項目 | 結果 |
|---|---|
| Rust 回帰テスト | `MIWATASHI_TEST_DATABASE_URL` を指定して 12 件合格（Run・資料 7 件、実行・所見 5 件）。未指定では全件失敗し、暗黙にスキップしない |
| API 実測 | 上記 7 経路と資料 2 経路、SSE を確認。201／200／409、404、400、`Last-Event-ID` による再開 |
| 画面 | 製品モード（`?mode=product`）の `#/local-runs` は実 API に接続済み。デモモードはブラウザー内データ |
| 調査実行 | 実装済み。[ローカル調査実行](LOCAL_EXECUTIONS_ja.md) を参照 |
