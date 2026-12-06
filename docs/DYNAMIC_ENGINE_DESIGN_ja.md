# 動的調査エンジン詳細設計

状態 — 次段階の実装仕様案。Web 原型のローカルデータモデルと、技術 PoC のプロトコル検証を踏まえる。

## 1. 責務とデータ境界

Rust/Axum のプラットフォームに最初は調査エンジンをモジュールとして配置する。Codex App Server は推論と汎用ツール選択を担当し、調査エンジンは業務状態、許可、根拠、調査予算と確定条件を管理する。ナレッジ接続は独立サービスの MCP 契約を利用する。Platform PostgreSQL とナレッジ側の RAG／Graph は物理的に別の責務を持つ。

```mermaid
flowchart LR
 W["Web / VS Code"] --> P["Platform / Engine"]
 P <-->|App Server JSON-RPC| C["Codex"]
 C -->|調査 MCP| P
 P -->|Knowledge MCP| K["独立ナレッジ"]
 P --> D["Platform DB"]
```

| モジュール | インターフェースと責務 |
|---|---|
| ContextResolver | 取得済みのユーザーとプロジェクト所属を確認し、選択した KB の接続先と不変 Snapshot、エンジン公開版を解決する。 |
| EngineRegistry | Profile、Strategy、Viewpoint、EvidencePolicy、CompletionPolicy、許可する Skill／MCP／Plugin 版を検証し、構成の内容ハッシュを固定する。 |
| CodexAdapter | thread／turn 発行、通知の正規化、キャンセル／切断時の業務ステータス更新。バージョン別のワイヤ変換を境界に置く。 |
| Investigation MCP | 実行コンテキストから Run を解決し、検索、関係照会、根拠付与、計画／判定の更新を仲介する。 |
| KnowledgeGateway | 接続プロファイルごとに能力と関係語彙を変換。RAG、Graph、原文、差分、Snapshot 解決を個別契約とし、実装交換を可能にする。 |
| RunRepository | 楽観ロック、監査イベント、読み取り用の投影、再開位置。申請とナレッジ反映は別トランザクション。 |

## 2. 固定されるデータ

| データ | 主な項目と制約 |
|---|---|
| ProjectBinding | project_id、kb_connection_id、snapshot_policy、engine_id、profile_rev。論理ブランチを解決して取得した Snapshot を Run に保存。大版の順序は明示的な親子関係で管理し、表示名から推定しない。 |
| EngineVersion | engine_id、version_id、config_hash、stage、profile、strategy、viewpoints、evidence_policy、completion_policy、asset_revision_refs。公開済みはイミュータブル。公開ポインタの移動でロールバックする。 |
| Run | id、project_id、thread_id、subject、input_refs、engine_version_id、snapshot_id、model_ref、asset_revision_refs、state、revision、budget、created_by。 |
| Task | id、run_id、parent_id、viewpoint_id、question、rationale、state、depends_on、revision。親・依存先は同一 Run。循環は拒否。 |
| BusinessDomain / Process | project_id、domain_id、process_id、domain_revision、担当ロール、段階、入力・出力、関係する資料／システム参照。業務判定は、工程、影響を受ける担当、理由、根拠、未確認事項を保持する。 |
| Candidate / Finding | candidate_key は Run・Snapshot・対象の組で一意。Finding は impact_state、rationale、evidence_ids、uncertainty、review_revision を保持。 |
| Evidence | id、run_id、source_id、snapshot_id、source_kind、locator、excerpt_hash、raw_ref、graph_path、observed_at。locator は XLSX のシート範囲、コードのパス・コミット・行、Graph の辺／スナップショット。 |
| Audit / KnowledgeSubmission | actor、mutation_key、before_revision、after_revision、operation、timestamp。申請は archived_run_id と添付根拠の版を固定し、承認・差戻しを別イベントにする。 |

複合外部キーで Run とその根拠が同じ project／Snapshot に所属することを保証する。履歴の根拠を再取得できない場合は保存済み抜粋とハッシュを残し、原文は「取得不可」と表示する。CIS では JSP → Action → BLogic → DataFunc → DBAccess → DB をプロファイルの語彙として扱う。ノードの粒度は文書・ファイル。必要時にメソッド周辺を原文参照し、グラフの粒度は維持する。

