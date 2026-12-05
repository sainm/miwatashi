# 実測した検証結果

Chrome 系 Chromium 158.0.8127.0 と Playwright 1.58.2 で、静的ビルドを起動して実測。Node.js 24.22.3 環境で型検査・ビルド済み。受領した README、AGENTS.md、他の Markdown と 00〜06 の画像はすべて確認した。

| 検証項目 | 結果 |
|---|---|
| 14 の主画面の日本語表示、デモ表示、1440px の横はみ出しとブラウザー例外 | 合格 |
| OpenUI の埋め込み表示、会話と同一 Run、一般質問と調査起票の区別 | 合格 |
| 根拠の出典・差分、異なる Snapshot の追加拒否、同一版の追加と再読み込み | 合格 |
| 人による調査修訂、レポート出力、確定・アーカイブ・明示申請・審査 | 合格 |
| エンジン構成のエラーと差分、デモ公開、既存 Run と新規 Run の版固定 | 合格 |
| Skill／MCP の作成、編集、形式検証、試行の入力エラー、デモ公開とエンジン参照 | 合格 |
| プロジェクト別の版とエンジン、権限同意、導入管理、Evals、設定保存 | 合格 |
| 390px でのナビゲーション、探索、編集 | 合格 |
| 市場の組み合わせ、審査前の非表示、承認後の検索と明示導入 | 合格 |
| 自然言語からの MCP の Schema／コード草案、Agent の指示草案、Skill／MCP 版の参照、試行と公開 | 合格 |
| ダッシュボードから業務領域・工程を選択、業務影響を手修正、資料未紐付けを表示 | 合格 |

調査と市場のモック検証は、操作と状態遷移の動作確認です。企業データの精度・業務網羅率、汎用 Agent 生成、実行サンドボックス、複数ユーザーの権限、MCP サービスの配布、正式 KB 反映はこの原型の実測範囲外です。実際のプロトコル検証は [技術 PoC](TECHNICAL_POC_ja.md) に記載しています。

## Miwatashi への構成変更後

ルートから `npm ci`、`npm run build`、`npm test` を再実行し、11 件すべて合格しました。`npm run dev` でフロントエンドと Rust API を起動し、ブラウザーに API 接続表示と OpenUI の調査計画が出ることを確認しました。終了時は両方のリスナーが閉じました。別起動の PoC では、Codex 0.125.0 が MCP ツールを呼び出して応答するところまで再確認しました。

## PostgreSQL での現行基線実装（2026-12-05）

`docs/MIWATASHI_DEVELOPMENT_SPEC_ja.md` の章 3 の現行 API を PostgreSQL 18.4 上に実装した。

| 検証項目 | 結果 |
|---|---|
| マイグレーション 001／002 の適用と再適用 | 合格。`_sqlx_migrations` に 1・2 を記録 |
| Rust 回帰テスト | 7 件合格。`MIWATASHI_TEST_DATABASE_URL` 未指定では全件失敗し、暗黙にスキップしない |
| API 実測（9 経路） | 合格。Run 作成 201／再送 200／内容変更 409、他 project 404、`projectId` 検証 400、存在しない Run 404 |
| 引用 | 合格。201／再送 200／行外 400。原文はサーバー側で再取得 |
| SSE | 合格。`after=0` で連番 1〜3 を配信、`Last-Event-ID: 2` で 3 から再開 |
| 付録 A の 003 SQL | 合格。001／002 適用済み DB に適用し、旧イベントを保持。新種別と payload の制約が機能 |
| 画面 | `#/local-runs` は未接続。調査実行も未実装で、次段階 |

## 調査実行エンジン（2026-12-05）

`docs/MIWATASHI_DEVELOPMENT_SPEC_ja.md` の章 4・5 の実行 API、ワーカー、所見 API を PostgreSQL 18.4 上に実装し、保存後の実データで実測した。実行先は固定応答アダプター（`MIWATASHI_EXECUTION_ADAPTER=fixture`）で、実ランタイムへの接続は未実施。

| 検証項目 | 結果 |
|---|---|
| マイグレーション 003 | 合格。`miwatashi` と `miwatashi_test` に適用。`run_executions`／`execution_sources`／`run_findings`／`finding_evidence` と `run_events.payload_json` を確認 |
| Rust テスト | 12 件合格（既存 7 件＋実行・所見 5 件）。`MIWATASHI_TEST_DATABASE_URL` 未指定では失敗し、暗黙にスキップしない |
| 受付 | 合格。新規 202／同一内容再送 200／内容差分 409 `request_conflict`／未終端実行 409 `execution_active`／他 project・存在しない資料 404 |
| 資料版の固定 | 合格。`sourceIds` 省略で受付時点の最新版のみ、空配列で資料なし。`execution_sources` に固定版を記録 |
| 結果種別 | 合格。`findings_proposed`／`no_match`／`insufficient_evidence`／`source_unavailable` を実データで確認 |
| 根拠の検証 | 合格。2 行を別々の `run.evidence_added` として保存し、原文はサーバー側で再取得。固定外の資料と範囲外行は `engine_invalid_output` で終端し、根拠も所見も残さない |
| 所見の編集 | 合格。200／古い revision 409 `revision_conflict`／根拠不正 422 `evidence_required`／確認済み 409 `finding_confirmed`／他 project 404 |
| 所見の確認 | 合格。200／同一 requestId 再送 200／別 requestId 409／確定条件不足 422 |
| 停止 | 合格。実行中 202 `cancel_requested`→`cancelled`、待ち行列の停止 200、終端後の再送 200、完了済み 409 `execution_terminal` |
| 再起動復旧 | 合格。`running` を `failed`／`engine_interrupted`、`cancel_requested` を `cancelled` に確定し、`queued` は再開 |
| 実行先未設定 | 合格。503 `runtime_unconfigured` を受付前に返す |
| SSE | 合格。`execution.queued`／`started`／`progress`／`finished` と `finding.proposed`／`updated`／`confirmed` を `id`＝連番で配信 |
| 画面 | 未接続。実行・所見の UI とレポート・アーカイブは次段階 |
| 実ランタイム | 未検証。Codex App Server／Copilot SDK への接続は未実施で、固定応答アダプターでの契約確認まで |

## 契約とマイグレーション（2026-12-05）

`docs/openapi.yaml`、`docs/sql/003_run_execution.sql`、`docs/sql/004_projects_registry.sql`、`docs/sql/005_workflows.sql`、`docs/verify_contracts.py` を作成し、PostgreSQL 18.4 で実測した。`python docs/verify_contracts.py` は 55 件すべて合格（失敗 0）。

