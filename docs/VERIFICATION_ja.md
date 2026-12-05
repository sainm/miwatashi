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
| 画面 | 合格。`npm run typecheck`、`npm run build`、Playwright 11 件が緑。製品モードは local-runs と local-knowledge を実 API に接続し、503 `runtime_unconfigured` などのサーバー文言をそのまま表示 |


