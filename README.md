# Miwatashi（ミワタシ）

業務影響調査・ナレッジ探索の Web アプリケーションです。利用者はブラウザーから操作し、Rust API と Codex App Server はサーバー側で動作します。端末へのネイティブアプリの導入や、別の PG／UT Agent の実装は本工程の対象外です。

## 開発を始める

Node.js 22.12 以降、npm、Rust 1.90.0（rustup）、PostgreSQL 18 を用意して、このディレクトリで実行します。バックエンドは起動時に PostgreSQL へ接続し、マイグレーション（`backend/migrations/`）を適用してから待受を開始します。接続先は環境変数 `MIWATASHI_DATABASE_URL` で指定し、未指定は `postgres://sainm@127.0.0.1:5432/miwatashi` です。テストは `MIWATASHI_TEST_DATABASE_URL` の指定が必要です。

```sh
npm ci
npm run dev
```

起動先は `http://127.0.0.1:4319`、API 確認先は `http://127.0.0.1:4319/api/health` です。初回は Cargo のビルドを待ちます。終了は Ctrl+C です。フロントエンドから同一オリジンの `/api/health` を呼び、接続結果をトップバーに表示します。データベースに接続できない場合は API が起動せず、フロントエンドのトップバーは「API 未接続」になります。

## 工程構成

```text
miwatashi/
├── frontend/
│   ├── src/
│   │   ├── app/           起動・ナビゲーション・画面全体の状態
│   │   ├── features/      チャット、調査、探索、Studio、管理・Evals
│   │   ├── domain/        プロジェクト、Run、業務工程などの型
│   │   ├── ui/            共通コンポーネントと関係グラフ
│   │   └── demo/          合成データ、デモ実行、PoC の表示
│   └── tests/             ブラウザー受入テスト
├── backend/               Rust／Axum のアプリケーション API
├── poc/                   Codex App Server／MCP の独立した技術検証
├── scripts/               開発起動
└── docs/                  画面・調査エンジンの設計と検証結果
```

| やりたいこと | 開く場所 |
|---|---|
| 調査画面の改善 | `frontend/src/features/investigation/` |
| ナレッジ探索やチャットの改善 | `frontend/src/features/knowledge-explorer.tsx`、`chat.tsx` |
| エンジン、Skill／MCP／Agent、プラグインの改善 | `frontend/src/features/studio/`、`management/` |
| API の実装 | `backend/src/main.rs` から開始。実装済みは契約 92 操作のすべて（health、Run・ローカル資料・実行と所見、プロジェクト・Engine・メンバー・プロファイル、会話と利用者設定、ナレッジ、Evals、Run の文脈・候補・工程評価・報告、アーカイブと申請・審査、制作資産 Skill／MCP／Agent、市場と利用許可）。 |
| Codex と MCP の接続確認 | `poc/src/codex.rs`（App Server）、`knowledge.rs`（MCP サンプル）、`model_fixture.rs`（固定モデル応答）。手順は [技術 PoC](docs/TECHNICAL_POC_ja.md)。 |

npm の定義・ロックファイルはルートと `frontend/package.json`、TypeScript／Vite／Playwright の設定は `frontend/` にあります。Rust のマニフェスト、ロックファイル、ツールチェーン指定は `backend/` と `poc/` に独立して配置しています。

開発起動に Codex、ナレッジベース、資格情報は不要です。PostgreSQL だけは必要で、バックエンドが起動時に接続とマイグレーションを行います。Codex App Server の連携を試す場合、別プロセスを起動し、stdio 上で改行区切りの JSON-RPC を使います。実運用へ進む際は、利用を許可された実行エンジン一つを選び、`backend/` 側から同じマシン上の子プロセスとして接続する構成を最初の候補とします。開発起動からブラウザーの API 接続表示と OpenUI の調査計画表示まで Linux の Chromium で確認しました。

CIS / Java Web と CRM / Batch の合成データで、業務影響の調査、ナレッジ探索、エンジン設計、Skill／MCP／Agent の制作、社内プラグイン市場を試せる日本語の Web 原型です。