| 検証項目 | 結果 |
|---|---|
| 空 DB への 001〜005 適用 | 合格。49 テーブル、5 インデックス、2 制約、13 外部キー |
| 001/002 適用済み DB への 003〜005 適用 | 合格。既存の Run 2 件、イベント 3 件、資料 2 件を保持 |
| 既存 project の登録 | 合格。`legacy-a`／`legacy-b` を `projects` に登録し、`local-user` に admin を付与 |
| 既存 Run の文脈 | 合格。`run_contexts` は 0 件で、旧 Run は文脈なしのまま読める |
| project 間 FK | 合格。未登録 project の Run と資料は外部キー違反で拒否 |
| 同一 Run の並行実行制約 | 合格。`one_active_execution` が 2 件目を拒否 |
| 製品実行の版固定 | 合格。`connected` は engine 版が必須、`fixture` は engine 版を持てない |
| アーカイブと申請の分離 | 合格。同一アーカイブの進行中申請を `one_open_review_per_archive` が拒否 |
| 市場の配布版と利用許可 | 合格。同一 package の進行中申請を拒否し、参照中の配布版・資産版・エンジン版は削除不可、別 project の許可は参照不可 |
| イベント種別の拡張 | 合格。既存 3 種別は保存でき、製品種別は payload を必須とする |
| OpenAPI | 合格。3.1.0、`$ref` の解決、operationId の一意、パス引数の定義、実装済み 16 経路の記載 |
| Rust 回帰テスト | 12 件合格。`sqlx::migrate!` が 004／005 を適用し、2 回目の適用も成功 |
| 製品 DB | `miwatashi` に 004／005 を適用。Run 作成 201／同一内容 200／内容差分 409 を確認 |
| 未実装の契約 | 84 経路のうち 68 経路は設計のみで未実装 |

## 実ランタイム接続（2026-12-05）

Codex App Server（codex-cli 0.136.0）を製品実行経路に接続した。製品経路は `mode='connected'` かつ `engine_release_id` 必須で、fixture は入らない。

| 検証項目 | 結果 |
|---|---|
| 製品実行の前提 | 合格。公開済み Engine 版がない project の実行作成は 503 `runtime_unconfigured` |
| Engine 版の固定 | 合格。`run_executions` に `mode=connected`、`adapter=codex-app-server`、`adapter_version=codex-cli 0.136.0`、`engine_release_id=1` を保存 |
| app-server 接続 | 合格。実プロセスで `initialize` → `thread/start` → `turn/start` を確立し、`item/started` を `execution.progress`（stage=search）として保存 |
| 出力検証 | 合格。単体 8 件で、根拠のない所見、範囲外の行、未固定の資料、上限超過、未知の resultKind を `engine_invalid_output` として拒否 |
| タイムアウト | 合格。300 秒で `engine_timeout` を保存し、子の app-server を残さない |
| 停止 | 合格。実行中の turn に停止要求を送り、202 `cancel_requested` から `cancelled` になり、所見は 0 件、子の app-server も残さない |
| モデル推論 | 未検証。Codex の認証更新が `403 unsupported_country_region_territory` を返し、応答が得られない |
| 利用者の Codex 設定 | `~/.codex/config.toml` の `model_reasoning_effort = "max"` を codex 0.136.0 が読めず `thread/start` が失敗する。`MIWATASHI_CODEX_HOME` で隔離した設定ディレクトリを渡すと接続できる |
| 回帰 | Rust 20 件合格（既存 12 件と Codex アダプター 8 件）、ビルド警告 0 |

## Engine レジストリと製品実行の接続（2026-12-05）

`backend/src/registry` を実装して `main.rs` に接続し、psql の直接投入ではなく API 経由で Engine 版を作って製品実行まで通した。対象 project は `reg-api-check`。

| 検証項目 | 結果 |
|---|---|
| レジストリ API | 合格。project 一覧・作成・取得、設定の取得・更新、Engine の一覧・作成・取得・更新、検証、版の公開・一覧の 12 操作を実装 |
| 回帰 | Rust 33 件合格（既存 20 件と registry 13 件）、ビルド警告 0 |
| 製品実行までの経路 | 合格。project 作成 201 → Engine 作成 201 → 検証 200 `passed` → 版を公開 201 → 設定で版を固定 200 → 実行 202（`mode=connected`、`adapter=codex-app-server`、`adapter_version=codex-cli 0.136.0`） |
| 版の固定の優先 | 合格。設定で固定した release_no 1 を、後に公開した release_no 2 ではなく実行に採用し、`run_executions.engine_release_id` に保存 |
| 公開の前提 | 合格。検証していない revision の公開は 422 `stale_validation`、古い revision の公開は 409 `revision_conflict` |
| 冪等性 | 合格。project の同一 requestId 再送は 200、内容を変えた再送は 409 `request_conflict` |
| 越境 | 合格。別 project の Engine 取得は 404 `not_found` |
| 公開済み版なし | 合格。Engine 版を持たない project の実行作成は 503 `runtime_unconfigured` |
| 進捗と停止 | 合格。`execution.progress`（plan、search）を保存し、実行中の停止要求で 202 `cancel_requested` から `cancelled` になり、所見は 0 件、子の app-server も残さない |
| モデル推論 | 未検証。Codex の認証更新が `403 unsupported_country_region_territory` を返し、応答が得られない |

## L01 ローカル調査の受入（2026-12-05）

製品 DB `miwatashi` の project `reg-api-check`（Engine 版 release_no 1 を固定）で実測した。

| 検証項目 | 結果 |
|---|---|
| 資料ゼロの起票 | 合格。資料を取り込まない Run（id 18）を作成 |
| 資料ゼロの実行 | 合格。`sourceIds: []` の実行が 202 で受理され、`execution_sources` は 0 件、`mode=connected`、`engine_release_id=2` で `execution.started` と `execution.progress`（plan）を保存 |
| 実行中の停止 | 合格。202 `cancel_requested` から `cancelled` になり、所見 0 件、子の app-server なし |
| 再起動復元 | 合格。実行中と待ち行列の 2 件を同時に持ち、サーバーを SIGKILL して再起動すると、実行中は `failed`／`engine_interrupted` に確定し、待ち行列は再開して `execution.started` まで進んだ。子の app-server は残らない |
| 二画面同期 | 合格。SSE で実行・所見イベントを配信し、保存済みの `run_events` と一致 |
| 画面 | 合格。`npm run typecheck`、`npm run build`、Playwright 11 件が緑。製品モードは local-runs・local-knowledge・エンジン設計を実 API に接続し、503 `runtime_unconfigured` などのサーバー文言をそのまま表示 |



## 会話・ナレッジ・評価・Run 工程 API（2026-12-05）

`backend/src/conversations`、`backend/src/knowledge`、`backend/src/evals`、`backend/src/runs/workflow_store` を `main.rs` と `runs/mod.rs` に接続し、HTTP 層を実装した。実 API は 54 操作（契約 84 操作）。`cargo check --all-targets` は警告 0、`cargo test` は 47 件合格（既存 33 件＋新規 14 件）。`MIWATASHI_TEST_DATABASE_URL` 未指定では全件失敗し、暗黙にスキップしない。

