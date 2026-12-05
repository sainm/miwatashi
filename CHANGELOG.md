# Changelog

## 未リリース

### 追加

- Evals は受付時に両版の資料 ID を固定。Agent 単体と資料ありを区別し、結果状態・照合できない引用数と、各版の評価分母を確認できる。

- 正式調査で運用者が固定版を許可した読み取り専用 MCP を明示選択して 1 回照会。応答は未検証ヒントとして扱い、出典や所見に直接登録しない。

- 公開 Agent を Engine の固定調査方針として利用。同一プロジェクトの公開 Skill を指定版で試行・実行し、依存の差替えや未許可の外部実行を拒否する。

- 接続モードの調査で再確認済みの外部引用を明示選択。受付時の固定範囲を照合し、所見に元資料位置と版を残す。

- 外部ナレッジの検索・Graph の引用を調査 Run に追加。接続先で位置と抜粋を再確認し、同一 Run に複数の固定版を混在させない。

- 外部ナレッジの関係探索: 固定版、起点、上流／下流、最大深さを指定。図と出典付きの辺を表示し、部分的な取得失敗では確認済みの辺を保持する。

- 製品のナレッジ探索: プロジェクトに登録した外部接続と固定 Snapshot を選択して MCP 検索。根拠の位置、成功 0 件、取得不可を区別して表示する。

- 調査エンジン: 固定資料で根拠が不足した場合の補足調査を 1 回に制限して実施。初回と補足は同じ時間枠を共有し、補足が失敗した場合は初回結果と引用を保持する。

- 会話 API: thread の作成・一覧、message の作成・一覧、利用者設定の取得・更新
- ナレッジ API: 接続とスナップショットの作成・一覧、Run への外部根拠追加、申請と審査
- Evals API: ケースと版の登録、実行の作成・一覧・詳細
- Run 工程 API: 文脈登録、業務影響候補の作成・一覧・修訂、工程評価の記録、報告の取得
- アーカイブと審査 API: 報告のアーカイブ作成・一覧、申請の作成、プロジェクト別の申請一覧、審査の決定
- 共通 HTTP 補助（`backend/src/support.rs`）と API 統合テスト（`backend/src/api_tests.rs`）
- 製品モードのエンジン設計スタジオ（`frontend/src/features/studio/engine-product.tsx`）: 下書き保存、検証、公開、有効版の切替、エンジン作成、公開版との差分を実 API に接続
- 製品モードの制作資産スタジオ（`frontend/src/features/studio/asset-product.tsx`）: Skill／MCP／Agent の一覧・作成、下書き保存、形式検証、隔離試行の記録、公開版の一覧と差分、AI 草案生成の依頼を実 API に接続。公開は検証合格と隔離試行の成功の両方を要求し、隔離実行先が未接続の間は公開ボタンを無効のままにする
- 製品モードのアーカイブ・申請・審査（`frontend/src/features/management/reviews-product.tsx`）: `#/reviews` で報告のアーカイブ、申請理由付きの申請、承認と差し戻し、状態ごとの絞り込みを実 API に接続。確認済みの所見がない調査はアーカイブできないこと、アーカイブごとに申請は 1 件であること、承認を記録しても正式なナレッジベースへは反映しないことを画面で明示する
- 製品モードのメンバーと業務プロファイル（`frontend/src/features/management/members-product.tsx`、`profiles-product.tsx`）: 管理カテゴリに `#/members` と `#/profiles` を追加し、メンバー一覧と役割の付与、プロファイルの作成、版の公開と一覧、プロジェクト設定への版の反映を実 API に接続。契約に利用者作成の操作がないため存在しない利用者は追加できないこと、版は上書きできず積み上げることを画面で明示する。デモモードではモードゲートを出す
- 製品モードのプラグイン市場と利用許可（`frontend/src/features/management/market-product.tsx`、`grants-product.tsx`、`market-shared.ts`）: カタログ検索（`category` 完全一致と `q` 部分一致）、パッケージ作成、申請、審査の決定、要求能力への同意を強制した許可の付与、状態変更と撤回を実 API に接続。申請一覧の操作が契約にないため、申請中の内容が再読み込みで失われることを画面で明示する
- 制作資産 API（`backend/src/assets`）: Skill／MCP／Agent の一覧・作成・取得・下書き更新、形式検証、試行、版の公開と一覧、自然言語からの草案生成と取得の 11 操作
- 市場 API（`backend/src/market`）: パッケージの一覧・作成、公開申請、審査の決定、承認済み配布版の検索の 5 操作。審査前はカタログに出さず、承認時に構成資産版を固定して配布版を発行する
- 利用許可 API（`backend/src/market`）: プロジェクト単位の許可の一覧・付与・状態変更の 3 操作。付与には配布版が要求する能力への同意が必要で、状態変更の履歴を `plugin_grant_events` に残す
- メンバー API（`backend/src/registry`）: プロジェクトメンバーの一覧と追加の 2 操作。存在しない利用者は自動作成せず 404 を返す
- プロファイル API（`backend/src/registry`）: プロファイルの一覧と作成の 2 操作。`key` はプロジェクト内で一意
- プロファイル版 API（`backend/src/registry`）: 版の一覧と公開の 2 操作。版番号を採番して不変の内容と `contentHash` を保存し、設定の `profileVersionId` から参照できる。契約 84 操作のすべてに実 API がある

### 修正

- `updateProjectSettings` が `engineReleaseId` を常に送信していたため、未指定のときにエンジンの公開版を解除していた。渡された項目だけを送るようにし、`profileVersionId` と `knowledgeConnectionId` も指定できるようにする
- 停止要求と完成が競合した実行が `cancel_requested` のまま残らないよう、破棄した結果を終端させ、Worker のポーリング冒頭で放置された停止要求を `cancelled` に確定する
- 出典の検証を「実際にモデルへ渡した資料版と行範囲」に限定（`ExaminedScope`）。Prompt の予算で切れた行は保存しない
- 実行作成の冪等判定を `sourceIds` のみに変更し、公開 Engine 版を切り替えた後の同一 requestId 再送で `request_conflict` を返さない
- `docs/openapi.yaml` の未クォート `event: run.event` を修正し、README の起動前提を PostgreSQL 必須に更新
- エンジン設計スタジオで公開成功の通知が直後の再読み込みで消える不具合を修正（通知の破棄をプロジェクト／エンジンの切替時のみに限定）

## 0.1.0 - 2026-12-05

### 追加

- フロントエンド原型（React 19.2 / TypeScript 5.9 / Vite 7.3 / OpenUI）: ダッシュボード、AI 調査チャット、影響調査、ナレッジ探索、エンジン設計、Skill／MCP／Agent Studio、プラグイン市場、Evals、設定
- Rust/Axum アプリケーション API: `GET /api/health`
- 技術 PoC: Codex App Server 接続、MCP サーバー、固定モデル応答
- 開発起動（`npm run dev`）、npm workspace 構成、Playwright 受入テスト
- 設計・検証・仕様ドキュメント（`docs/`）
