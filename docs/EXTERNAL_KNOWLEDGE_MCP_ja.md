# 外部ナレッジ MCP 検索

## MVP の接続境界

「ナレッジ探索」の外部検索は読み取り専用。操作者は登録済みの接続と固定 Snapshot を選ぶ。プロジェクト所属と接続・Snapshot の組み合わせを API が照合する。検索語は POST 本文で渡し、応答をキャッシュさせない。調査 Run、正式ナレッジ、申請・審査には書き込まない。

サーバー運用者が環境変数 `MIWATASHI_KNOWLEDGE_MCP_BINDINGS` に JSON 配列を設定する。各項目の `projectId` と `refKey` は、登録済み `external_kb` 接続と完全一致させる。 `command` は絶対パス、`args` は省略可。HTTP や DB 経由で実行ファイルや引数は指定できない。同一キーの設定重複は拒否する。シェルは介さず子プロセスに親の環境変数は引き継がない。

この仕組みは信頼済みのアダプターを起動するもので、OS サンドボックスではない。運用者は読み取り権限に限定したアダプターのみ登録し、接続先や資格情報はアダプター側で管理する。企業環境への既定接続はない。

## アダプター契約

- [MCP 2025-06-18 のライフサイクル](https://modelcontextprotocol.io/specification/2025-06-18/basic/lifecycle)と[標準入出力](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports)を使用。検索ごとに 1 セッション、タイムアウト 5 秒、応答 1 フレーム最大 128 KiB、同時 4 件。
- [ツール呼び出し](https://modelcontextprotocol.io/specification/2025-06-18/server/tools)は `search_knowledge` のみ。引数は `snapshotKey`、`query`、`limit`。検索対象はアダプター内で固定 Snapshot として解決する。プロジェクトの接続例に合わせて、独立した KB 側 MCP、または固定設定の読み取り専用ブリッジを用意する。
- `structuredContent` は `{ "snapshotKey": "固定版のキー", "hits": [] }`。各 hit に `sourceId`、`title`、`locator`、`excerpt` が必要。最大 20 件。要求と異なる版の応答・不正な応答は採用しない。
- `matched` は出典付きヒットあり、`no_match` は指定した版で検索成功・0 件、`source_unavailable` は未設定・接続エラー・タイムアウト・版不一致等。0 件はナレッジ全体での不存在を意味しない。

## 合成資料で検証

テスト専用 DB に向けた製品起動で、`cis` の `synthetic-readonly` へリポジトリ同梱のアダプターを設定する。Python 3 と Playwright が必要。

```sh
export MIWATASHI_KNOWLEDGE_MCP_BINDINGS="[{\"projectId\":\"cis\",\"refKey\":\"synthetic-readonly\",\"command\":\"$(pwd)/backend/tests/fixtures/knowledge-mcp.py\"}]"
npm run dev
# 別の端末から、必要に応じて CHROMIUM_PATH を指定
node scripts/verify-knowledge-mcp.mjs
```

スクリプトは開発用 `cis` に接続と 3 つの合成 Snapshot を登録し、同じ入力で命中、成功 0 件、取得不可を区別する。固定版と出典位置が画面に出ることも確認する。これで企業データの網羅性、グラフ、Run への根拠保存、正式調査からの呼び出しは検証しない。