| 検証項目 | 結果 |
|---|---|
| 会話 | 合格。thread 作成 201／同一内容再送 200／内容差分 409 `request_conflict`、一覧 1 件。message 作成 201／再送 200／内容差分 409、mode 不正 400 `invalid_input`、他 project の thread 404 |
| 利用者設定 | 合格。GET は既定値、PUT 200 で revision 増加、古い revision 409 `revision_conflict`、language 不正 400、`displayName: null` で解除 |
| ナレッジ接続とスナップショット | 合格。接続 201／同一 refKey 409、スナップショット 201／再送 200／内容差分 409。外部サービスには接続せず `state=unverified` のまま |
| 外部根拠 | 合格。201／同一位置・同一抜粋 200／同一位置で異なる抜粋 409、他 project のスナップショット 404、`contentHash` は 64 桁 |
| ナレッジ申請と審査 | 合格。申請 201、`state` フィルタ、不正な `state` 400、承認 200／同一 requestId 再送 200／別 requestId 422 `invalid_transition` |
| Evals | 合格。ケース 201／同一 key 409、版 201 で versionNo 1→2、`latestVersionId` が最新版、`expected` が配列は 400、実行 202 `queued`／再送 200／内容差分 409、同一版指定 400、未知の版 404、詳細 200 で results 空 |
| Run 文脈 | 合格。201／再送 200／別 requestId 409、他 project の Engine 版 404 |
| 業務影響候補 | 合格。作成 201／再送 200／内容差分 409、不正な impactState 400、修訂 200 で revision 2、古い revision 409 `revision_conflict` |
| 工程評価 | 合格。初回 200 で revision 1、revision 指定で更新 200、古い revision 409 `revision_conflict` |
| 報告 | 合格。確認済み所見なしは 422 `invalid_transition`、確認済み所見と候補・評価を含む報告 200、他 project 404。200 の実測は確認済み所見を SQL で直接投入した条件（実行 API は adapter 未設定のため） |
| イベント | 合格。`run.context_registered`／`run.candidate_updated`／`run.assessment_updated` を計 5 件保存 |
| 画面 | 未接続。会話・ナレッジ・Evals・工程評価の UI は次段階 |
| 未実装 | 会話のアシスタント応答と Run 連携（実ランタイム呼出なし）、ナレッジの外部読取りとスナップショット取得、Evals 実行ワーカー（`queued` のまま）、報告の Markdown 出力とアーカイブ・申請 |

## アーカイブ・申請・審査（2026-12-05）

`backend/src/runs/review_store.rs` と `backend/src/runs/review.rs` を追加し、報告のアーカイブ、申請、審査の HTTP 層を実装した。実 API は 59 操作（契約 84 操作）。`cargo check --all-targets` は警告 0、`cargo test` は 48 件合格。

| 検証項目 | 結果 |
|---|---|
| アーカイブ | 合格。確認済み所見なしは 422 `invalid_transition`。201 で revision 1、`contentHash` は 64 桁、報告に所見を含む。同一 requestId 再送は同一 ID。古い revision 指定は 409 `revision_conflict`、revision 省略は次の連番 |
| アーカイブと申請の分離 | 合格。アーカイブ直後の申請一覧は 0 件。申請は別操作で作成 |
| 申請 | 合格。201 `submitted`／同一内容再送 200／内容差分 409 `request_conflict`、同一アーカイブの二重申請 409、存在しないアーカイブ 404 |
| 申請一覧 | 合格。`state=submitted` で 1 件、不正な `state` は 400、他 project は 0 件 |
| 審査 | 合格。承認 200 で `reviewerId` と `decidedAt` を保存、同一 requestId 再送 200、別 requestId は 422 `invalid_transition`、承認後の同一アーカイブ再申請は 409 |
| イベント | 合格。`run.archived` 2 件、`run.review_submitted` 1 件、`run.review_decided` 1 件 |
| 既存 KB への反映 | 未実装。承認は Miwatashi 内の承認状態を表すのみで、外部への正式反映は行わない |
| 画面 | 接続済み。製品モードの `#/reviews` を `frontend/src/features/management/reviews-product.tsx` で実 API に接続した（詳細は「アーカイブ・申請・審査の画面実機確認」）。報告の Markdown 出力は未実装 |

## コードレビュー指摘の修正（2026-12-05）

レビューで指摘された P1 4 件と P2 2 件を修正した。`cargo check --all-targets` は警告 0、`cargo test` は 53 件合格（48 件＋新規 5 件）。フロントエンドは `npm run typecheck` と `npm run build` が緑。

| 指摘 | 対応 | 検証 |
|---|---|---|
| P1 停止と完成の競合で Run が止まる | `run_execution` が `FinalizeOutcome::Discarded` を受けた場合に `settle_execution(..., None)` で終端させる。Worker のポーリング冒頭に `settle_orphan_cancels()` を追加し、停止要求だけ残して Worker が手放した実行を `cancelled` に確定する | 合格。`discarded_result_still_terminates_cancelled_execution`（破棄後も `cancelled`、次の実行を受付）、`worker_safety_net_settles_abandoned_cancels`（安全網で 1 件確定、再実行は 0 件、重複停止は `cancelled` を返す） |
| P1 モデルが受け取っていない行が検証済み根拠になる | `runtime::ExaminedScope { source_id, lines }` と `scope_covers()` を追加。`ExecutionOutput.evidence_scopes` に「実際に Prompt へ渡した資料版と行範囲」を持たせ、Codex の `resolve` と `save_evidence` の両方で範囲外を `engine_invalid_output`／`InvalidEvidence` にする。`build_prompt` は予算で切れた資料の読ませた行数だけを範囲に記録 | 合格。`rejects_line_the_model_never_received`、`prompt_budget_limits_citable_lines`（40 行の資料で引用可能行が予算内に収まる）、`finalize_rejects_unpinned_and_out_of_range_evidence` に「資料にあるが Prompt に含めていない行」のケースを追加 |
| P1 Engine 切替後に同一リクエストを冪等再送できない | `Store::find_execution_request` を追加し、handler は adapter／公開 Engine 版の解決より先に既存実行を引く。冪等判定は `sourceIds` のみで行い、`enqueue_with_engine` の比較も `engineReleaseId` を除外 | 合格。`engine_switch_keeps_idempotent_retry`（Engine 版を変えても 200 相当の `Existing`、資料指定を変えると `Conflict`、他 project・未登録 requestId は `None`） |
| P1 エンジン設計スタジオが実 API に未接続 | `frontend/src/features/studio/engine-product.tsx` を追加し、製品モードの `#/engines` を実 API に接続。下書き保存（PATCH）、検証（POST validations）、公開（POST releases）、有効版の切替（PUT settings）、エンジン作成、公開版との差分表示を実装。`api/client.ts` に registry 操作 9 種、`api/schemas.ts` に Engine／Validation／Release／Settings のスキーマを追加 | 合格。`npm run typecheck` と `npm run build` が緑。実ブラウザでも確認（下の「エンジン設計スタジオの画面実機確認」を参照） |
| P2 `docs/openapi.yaml` が YAML として解析できない | 189 行目の `description` の `event: run.event` をクォート | 合格。YAML パーサーで読み込み可能 |
| P2 README の起動前提が古い | PostgreSQL 18、`MIWATASHI_DATABASE_URL`、起動時マイグレーション、`MIWATASHI_TEST_DATABASE_URL` を明記。「UI 原型だけを起動」は PostgreSQL 不要と明記 | 合格 |

## エンジン設計スタジオの画面実機確認（2026-12-05）

`MIWATASHI_DATABASE_URL=…/miwatashi_test` と `MIWATASHI_EXECUTION_ADAPTER=fixture` でバックエンドを起動し、`npx vite --mode app`（`127.0.0.1:4319`、`/api` を `127.0.0.1:4320` へプロキシ）で製品モードの画面を開いた。ブラウザは Playwright 1.58.2 から本機の Google Chrome を `channel: 'chrome'` で起動した（`npx playwright install chromium` は `chromium_headless_shell-1208` の取得が 12 分進まなかったため中止）。