### 製品モードの接続範囲

- Chat の通常送信は会話を保存し、Codex App Server が設定されている場合に応答を生成します。「調査を開始」は同じ会話に PostgreSQL の Run を作成し、影響調査の同一 Run を開きます。差分ファイルの取り込みは影響調査の新規作成画面で行います。
- ダッシュボード、影響調査、プロジェクトと個人設定、ローカル資料探索は製品 API を使用します。探索から同じプロジェクトの調査へ根拠を追加できます。OpenUI Inspect は開発モードでも表示しません。
- OpenUI の Steps、Accordion、Tag、Table、TextCallout を、製品の調査計画、Chat の Run 要約、影響所見と根拠に使用します。調査ワークスペースの「候補と工程評価」では、所見確定前に影響候補と工程評価を保存・更新できます。候補や工程評価を記録しても、所見確定やナレッジ登録は行いません。
- 新規 Run は登録済みの Engine と業務プロファイルの版を固定します。Profile の `domains[].processes[]` と公開済み Engine の観点から、質問に関連する工程を優先した計画を表示し、実行入力へ渡します。Dashboard では最新の完了済み実行の領域・工程を集計します。
- Engine で「調査中の計画修正を許可」を有効にすると、残り工程枠と時間があり、初回に一部の根拠と未確認事項がある場合だけ、Codex が同じ資料版で 1 回補足調査します。追加の有効な引用が所見に結び付かなければ初回結果を残します。新しい外部資料の取得や工程グラフの書き換えは行いません。
- 市場で許可された公開版を Engine に参照し、検証・公開・実行受付・実行開始時に許可を確認できます。公開 Skill の指示は Codex の調査入力に反映します。AI 草案と Skill／Agent の試行にはサーバーの Codex 設定が必要です。Agent の依存ツール実行は今後の実装範囲です。
- 製品の「ナレッジ探索」から、登録済み外部接続と固定 Snapshot を選び、読み取り専用 MCP で検索できます。検索成功の無命中と取得不可は区別します。見つかった資料を起点に同じ版の関係を探索でき、辺ごとの出典と未確認箇所が表示されます。設定・合成資料での確認手順は [外部ナレッジ検索](docs/EXTERNAL_KNOWLEDGE_MCP_ja.md) を参照してください。
- MCP author の試行は Linux の Bubblewrap と名前空間、およびシステムの Node.js または Python を使用します。隔離を開始できない環境では試行がブロックされます。既存の企業環境への接続は既定で行いません。
- 「動的な調査計画」は、条件を満たす固定工程・観点の優先順位だけを同じモデルに問い合わせ、妥当な順序を実際の調査入力に使います。失敗時は元の順序で続行します。資料の範囲は変えません。
- 補足調査を有効にすると、条件を満たす場合に同じ固定資料を一度だけ再確認します。調査ワークスペースと Chat の Run 要約に、開始理由と候補の採否を表示します。採用は人による所見確認やナレッジへの反映を意味しません。
- Evals は同一ランタイム上で二つの Engine 版を比較します。要求したプロファイルと実際のアダプターが異なる場合は実行を失敗として記録します。
- 「版の履歴」では目的と判定条件を確認し、過去のケース版も新規評価に選べます。「同じ条件で再実行」は、元の Engine 版・実行プロファイル・ケース版・資料条件と資料版を使って別の実行を作成します。資料を固定していない旧実行は再実行できません。実行先の状態やモデル出力の一致までは保証しません。

## 合成データで製品モードを検証

