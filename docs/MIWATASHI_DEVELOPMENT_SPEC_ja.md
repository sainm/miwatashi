# Miwatashi 開発実装仕様書

| 項目 | 内容 |
|---|---|
| 版 | 1.0　2026-12-05 |
| 対象 | 業務影響調査・ナレッジ探索プラットフォーム Miwatashi |
| 実装基準 | `Miwatashi_Starter_Knowledge.zip`、ファイルの SHA-256 は `9086b417e203d50382b7dc28b3b0a62a8b24e240ec6236ed132cb76f6c2656ec` |
| 最初の実装単位 | 既存の「ローカル調査」に実行機能を追加し、同じ Run に根拠付きの所見を保存する |
| 対象読者 | 手元の環境で実装・試験を行う開発者 |
| 記載区分 | **現行**は基準ソースに存在する機能。**次段階**は実装用の設計値。**後続**は依存条件が揃った後の実装契約。 |

## 目次

- [1. 開発着手と実装範囲](#1-開発着手と実装範囲)
- [2. 現行工程と起動方法](#2-現行工程と起動方法)
- [3. 現行 API・SQLite・SSE](#3-現行-apisqlitesse)
- [4. 最初に実装する調査実行](#4-最初に実装する調査実行)
- [5. 実行 API・データベース詳細](#5-実行-apiデータベース詳細)
- [6. 実行アダプターと Codex 接続](#6-実行アダプターと-codex-接続)
- [7. 動的調査・業務影響・人の確認](#7-動的調査業務影響人の確認)
- [8. Web 画面の接続設計](#8-web-画面の接続設計)
- [9. 後続機能の実装契約](#9-後続機能の実装契約)
- [10. 実装順序と受入試験](#10-実装順序と受入試験)
- [11. 未実装事項・検証記録](#11-未実装事項検証記録)
- [付録 A. マイグレーション 003 の SQL 案](#付録-a-マイグレーション-003-の-sql-案)

## 1. 開発着手と実装範囲

最初の作業は `backend/migrations/003_run_execution.sql`、`backend/src/runs/`、`frontend/src/features/investigation/`。既存の Run 作成・資料取り込み・行の引用を起点に、実行の開始／停止、経過表示、根拠付きの所見、担当者の確認を同じ Run に追加する。SQLite と合成テキストで実装・試験を完結できる。実際の推論は、実行先が利用可能になった時点で同じ契約に接続する。

| 区分 | 現時点の到達点 | 開発中の扱い |
|---|---|---|
| 日本語 Web 原型 | Chat、影響調査、ダッシュボード、探索、エンジン、各 Studio、市場、管理、Evals、設定に一通りの操作がある | `frontend/src/demo/` とブラウザー内の状態を使う。各画面の状態・検証・公開はデモと表示する |
| ローカル調査 | Run、メモ、資料の検索、出典付き引用、SSE が実動作する | ドメイン実装の出発点。既存 Run ID とイベント連番を引き継ぐ |
| 技術 PoC | 独立した `poc/` で Codex・MCP・OpenUI の接続を確認済み | サンプルモデル経路の再現に使う。実行機能の業務ステータスや回復処理は次段階で実装する |
| 次段階 | 既存 Run に調査実行と確認を追加 | まず固定応答アダプターで契約を確認し、接続可能な実行先を一つ選ぶ |
| 後続 | プロジェクト設定に従う動的調査、Knowledge MCP、各 Studio の実運用化 | 実行経路の受入後、章 9 の境界ごとに追加する |

業務判断は業務領域・工程・担当・業務ルール・システム資産を参照する。資料不足、調査未実施、結果なしを個別に記録する。Run の保存、結果確定、アーカイブ、正式ナレッジの申請・承認・反映はそれぞれ独立した操作とする。

### 利用者と開発前提

| 利用者 | 担当する操作 |
|---|---|
| 調査担当 | Run 作成、入力資料の選択、実行・停止、根拠の追加、所見の修正 |
| 確認担当 | 根拠と対象を照合し、所見を確定または差し戻す。個人ローカル版では調査担当と同一人物で実施可能 |
| 構成管理担当 | プロジェクト、エンジン公開版、接続先、資産版、プラグイン許可の設定 |
| ナレッジ審査担当 | 改訂・参照先を確認し、正式ナレッジの申請を承認または差し戻す。複数ユーザーの権限配備時に役割を分ける |

## 2. 現行工程と起動方法

### 2.1 実行前に用意するもの

Node.js 22.12 以上、npm、rustup、Rust 1.90.0、C コンパイラとリンカー。SQLite は rusqlite の bundled 構成で組み込む。Windows を使う場合は MSVC の C++ ビルド環境を用意し、下記の Windows 手順も検証する。基準版の動作検証環境は Linux。

| 構成 | 基準版の固定値・参照先 |
|---|---|
| Web | React 19.2.0、TypeScript 5.9.3、Vite 7.3.1、Zod 4.3.6、Playwright 1.58.2 |
| OpenUI | `@openuidev/react-lang` 1.2.1、`@openuidev/react-ui` 0.20.3。Chat の表示部で `Renderer`、`TextContent` 等を再利用 |
| Rust API | Rust 1.90.0、Axum 0.8.9、rusqlite 0.37.0、Tokio 1.51.1 |
| PoC | 依存は `poc/Cargo.lock`。Codex CLI の正常系実測は 0.125.0。0.174.0 は初期化とツール検出まで |
| 保存先 | 開発起動では `backend/data/miwatashi.sqlite3`。`MIWATASHI_DB_PATH` に絶対パスで指定すると検証データを分離できる |

### 2.2 起動・確認

解凍後の `miwatashi/` をカレントディレクトリにする。

```sh
npm ci
npm run dev
```

ブラウザーで [ローカル調査](http://127.0.0.1:4319/#/local-runs) を開く。API 確認先は `http://127.0.0.1:4319/api/health`。UI は `4319`、Rust API は `4320` をループバックで使用し、Vite が同一オリジンの `/api` を転送する。終了は Ctrl+C。同じ DB ファイルを使用して再起動すると、同じ URL から Run を再表示できる。

| コマンド | 目的 |
|---|---|
| `npm run dev:ui` | UI 原型だけを起動。ブラウザー内のデモデータを使用 |
| `npm run build` | 型チェックと静的 UI ビルド。静的原型には開発用 API プロキシがない |
| `npx playwright install chromium`、`npm test` | 静的 UI の回帰テスト。手元に Chromium がある場合は `CHROMIUM_PATH` を指定可能 |
| `cargo test --locked --manifest-path backend/Cargo.toml` | ローカル Run／資料の Rust 回帰テスト |
| `npm run dev:poc` | 独立 PoC の画面。別端末で Rust の PoC サーバーを起動して `#/chat?poc=1` を開く |

Windows PowerShell で、検証用 DB を明示する場合。

```powershell
$env:MIWATASHI_DB_PATH = Join-Path $env:TEMP "miwatashi-dev.sqlite3"
npm run dev
```

### 2.3 ソースを開く順番

| 場所 | 現行の責務 | 次の変更 |
|---|---|---|
| `scripts/dev.mjs`、`frontend/vite.config.ts` | API を起動・待機して Vite を開く | 接続トラブルの切り分け。開発用ポートを流用 |
| `backend/src/main.rs` | ループバックの待受、DB パス、シャットダウン | 実行ワーカーの生成と終了処理 |
| `backend/src/runs/mod.rs`、`store.rs` | HTTP、SSE、Run 保存、マイグレーション | 実行・所見 API、イベント連番付与、状態の整合 |
| `backend/src/runs/sources.rs` | 取り込み、検索、原文の解決 | 実行時の許可済み資料 ID で検索する経路を追加 |
| `frontend/src/features/investigation/local-api.ts` | HTTP 共通関数、Zod のイベント型 | 実行 API と型を追加 |
| `frontend/src/features/investigation/local-runs.tsx`、`local-knowledge.tsx` | Run 詳細・履歴・資料の表示 | 「調査を実行」「停止」「所見」「確認」 |
| `frontend/src/app/main.tsx`、`chat.tsx` | AppShell、ルート、原型 Chat | 実 Run への導線追加。切替は明示する |
| `poc/src/codex.rs`、`knowledge.rs`、`model_fixture.rs` | 独立したプロセス変換、読取 MCP、固定応答 | プロトコル試験に使う。アプリ層を `poc/` に依存させず、必要な処理を `backend/` の境界に移す |

## 3. 現行 API・SQLite・SSE

### 3.1 HTTP 契約

`projectId` と `requestId` は ASCII 英数字と `_`、`-` の 1～100 バイト。Run ID、資料 ID、行番号は正の整数。件名は最大 160 文字、目的／メモは最大 4,000 文字。通常のドメインエラーは `{"error":"日本語の表示文言"}`。Axum が返す JSON 構文・形式・サイズのエラーはこの本体を持たない場合がある。画面側では HTTP 状態と本文の型を確認し、文言がなければ共通エラーを使う。

| HTTP | 入力 | 正常時 | ドメインエラー |
|---|---|---|---|
| GET `/api/health` | なし | 200、`{status,service,version}` | API が起動していない場合は接続不可 |
| GET `/api/runs` | query `projectId` | 200、Run 配列を ID 降順 | 400 |
| POST `/api/runs` | `{projectId,requestId,title,objective}` | 201 作成、同じ内容の再送は 200。Run 本体を返す | 400、409 |
| GET `/api/runs/{id}` | query `projectId` | 200、`{id,projectId,title,objective,createdAt}` | 400、404 |
| POST `/api/runs/{id}/notes` | query `projectId` と `{requestId,text}` | 201 追加、再送は 200。イベント本体を返す | 400、404、409 |
| GET `/api/runs/{id}/events` | query `projectId`、任意 `after`。再接続時は `Last-Event-ID` を優先 | 200、`text/event-stream` | 400、404 |
| GET `/api/local-sources` | query `projectId` | 200、`[{id,name,importedAt}]`、同名は最新の一件 | 400 |
| POST `/api/local-sources` | `{projectId,name,content}` | 新版は 201、最新版と内容が一致すれば 200。同じ資料形式を返す | 400 |
| GET `/api/local-sources/search` | query `projectId,q`。検索語は 1～120 文字 | 200、`{hits:[{source:{id,name,line},text}],truncated}`、最大 40 行 | 400 |
| POST `/api/runs/{id}/evidence` | query `projectId` と `{sourceId,line}` | 201 追加、同一 Run／資料版／行の再送は 200。イベント本体を返す | 400、404 |

一覧と検索は同じプロジェクトのみ。異なるプロジェクトの Run／資料を ID で指定しても 404。現行版のプロジェクトフィルターは個人利用向けのデータ区分。共有時には認証主体からサーバー側で所属・操作権限を確認する。

### 3.2 資料と出典

取り込み対象は UTF-8 の `.txt`、`.md`、`.diff`、`.patch`、`.csv`、`.java`、`.sql`。256 KiB／件、1 行 4,000 文字まで。内容を SQL やプログラムとして実行する機能はない。検索は大文字・小文字を区別しない行単位の部分一致で、行番号は 1 始まり。新しい同名資料を取り込んだ後も、旧資料 ID と引用の原文を保持する。原文は添付リクエストの利用者入力から受け取らず、サーバー側で該当版・行を再取得する。

### 3.3 保存と再接続

| テーブル | 主な物理設計 |
|---|---|
| `runs` | `id` PK。 `project_id`、`request_id`、`title`、`objective`、`created_at`。 `UNIQUE(project_id,request_id)` |
| `run_events` | PK `(run_id,sequence)`。 `kind`、`text`、`request_id`、`occurred_at`、`source_id`、`source_line`。 `UNIQUE(run_id,request_id)` と資料付きイベントの部分一意制約 |
| `local_sources` | `id` PK、`project_id`、`name`、`content`、`imported_at`。 `(project_id,name,id DESC)` のインデックス |

SQLite `user_version=2`。旧版の DB は起動時に `001_runs.sql` と `002_local_sources.sql` の必要な処理を実行し、Run とイベント ID を保持する。WAL、外部キー有効、busy timeout 3 秒。更新は即時書き込みトランザクション内で行い、通常のイベント ID は Run ごとの連番。DB への書き込み確定後に通知する。SSE は DB から連番順に最大 128 件ずつ取得し、15 秒間隔で keepalive。通知チャネルは取得のきっかけに使い、再接続の基準を DB に置く。

```text
id: 3
event: run.event
data: {"sequence":3,"kind":"run.evidence_added","text":"受付番号は必須。","occurredAt":"2026-12-05T08:00:00.000Z","source":{"id":1,"name":"受付ルール.md","line":2}}

```

現行種別は `run.created`、`run.note_added`、`run.evidence_added`。Run 作成時は `text:null`。画面は POST の応答と SSE の両方を受け取れるため、連番をキーに重複を除き、昇順に表示する。プロジェクト変更時には以前のリクエストと購読を解放する。

### 3.4 手元で動かす API 例

下記は新規テスト DB を使ったときの例。実際の応答に合わせて `RUN_ID` と `SOURCE_ID` を設定する。SSE は別端末で実行し、確認後 Ctrl+C で終了する。

```sh
BASE=http://127.0.0.1:4319
curl -sS -X POST "$BASE/api/runs" -H 'Content-Type: application/json' \
  -d '{"projectId":"cis","requestId":"spec-run-1","title":"受付入力の確認","objective":"受付番号の入力要件と業務影響を調査する"}'
curl -sS -X POST "$BASE/api/local-sources" -H 'Content-Type: application/json' \
  -d '{"projectId":"cis","name":"受付ルール.md","content":"# 受付\n受付番号は必須。\n"}'
curl -sSG "$BASE/api/local-sources/search" --data-urlencode projectId=cis --data-urlencode 'q=受付番号'
RUN_ID=1
SOURCE_ID=1
curl -sS -X POST "$BASE/api/runs/$RUN_ID/evidence?projectId=cis" -H 'Content-Type: application/json' \
  -d "{\"sourceId\":$SOURCE_ID,\"line\":2}"
curl -sSN "$BASE/api/runs/$RUN_ID/events?projectId=cis&after=0"
```

## 4. 最初に実装する調査実行

### 4.1 利用の流れ

1. 「ローカル調査」で Run を作成し、目的を入力する。
2. Run 詳細の「実行に使う資料」で範囲を確認する。開始した時点で資料版 ID の集合を固定する。「資料なし」でも Run とメモを使える。
3. 「調査を実行」で同じ Run に実行を作成する。API は処理受付を返し、ブラウザーは既存の SSE で工程の進捗を表示する。
4. 実行アダプターが根拠候補と所見案を返す。サーバーが版・行・関係の出典を照合し、引用と所見案を保存する。
5. 担当者が所見、影響対象、根拠を確認・修正し、「所見を確認済みにする」を実行する。必要に応じて新しい実行を行い、それぞれの結果を比較する。

```mermaid
stateDiagram-v2
    [*] --> queued
    queued --> running
    queued --> cancelled
    running --> cancel_requested
    running --> succeeded
    running --> failed
    cancel_requested --> cancelled
```

### 4.2 ステータスと成立条件

| 状態 | 保存・表示 | 次の扱い |
|---|---|---|
| `queued` | 実行と資料版を DB へ保存済み。「開始待ち」 | ワーカーが一件取得して `running` へ。停止要求は `cancelled` へ |
| `running` | `startedAt` を記録。「調査中」と確認できた工程を表示 | 正常結果で `succeeded`。接続・制限・形式の失敗は `failed`。停止要求で `cancel_requested` |
| `cancel_requested` | 「停止処理中」。停止要求の時刻を記録 | アダプター停止を待つ。既定の待ち時間を過ぎた場合は子プロセス終了を試みて実行を終端にする |
| `succeeded` | 実行完了と `resultKind` を保存 | `findings_proposed` なら所見の確認へ。残りは追加資料・入力を促す |
| `failed` | 分類済みのエラーと `finishedAt` を保存 | 同じ Run に新しい実行を作成できる |
| `cancelled` | 停止を確定。「停止済み」 | 同じ Run に新しい実行を作成できる |

`resultKind` は `findings_proposed`、`source_unavailable`、`no_match`、`insufficient_evidence`。前者は所見案の保存完了を示す。`source_unavailable` は利用できる資料版ゼロ、`no_match` は指定された資料範囲と検索語で該当行ゼロ、`insufficient_evidence` は原文を取得できたが判断条件に足りない状態。検索語、探索範囲、未確認事項を併記する。所見の `impactState` と実行の成否は別フィールド。

停止処理と正常完了が競合するときは、DB の条件付き更新を先に確定した側を優先する。完了保存は `status=running` のときに限る。停止要求が先に確定した場合、後着の完了通知で所見や根拠を保存しない。旧実行の確認済み所見は、新しい実行の作成・失敗・停止で変わらない。

### 4.3 並行性と復旧

- ループバックで動く一つの API プロセスと一つの実行ワーカーで開始する。待ち順は `queued_at,id`。同一 Run の未終端実行は一件。複数 Run は順番に実行する。
- 受付トランザクションは Run と資料集合を確認し、実行、実行資料、開始待ちイベントを一括確定する。HTTP は DB の確定後に 202 を返す。
- ワーカーは起動時と通知後に DB を読む。ワーカーが `queued` を `running` に更新した時点で所有権を取得する。実行中は DB トランザクションを開いたままにしない。
- API 再起動時、`queued` は処理を再開する。旧プロセスの `running` は `failed / engine_interrupted`、`cancel_requested` は `cancelled` としてイベントを保存する。ユーザーの明示操作で新しい実行を開始する方式から始める。
- ブラウザーの離脱や SSE 再接続で実行の状態を変えない。所見と実行一覧は API から再読込できる。進捗に必要なイベントは DB 保存後に通知する。

## 5. 実行 API・データベース詳細

以下は**次段階の契約**。既存のメモ、資料、引用 API と ID を再利用する。

### 5.1 HTTP と入力検査

| HTTP | 入力と応答 | 主な失敗 |
|---|---|---|
| POST `/api/runs/{runId}/executions` | query `projectId`、JSON `{requestId,sourceIds?}`。新規 202、同じ内容の再送は 200。Execution を返す | 400 入力形式、404 Run／資料、409 同一要求 ID の差分／未終端実行、503 実行先を選べない場合 |
| GET `/api/runs/{runId}/executions` | query `projectId`。200、Execution の配列。新しい実行から降順 | 404 |
| GET `/api/runs/{runId}/executions/{executionId}` | query `projectId`。200、Execution と所見配列 | 404 |
| POST `/api/runs/{runId}/executions/{executionId}/cancel` | query `projectId`。202 停止処理中、待ち行列で停止済み・同一終端の再送は 200 | 404、409 完了・失敗済み |
| PATCH `/api/runs/{runId}/findings/{findingId}` | query `projectId`、JSON `{revision,rationale,impactState,target,openQuestions,evidenceSequences}`。200、更新後の所見。修正は `draft` に限る | 404、409 競合／確認済み、422 根拠・項目の条件違反 |
| POST `/api/runs/{runId}/findings/{findingId}/confirm` | query `projectId`、JSON `{revision,requestId}`。200、確認済み所見。同一要求は同じ結果を返す | 404、409 競合、422 確定条件不足 |

共通で Run 所属、実行・所見の Run 所属を確認する。 `sourceIds` 省略時は受付トランザクション時点の最新版。明示された配列は指定版のみを使い、空配列は資料なしの入力として扱う。正の整数を昇順で正規化し、重複は一件にまとめる。初期上限は一実行 32 件。省略と空配列は別の要求として扱い、再送では初回に固定した資料集合と実行を返す。UI から実行コマンド、接続先 URL、サンドボックス設定、システム指示の上書き値は受け取らない。

新規エラーは `{"error":"画面表示用の日本語","code":"execution_active"}` の形で返す。`code` で UI の復旧操作を選ぶ。既存クライアントは `error` を引き続き利用できる。HTTP 503 は受付前に固定構成を解決できない場合。受付後の実行異常は Execution に保存する。

```json
{
  "id": 3,
  "runId": 12,
  "status": "succeeded",
  "mode": "fixture",
  "adapter": "fixture",
  "adapterVersion": "1",
  "sourceIds": [7, 8],
  "resultKind": "findings_proposed",
  "failureCode": null,
  "queuedAt": "2026-12-05T08:00:00.000Z",
  "startedAt": "2026-12-05T08:00:01.000Z",
  "finishedAt": "2026-12-05T08:00:02.000Z"
}
```

`mode` の値は `fixture` または `connected`。Codex プロセスが実動作していても、モデル応答が固定サンプルなら `fixture`。実モデルを利用する経路を計測・確認してから `connected` として表示する。

### 5.2 マイグレーション 003 の定義

新規のマイグレーションを `backend/migrations/003_run_execution.sql` に置く。`Store::initialize` は 0→1→2→3 を順に補完し、適用済みの手順はスキップする。現行の WAL、外部キー、即時トランザクションを維持する。基準版 DB のバックアップはアプリ停止後に行い、移行の試験では基準版で作成したコピーを使う。

| テーブル | カラム・主な制約 |
|---|---|
| `run_executions` | `id INTEGER PK`、`run_id INTEGER FK`、`request_id TEXT`、`request_spec_json TEXT`、`status TEXT CHECK`、`mode TEXT CHECK`、`adapter TEXT`、`adapter_version TEXT`、`result_kind TEXT NULL`、`failure_code TEXT NULL`、`queued_at TEXT`、`started_at TEXT NULL`、`cancel_requested_at TEXT NULL`、`finished_at TEXT NULL`。 `UNIQUE(run_id,request_id)` と `UNIQUE(run_id,id)`。未終端状態に部分一意 `(run_id)` |
| `execution_sources` | `execution_id INTEGER FK`、`source_id INTEGER FK local_sources`、複合 PK `(execution_id,source_id)`。Run と同じ project の資料を受付時に照合 |
| `run_findings` | `id INTEGER PK`、`run_id INTEGER`、`execution_id INTEGER`、`target_json TEXT`、`impact_state TEXT CHECK`、`rationale TEXT`、`open_questions_json TEXT`、`review_state TEXT CHECK`、`revision INTEGER CHECK(revision>0)`、`confirmed_at TEXT NULL`、`confirm_request_id TEXT NULL`。 `FK(run_id,execution_id)` と `UNIQUE(run_id,id)` |
| `finding_evidence` | `run_id`、`finding_id`、`evidence_sequence`。PK `(finding_id,evidence_sequence)`、複合 FK `(run_id,finding_id)` と `(run_id,evidence_sequence)`。参照先が `run.evidence_added` であることを同一トランザクションで検査 |
| `run_events` | 003 で `payload_json TEXT NULL` を追加し、`kind` に節 5.3 の種別を追加。既存の PK、FK、全行、`source_id` と `source_line`、一意制約を引き継ぐ |

索引は `run_executions(status,queued_at,id)` と `run_findings(run_id,execution_id,id)`。SQLite のテーブル再作成は `run_events` を参照する新規テーブルの作成より先に行う。移行時は `PRAGMA foreign_key_check` を試験で確認し、移行エラーはサーバーを起動せずに報告する。Unicode の意味照合や検索規模が必要になった時点で索引や DB を検討する。

### 5.3 イベント設計

既存イベント形式に任意の `payload` を追加する。新規の種別は `text:null`、構造化データは `payload`。既存 3 種の形式は維持する。`run.event` の SSE 名と連番を共用する。

| `kind` | `payload` | 発生点 |
|---|---|---|
| `execution.queued` | `{executionId,mode}` | 受付確定 |
| `execution.started` | `{executionId}` | ワーカーの取得確定 |
| `execution.progress` | `{executionId,stage,message}` | 計画／検索／照合／所見などの工程が変化したとき。本文断片を一件ずつ保存しない |
| `execution.cancel_requested` | `{executionId}` | 実行中の停止要求が確定 |
| `execution.finished` | `{executionId,status,resultKind?,failureCode?}` | 終端状態と結果の保存完了 |
| `finding.proposed` | `{executionId,findingId,revision}` | サーバー側で根拠を検証した後、所見を保存 |
| `finding.updated`、`finding.confirmed` | `{findingId,revision}` | 人の更新・確認が確定 |

正常結果は検証済み引用イベント、所見行・関連行、所見イベント、実行終端イベントの順に一トランザクションで確定する。保存に失敗したときは途中の所見や引用を見せず、取引を巻き戻して終了理由を記録する。1 回のプッシュが欠落しても、再接続や次の通知で DB を再読込する。

### 5.4 所見更新と確認

`target` は `{kind,label,domainId?,processId?,roleIds?,assetRef?}`。 `kind` は `business_process`、`business_rule`、`system_asset` を初期値とする。制御文字・空見出しを拒否する。提案値の上限は、所見 10 件／実行、理由 2,000 文字、未確認事項 10 件・各 400 文字、根拠 20 件／所見。画面と API で一致させる。

| `impactState` | 確認時に満たす条件 |
|---|---|
| `impact` | 変更対象と影響対象を結ぶ理由と一件以上の照合済み根拠 |
| `no_impact` | 判断した範囲と、対象が影響を受けないことを支持する一件以上の根拠 |
| `unknown` | 不足資料、未確認区間、追加確認先などを一件以上記録 |
| `not_examined` | 所見案・作業状態として保存。確認 API は 422 を返す |

確認操作は `revision` の比較と更新、イベント追加を一度に確定する。競合時は最新の所見を取得し、修正差分を目視で再適用する。確認済み所見の改訂履歴が必要な場合は新しい実行・所見を追加する。アーカイブとナレッジ申請は章 9 で扱う。

## 6. 実行アダプターと Codex 接続

### 6.1 モジュールと責務

`backend/src/runs/execution.rs`（状態とワーカー）、`execution_store.rs`（トランザクション）、`findings.rs`（所見 API）、`backend/src/runtime/mod.rs`（契約）、`fixture.rs`（固定応答）、`codex.rs`（外部接続）を最初の配置案とする。API の登録は `runs/mod.rs` に置く。既存のプロジェクト照合と連番取得を共用する。永続化とモデルのワイヤ型は共有しない。

```text
ExecutionAdapter.execute(
    input: ExecutionInput,
    progress: ProgressSink,
    cancellation: CancellationSignal
) -> Result<ExecutionOutput, ExecutionFailure>

ExecutionInput = { runId, executionId, projectId, title, objective,
                   pinnedSourceIds, policy, profileRevision? }
ExecutionOutput = { resultKind, findings[], examinedScopes[], openQuestions[] }
FindingDraft = { target, impactState, rationale, openQuestions[], evidenceRefs[] }
LocalEvidenceRef = { sourceId, line }
```

`ExecutionInput` の Run と資料はサーバーが解決する。アダプターは `LocalEvidenceRef` を提案できる。アプリは資料版と信頼できる読取記録を照合し、原文を再取得する。固定応答アダプターの受入では、合成資料の用意と所定行の読取りを実際に行う。

```mermaid
sequenceDiagram
    participant W as React
    participant A as Rust API
    participant D as SQLite
    participant E as 実行アダプター
    W->>A: Run に実行を作成
    A->>D: Run と資料を照合し実行を確定
    A-->>W: 202 と実行 ID
    A->>E: 資料版を固定して実行
    E-->>A: 進捗と候補
    A->>D: 根拠・所見・終端を確定
    A-->>W: 同じ Run の SSE
    W->>A: 所見を修正して確認
```

### 6.2 固定応答アダプターの受入データ

下記の文書を使用する。業務領域の例は `受付`、工程は `受付内容の入力`、担当は `受付担当`。

```text
# 受付
受付番号は必須。
受付番号が空の場合は、入力者に差し戻す。
```

目的が「受付番号を任意にした場合の影響」で、対象行を実際に読み出せた場合は「受付内容の入力に影響する」の所見案を 1 件返す。理由には必須チェックと差戻しルールを含め、2～3 行目を別々の出典として保存する。後続工程への影響は未確認事項にする。空 DB は `source_unavailable`、対象の文言を含まない資料は `no_match`、入力条件の根拠だけが得られ工程との関係を読めないケースは `insufficient_evidence` とする。UI に「デモ実行」を表示する。

### 6.3 Codex App Server アダプター

最初の統合案は、Rust が同じマシンで固定バージョンの `codex app-server` を子プロセスとして起動し、標準入出力で改行区切りの JSON-RPC を扱う構成。PoC で確認した版のメソッドを使用する。各実行に専用の試験作業ディレクトリと許可された読取 MCP の構成を渡し、実行終了後はプロセスを閉じる。利用者端末の既存設定・認証情報を勝手に流用しない。接続に必要な認証と実モデルの利用権限を開発環境で確認してから有効にする。

1. 設定された実行ファイルで `--version` を確認し、アダプターの対応版と照合する。固定 CLI で `codex app-server generate-json-schema --out <dir>` を実行し、生成型と通知テストの差を確認する。
2. stdin と stdout、stderr を分けて起動する。reader タスクを先に開始し、応答は RPC の ID で対応付ける。通知とサーバーからの要求を応答待ちと並行で処理する。
3. `initialize` → `initialized` → `thread/start` → `turn/start`。Run の目的、許可済み資料、回答の構造、未確認情報の扱いを渡す。取得した thread／turn ID はアダプターに保持する。
4. 当該 turn の確定通知と許可済みツールの出典のみをアプリの結果へ変換する。子プロセスの本文断片をそのまま所見にしない。工程の変更を `execution.progress` に正規化する。ID が一致しない通知は対象 Run に結合しない。
5. `turn/completed` の後に結果本体を検査する。所見の構造不正、上限超過、許可範囲外の出典を検出した場合は `engine_invalid_output`。索引や資料が足りない場合は取得できた出典と問題の内容を記録する。
6. 停止時は active turn を `turn/interrupt` で停止し、通知を待つ。開始中で turn ID がない場合や通知を待てない場合は子プロセスを終了する。停止の結果はプラットフォーム DB に確定する。

| 提案値 | 初期設定 | 実装上の扱い |
|---|---|---|
| 受付上限 | 32 資料、所見 10 件 | API と結果検査で同じ定数を使う |
| 実行予算 | RPC 応答 10 秒、実行 120 秒、停止待ち 5 秒、読取ツール 20 回 | ローカル計測前の初期値。他の時間制限より短い値を優先 |
| IO | RPC 1 行 1 MiB、通知バッファ 128 件 | 超過は失敗扱い。バッファ満杯では終端通知を取りこぼさない |
| 実行許可 | 読取専用。最初は資料検索・引用に必要な MCP のみ | 許可リストをサーバーで検査。ファイル書込、一般コマンド実行、任意接続を有効にしない |
| エラー | `engine_unavailable`、`engine_timeout`、`engine_interrupted`、`engine_invalid_output`、`storage_failed` | 日本語メッセージへ対応。画面には秘密値、スタック、プロンプトを含めない |

サンドボックス初期化に失敗した環境は、固定応答を利用して UI と業務状態を検証する。正常系・停止・障害・再接続とツール制限を、採用 CLI と実行環境の組み合わせで別々に検証する。既存 PoC は正常系のローカル接続の証跡として使用する。

Copilot SDK の利用だけが許可される環境では、選定した SDK の呼び出しを `ExecutionAdapter` に変換する。session の ID、通知、停止をこの契約に正規化し、Run、確認、出典、権限は Miwatashi 側に保持する。SDK 言語・バージョン・資格情報・読み取りツールの制限は採用前の PoC 項目。既存の Codex PoC の結果を Copilot の合否として扱わない。OpenCode はセッションとイベントの設計参照として扱い、現行工程に追加の実行依存は入っていない。

- [Codex App Server 公式仕様](https://learn.chatgpt.com/docs/app-server)
- [GitHub Copilot SDK のイベント仕様](https://docs.github.com/en/copilot/how-tos/copilot-sdk/features/streaming-events)
- [OpenCode API](https://opencode.ai/docs/api)

## 7. 動的調査・業務影響・人の確認

最初の実行ができたら、`ProjectProfile` をもとにモデルが調査計画を作成し、アプリが候補タスクの妥当性を検査する。モデルには質問の分解、候補と理由の提示を担当させる。アプリは権限、資料版、タスク依存、予算、根拠照合、完了条件、担当者の確定を管理する。

### 7.1 主要エンティティと版

| エンティティ | 必須項目と整合性 |
|---|---|
| `ProjectBinding` | `projectId,profileRevision,engineVersionId,knowledgeConnectionId,snapshotPolicy`。新規 Run は確定時の版を保存 |
| `BusinessDomain`／`Process` | `domainId,processId,label,roleIds,inputs,outputs,ruleRefs,assetRefs,profileRevision`。変更対象から業務ルール・担当・前後工程を探索できる |
| `Task` | `id,runId,viewpointId,question,reason,dependsOn,state`。依存は同一 Run に限定し、循環を拒否する |
| `ImpactCandidate` | `id,runId,targetRef,proposedByTask,reason,state,evidenceRefs`。 `targetRef` と Snapshot で重複を統合 |
| `Finding` | 判断、業務影響、対象、根拠、未確認事項、担当者、確認リビジョン。技術資産だけの所見も業務との紐付け状況を保持 |
| `Evidence` | `runId,connectionId,snapshotId,sourceId,kind,locator,excerpt,observedAt`。文書はシートとセル範囲、コードはコミット・ファイル・行、Graph はノード／辺／関係パスを記録 |

`current`／`preview`／`release` はプロジェクト選択時の参照方針。Run では解決済みの不変 Snapshot ID を持つ。大版の先後は明示した親子関係で管理し、業務ラベルの並びで推定しない。既存 Run の設定はプロジェクトや公開ポインター変更後も保持する。後続で API 化する際はプロジェクト、実行設定、接続／Snapshot が相互に整合する複合制約を置く。

### 7.2 計画・探索・完了の順序

| 工程 | 入力 | 出力と判定 |
|---|---|---|
| 入力確認 | 質問、設計差分、対象工程・画面、調査可能な資料と Graph 能力 | 解決した対象、前提、利用可能な機能、資料が足りない条件 |
| 計画作成 | Profile の観点、Change、利用可能能力、残予算 | タスク、各タスクの理由、依存。初回は最大 8 タスクを提案値として使う |
| 探索 | タスク、キーワード、対象 ID、Snapshot | 文書・コード・業務用語・関係パス、出典、検索範囲 |
| 候補の精査 | 候補、直接・間接の根拠、反証、未確認部分 | 業務工程・担当・ルール・技術資産に対する判断案 |
| 完了判定 | 予定観点と実績、根拠の有効性、上限 | 追跡タスク、確認待ち、または資料不足を含む部分結果 |
| 人の確認 | 所見案、根拠、未確認事項 | 修正済み所見、確定版、再調査の依頼 |

CIS の JSP → Action → BLogic → DataFunc → DBAccess → DB は Profile の関係語彙に置く。関連付けの粒度は文書・ファイル。必要に応じてコード本文や SQL 手掛かりを読む。共通部品、反射的に組み立てる SQL、バッチ後続、運用帳票の関連が欠ける場合は、「関連未確認」「追加資料が必要」と記録する。

### 7.3 調査ケース

| ケース | 生成する観点・確認ポイント | 結果を判断する材料 |
|---|---|---|
| 画面 Check の変更 | 入力者、対象項目、必須判定、エラー表示、再入力、下流処理 | 画面仕様・入力規則と Java ファイルの対応。下流の事務工程と担当の根拠 |
| 設計書差分 | 変更箇所、従来挙動、新挙動、参照先、適用版 | 旧・新版の出典、変更の影響を受ける業務・機能。差分外は未確認として扱う |
| 例外条件の質問 | 「停止 2 時間」等を業務条件に分解。再開手順、受付済み／未送信、締め時刻、二重処理、依存先を確認 | 運用手順、再開点、受付・バッチの境界。資料があれば照合し、なければ未確認のまま提示 |
| 業務照会 | 対象工程、役割、入力・出力、要件の出典を確認 | 資料の該当範囲と確認者。調査 Run を作るかは画面操作で決定 |

## 8. Web 画面の接続設計

既存 AppShell、共通コンポーネント、パネル、フォーカス挙動、日本語の操作名を使う。01 を共通の視覚基準、02～06 を該当ページの基準、00 を履歴参考とする。根拠とレビューに必要な表示を優先する。モバイル幅でフォーム、強調表示、横スクロールを確認する。

| 画面 | 次に実装する接続 | 状況と表示 |
|---|---|---|
| ローカル Run 一覧／詳細 `#/local-runs/{id}` | `local-runs.tsx` に実行一覧、資料選択、所見確認。 `local-api.ts` に Zod の判別共用体 | 未接続・起動待ち・実行中・停止処理中・停止・失敗・所見あり。資料なし、無命中、根拠不足を別表示 |
| チャット `#/chat` | 実モードでは「調査として開始」を明示。Run 作成を API に送信し、返却された ID で実 Run 詳細へのリンクを生成 | 一般質問では Run を作らない。リンク表示は取得・確認済みのプロジェクトと Run ID を使う |
| 影響調査 `#/investigations/{id}` | ローカル UI で操作を確かめてから業務画面にサーバーの結果を取り込む。業務、根拠、所見の同一 ID を維持 | 影響あり、影響なし、未確認、未調査。コード、業務担当、工程、ルールを対象にできる |
| ナレッジ探索 `#/explore` | プロジェクトと Snapshot で検索し、対象 Run を明示。資料詳細から同じ Run の根拠に追加 | 資料に到達した方法、出典、差分、対象 Snapshot、能力の有無 |
| ダッシュボード `#/dashboard` | 実 API に移す段階で、プロジェクト別に確認待ち・未確認の業務・根拠不足を集計。対象一覧へドリルダウン | デモと実データを混算しない。集計対象には対象プロジェクト・状態・時点を表示 |
| アプリ共通 | デモと実行モードを表示。更新中は該当操作だけを無効化し、理由を示す | API エラー時は入力を保持。再読込、再試行、権限の確認など必要な操作を提示 |

OpenUI は取得済み・検証済みの Run 参照や出典を表示する層として使う。サーバー更新は定義済みの React 操作と型付き API で行う。OpenUI の生成内容から任意 HTML、実行コマンド、外部 URL の自動実行を許可しない。SSE 接続解除後も実行が継続すること、既存のメモと引用が表示されることを確認する。

### 8.1 Run 詳細の画面項目

| 領域 | 参照フィールド | 操作 |
|---|---|---|
| 上部・調査目的 | Run ID、件名、目的、現在のプロジェクト | 一覧へ戻る、最新表示へ |
| 資料 | 固定前は利用可能な資料版、実行後は `sourceIds` | ファイル取込、原文検索、根拠追加、実行対象選択 |
| 実行 | Execution の状態、実行モード、開始・終了、失敗区分 | 実行開始、停止、新しい実行、過去の実行を選択 |
| 所見・業務 | 対象の種別、業務工程・担当、理由、根拠、未確認事項、リビジョン | 下書き修正、根拠確認、所見を確認 |
| 履歴 | `sequence,kind,occurredAt,text,source?,payload?` | 同じ Run を別画面で開く。追加済みの出典を追跡 |

競合時は、入力中の下書きを保持した上で最新リビジョンを読み直す。失敗通知の受信で既存の確認済み所見を消去しない。画面遷移の直前にプロジェクトが変更された場合は、旧プロジェクトの所見・ヒット・エラーを表示し続けない。

## 9. 後続機能の実装契約

### 9.1 独立ナレッジベースとの接続

ローカル版では `LocalKnowledgeGateway` が SQL の資料版を読む。外部利用が許可された段階で、既存の業務型を使う `McpKnowledgeGateway` を追加する。RAG・Graph・原文の能力が欠ける接続も選べる。操作ごとに capability を検査し、「未接続」「権限なし」「利用可能」「取得失敗」を区別する。

| 読取操作（アプリ内契約名） | 必須入力 | 必須出力 |
|---|---|---|
| `describe` | 登録済み connection ID | 能力と対応する検索・文書形式。接続先の認証状態 |
| `resolveSnapshot` | 対象 project、branch または版 | 不変の Snapshot ID、表示ラベル、接続 ID、照会可能範囲 |
| `search` | Snapshot ID、query、業務／資料フィルター、limit、cursor | 資料 ID、locator、抜粋、次 cursor。空結果とエラーを区別 |
| `neighbors` | Snapshot ID、node ID、関係の種別、最大深さ | 許可範囲のノード・辺、出典、打ち切りフラグ |
| `readEvidence` | Snapshot ID、source ID、locator | 原文の指定範囲、版、検索可能な原本の参照 |
| `compare` | 比較元と比較先の Snapshot、対象の stable ID | 旧・新版の出典、差分、片側の原文を取得できない理由 |

アプリ内の操作名を外部 MCP の確定した Tool 名として扱わない。接続プロファイルで入出力と語彙を変換する。MCP のバージョンと実ツールのスキーマを採用時に固定し、合成データで `initialize`、`tools/list`、`tools/call`、能力欠落、古い Snapshot とアクセス拒否を検証する。プラットフォームには案件・Run・出典を保存し、ナレッジ側の RAG／Graph の構築と版管理は独立サービスが所有する。

### 9.2 エンジン・プロジェクト・プラグイン

| 機能 | 最小の保存対象 | API・状態遷移の方針 | 受入条件 |
|---|---|---|---|
| プロジェクト設定 | project、Profile 版、Knowledge 接続、Snapshot 方針、Engine 公開版 | 設定更新に revision を使う。選択した組み合わせの有効性を API で確認 | 設定変更後の新規 Run は新版、旧 Run は作成時の版 |
| エンジン設計 | engine、draft revision、immutable version、active version、設定ハッシュ | 草案保存→検証→公開。公開処理で検証対象の revision とハッシュを照合 | 草案変更で検証結果が失効。公開済み版だけが project の有効設定に選択可能 |
| プラグイン詳細と許可 | package revision、要求能力、許可範囲、project 別の許可状態 | 詳細確認→プロジェクトで許可→有効化。無効化は次の呼び出しから反映 | 利用時にサーバーが権限を再確認。旧 Run は由来を表示可能 |
| 市場 | package、構成資産と版、申請、審査、分類 | 下書き→申請→審査済み→カタログ。導入は明示操作を別に実行 | 審査前は検索に出ない。要求能力が見える。プロジェクト単位で撤回可能 |

### 9.3 Skill／MCP／Agent の制作

| Studio | 編集・AI 支援 | 検証・試行 | 公開版 |
|---|---|---|---|
| Skill | 説明、対象業務、指示、資料、テスト例、`SKILL.md` 等を新規作成。AI の草案と差分を確認して取り込む | 必須項目、テンプレート変数、参照、テスト入力を検証。実行経路が有効なら固定ケースで試行 | ファイル一式、内容ハッシュ、検証記録。公開済み revision を Agent／Engine に割り当て |
| MCP | サービス説明、Tools と入出力 JSON Schema、コードファイル、許可を編集。自然言語から草案を生成 | スキーマと実装の照合。正式な実行は審査済みコードを隔離し、時間・サイズ・ネットワーク・権限を制限。先に固定入力を使う | 公開済みサービス版、ツールのスキーマと許可。接続先とデプロイ成果物は別の情報として管理 |
| Agent | 目的、開始条件、指示、利用する公開 Skill／MCP 版、完了条件。AI で草案・改善案を作成 | 必須入力・禁止操作の例、根拠あり／なし、停止。採用ランタイムと許可で固定テスト | プロンプト、公開依存版、実行方針を固定。Engine でこの版を選択 |

各 Studio は `edit`、`validate`、`trial`、`publish` を別処理とする。検証と試行の成果には `revision,contentHash,validationMode,testCaseId,result` を持たせる。現行デモのテンプレート生成・シミュレーションはその状態を表示する。AI 生成を実装するときは実行先を一つに定め、完成済みのアダプターの境界を利用する。草案のコードと外部 Tool 応答をデータとして扱い、その場で実行許可や公開ポインターを更新しない。

### 9.4 申請・レビュー・正式ナレッジ

| 操作 | 起点 | DB の更新 |
|---|---|---|
| 調査結果確認 | 同じ Run の所見案 | 確認済みリビジョンと担当者 |
| アーカイブ | 確認済み結果と未確認事項の明示 | Run、版、所見、出典、確認履歴への不変参照 |
| 登録申請 | アーカイブ済みの版から利用者が操作 | `knowledge_submissions` に申請リビジョン、提出者、提案内容・出典、取込先の参照を保存 |
| 審査と反映 | 審査担当が対象リビジョンを確認 | 承認・差戻しを記録。承認された版を別の書込み処理が照合し、外部側の受領 ID／失敗を保存 |

状態は `submitted` → `approved`／`changes_requested` → `applied`（承認時のみ）。`apply_failed` は承認済みの同一リビジョンを再試行できる。外部書込みに送る識別子は `submissionId + revision`。正式反映の確認前に Snapshot や検索結果を更新しない。実行アダプターと読取 Knowledge MCP に正式ナレッジの書込み権限を渡さない。

### 9.5 Evals・設定

- 評価ケースにはタスクの入力、許される資料版、期待する対象、必要な根拠、許容する未確認事項を保持する。同じ Snapshot、Engine、実行先、予算で比較する。
- 第一指標は「有効な出典の割合」「登録済みの期待候補の再現」「根拠のない確定が発生した件数」「未確認の理由の妥当性」。判定集合、分母と未評価数を明記する。
- 設定は表示・実行先設定・プロジェクト設定を別の責務とする。表示設定は個人、公開版や接続先はプロジェクト管理者。秘密値は接続の設定で参照し、画面やエクスポートから除く。

## 10. 実装順序と受入試験

### 10.1 タスクの切り方

| 順序 | 変更対象 | 完了条件 |
|---|---|---|
| 1 | `003_run_execution.sql`、`Store::initialize`、イベントの型 | v2 のデータが残る。新旧イベントの ID を同じ SSE で再送できる |
| 2 | 実行受付・一覧・詳細・停止 API とワーカー | 合成データで受付、取得、停止、重複要求、再起動を確認。未終端実行の一意性を DB で確認 |
| 3 | 固定応答アダプターと出典取得 | 受付時に資料版を固定。後の差替えで以前の実行の原文が変わらない。出典と所見を一括保存 |
| 4 | 所見修正・確認 API、ローカル調査の画面 | 二つのウィンドウで進捗が同期。人の確認まで完了し、資料なし／不足／失敗から次の操作へ進める |
| 5 | Codex または利用可能な実行先を一つ接続 | 版と資格情報を管理。合成資料で正常、停止、切断、出力不正を注入して実測。実モデルの結果は別途記録 |
| 6 | Chat と業務影響の実データ接続、動的計画 | 新規実 Run のリンクと参照 ID が一致。表の 3 種の調査ケースで業務工程まで追跡できる |
| 7 | プロジェクト・Snapshot・エンジン、外部 KB 読取り | 設定変更の履歴と版固定、外部接続の契約・権限・取得不可時の挙動を検証 |
| 8 | Studio・市場・Evals・知識審査 | 制作資産の版、審査、許可、Evals を実データへ移す。正式反映は明示申請と承認の受入後に接続 |

交接時の `DEVELOPMENT_PLAN.md` では、原型が A、技術 PoC が B、調査エンジンが C、工作台と構成が D、制作と評価が E、共有運用が F。上表の 1～4 は B と C の間で、既に使えるローカル調査を一段広げる実装単位。1～4 を始めるための企業データ、外部接続、正式 DB の準備は不要。

### 10.2 実装前に同梱しておく合成データ

| データ | 内容と使い方 |
|---|---|
| `empty` | 取り込みゼロ。Run とメモは作成でき、実行理由は `source_unavailable` |
| `miss` | 文書はあるが「受付番号」が存在しない。 `no_match` |
| `hit-v1` | 節 6.2 の本文。2～3 行で必須・差戻しを照合 |
| `hit-v2` | 同じファイル名で「受付番号は任意。」に変更。旧実行で v1 に、次回実行で v2 に固定 |
| `other-project` | 別 project で同名・同語の資料を取り込む。検索・根拠追加・実行範囲から除外 |
| `engine-failures` | 実行中停止、上限超過、異常終了、構造不正、許可範囲外の出典を発生させる固定アダプター |

### 10.3 受入試験一覧

| ID | 前提・操作 | 期待 |
|---|---|---|
| DB-01 | 旧版で Run・メモ・引用を保存。DB をコピーして版 3 に移行し、再起動 | 型・ID・原文・時刻を維持。 `foreign_key_check` は問題なし。二回目の起動で重複なし |
| RUN-01 | 同じ `requestId`、同じ入力を再送。同じキーで別の資料集合を送る | 受付は一件。同一結果は 200、異なる入力は 409 |
| RUN-02 | 異なる要求を同じ Run に同時送信する | 未終端実行は一件。もう一つは 409 |
| RUN-03 | 別プロジェクトの Run／資料／実行／所見 ID を指定 | 404。他プロジェクトの存在・内容に依存する応答を返さない |
| RUN-04 | `empty`、`miss`、根拠不足、`hit-v1` の順で実行 | ラベルと `resultKind` が一致。判断できるケースだけ所見を提案 |
| RUN-05 | 待ち行列中に停止。実行中に停止。完了処理と停止を競合させる | 一つの終端だけを保存。停止確定後の遅延通知で根拠や所見が増えない |
| RUN-06 | 待ち・実行中・停止処理中に API を再起動 | 待ちは再開、実行中は中断理由、停止処理中は停止確定。同じ実行を自動で再実行しない |
| EVD-01 | 資料 v1 を選択して実行中に v2 を取り込む | 対象版 ID は受付後に変わらない。引用の原文は v1、新しい実行は設定に従って v2 |
| EVD-02 | アダプターが存在しない行・許可されていない資料を参照 | 所見・引用が途中まで保存されない。エラーを確認可能 |
| WEB-01 | 二つのブラウザーで同じ Run。片方を切断→復帰 | 連番から正しく再送。一件を重複表示しない |
| WEB-02 | 一般質問と調査開始をそれぞれ実行。調査リンクで遷移 | 一般質問は Run を作成しない。使用した Run ID の詳細に遷移 |
| REV-01 | 二画面で同じ所見を更新。根拠なしの「影響なし」を確認しようとする | 先勝ちで一件だけ更新。古い revision は 409。必要条件不足は 422 |
| REV-02 | 確認→アーカイブ→申請→差戻し→再申請→承認 | 操作が独立し、承認済みの版だけ反映結果を記録できる |
| ENG-01 | 固定 CLI の正常、停止、タイムアウト、接続断、構造不正を検証 | UI は真の結果と終端を表示。上限・再実行・許可が意図どおり |
| CFG-01 | Engine 新版を公開しプロジェクトに適用。権限を取り消す | 新 Run は新版。旧 Run の版と出典は不変。新たなツール実行は許可に従う |
| EVAL-01 | 三種の標準事例と資料欠落事例を同じ版で再実行 | 根拠、判断、未確認事項を比較できる。計測不能な値は未評価と表示 |

DB-01、RUN-01～06、EVD-01～02、WEB-01、REV-01 を最初のローカル実装の受入に使う。WEB-02、REV-02、CFG-01、EVAL-01 はそれぞれ該当機能を接続した時点の受入。ENG-01 は固定応答の契約テストに加え、採用実行先でも個別に検証する。

### 10.4 合格記録と作業完了

`docs/VERIFICATION_ja.md` に、コマンド、OS、ランタイム版、実行先、データの種類、結果、未実施事項を記録する。手動シナリオは操作したブラウザーと Run ID、確認したイベントを残す。実装の完了条件は、手元でコンパイルでき、既存の Run を開け、対象の受入を再現でき、残件が明確であること。公開デプロイはこの作業単位に含めない。

## 11. 未実装事項・検証記録

| 対象 | 基準版の記録 | 次の判断 |
|---|---|---|
| 静的な日本語 UI、ビルド | 基準版の Playwright 11 ケースとビルドが合格 | 実接続へ移した画面の受入を追加 |
| ローカル Run と資料 | Rust 4 テストが合格。ブラウザーで 3 状態・出典・SSE・再起動を確認 | 実行と確認は章 4～5 を実装後に受入 |
| 資料の API サンプル | 本仕様の作成時、合成テキストと一時 SQLite で、Vite 経由の Run 作成・取込・検索・引用・SSE 再送を再確認 | Windows での受入は未実施 |
| 付録の SQL 案 | 基準版のマイグレーションで作った SQLite v2 に適用。旧イベントの保存、外部キー、同一 Run の未終端実行の一意制約を確認 | Rust サーバーへの組込みと実行 API の受入は未実施 |
| Codex 0.125.0 の技術 PoC | ローカル固定モデルと合成 MCP で正常系を実測 | 実モデルの権限、実行の中断・失敗・回復は未実測 |
| Codex 0.174.0 | 初期化と MCP 検出まで。対象 Linux 環境では thread 作成に失敗 | 採用環境で改めて最小検証。PoC 失敗の原因は既存 PoC 文書に記録済み |
| 外部ナレッジ、Copilot SDK、共有運用 | 未接続。認証、企業データ、正式な公開処理は未実装 | 利用できる実行先・事業データが決まってから実施 |
| AI 制作・配布・承認 | 画面と状態遷移はデモ | モデル利用・隔離試行・署名・実配布・識別可能な権限は後続 |

基準 ZIP の既存資料は、ローカル API と実装の裏付けに `docs/LOCAL_RUNS_ja.md` と `docs/LOCAL_KNOWLEDGE_ja.md`、プロトコル実測に `docs/TECHNICAL_POC_ja.md`、動的調査の詳細に `docs/DYNAMIC_ENGINE_DESIGN_ja.md`、画面の設計に `docs/UI_PROTOTYPE_DESIGN_ja.md`、既存の受入履歴に `docs/VERIFICATION_ja.md` を参照する。版 3 のテーブル名、実行 API、待ち時間と件数の上限は本書で置いた初期設計値とする。

## 付録 A. マイグレーション 003 の SQL 案

下記は基準版 v2 の直後に適用する初期案。呼出側の `Store::initialize` で一つの即時トランザクションを開始し、成功後に `user_version=3` を記録する。現行の既存マイグレーションを編集せず、003 として追加する。 `request_spec_json` の生成、出典種別の照合、状態遷移の判定は Rust 側で行う。

```sql
ALTER TABLE run_events RENAME TO run_events_v2;

CREATE TABLE run_events (
    run_id INTEGER NOT NULL REFERENCES runs(id),
    sequence INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'run.created', 'run.note_added', 'run.evidence_added',
        'execution.queued', 'execution.started', 'execution.progress',
        'execution.cancel_requested', 'execution.finished',
        'finding.proposed', 'finding.updated', 'finding.confirmed'
    )),
    text TEXT,
    request_id TEXT,
    occurred_at TEXT NOT NULL
        DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    source_id INTEGER REFERENCES local_sources(id),
    source_line INTEGER,
    payload_json TEXT,
    PRIMARY KEY(run_id, sequence),
    UNIQUE(run_id, request_id),
    CHECK (
        (kind = 'run.evidence_added' AND text IS NOT NULL
          AND source_id IS NOT NULL AND source_line IS NOT NULL AND source_line > 0)
        OR (kind != 'run.evidence_added' AND source_id IS NULL AND source_line IS NULL)
    ),
    CHECK (
        (kind IN ('run.created', 'run.note_added', 'run.evidence_added') AND payload_json IS NULL)
        OR (kind NOT IN ('run.created', 'run.note_added', 'run.evidence_added')
            AND payload_json IS NOT NULL AND json_valid(payload_json) AND text IS NULL)
    )
);

INSERT INTO run_events(
    run_id, sequence, kind, text, request_id, occurred_at, source_id, source_line
)
SELECT run_id, sequence, kind, text, request_id, occurred_at, source_id, source_line
FROM run_events_v2;

DROP TABLE run_events_v2;
CREATE UNIQUE INDEX run_evidence_location ON run_events(run_id, source_id, source_line)
    WHERE source_id IS NOT NULL;

CREATE TABLE run_executions (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL REFERENCES runs(id),
    request_id TEXT NOT NULL,
    request_spec_json TEXT NOT NULL CHECK (json_valid(request_spec_json)),
    status TEXT NOT NULL CHECK (status IN (
        'queued', 'running', 'cancel_requested', 'succeeded', 'failed', 'cancelled'
    )),
    mode TEXT NOT NULL CHECK (mode IN ('fixture', 'connected')),
    adapter TEXT NOT NULL,
    adapter_version TEXT NOT NULL,
    result_kind TEXT CHECK (result_kind IN (
        'findings_proposed', 'source_unavailable', 'no_match', 'insufficient_evidence'
    )),
    failure_code TEXT,
    queued_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    started_at TEXT,
    cancel_requested_at TEXT,
    finished_at TEXT,
    UNIQUE(run_id, request_id),
    UNIQUE(run_id, id),
    CHECK ((status = 'succeeded') = (result_kind IS NOT NULL)),
    CHECK ((status = 'failed') = (failure_code IS NOT NULL)),
    CHECK ((status IN ('succeeded', 'failed', 'cancelled')) = (finished_at IS NOT NULL))
);

CREATE UNIQUE INDEX one_active_execution ON run_executions(run_id)
    WHERE status IN ('queued', 'running', 'cancel_requested');
CREATE INDEX executions_by_queue ON run_executions(status, queued_at, id);

CREATE TABLE execution_sources (
    execution_id INTEGER NOT NULL REFERENCES run_executions(id),
    source_id INTEGER NOT NULL REFERENCES local_sources(id),
    PRIMARY KEY(execution_id, source_id)
);

CREATE TABLE run_findings (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL,
    execution_id INTEGER NOT NULL,
    target_json TEXT NOT NULL CHECK (json_valid(target_json)),
    impact_state TEXT NOT NULL CHECK (impact_state IN ('impact', 'no_impact', 'unknown', 'not_examined')),
    rationale TEXT NOT NULL,
    open_questions_json TEXT NOT NULL CHECK (json_valid(open_questions_json)),
    review_state TEXT NOT NULL DEFAULT 'draft' CHECK (review_state IN ('draft', 'confirmed')),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    confirmed_at TEXT,
    confirm_request_id TEXT,
    FOREIGN KEY(run_id, execution_id) REFERENCES run_executions(run_id, id),
    UNIQUE(run_id, id),
    CHECK ((review_state = 'confirmed') = (confirmed_at IS NOT NULL)),
    CHECK ((review_state = 'confirmed') = (confirm_request_id IS NOT NULL))
);
CREATE INDEX findings_by_execution ON run_findings(run_id, execution_id, id);

CREATE TABLE finding_evidence (
    run_id INTEGER NOT NULL,
    finding_id INTEGER NOT NULL,
    evidence_sequence INTEGER NOT NULL,
    PRIMARY KEY(finding_id, evidence_sequence),
    FOREIGN KEY(run_id, finding_id) REFERENCES run_findings(run_id, id),
    FOREIGN KEY(run_id, evidence_sequence) REFERENCES run_events(run_id, sequence)
);
```

### 付録 A.1 実行処理の擬似コード

```text
enqueue(run_id, project_id, request):
    BEGIN IMMEDIATE
    run = get_run_with_project(run_id, project_id)
    spec = canonicalize(request.source_ids)
    if existing_request(run_id, request.request_id):
        return same_spec_or_conflict(spec)
    assert_no_active_execution(run_id)
    source_ids = resolve_versions(run.project_id, spec)
    execution = insert_queued_execution(run, spec, resolved_adapter)
    insert_execution_sources(execution.id, source_ids)
    append_event(run.id, "execution.queued", execution.id)
    COMMIT
    signal_worker_and_sse()
    return Accepted(execution)

finalize(run_id, execution_id, output):
    BEGIN IMMEDIATE
    require_authoritative_state(execution_id, "running")
    refs = validate_adapter_output_against_reads(output, execution_id)
    evidence = save_or_reuse_verified_quotes(run_id, refs)
    persist_draft_findings_and_links(run_id, execution_id, output, evidence)
    append_finding_events()
    set_success_with_result_kind(execution_id, output.kind)
    append_event(run_id, "execution.finished", execution_id)
    COMMIT
    signal_sse()
```

既存イベントの存在が確認できる Run に限って連番を採番する。再送応答では新規イベントを発行しない。 `finalize` は有効な出典と状態を確認できた場合のみ結果を確定し、異常時はトランザクションを破棄する。確認 API の競合処理では、同じ確認要求 ID の再送を最初に判定し、その後に revision と確定条件を検査する。