| 検証項目 | 結果 |
|---|---|
| 空状態 | 合格。エンジンのないプロジェクトで「エンジンがありません」と作成導線を表示 |
| エンジン作成 | 合格。ダイアログから作成し `#/engines/{id}` へ遷移 |
| ボタンの有効条件 | 合格。未検証では公開不可、未保存の変更がある間は検証不可、保存済みの下書きはそのまま検証可、保存直後は再検証まで公開不可、検証合格後は公開可 |
| 下書き保存 | 合格。PATCH で revision 1→2、完了通知を表示 |
| 検証 | 合格。`passed` を受けて「検証に合格しました。公開できます。」を表示 |
| 公開 | 合格。release 1 を公開し、公開版の履歴に `revision 2` と日時を記録 |
| 有効版の切替 | 合格。PUT settings で有効版が release 1 になり、文脈バーの「有効版 release 1」に反映 |
| 再読み込み後の保持 | 合格。有効版・検証済み表示・公開版の履歴がすべて保持される |
| バージョン比較 | 合格。`#/engines/{id}/versions` で公開版と下書きの差分（一致時は「差分はありません。」）と有効表示 |
| 実行時エラー | 合格。ページ例外 0 件、HTTP 4xx／5xx 0 件 |
| 契約 | 合格。画面が使う `api/schemas.ts` の Engine／Validation／Release／Settings を実 API の応答に safeParse して全件一致 |
| 発見した不具合 | 公開成功の通知が、直後の再読み込みで消えて表示されない不具合を実機確認で検出し修正（通知の破棄をプロジェクト／エンジン切替時のみに限定） |
| 残件 | Playwright 標準の Chromium（`chromium_headless_shell-1208`）は未取得。`npm test`（`tests/prototype.spec.ts`、デモモード）は本機 Chrome を使えば `CHROMIUM_PATH` で実行可能だが今回は未実行 |

## 制作資産 API（Skill／MCP／Agent）（2026-12-05）

`backend/src/assets`（`validate.rs`／`models.rs`／`store.rs`／`mod.rs`）を追加し、`main.rs` に接続した。契約 84 操作のうち制作資産の 11 操作（`listAssets`／`createAsset`／`getAsset`／`updateAsset`／`validateAsset`／`trialAsset`／`listAssetReleases`／`createAssetRelease`／`suggestAssetDraft`／`getAssetSuggestion`）を実装し、実 API は 59 操作から 70 操作になった。`cargo check --all-targets` は警告 0、`cargo test` は 62 件合格（既存 53 件＋`assets::validate` 7 件＋`assets::models` 1 件＋API 統合 1 件）。`MIWATASHI_TEST_DATABASE_URL` 未指定では全件失敗し、暗黙にスキップしない。

| 検証項目 | 結果 |
|---|---|
| 作成と冪等性 | 合格。201／同一 requestId・同一内容再送 200／同 project・同 kind・同 name は 409、不正な `kind` は 400 `invalid_input` |
| 一覧と取得 | 合格。`kind` フィルタ、不正な `kind` は 400、他 project の資産は 404 |
| 下書き更新 | 合格。PATCH で revision 1→2、古い revision の指定は 409 `revision_conflict` |
| 形式検証 | 合格。Skill は `SKILL.md` の frontmatter（`name` は英小文字・数字・ハイフン、`description` 必須）、MCP は `mode=author` で Tool 名の一意性・説明・`type: object` の input／output Schema・`src/` 実装、`mode=connection` で `endpoint`、Agent は `AGENT.md` の frontmatter と `agent.model`／`agent.maxSteps`（1〜100）／`agent.refs` を検査。files は相対パス・`..` 不可・内容非空・100 件以下。違反は `problems` に列挙し `passed=false` で保存 |
| 検証の鮮度 | 合格。検証後に下書きを直すと release は 422 `stale_validation`、古い revision での検証は 409 `revision_conflict` |
| 試行 | 合格。隔離実行ランタイムが未接続のため `result=blocked`／`detail.reason=runtime_unconfigured` を保存して 200 を返す。成功を暗黙に作らない |
| 公開 | 合格。同一 revision・同一 `contentHash` の検証 `passed` と試行 `passed` の両方を要求。試行が `blocked` のままだと 422 `invalid_transition`。SQL で `passed` の試行を直接入れた条件では 201 で releaseNo 1 を発行し、同一 requestId 再送は同一 ID、`dependencyIds` を変えた再送は 409、未知の依存版は 404 |
| 依存関係 | 合格。依存版は同一 project のみ。Engine の検証は `detail.assetVersionIds` に参照した資産版を記録し、Agent が公開版を参照すると `passed`、未公開版を参照すると `failed` |
| 草案生成 | 合格。生成ランタイムが未接続のため `state=failed`／`failureCode=runtime_unconfigured` を保存して 202 を返す。`baseRevision` が現在の revision と違う場合は 409 `revision_conflict`、未知の suggestion は 404 |
| イベント | 対象外。契約は制作資産のイベントを定めておらず、資産の履歴は `asset_validations`／`asset_trials`／`asset_releases`／`asset_suggestions` の各テーブルで追う（`run_events` は Run 専用） |
| 画面 | 接続済み。製品モードの `#/skills`／`#/mcp`／`#/agents` を `frontend/src/features/studio/asset-product.tsx` で実 API に接続した（詳細は「制作資産スタジオの画面実機確認」） |
| 残件 | 隔離試行ワーカーと草案生成ランタイム（`blocked`／`failed` を成功へ変えないため公開はできない）。市場・利用許可・メンバー・プロファイルの操作は実装済み |

## 市場 API（パッケージ・申請・審査・カタログ）（2026-12-05）

`backend/src/market`（`draft.rs`／`models.rs`／`store.rs`／`mod.rs`）を追加し、`main.rs` に接続した。契約 84 操作のうち市場の 5 操作（`listMarketPackages`／`createMarketPackage`／`createMarketSubmission`／`decideMarketSubmission`／`listMarketReleases`）を実装し、実 API は 70 操作から 75 操作になった。`cargo check --all-targets` は警告 0、`cargo test` は 70 件合格（既存 62 件＋`market::draft` 4 件＋`market::models` 2 件＋`market::store` 1 件＋API 統合 1 件）。

| 検証項目 | 結果 |
|---|---|
| パッケージ作成と冪等性 | 合格。201／同一 requestId・同一内容再送 200／同 project・同 name・同 semver は 409 `request_conflict`、空の name は 400 `invalid_input`、草案は 256 KiB 以下 |
| 一覧 | 合格。project 単位で 1 件、他 project は 0 件 |
| 申請の前提 | 合格。草案に `summary` と `assets`（`assetId`＋`releaseNo`）が必要で、欠落・型違い・未公開版参照は 400 `invalid_input`。`permissions`（要求能力）は任意だが、文字列の配列のみ |
| 申請 | 合格。201 `submitted`（`submittedBy=local-user`、`reviewerId` と `decidedAt` は null、`contentHash` は 64 桁）／同一 requestId 再送 200／同一 requestId で revision を変えると 409 `request_conflict`／別 requestId での再申請は 409（申請中または公開済み）／古い revision は 409 `revision_conflict`／他 project のパッケージは 404 |
| 審査前の非表示 | 合格。承認前は `GET /api/market/releases` の結果に現れない |
| 承認 | 合格。200 で `state=approved`、`reviewerId`・`comment`・`decidedAt` を保存。同一 requestId 再送 200、別 requestId は 422 `invalid_transition`、不正な `decision` は 400 |
| 配布版 | 合格。承認で `market_releases` に releaseNo 1 を発行し、`market_release_assets` に構成資産版を記録。公開前に申請時の `contentHash`（草案のハッシュ）と現在のパッケージを照合し、一致しなければ 422。`contentHash` は `content`（name／category／semver／draft）のハッシュ |
| カタログ検索 | 合格。`category` は完全一致、`q` は name と summary の部分一致（大文字小文字無視、`%`／`_`／`\` はエスケープ）。121 文字の `q` は 400 `invalid_input`。上限 200 件 |
| 差し戻し | 合格。200 `returned` を保存し、配布版は作らない。同じ revision・同じ内容での再申請は 409 `request_conflict`（`market_submissions` の一意制約） |
| 画面 | 接続済み。製品モードの `#/market` を `frontend/src/features/management/market-product.tsx` で実 API に接続した（詳細は「市場・利用許可の画面実機確認」） |
| 残件 | 契約にパッケージ下書きの更新と申請一覧の操作がないため、差し戻し後の再申請は新しい semver のパッケージ作成が必要。導入（`grants` 3 操作）、メンバー 2、プロフィール 4 は実装済み |