## 3. 動的計画と状態

```mermaid
stateDiagram-v2
 [*] --> Created
 Created --> Planning
 Planning --> Running
 Running --> Validating
 Validating --> Running: 補足調査
 Validating --> Review: 根拠を揃える
 Validating --> Partial: 資料不足または上限
 Partial --> Review
 Review --> Running: 人が再調査を依頼
 Review --> Confirmed: 人が確定
 Confirmed --> Archived
 Running --> Failed
 Running --> Cancelled
```

1. 一般質問は会話内で答える。正式調査を選んだ場合、ContextResolver が Run を作成して固定版を返し、会話の artifact 参照をコミットする。初回の依頼が曖昧なら、対象と条件が取れるまで計画の必要事項として記録する。
2. Codex にプロジェクトの専門語彙、現在の質問、既定と臨時の観点、残予算を与える。変更箇所に応じて検索順序・依存先・検証観点を計画し、実行結果に応じて追加または省略を提案する。エンジンは特定の顧客処理や質問を固定フローにしない。
3. 各観点に適用・非適用・未確認と理由を残す。グラフでは方向、辺タイプ、深度、最大件数、ページ継続キーを明示する。巨大経路、資料欠落、タイムアウト、動的 SQL 未解決を結果に記録する。
4. 業務影響は、領域と工程を起点に担当・入力・出力・運用に何が変わるかを追う。資料と実装の関係は業務影響の根拠として追加する。業務資料の未紐付けはナレッジの不足として表示する。候補を発見した時点と影響を確定した時点を分ける。確定・根拠付き影響なしには同一 Snapshot の根拠と理由を必須にする。経路が存在しない場合は、探索の切断や情報不足を確認する。
5. 完了判定が不足を返した場合、残予算内で Codex の追加 turn を明示的に開始できる。予算が尽きたときは部分結果と未確認事項をレビューに送る。タスクや判定の後修正には revision と変更前後を保持する。

通常の画面 Check 変更では、入力条件、関連設計・コード、共通部品の利用先、DB の挙動を確認する。設計書差分では比較元・比較先を固定し、前後の位置を根拠に保持する。「2 時間停電」のような問いでは、与えられた停止条件からオンライン、Batch／Jobnet、外部連携、トランザクションと復旧可否の観点をモデルが提案する。実時刻、再送猶予、重複配送の条件が不足する場合は明示し、人が入力できるようにする。

### 固定した工程・観点の順位付け（実装済み範囲）

- 公開 Engine の `dynamic` が有効で、24 件以下の固定計画に並べ替え対象が複数あるか、追加確認のための工程枠がある場合、同じモデルのテキスト専用 turn を最大 1 回追加する。Agent の工程枠が 1 以下なら行わない。資料本文・引用・MCP の応答は渡さない。
- 初期計画の各候補を一度だけ指定した完全な順序だけを採用し、本調査の入力にその順序を指定する。候補の追加・削除、権限変更、外部検索はしない。不正な応答、実行先の失敗や時間切れでは固定順序に戻す。
- 固定観点で足りない場合、残工程枠から最大 3 件（補足調査枠は別に確保）を、疑問文と必要な資料種別の組として提案できる。通常の問いで追加観点が不要なら空配列とする。停電等の特定語による分岐は行わない。提案は所見、出典、実行コマンドではなく、同じ固定資料に照らすための未確認項目である。候補を渡す本調査もテキスト専用とし、資料の追加取得や外部操作を行わない。
- 順位付けと候補の提案は実行期限の 1/5、最大 10 秒で打ち切り、同じ期限内で本調査を続ける。順序と確認候補、実行後に残った未確認事項をワークスペースと Chat の Run 要約に分けて表示する。

### 固定資料での補足調査（実装済み範囲）

