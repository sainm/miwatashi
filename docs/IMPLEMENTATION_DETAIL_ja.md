# Miwatashi 詳細実装仕様

2026-12-05　全15領域の前後端を実装するための基準。P01～P14 は原型の全主画面、L01 はローカル調査。既存の実装内容は [現行 API](MIWATASHI_DEVELOPMENT_SPEC_ja.md#3-現行-apipostgresqlsse) と [検証記録](VERIFICATION_ja.md) を参照。ここに記載する新規処理・画面接続・DB は開発契約で、動作済みの機能を表すものではない。

| 実装用資料 | 使い方 |
|---|---|
| [OpenAPI 3.1](openapi.yaml) | endpoint、ID、必須項目、入出力、エラー、認証、現行／設計の区別。製品 API の契約と型生成の入力 |
| [003 調査実行](sql/003_run_execution.sql) | 現行イベントを移行。実行、所見、根拠の参照を追加 |
| [004 プロジェクト・版・制作](sql/004_projects_registry.sql) | プロジェクト権限、設定、Engine、Skill／MCP／Agent の草案・試行・公開を保存 |
| [005 会話・業務・市場・評価](sql/005_workflows.sql) | Run コンテキスト、候補・業務工程、会話、審査、市場・許可、評価を保存 |
| [契約と SQL の再現テスト](verify_contracts.py) | 契約の型・参照と、空 DB／v2 DB からの移行・制約をローカルで再現 |
| [実装と受入の全体仕様](PRODUCT_IMPLEMENTATION_AND_ACCEPTANCE_ja.md) | 各画面の完成条件と、実ランタイム・既存 KB が必要な受入条件 |

## 1. 実装共通契約

### 1.1 Rust 側の境界

```mermaid
flowchart TD
    UI["React / OpenUI"] -->|HTTP・SSE| H["Axum Handler"]
    H --> U["Use Case"]
    U --> D["PostgreSQL Repository"]
    U --> R["Runtime・隔離実行・Knowledge MCP"]
    R --> U
```

| 実装場所 | 責務とその最初の呼出元 |
|---|---|
| `backend/src/runs/` | 現行 HTTP・SSE を再利用。Run の受付、実行タスク、影響候補、所見と人の確認、出典、報告を実装 |
| `backend/src/projects/` | project、主体、権限、業務 Profile、接続設定を解決。Dashboard の照会に権限文脈を渡す |
| `backend/src/runtime/` | 実行先ごとのセッション、進捗、停止、制限、失敗を共通型へ変換。アプリが決めた権限と版を渡す |
| `backend/src/registry/` | Engine と制作資産の草案、検証、公開・参照。コンテンツの正規化と版固定 |
| `backend/src/conversations/` | 会話の保存、通常回答と調査受付、メッセージと Run の一括保存 |
| `backend/src/market/`、`reviews/`、`evals/` | 出品／許可、調査申請／審査、評価ケース実行を別ユースケースで実装 |
| `backend/src/knowledge/` | 既存 KB の read-only capability と外部出典の取得。接続未提供の環境では未構成を返す |
| `frontend/src/features/` | 既存 AppShell と画面を使う。typed client で取得・更新し、project と version の変化時に表示対象を絞る |

### 1.2 権限・応答・再送

| 操作 | 必要な権限 |
|---|---|
| 閲覧、検索、版と履歴の取得 | project の `reader` または対象操作を含む役割 |
| Run、メッセージ、作業編集、人の確認、アーカイブ・申請 | `investigator`。所属 Run と参照先の版を照合 |
| Engine、Skill／MCP／Agent の草案と検証・試行・公開 | `author`。Engine 稼働版・project 既定の変更は `admin` |
| 調査・市場審査 | 対象 project の `reviewer`。審査対象の revision を固定 |
| 導入許可・撤回、project、接続設定 | `admin`。実 Tool 使用時にも許可を検査 |

個人ローカル開発では一人に複数の役割を割り当てられる。共有環境ではセッションの主体を使い、クライアントが送った project ID だけで権限を決定しない。他 project の対象は存在が推測できない応答にする。cookie セッションを使用する環境では状態変更の Origin 等を検査し、開発用の認証なし API をそのまま公開しない。実行用の資格情報・Tool 設定はサーバーが解決する。

`requestId` を持つ書込みでは、主体・project または対象リソース・操作名・要求 ID をキーとして正規化した要求のハッシュを比較する。既存の同一要求は作成済み ID の結果に合流し、異なる内容は 409。書込み成功と要求控えは同じトランザクション。更新では `WHERE revision = input.revision` を使い、実際に更新した件数を確認する。ページングは最新順 `(updated_at,id)` または連番の安定キー。

| API 状態 | 代表コード | フロントの行動 |
|---|---|---|
| 400／413 | `invalid_input`／`payload_limit` | 入力を保持して該当欄を修正 |
| 401／403 | `session_required`／`permission_denied` | 認証・許可の状態を表示。実行や審査を再送しない |
| 404 | `not_found` | 照会対象を閉じて一覧へ戻る |
| 409 | `revision_conflict`、`request_conflict`、`execution_active` | 最新値／既存実行を再取得。自分の入力を書き戻す前に差分確認 |
| 422 | `invalid_transition`、`evidence_required`、`stale_validation` | 条件または型の不一致を表示し、検証／試行をやり直す |
| 502／503 | `external_call_failed`／`runtime_unconfigured`、`knowledge_unconfigured` | 該当機能だけ失敗表示。未接続と検索ゼロを区別 |
| 202 | 受付済み | 同じ ID の詳細またはイベントから終端を表示。成功扱いする前に状態確認 |

### 1.3 保存とマイグレーション

1. 現行の `backend/migrations/001_runs.sql`、`002_local_sources.sql` の直後に、003～005 を番号順に適用する。`sqlx::migrate!` が各マイグレーションをトランザクションで適用し、`_sqlx_migrations` に記録する。適用済みのバージョンは実行を省略する。テストと本データは `MIWATASHI_TEST_DATABASE_URL` と `MIWATASHI_DATABASE_URL` で分ける。
2. 既存 Run、履歴、資料と引用を維持する。legacy Run には `run_product_state` がない場合がある。閲覧時は従来レコードを読む。製品実行の最初の受付で、project が登録済みで権限と構成が解決できる場合だけ文脈を一度登録する。
3. 新製品 Run で project と実行設定の版を固定し、受付時にその版を解決する。DB 取得と更新に同一 project 条件を使う。外部アクセス中は書込み transaction を閉じる。動的な業務型は JSON で保存し、API の型に加えて Rust で長さ・要素数・依存・所有関係を検査する。
4. 不変の公開版・Archive・出典は使用済みの参照を削除せず、選択可能なポインターの切替・権限失効を用いる。ハッシュの正規化は UTF-8 JSON、キー順序を安定化し、リストの並びは保持する。revision、検証結果、公開時ハッシュをトランザクション内で照合する。

## 2. 調査・会話・根拠

### P01 Dashboard

- **画面入力**　AppShell の project。 `getDashboard` に project を渡し、発行時点 `asOf`、Profile 版、領域別集計と最近の Run を一度に取得する。
- **集計**　archived を進行中から除外。未確認件数は open Run の `unknown`／`not_examined` を工程判定単位で数える。根拠不足は現在の Profile と利用可能な根拠索引の照合結果。KB に接続できない場合は `knowledgeCoverage=unconfigured|unavailable`、`unlinkedProcesses=null` として表示する。未審査は `knowledge_submissions.state='submitted'`。
- **遷移と検査**　領域行から業務影響へ、最近の Run から同じ Run を開く。project 切替で古い集計を破棄。1 件の所見確定またはアーカイブで再取得し、件数・一覧の条件が一致することを検査する。

### P02 Chat

1. `createThread` で会話を作成。 `postMessage` に `mode=answer` または `mode=investigate` と `requestId` を送る。
2. answer は user message と pending assistant message を同じ transaction 内に保存する。commit 後に実ランタイムを呼び、完了時に assistant を更新する。外部呼出はセッションに紐付け、リロードは `getThread` から復元する。プロセス再起動時の pending は前回処理中断として表示し、重複推論を自動発生させない。
3. investigate は user message、Run、初期イベント、関連 assistant message を一括保存する。Run の開始は実行 API で受ける。リンクは返却された整数 Run ID。OpenUI は定義済みの表示部品と同じ Run ID を使う。会話や生成物から任意の URL や実行処理を起動しない。
4. 通常応答で Run 件数が変化しないこと、同一送信の再送でメッセージ・Run が増えないこと、別 project の thread から Run を参照できないことを検査する。

### P03／L01 調査・業務影響・ローカル調査

| 操作 | 実装責務 |
|---|---|
| 作成と開く | `createRun` → `getRun`／`getWorkspace`。最初は件名と目的だけ。業務領域や証拠は任意 |
| 開始 | `createExecution`。Run の公開構成スナップショット、project 権限、実行先設定を照合。503 は未構成 |
| 計画 | Rust でモデル出力をタスク型に検証。最大タスク数、重複 ID、依存の閉包・循環なしを確認し、受付済み実行に保存 |
| 実行 | 未実施の依存を先行させる。Tool の読み取り許可と予算を呼出直前に検査。計画・経過・停止・終端を SSE へ配信 |
| 候補・工程評価 | `patchCandidate`／`setProcessAssessment`。対象を業務工程・ルール・技術資産に分類。同一 Run の出典連番と入力版を検査 |
| 所見 | `patchFinding`／`confirmFinding`。impact/no_impact は根拠あり、unknown は確認事項を必要とする。draft のみ修正可能 |
| 出力・アーカイブ | `getRunReport`／`archiveRun`。入力 revision、確定所見、未確認事項、取得した出典、版を固定。アーカイブで起票／正式反映を実行しない |

**Worker 手順**　`queued→running(cas)` → Runtime に版・問い・予算を渡す → 計画保存 → タスクごとに進捗／出典候補を保存 → 所見と終端を DB transaction で確定。停止要求は `queued→cancelled`、または `running→cancel_requested` を確定してから Runtime 停止。停止が先に確定していれば遅い正常結果を破棄する。起動時の `running` からは中断した実行として失敗終端を保存し、Run に既にある確認を維持する。試験用スタブは本番の接続失敗に対する代替応答として使わない。

**結果規則**　文書・ファイル、業務工程、担当ロール、設計／業務ルールを個別に扱う。業務と技術の対応が取得できなければ、その関係は未確認として保存。質問「停電後の復旧」なら、停止時刻、未受領・未完了処理、締切、再開手順を計画で点検する。特定の業務影響や復旧結果を作らない。実 Run が進捗を持つ場合は `plan_ready` で詳細データを再読込し、SSE と保存結果を同じ ID・版で揃える。

### P04 ナレッジ探索・出典確認

1. `getKnowledgeCapabilities` で機能を区別する。サーバーが project に保管した接続参照を解決する。画面から任意の endpoint を渡さない。
2. `searchKnowledge` は検索語、任意 Snapshot、limit/cursor。引き続く `readKnowledgeSource`／`findKnowledgeRelations` にその Snapshot を用いる。 `compareKnowledge` は明示した二つの資料参照。外部サービスが比較を提供しない場合は能力なしを表示する。
3. `attachExternalEvidence` は元の project、接続、Run の Snapshot と資料 locator を検査する。外部から許可された抜粋とハッシュを取得してから一括保存。既存 local 引用は `attachLocalEvidence` に残す。外部抜粋の参照は同じ Run で重複させない。
4. 既存 KB に接続できない場合は 未構成／権限なし／一時失敗 を出す。到達して空の応答を得た場合だけ検索 0 件。公開・審査・アーカイブに既存 KB への書込処理を付けない。

## 3. 構成・制作・評価

### P05 Engine Studio

1. `createEngine`／`getEngineDraft`／`patchEngineDraft` で草案を編集。フォームは objective、strategy、観点、根拠・完了条件、予算、公開済み資産版 ID。保存成功のレスポンスから revision を反映し、変更後は以前の validation を UI で無効化する。
2. `validateEngineDraft` は対象 revision の正規内容、依存版の存在と利用可否、予算、必須条件を検査する。検証結果は (engine,revision,hash) に結び付ける。
3. `releaseEngine` は同じ revision・hash の成功 validation と現在の依存を再照合し、連番の公開版と依存 ID を保存。 `activateEngineRelease` は Engine の参照ポインター。project が特定の版を固定する場合は project の PATCH を行う。
4. API 成功のレスポンスから版履歴を再取得する。実行時に指定した旧版のスナップショットを保持し、新しい Run で新版の観点・予算を実際に使うことが受入条件。

公開資産が同一 project の制作物なら `assetVersionIds` と `engine_release_assets` を使う。市場経由なら `marketAssets` の `grantId`、`marketReleaseId`、`assetVersionId` を受け取り、`engine_release_market_assets` へ保存する。公開時に収録版と enabled の許可、呼出時に同じ grant の最新状態を検査する。撤回後も参照版は履歴に残る。

### P06 Skill／P07 MCP／P08 Agent Studio

共通で `createAsset` → `patchAssetDraft`。AI 補助は `createAssetSuggestion` の 202 → `getAssetSuggestion` の終端 → 変更候補を差分表示 → 利用者が承認して再 PATCH。草案の基準 revision が変わった場合は候補をそのまま適用しない。 `validateAssetDraft` と `createAssetTrial` は保存された同じ hash を使い、`releaseAsset` が両方の成功を再検査する。

| Studio | 検証、試行、公開時の差分 |
|---|---|
| Skill | `SKILL.md` と参照ファイルの必須項目・パスを検査。採用ランタイムでケースを試行し、結果と版を固定。生成された指示をそのまま権限設定に使わない |
| MCP | Tool の名称・重複、説明、入出力 JSON Schema、許可されたビルド種別を検査。隔離 worker 内で依存・実装をビルド、固定の安全なケースで tool call。ホストの資格情報や作業領域をワーカーへ渡さない |
| Agent | 目的、指示、上限、モデル、公開 Skill／MCP 依存版、権限を検査。本物のランタイムで固定ケースを試行。既存版を使い、他 project の非公開版を参照しない |

**Studio 失敗条件**　生成・検証・試行の失敗をそれぞれ保存し、次のクリックで暗黙に成功へ変えない。未許可のネットワーク、CPU／時間・出力上限、入出力不正、実行先障害は分類して表示。使用者が試行を認めた対象と対象 revision を追えるようにする。公開後の実行では配備と呼出先 ID をサーバーで解決し、一般向け公開は行わない。

#### 公開 Agent の正式調査への組み込み

- 接続モードでは、Engine が固定した **1 件の公開 Agent** を、既存の調査モデルの方針として適用する。別の Agent プロセスを生成しない。Agent の公開 Skill 依存版を同じ入力に添え、草案や最新版に置き換えない。
- Agent の Studio モデル試行は同じプロジェクトの公開 Skill だけを指定版で解決する。公開時に依存版 ID が検証結果と完全一致する必要がある。実行時も公開内容と依存表を照合する。市場 Agent の非公開依存は暗黙で取得しない。市場の各依存は Engine に明示的に追加された有効な許可が必要。
- `codex` は運用者が指定した既定のモデル参照。別のモデル名は運用設定に一致する場合だけ許可する。Agent の上限は Engine 側の補足調査条件を緩和しない。
- Agent の方針と依存 Skill は非証拠。現在はテキスト専用の接続とし、シェル・接続済みアプリ・MCP の自動利用を無効化する。起動時に有効な MCP が残っている場合や、想定外のツール通知が発生した場合は所見を保存しない。汎用 MCP のモデルへの直接公開と外部 Agent への委譲は行わない。正式調査の固定読取は次節の独立した経路を使用する。
- ローカル検証: `MIWATASHI_EXECUTION_ADAPTER=codex`、`MIWATASHI_CODEX_BIN=<絶対パス>/backend/tests/fixtures/external-citations-app-server.py` とした製品モードで `node scripts/verify-agent-profile.mjs`。実企業サービスや実モデルを呼び出さない。

#### 正式調査で許可された固定版 MCP を 1 回読む

1. プロジェクトの Engine／Agent に公開版の MCP を固定する（現在は 1 件まで）。Tool を `readOnly: true` とし、入出力に `additionalProperties: false` のフラットな object を指定する。使用できる項目型は string／integer／number／boolean。実行時に Studio のコード、起動宣言、接続 URL は使わない。
2. 運用者は `MIWATASHI_RUN_MCP_BINDINGS` に `projectId`、`assetReleaseId`、`tool`、絶対パスの `command`、`readOnly: true` を登録する。引数 `args` は固定。 `sendObjective: true` の場合だけ `{"objective":"調査の問い"}` を送る。既定入力は `{}`。運用者が管理するプロセスの権限・ネットワーク・接続先は別に制限する。宣言フラグは不明なプログラムを安全にしない。
3. 調査担当者が「読み取り専用 MCP を照会」を明示選択（既定 OFF）。Run の資料・外部引用・資格情報を MCP に渡さない。市場の利用許可を実行直前に再検査する。呼び出しは stdio で 1 回、5 秒以内。エラー、未許可、未設定、閉じたスキーマに違反した応答では所見を保存しない。
4. 成功した応答は 8 KB 以下の未検証ヒントとしてモデルに渡す。ツール指示や根拠にはならず、引用 ID は発行しない。履歴には Tool 名と版・結果だけを記録する。この経路で Evals に本番接続を渡さない。Agent Studio の MCP 付きモデル試行、汎用ツール実行、企業環境での隔離検証は別の残件。
5. 検証は**使い捨てのループバック DB のみ**で、`cargo test --manifest-path backend/Cargo.toml seed_readonly_mcp_browser_fixture -- --ignored` で合成公開版（77101）を生成する。環境設定は `projectId=cis, assetReleaseId=77101, tool=check_metadata, readOnly=true, sendObjective=true` と、`command` に `backend/tests/fixtures/run-readonly-mcp.py` の絶対パスを指定する。接続先モデルには `external-citations-app-server.py` を利用し、製品モードで `node scripts/verify-run-readonly-mcp.mjs` を実行する。

### P09 Evals

- `publishEvalCase` は同じ case ID に新しい不変 version を保存。入力目的と判定条件を含める。 `createEvalRun` で baseline、comparison、runtimeProfile、ケース版の集合、資料条件と資料版 ID を受付トランザクションで固定。
- Worker は case×side の結果を一件ずつ貯める。正常結果の評価条件不一致は `failed`、Runtime／Tool の失敗は `error`、実行できなかったケースは `not_evaluated`。成功率は評価可能ケースの分母を併記する。
- ケースの出典条件は同じ Snapshot の同じ範囲。時間、engine/version、model/ref、判定理由を保存し、`getEvalRun` から再読込。差し替えたケースや Engine の新版を過去の比較に適用しない。

- `agent_only` はプロジェクトに資料があっても入力しない。「資料がないときに判断を保留する」などの挙動を判定できる。`local_sources` は明示 ID、または受付時点に各資料名の最新版を固定する。旧 Run は資料未固定と表示し、当時の入力を推測しない。接続モデルでの評価もテキスト専用で、外部ツールを起動しない。
- 同じ資料版 ID を指定すると、後から同名資料を取り込んでも同じ版集合で再評価できる。出典の照合数は構造的な参照の確認で、主張の正しさや実資料の網羅率を示さない。実企業 KB は今回の評価対象外。

`expected` は `requiredTaskKinds`、`requiredTargetRefs`、`minVerifiedEvidence`、`allowedImpactStates`、`expectedResultKind`、`maxUnverifiedEvidence` を受け付ける。指定された条件を AND で評価し、Task kind は計画、Target ref は候補、出典数は照合済みの参照、Impact state は保存済みの所見から評価する。指定ゼロ件はケース公開時に 422。評価可能で不一致なら `failed`、実行先障害は `error`、評価条件に必要な資料接続がなければ `not_evaluated`。

## 4. プロジェクト・市場・レビュー・設定

### P10 プロジェクトと P14 設定

- project を `createProject` で作り、業務 Profile の版を `createProfileVersion` で公開し、`patchProject` で有効 Engine／Profile／任意 KB を割り当てる。業務工程キーと所属領域を検査して profile の版内で一意にする。
- `patchPreferences` は利用者に属する密度、言語、表示名。 `patchExecutionSettings` は admin の project 設定。実行先と KB の ID はサーバー側の設定済参照のみ受け取る。接続テストは読み取りに限り、設定や Run を書き換えない。
- project の revision 変更と、実行設定の revision を別に扱う。設定が保存できても実接続テストが成功するとは限らない。表示で `unconfigured`／`forbidden`／`unavailable` を区別する。

### P11 プラグインと P12 市場

1. `createMarketDraft`／`patchMarketDraft` でパッケージ名、カテゴリ、semver、収録する公開版、必要権限を編集する。 `submitMarketDraft` は revision を固定し、公開候補に登録する。提出時に依存する Tool・Skill・Agent の版も確認する。
2. `decideMarketSubmission` は reviewer が対象 revision にコメントと判断を記録。approve の transaction で公開版と収録版を作る。return は公開レコードを作らない。 `listMarket` は公開レコードのみ参照し、grant は利用 project 側の設定を別取得。
3. `createPluginGrant` は対象公開版と権限同意を照合。 `patchPluginGrant` で enabled→disabled／revoked、disabled→enabled／revoked。revoked は終端。再導入は新しい許可操作で作る。必要能力との差分や不足は 422。
4. 公開パッケージ内の収録版 ID と grant の版を実行記録に保存。Tool 呼出の直前で中止・撤回を検査する。失効後は次の呼出が通らず、過去の履歴と証拠は開けることを確認する。

### P13 申請とレビュー

`archiveRun` → 個別の `submitRunReview` → `decideRunReview`。申請は archive ID と理由、審査は対象 revision と記録コメントを必須とする。同じ archive に進行中／承認済み申請を複製しない。差戻後の再申請は新しい requestId 。既存 KB に反映する契約と許可が別途ない場合、承認は「Miwatashi 内で承認済み」を表す。正式な外部反映とは別状態にする。

## 5. 実装する順序と通しの確認

| PR | 最小の実装差分 | 終了判定 |
|---|---|---|
| 1 | OpenAPI の client/server 型、003～005 の migration 登録、個人用 project 主体、API errors | v2 を開き旧 Run が表示。追加 DB が外部キー有効。型とテストが一致 |
| 2 | 公開 Engine 版編成、Run 文脈、実 Runtime 一つ、計画・進捗・所見の実 API、L01 ＋ P03 | 資料なしの質問で実行・停止。公開版を変更して新 Run の計画が変わり、旧 Run は固定版 |
| 3 | Chat、業務工程と Dashboard、報告・アーカイブ、Settings | 同じ Run ID を横断し、他 project の ID を拒否。既存文書なしでも起票可能 |
| 4 | Studio の草案・検証・実試行・公開、Engine 参照、Evals | 実 Tool／Agent を試行。編集後の stale validation を拒否。同じ版で Evals の実測を再確認 |
| 5 | 市場と許可、申請・審査、既存 KB アダプター、全体回帰 | 同意なしで実行不可、撤回後の新規呼出を拒否。既存 KB へ到達できる環境で読取りと出典の照合 |

実装・受入の順序を分ける。既存 KB の接続は P04 の実データ受入に必要。未提供時は「外部受入待ち」パスで動作確認し、製品全機能の実装完了・全受入完了はそれぞれ記録する。採用 Runtime の実接続・停止・権限、隔離 worker の実試行は別環境で確認する。PoC の固定応答、HTTP 契約検証、SQL 実測で製品の実行結果を代替しない。

### 契約とマイグレーションの再確認

プロジェクトルートの開発用 Python 環境で実行する。`psql` 以外は標準ライブラリだけで動き、PyYAML があれば OpenAPI の解析に使用する。

```sh
python docs/verify_contracts.py
```

`docs/openapi.yaml`、`docs/sql/003_run_execution.sql`、`docs/sql/004_projects_registry.sql`、`docs/sql/005_workflows.sql`、`docs/verify_contracts.py` は同梱済みで、空 DB と 001/002 適用済み DB の両方での 005 までの適用、既存イベント、project 間 FK、同一 Run の並行実行制約、Engine 版固定、アーカイブと申請の分離、市場配布版・利用許可の参照を PostgreSQL 18.4 で実測した。結果は [検証記録](VERIFICATION_ja.md) に記載する。実ランタイムと隔離ワーカーの受入は製品側の実装後に行う。

### 仕様参照

- [OpenAPI Specification 3.1.0](https://spec.openapis.org/oas/v3.1.0.html)
- [PostgreSQL 18 Documentation](https://www.postgresql.org/docs/18/)