## 利用許可 API（導入・有効化・撤回）（2026-12-05）

`backend/src/market` に `consent.rs` と `grants` の 3 操作（`listPluginGrants`／`createPluginGrant`／`updatePluginGrant`）を追加した。実 API は 75 操作から 78 操作になった。`cargo check --all-targets` は警告 0、`cargo test` は 74 件合格（既存 70 件＋`market::consent` 3 件＋API 統合 1 件）。

| 検証項目 | 結果 |
|---|---|
| 付与の前提 | 合格。承認済みの配布版だけを許可でき、未知の `marketReleaseId` は 404。配布版が要求する能力（承認時に `content_json` の `draft.permissions` へ固定）が `consent.permissions` に含まれていない場合は 400 `invalid_input` で、不足している能力を返す |
| 付与 | 合格。201 で `state=enabled`・`revision=1`・`consent` を保存し、`plugin_grant_events` に履歴を 1 件追加。同一 requestId・同一内容再送は 200、同一 requestId で内容を変えると 409、既導入の配布版は 409 `request_conflict` |
| プロジェクト単位 | 合格。別プロジェクトは同じ配布版を許可できる。他プロジェクトの許可 ID は 404 |
| 状態変更 | 合格。`enabled`→`disabled`（revision 2）→`enabled`（3）→`revoked`（4）。古い revision は 409 `revision_conflict`、同じ状態への変更と撤回後の変更は 422 `invalid_transition`、不正な `state` は 400。変更ごとに `plugin_grant_events` へ履歴を追加（4 件） |
| 撤回の終端 | 合格。撤回後は同じ配布版を再導入できない（`plugin_grants` の `(project_id, market_release_id)` 一意制約） |
| 画面 | 接続済み。製品モードの `#/plugins` を `frontend/src/features/management/grants-product.tsx` で実 API に接続した（詳細は「市場・利用許可の画面実機確認」） |
| 残件 | 利用時の権限再確認（実行・Engine 参照時に許可状態を再確認する経路）と `engine_release_market_assets` への記録は未実装。メンバー 2、プロフィール 4 は実装済み |

## メンバー API（2026-12-05）

`backend/src/registry` に `listProjectMembers`／`addProjectMember` の 2 操作を追加した。実 API は 78 操作から 80 操作になった。`cargo check --all-targets` は警告 0、`cargo test` は 76 件合格（既存 74 件＋`registry::models` 1 件＋API 統合 1 件）。

| 検証項目 | 結果 |
|---|---|
| 一覧 | 合格。作成直後は作成者（`local-user`・`admin`）の 1 件。`projectId`／`subjectId`／`role`／`displayName` を返し、他プロジェクトのメンバーは見えない |
| 追加 | 合格。201／同一 requestId・同一内容再送 200／同一 requestId で役割を変えると 409 `request_conflict`／同じ役割の再付与は 409／同じ利用者への別役割の追加は 201 |
| 入力検証 | 合格。不正な `role` は 400 `invalid_input`、空や 100 文字超の `subjectId` は 400 |
| 存在しない利用者 | 合格。404 `not_found`。契約に利用者作成の操作がないため、存在しない `subjectId` は自動作成しない（勝手な身份へ権限を付与しない） |
| 権限 | 追加はプロジェクト管理者のみ。一覧は reader 以上 |
| 画面 | 接続済み。製品モードの `#/members` を `frontend/src/features/management/members-product.tsx` で実 API に接続した（詳細は「メンバー・プロファイルの画面実機確認」） |
| 残件 | プロフィールの 4 操作は実装済み。利用者の招待・作成は契約にない |

## プロファイル API（2026-12-05）

`backend/src/registry` に `listProfiles`／`createProfile` の 2 操作を追加した。実 API は 80 操作から 82 操作になった。`cargo check --all-targets` は警告 0、`cargo test` は 78 件合格（既存 76 件＋`registry::models` 1 件＋API 統合 1 件）。

| 検証項目 | 結果 |
|---|---|
| 一覧 | 合格。プロジェクト単位で 2 件（`id`／`projectId`／`key`／`name`／`latestVersionId`）。他プロジェクトのプロファイルは見えない |
| 作成と冪等性 | 合格。201／同一 requestId・同一内容再送 200／同一 requestId で名前を変えると 409 `request_conflict`／同じ `key` の別作成は 409（`profiles_project_id_key_key`） |
| 入力検証 | 合格。空の `key` と 101 文字の `key` は 400 `invalid_input`、`name` は 160 文字以内 |
| 最新版 | 作成直後は `latestVersionId` が null。版の一覧と公開は次段階 |
| 権限 | 作成は author 以上、一覧は reader 以上 |
| 画面 | 接続済み。製品モードの `#/profiles` を `frontend/src/features/management/profiles-product.tsx` で実 API に接続した（詳細は「メンバー・プロファイルの画面実機確認」） |
| 残件 | プロファイル版の 2 操作（`listProfileVersions`／`createProfileVersion`）は実装済み。画面も接続済み |

## プロファイル版 API と契約の全操作（2026-12-05）

`backend/src/registry` に `listProfileVersions`／`createProfileVersion` の 2 操作を追加した。これで契約 84 操作のすべてに実 API があり、実 API は 82 操作から 84 操作になった。`cargo check --all-targets` は警告 0、`cargo test` は 80 件合格（既存 78 件＋`registry::models` 1 件＋API 統合 1 件）。

| 検証項目 | 結果 |
|---|---|
| 版の一覧 | 合格。公開直後は 0 件、2 件公開後は `versionNo` の降順で 2 件。プロファイルが存在しない場合は 404、他プロジェクトのプロファイルは 404 |
| 版の公開 | 合格。201 で `versionNo` を採番（1→2）、`contentHash` は 64 桁、`publishedAt` を保存。`content` が配列のときは 400 `invalid_input` |
| 冪等性 | 合格。同一 requestId・同一内容再送は 201 で同じ版を返す（契約に 200 の再送応答がないため）。同一 requestId で内容を変えると 409 `request_conflict` |
| 採番の直列化 | プロファイル行を `FOR UPDATE` でロックしてから `MAX(version_no) + 1` を採番 |
| 最新版との整合 | 合格。プロファイル一覧の `latestVersionId` が採番した最新の版を指す |
| 設定からの参照 | 合格。公開した版を `PUT /api/projects/{projectId}/settings` の `profileVersionId` に指定でき、設定に保存される |
| 権限 | 公開は author 以上、一覧は reader 以上 |
| 画面 | 接続済み。製品モードの `#/profiles` で版の一覧・公開・設定への反映まで接続した（詳細は「メンバー・プロファイルの画面実機確認」） |
| 残件 | 契約上の未実装は 0。画面接続は制作資産・市場・利用許可・メンバー・プロファイル・アーカイブと審査まで完了し、残り未接続は Dashboard・Chat・影響調査・探索・設定。草案生成ランタイム、報告の Markdown 出力、正式 KB 反映は未実装（Evals 実行ワーカー・Evals 画面・MCP author の隔離試行は実装済み） |