- 公開 Engine の `replan` を有効にし、`steps` が 2 以上の場合は、初回計画に使わない工程枠を 1 件確保する。
- 初回応答が根拠不足で、検証可能な出典と未確認事項が残る場合、同じ固定資料・引用可能行の範囲で Codex に補足 turn を 1 回だけ依頼する。初回と補足は同じ実行期限を共有する。
- 初回出典をすべて保持し、少なくとも 1 件の新規出典を所見で参照する有効な応答のみ採用する。補足の失敗、根拠不足、不正な行番号では初回結果を保持する。停止要求は実行全体に適用する。
- Run の実行単位で開始ステージ `replan` と採否を記録し、SSE の再送で調査ワークスペースと Chat の要約に復元する。既存の所見レビューや確定条件は変更しない。検索対象の追加、外部 MCP 取得、工程グラフ更新はこの実装の対象外。

## 4. API と投影の境界

| プラットフォーム API 案 | 契約 |
|---|---|
| POST /api/projects/{project}/runs | objective、input_ref、resolution_policy、idempotency_key を検査し、不変 context と run_id を返す。 |
| GET /api/runs/{run}、GET /api/runs/{run}/events | 取得時に現在のアクセスを確認。SSE は platform event ID を使い、Last-Event-ID で再送。保持期間外は GET の最新投影から復元。 |
| PATCH /api/runs/{run}/plan または /findings | expected_revision と mutation_key。衝突の 409 応答で最新版と変更可能な差分を返す。 |
| POST /api/runs/{run}/confirm、/archive | それぞれの状態・人の権限・根拠・未確認事項を検査。アーカイブでナレッジ申請を作成しない。 |
| POST /api/knowledge-submissions | ユーザーが明示してアーカイブ版から申請する。担当の審査で承認されたものだけを、外部 KB の更新ワークフローに引き渡す。 |

調査 MCP の提案ツールは get_context、update_plan、search_knowledge、trace_impact、inspect_source、get_evidence、register_finding、check_completion。呼び出しの対象 Run とプロジェクトは署名付き実行コンテキストまたは隔離済みセッションからサーバーが設定する。入力の任意 ID だけでは紐付けない。外部出典もプロンプトとして扱わず、型と長さを検証したデータとして保管する。ツールの書き込み操作は調査下書き内に限定し、公開、アーカイブ、承認、正式ナレッジ反映は人向け API と分離する。

### 再試行と確定の整合性

Run の作成・確定など、書き込みは対象の revision、イベント、冪等キーを同じ DB 取引で処理する。開始要求と Codex 起動の境界には outbox を置く。応答不明の場合に同一 turn を盲目的に再実行せず、thread の状態と外部重複の可否を確認してから再開する。サーバーへ未達のキャンセルは再送可能とする。到達後の競合では実行状態に応じ、既に終了した turn の結果と明示的な次のアクションを返す。

正式ナレッジ反映は申請の承認、KB 側の登録成功、Graph 投影、対象 Snapshot の公開を別状態にする。KB は登録成功の受領票と反映版を返す。申請 ID と内容ハッシュで二重登録を防ぎ、受領票のない承認は「承認済み・反映待ち」と表示する。

## 5. 受入ケースと実装順

| ケース | 必須の観測結果 |
|---|---|
| 画面 Check | JSP／Action／共通チェック間の候補、資料位置、未網羅の利用先を明示。 |
| 設計差分 | 2 版を固定し、変更前後に両方の位置がある。比較対象が足りなければ未確認。 |
| 停電・復旧 | 調査観点の分解、停止条件不足の明示、未完了処理と外部再送判断の根拠。 |
| 差し戻し・再実行 | 確認者がタスクと結論を修正し、旧版を再現できる。公開版変更は新規 Run へ反映。 |
| 権限・障害 | 他プロジェクト根拠を拒否。タイムアウト・中断・突発切断で架空の完了や正式 KB 更新を作らない。 |

先に PoC で App Server／MCP／モデルの経路を確認し、その後 B–C の間で Run・証拠・版管理を永続化する。運用へ進む前に Evals を同一 Snapshot、モデル版、予算で比較する。指標はラベル付け可能なケース集合に限定する。根拠の有効性、候補回収、未確認の妥当性を評価し、手元にない完全集合の精度は表記しない。