`npm run verify:product` で、一時 PostgreSQL を作成して Rust、画面、製品モードの一連の検証を実行します。実モデルや企業システムには接続しません。 Linux では `npm run verify:codex` で、実 Codex CLI とループバックの合成応答を使う別の検証も実行できます。[GitHub Actions の Product regression](https://github.com/sainm/miwatashi/actions/workflows/product-regression.yml) では PR と `main` への push ごとに SQL の旧版更新も含めて実行します。必要なツールと、実環境で確認すべき項目は [受入手順（日文）](docs/PRODUCT_ACCEPTANCE_ja.md) を参照してください。

## UI 原型だけを起動

Node.js 22.12 以降と npm を用意します。バックエンドを起動しないため、PostgreSQL も不要です。

```sh
npm ci
npm run dev:ui
```

ターミナルに表示されたローカル URL を開きます。初期画面は CIS / Java Web のプロジェクトダッシュボードです。React 19.2.0、TypeScript 5.9.3、Vite 7.3.1、OpenUI React Lang 1.2.1、OpenUI React UI 0.20.3 を固定しています。デモデータと変更はブラウザーの localStorage に保存されます。企業データや資格情報は不要です。

```sh
npm run build
npx playwright install chromium
npm test
```

既存の Chromium を使う場合、テスト実行時の環境変数 `CHROMIUM_PATH` に実行ファイルの絶対パスを指定できます。ビルド結果を手元で開く場合は `npm run preview` を使用します。

## 試せる流れ

| 開始画面 | 操作 |
|---|---|
| ダッシュボード | 業務領域、調査の進捗、根拠が未紐付けの工程と審査待ちを確認。領域から調査・探索へ移動。 |
| AI 調査チャット | 会話内の「調査ワークスペースを開く」で同じ Run を確認。新しい会話では一般質問と調査開始を試せる。 |
| 影響調査 | 業務工程、担当、業務影響を確認。タスク・候補・所見を編集し、根拠を確認して確定。報告を書き出し、アーカイブ後に別操作で登録申請。製品モード（`?mode=product`）の `#/reviews` は実 API に接続済み（報告のアーカイブ、申請、承認と差し戻し、状態ごとの絞り込み）。 |
| ナレッジ探索 | 絞り込み、関係図、資料の抜粋と差分を確認。同じプロジェクト・版の調査に根拠を追加。 |
| エンジン設計 | モデル・戦略・観点・根拠ポリシー・完了条件の編集、YAML、版の差分、検証と公開、有効版の切替。製品モード（`?mode=product`）の `#/engines` は実 API に接続済み。 |
| Skill / MCP / Agent Studio | 新規作成、エディター、ツールの入出力スキーマ、固定応答の試行、明示的なデモ公開。Agent に公開済み Skill／MCP を割り当て、公開版をエンジンで選択。製品モード（`?mode=product`）の `#/skills`／`#/mcp`／`#/agents` は実 API に接続済み（下書き保存・形式検証・隔離試行の記録・公開版の一覧と差分・AI 草案生成の依頼）。 |
| プラグイン市場 | 検索・分類、パッケージや権限の確認、プロジェクトへの導入。出品管理で Skill／MCP／Agent の公開版を組み合わせ、申請と模擬審査。製品モード（`?mode=product`）の `#/market` と `#/plugins` は実 API に接続済み（カタログ検索、パッケージ作成、申請と審査、要求能力への同意を伴う許可の付与、状態変更と撤回）。 |
| プロジェクト / プラグイン | ナレッジ参照とスナップショット、エンジンを切り替え。導入済みプラグインを無効化、再有効化、アンインストール。製品モード（`?mode=product`）の `#/members` と `#/profiles` は実 API に接続済み（メンバーと役割の付与、業務プロファイルの作成、版の公開、プロジェクト設定への版の反映）。 |
| Evals / 設定 | 同一スナップショットで固定ケースを照合し、設定・表示名・表示密度を保存。 |

## 実装と資料

- `poc/` は Rust、Codex App Server、MCP の独立技術 PoC です。起動方法と実測結果は [技術 PoC](docs/TECHNICAL_POC_ja.md) を参照してください。
- [画面と実装の設計](docs/UI_PROTOTYPE_DESIGN_ja.md)
- [動的調査エンジン詳細設計](docs/DYNAMIC_ENGINE_DESIGN_ja.md)
- [検証結果と未完了項目](docs/VERIFICATION_ja.md)