## 制作資産スタジオの画面実機確認（2026-12-05）

製品モード（`?mode=product`）の `#/skills`／`#/mcp`／`#/agents` を制作資産 API に接続した（`frontend/src/features/studio/asset-product.tsx`）。`npm run typecheck` と `npm run build` は成功し、実 API（`cargo run`）＋ `npx vite --mode app` の組み合わせで Chrome 実機から 15 項目を確認した。既存のデモモード受入テスト（`npm test`）は 11 件すべて合格した。

| 検証項目 | 結果 |
|---|---|
| 製品モードで開く | 合格。`Skill Studio`／`MCP Studio`／`Agent Studio` が実 API のプロジェクト選択で開き、デモ注記は表示されない |
| 一覧と作成 | 合格。空の一覧から作成ダイアログで作成し、`#/skills/{id}` へ移動する。作成直後は revision 1・未検証・未試行 |
| 下書き保存 | 合格。ファイルと基本情報を編集して保存すると revision が 2、3 と進み、通知に revision が出る |
| 検証の不合格表示 | 合格。`description` が空の frontmatter で検証すると不合格となり、問題文が警告欄に出る。公開ボタンは無効のまま |
| 検証の合格表示 | 合格。frontmatter を直して再検証すると合格し、状況帯が「検証済み」になる |
| 隔離試行 | 合格。隔離実行先が未接続のため `blocked` として記録され、理由（`runtime_unconfigured`）を表示する。公開ボタンと公開ヒントは試行成功まで無効 |
| AI 草案生成 | 合格。生成ランタイムが未接続のため、受付後に `failed`（`runtime_unconfigured`）として記録される |
| ファイル追加 | 合格。相対パスのみ受け付け、`references/check.md` を追加して編集できる。1440px で横スクロールは発生しない |
| 再読み込み | 合格。検証・試行の結果を取得する API が契約にないため、再読み込みで状態が消える（未検証・未試行に戻る）。公開ヒントも消える |
| 差分・公開版 | 合格。未公開の間は「まだ公開していません。」を表示する |
| MCP のモード切替 | 合格。author では Tool スキーマタブと Tools 一覧が出て、`connection` へ切り替えるとタブが消えて「接続設定」になる |
| Agent の参照版 | 合格。公開版がない場合は「選択できる公開版はありません。」を表示する。参照版の一覧は同一プロジェクト内の Skill／MCP の公開版から作る |
| 実行時エラー | 合格。ページエラー、コンソールエラー、API の 4xx／5xx は 0 件（`favicon.ico` の 404 は既存の未設定で無関係） |
| 残件 | 検証・試行の結果を一覧する API が契約にないため、画面の再読み込みで状態が失われる。公開版の発行は隔離試行ワーカーが接続されるまで UI から実行できない。市場・利用許可・メンバー・プロファイルの画面接続は未実装 |

## 市場・利用許可の画面実機確認（2026-12-05）

製品モード（`?mode=product`）の `#/market` と `#/plugins` を市場 API・利用許可 API に接続した（`frontend/src/features/management/market-product.tsx`、`grants-product.tsx`、`market-shared.ts`）。`npm run typecheck` と `npm run build` は成功し、実 API（`cargo run`）＋ `npx vite --mode app` の組み合わせで Chrome 実機から 11 項目を確認した。既存のデモモード受入テスト（`npm test`）は 11 件すべて合格した。

| 検証項目 | 結果 |
|---|---|
| 製品モードで開く | 合格。`プラグイン市場`／`プラグイン` が実 API のプロジェクト選択で開き、デモ注記は表示されない |
| 審査前の非表示 | 合格。出品申請前のパッケージは `GET /api/market/releases` の検索に出ず、「該当するパッケージがありません」を表示する |
| パッケージ作成 | 合格。名前・カテゴリ・バージョン・説明・収録する公開版・要求能力を入力して作成し、一覧に「未申請」で並ぶ。作成時に草案の不足を画面で先に示す |
| 申請 | 合格。「審査に提出」で `submitted` になり、状態が「申請中」に変わる。パッケージの revision をそのまま送る |
| 審査 | 合格。審査コメント付きで承認すると `approved` になり、状態が「公開済み」に変わる。承認後にカタログ検索へ出ると、配布版 release 1 が並ぶ |
| カタログ検索 | 合格。`q` は名前と概要の部分一致、`category` は完全一致。別カテゴリでは 0 件になる |
| 同意の強制 | 合格。要求能力に同意するまで「同意して許可を付与」は無効で、未同意の能力を一覧する。同意後に付与すると `enabled` で記録される |
| 状態変更 | 合格。`enabled`→`disabled`→`enabled`→`revoked` を順に実行でき、状態が通知とバッジに反映される |
| 撤回の終端 | 合格。撤回後は「撤回」「導入と権限を確認」の導線が出ない（再導入できない） |
| 実行時エラー | 合格。ページエラー、コンソールエラー、API の 4xx／5xx は 0 件（`favicon.ico` の 404 は既存の未設定で無関係） |
| 残件 | 契約に申請一覧の操作がないため、申請中の内容は画面の再読み込みで失われる（画面で明示）。パッケージの下書きを更新する操作がないため、差し戻し後の再申請は新しいバージョンで作成する。利用時の権限再確認と `engine_release_market_assets` への記録は未実装。検証では隔離試行が未接続のため、公開済みの資産版を検証用プロジェクトへ直接投入した |

## メンバー・プロファイルの画面実機確認（2026-12-05）

製品モード（`?mode=product`）の `#/members` と `#/profiles` をメンバー API・プロファイル API・プロファイル版 API に接続した（`frontend/src/features/management/members-product.tsx`、`profiles-product.tsx`）。管理カテゴリに 2 画面を追加し、デモモードではモードゲートを出す。`npm run typecheck` と `npm run build` は成功し、実 API（`cargo run`）＋ `npx vite --mode app` の組み合わせで Chrome 実機から 14 項目を確認した。既存のデモモード受入テスト（`npm test`）は 11 件すべて合格した。

| 検証項目 | 結果 |
|---|---|
| 製品モードで開く | 合格。`メンバー`／`業務プロファイル` が実 API のプロジェクト選択で開き、デモ注記は表示されない |
| メンバー一覧 | 合格。作成者は `local-user`・`admin`。`subjectId`・`displayName`・`role` を表示する |
| 役割の付与 | 合格。既存の利用者へ役割を付与すると 201 になり、一覧に `displayName` と役割が出る |
| 重複の拒否 | 合格。同じ利用者・同じ役割の再付与は 409 `request_conflict`（「同じ役割が既に付与されている…」）になり、画面の警告欄に表示する |
| 存在しない利用者 | 合格。404 `not_found`（「対象の利用者が見つかりません。」）になり、自動作成されない。一覧にも出ない |
| 複数役割 | 合格。同じ利用者へ別の役割を追加できる（`local-user` に `reader` を追加） |
| プロファイル一覧 | 合格。空のときは「プロファイルがありません」、設定の使う版は「指定なし」を表示する |
| プロファイル作成 | 合格。`key` と名前で作成し、作成直後は「版なし」。同じ `key` の再作成は 409 になる |
| content の検証 | 合格。配列は「content はオブジェクトで指定してください。」、壊れた JSON は解析エラーを表示し、公開ボタンは無効のまま |
| 版の公開と採番 | 合格。JSON オブジェクトを公開すると version 1、続けて version 2 が採番される |
| 版の一覧 | 合格。`versionNo` の降順（2 → 1）で並び、`contentHash` と公開日時を表示する |
| 設定への反映 | 合格。「この版を使う」で `PUT /api/projects/{projectId}/settings` の `profileVersionId` を更新し、「使用中」バッジと設定欄の版 ID が一致する。「指定を外す」で `null` を送り「指定なし」に戻る |
| 実行時エラー | 合格。ページエラー、想定外の API 失敗、想定外のコンソールエラーは 0 件（確認した 409／404 は負の経路で意図した応答） |
| モードゲート | 合格。`?mode=demo` では `この画面は API 接続が必要です` を表示する |
| 残件 | 契約に利用者を作成する操作がないため、存在しない利用者は追加できない（画面で明示）。プロファイル版の内容を更新する操作がないため、版は上書きできず積み上げる。検証では利用者を 1 名だけ `subjects` へ直接投入した |

## アーカイブ・申請・審査の画面実機確認（2026-12-05）

製品モード（`?mode=product`）の `#/reviews` をアーカイブ・審査 API に接続した（`frontend/src/features/management/reviews-product.tsx`）。`npm run typecheck` と `npm run build` は成功し、実 API（`cargo run`）＋ `npx vite --mode app` の組み合わせで Chrome 実機から 9 項目を確認した。既存のデモモード受入テスト（`npm test`）は 11 件すべて合格した。

| 検証項目 | 結果 |
|---|---|
| 製品モードで開く | 合格。`レビュー・申請` が実 API のプロジェクト選択で開き、デモ注記は表示されない。申請がないときは「登録申請はありません」を表示する |
| アーカイブの前提 | 合格。確認済みの所見がない調査は 422 `invalid_transition`（「確認済みの所見がないためアーカイブできません。」）になり、画面の警告欄に表示する |
| アーカイブ | 合格。確認済みの所見があると 201 になり、revision 1 として一覧に出る。作成時は次の版番号を期待値として送り、競合を 409 で検出できるようにする |
| 申請 | 合格。アーカイブを選び、申請理由（2,000 文字以内）を添えて提出すると `submitted` になり、状態が「審査待ち」に変わる |
| 再申請の拒否 | 合格。進行中または承認済みの申請があるアーカイブへの再申請は 409 `request_conflict`（「このアーカイブには進行中または承認済みの申請が既にあります。」）になる。画面では該当アーカイブに申請ボタンを出さず、状態バッジを表示する |
| 承認 | 合格。審査コメント付きで承認すると `approved` になり、「承認済み」になる。審査済みの申請には審査ボタンが出ない |
| 状態フィルタ | 合格。`state` の絞り込みで `submitted` は 0 件、`approved` は 1 件になる |
| 差し戻し | 合格。2 件目のアーカイブを申請して差し戻すと `returned` になり、「差戻し」と審査コメントが表示される |
| 実行時エラー | 合格。ページエラー、想定外の API 失敗、想定外のコンソールエラーは 0 件（確認した 409／422 は負の経路で意図した応答） |
| 残件 | 承認を記録しても正式なナレッジベースへの反映は行わない（契約外で、画面で明示）。報告の Markdown 出力は未実装。契約に申請の一覧を Run 単位で取得する操作がないため、申請はプロジェクト単位の一覧で参照する。検証では実行ランタイムが未接続のため、確認済みの所見を `run_executions`／`run_findings` へ直接投入した |

## Evals 実行ワーカーの実装と実機確認（2026-12-05）

`backend/src/evals/worker.rs`（実行ループと case×side の実行）と `backend/src/evals/expectation.rs`（`expected` の解釈と判定）を追加し、`main.rs` で起動時にワーカーを立ち上げた。実行レコードを持たない呼び出しのため、`runtime::ProgressSink` に進捗を保存せずタスク種別だけを記録する `recording` を追加した。スキーマ変更はない。`cargo check --all-targets` は警告 0、`cargo test` は 91 件合格（既存 80 件＋新規 11 件）、`python docs/verify_contracts.py` は 55 件合格。実 API（`cargo run`、`MIWATASHI_EXECUTION_ADAPTER=fixture`）で 22 項目を確認した。

| 検証項目 | 結果 |
|---|---|
| 実行の引き受け | 合格。`queued` の実行を `FOR UPDATE SKIP LOCKED` で 1 件だけ `running` にする |
| 実行先が未設定 | 合格。`MIWATASHI_EXECUTION_ADAPTER` 未設定では結果を書かず `failed`＋`engine_unavailable` で終端する。`queued` のまま残さない |
| case×side の実行 | 合格。baseline／comparison それぞれの Engine 版で、資料名ごとの最新版を固定して同じ範囲を実行し、結果を 1 件ずつ `eval_results` に保存する |
| 判定条件 | 合格。`requiredTaskKinds`（報告されたタスク種別）、`requiredTargetRefs`（所見の対象参照）、`minVerifiedEvidence`（資料版と照合できた出典数）、`allowedImpactStates`（所見の影響状態）を AND で評価する |
| 結果の分類 | 合格。条件不一致は `failed`、実行先障害は `error`、資料版がなく実行できないケースは `not_evaluated` |
| 実行の終端 | 合格。全ケースが `error` の実行は `failed`＋`execution_failed`、それ以外は `succeeded`。ケースが 0 件の実行は `failed`＋`no_cases` |
| 中断時の回復 | 合格。起動時に `running` のまま残った実行を `failed`＋`engine_interrupted` で確定する。終端済みの実行は上書きしない |
| 判定条件の検証 | 合格。条件ゼロ件は 422 `invalid_transition`、未知の条件と不正な値（配列でない・0 未満・未知の影響状態）は 400 `invalid_input` |
| 判定理由の保存 | 合格。`getEvalRun` から adapter・adapterVersion・engineReleaseId・runtimeProfile・固定した資料版・観測値・条件ごとの判定が再読込できる |
| 実測（合致） | 合格。`requiredTaskKinds: ["search"]`・`minVerifiedEvidence: 2`・`allowedImpactStates: ["impact"]` で baseline／comparison とも `passed`。照合済み出典 2 件、タスク種別は `plan`／`search`／`verify`／`findings` |
| 実測（不一致） | 合格。`requiredTaskKinds: ["replan"]`・`minVerifiedEvidence: 5` では両 side が `failed` になり、実行自体は `succeeded` で終端する |
| 残件 | `runtimeProfile` は実行時に検証せず、構成済みの adapter との不一致は `detail.runtimeMismatch` に記録する。判定条件が未対応または空の既存ケース版は `not_evaluated` になる。隔離試行ワーカーと草案生成ランタイムは未実装。Evals の画面は未接続 |

## 隔離試行ワーカーの実装と実機確認（2026-12-05）

`backend/src/assets/trial.rs` を追加し、`trial_asset` を「実行せず blocked を書く」実装から実際に起動する実装へ置き換えた。対象は `mcp` の author モードだけで、草案の `runtime.command`／`runtime.args` を宣言すると、草案のファイルを一時ディレクトリへ展開し、stdio の JSON-RPC で `initialize` → `tools/list` → `tools/call` を確認する。プロセスには作業ディレクトリ以外を渡さず、環境変数は `PATH` と `NO_COLOR` だけに絞る。応答は 1 行 1 MiB、標準エラーは 8 KiB、1 回の読み取り 5 秒、試行全体 10 秒で打ち切る。スキーマ変更はない。`cargo check --all-targets` は警告 0、`cargo test` は 100 件合格（既存 91 件＋新規 9 件）、`python docs/verify_contracts.py` は 55 件合格、既存のデモモード受入テスト（`npm test`）は 11 件すべて合格した。実 API（`cargo run`）で 22 項目を確認した。

| 検証項目 | 結果 |
|---|---|
| 起動宣言つきの MCP | 合格。`runtime: { command: python3, args: [src/server.py] }` を宣言すると、検証 passed → 隔離試行 passed → 公開 201 まで通る |
| 試行の中身 | 合格。`initialize`（protocolVersion 2024-11-05）→ `tools/list`（宣言 Tool が全て advertised）→ `tools/call`（`isError` なし）を `detail.steps` に記録する |
| 公開の前提 | 合格。成功した隔離試行がない草案の公開は 422 `invalid_transition` のまま |
| 再試行 | 合格。`(asset_id, revision, content_hash, runtime_profile)` が同じなら上書きされ、試行 id が変わらない |
| revision の不一致 | 合格。試行を実行する前に 409 `revision_conflict` を返す |
| 起動宣言なし | 合格。`blocked`＋`entrypoint_undeclared`。検証は従来どおり通る |
| 宣言 Tool が一覧にない | 合格。`failed`＋`tools_not_advertised`（不足した Tool 名を `detail.steps` に残す） |
| 応答しないプロセス | 合格。`failed`＋`timeout`（読み取り 5 秒で打ち切り） |
| 起動コマンドの制限 | 合格。`node`／`python3` 以外は検証で不合格（`runtime: command は node、python3 のいずれかで指定してください。`） |
| 引数の制限 | 合格。絶対パス・`..`・制御文字を含む引数は `blocked`＋`entrypoint_undeclared` |
| Skill と Agent | 合格。採用ランタイムが未接続のため `blocked`＋`model_runtime_unconfigured`（旧 `runtime_unconfigured` から理由名を明確化） |
| connection モード | 合格。接続先の参照をサーバーが解決できないため `blocked`＋`endpoint_unresolved` |
| 画面の入力欄 | 合格。製品モードの MCP author に「起動コマンド」「起動引数」を追加した。宣言しないと試行が blocked になる旨を補足に表示する |
| 残件 | プロセス級の隔離のため、試行中のプロセスが自分で外部へ通信するのを止められない（コンテナー隔離は未実装）。Skill／Agent の試行は採用ランタイムの接続待ち。接続モードの MCP は接続先参照の解決待ち |

## Evals 画面の製品モード接続と実機確認（2026-12-05）

製品モード（`vite --mode app`）の `#/evals` を Evals API に接続した（`frontend/src/features/management/evals-product.tsx`）。`api/client.ts` に Evals の 6 操作、`api/schemas.ts` に結果のスキーマを追加した。実 API（`cargo run`、`MIWATASHI_EXECUTION_ADAPTER=fixture`）＋ Chrome 実機から 20 項目を確認した。`npm run typecheck` と `npm run build` は成功し、既存のデモモード受入テスト（`npm test`）は 11 件すべて合格した。

| 検証項目 | 結果 |
|---|---|
| 製品モードで開く | 合格。`調査品質評価` が実 API のプロジェクト選択で開き、デモ注記は表示されない |
| 空の一覧 | 合格。ケースと実行がないときは空状態を表示する |
| ケース作成 | 合格。key を入力して 201 になり、一覧に「版なし」で出る |
| 条件ゼロ件の拒否 | 合格。判定条件を何も指定しないと公開ボタンが無効になり、1 件以上必要な旨を表示する（サーバーも 422） |
| 版の公開 | 合格。目的・`requiredTaskKinds`・`minVerifiedEvidence`・`allowedImpactStates` を入力して公開でき、一覧に最新版 ID が出る |
| 評価実行の登録 | 合格。基準版・比較版・ケース版を選んで 202 になり、実行一覧に出る |
| 自動再読込 | 合格。`queued`／`running` の間だけ 1.5 秒ごとに状態を取り直し、完了すると結果が表示される。`queued` のまま残らない |
| 合致ケース | 合格。baseline／comparison の 2 行が「合格」になり、`requiredTaskKinds：一致` の判定理由が出る |
| 分母の表示 | 合格。「合格 2 ／ 評価可能 2」と、実行エラー・評価不能を分母に含めない旨を表示する |
| 不一致ケース | 合格。条件を満たさない別ケースでは「合格 0 ／ 評価可能 2」となり、不一致の理由が出る。実行自体は完了として扱う |
| 実行履歴の切替 | 合格。「結果を見る」で過去の実行結果を API から再読込できる |
| デモモード | 合格。`?mode=demo` では従来のデモ版 Evals（サンプル評価）が表示される |
| 実行時エラー | 合格。想定外の API 失敗とコンソールエラーは 0 件（`/favicon.ico` の 404 は既知の環境要因として除外） |
| 残件 | 契約にケース版の一覧取得操作がないため、画面で選べるのは各ケースの最新版だけ。版の目的・条件は公開時の入力内容で確認する。判定理由と結果は `getEvalRun` から再読込できる |

## 固定資料での補足調査

Rust 1.90.0・PostgreSQL 18.4 で `cargo test --locked --manifest-path backend/Cargo.toml` は 105 件合格。固定の JSP／Java／DB 定義を使い、ローカルの JSON-RPC テスト応答との通信で次を検証した。

- 有効な Engine 設定と残り工程枠があり、初回結果に一部根拠と未確認事項がある場合だけ、補足を 1 回実行する。
- 同じ固定資料の有効な行が追加された場合は新しい所見案を採用する。範囲外の行を返した場合は最初の引用と根拠不足の結果を保持する。
- オプション無効、工程枠不足、無命中、資料取得不可は補足開始条件を満たさない。

モデル API、外部 Knowledge MCP、実 CIS 資料は使用していない。

## 外部ナレッジ MCP 検索

PostgreSQL 18.4 で Rust 108 件、Playwright の原型テスト 11 件、フロントエンドビルドが合格。さらに製品モードのブラウザーから Rust API と合成 stdio MCP を通し、同じ入力で命中、検索成功 0 件、取得不可の 3/3 を確認した。固定版、出典位置、`Cache-Control: no-store` を確認。Rust テストでは、別版応答の拒否、接続に属さない Snapshot の拒否、未設定を無命中と混同しないことも確認した。実企業 KB、Graph 探索、Run への外部根拠保存は未検証。

## 外部ナレッジの関係探索

Rust 110 件、Playwright の原型テスト 11 件、フロントエンドビルドが合格。製品モードでは合成 MCP を通し、JSP → Java → DB の出典付きの辺 2/2、深さ 1 なら 1 辺のみ、指定方向での無命中、DB 取得不可時の部分結果（JSP → Java を保持）を確認した。範囲外の辺・版違い・起点違いは Rust テストで拒否を確認。実 KB の根拠品質や業務影響の網羅性は検証していない。
