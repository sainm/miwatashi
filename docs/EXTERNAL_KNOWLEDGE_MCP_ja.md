# 外部ナレッジ MCP 検索

## MVP の接続境界

「ナレッジ探索」の外部検索は読み取り専用。操作者は登録済みの接続と固定 Snapshot を選ぶ。プロジェクト所属と接続・Snapshot の組み合わせを API が照合する。検索語は POST 本文で渡し、応答をキャッシュさせない。この Explorer の検索操作は、調査 Run、正式ナレッジ、申請・審査には書き込まない。

サーバー運用者が環境変数 `MIWATASHI_KNOWLEDGE_MCP_BINDINGS` に JSON 配列を設定する。各項目の `projectId` と `refKey` は、登録済み `external_kb` 接続と完全一致させる。 `command` は絶対パス、`args` は省略可。HTTP や DB 経由で実行ファイルや引数は指定できない。同一キーの設定重複は拒否する。シェルは介さず子プロセスに親の環境変数は引き継がない。

この仕組みは信頼済みのアダプターを起動するもので、OS サンドボックスではない。運用者は読み取り権限に限定したアダプターのみ登録し、接続先や資格情報はアダプター側で管理する。企業環境への既定接続はない。

## アダプター契約

- [MCP 2025-06-18 のライフサイクル](https://modelcontextprotocol.io/specification/2025-06-18/basic/lifecycle)と[標準入出力](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports)を使用。検索ごとに 1 セッション、タイムアウト 5 秒、応答 1 フレーム最大 128 KiB、同時 4 件。
- [ツール呼び出し](https://modelcontextprotocol.io/specification/2025-06-18/server/tools)は読み取り専用の `search_knowledge` と `trace_knowledge` のみ。検索の引数は `snapshotKey`、`query`、`limit`。検索対象はアダプター内で固定 Snapshot として解決する。プロジェクトの接続例に合わせて、独立した KB 側 MCP、または固定設定の読み取り専用ブリッジを用意する。
- `structuredContent` は `{ "snapshotKey": "固定版のキー", "hits": [] }`。各 hit に `sourceId`、`title`、`locator`、`excerpt` が必要。最大 20 件。要求と異なる版の応答・不正な応答は採用しない。
- `matched` は出典付きヒットあり、`no_match` は指定した版で検索成功・0 件、`source_unavailable` は未設定・接続エラー・タイムアウト・版不一致等。0 件はナレッジ全体での不存在を意味しない。

## 関係探索

検索結果から起点を選び、同じ Snapshot を下流・上流・双方向に探索する。深さは 1～3、関係は 24 件まで。アダプターの `trace_knowledge` は引数 `snapshotKey`、`sourceId`、`direction`（`incoming`、`outgoing`、`both`）、`depth`、`limit` を受け取る。

`structuredContent` は要求の `snapshotKey`、`sourceId` のほか `edges`、`gaps`、`truncated` を返す。辺には `from`、`to`、`relation`、`evidenceSourceId`、`locator`、`excerpt` を含める。未確認の辺を生成せず、探索できなかった箇所は `gaps`（`sourceId` と `reason`）で返す。上限で打ち切ったときは `truncated: true`。API は起点から許可された方向と深さで到達できない辺や不正な出典を拒否する。

`partial` では取得できた辺を表示し、欠けた関係は未確認のまま残す。取得エラーで応答が成立しなければ `source_unavailable`。図の矢印はアダプターが出典付きで返した関係であり、業務影響の承認ではない。

## ナレッジの不足チェック

「ナレッジ探索」の外部接続で Snapshot を選択し、「ナレッジの不足チェック」に検索語と画面・Java・DB 定義のソース ID を指定する。資料 ID は同じ Snapshot の外部検索結果を候補にも使える。画面 → Java、Java → DB の直接関係を別々に照会するため、一方が取得できなくても他方の出典を表示できる。

- **根拠あり**：指定した直接関係に、接続先が返した資料 ID、位置、抜粋がある。
- **該当なし**：指定範囲を正常に探索したが、その直接関係は返らなかった。全資料に存在しないとは断定しない。
- **取得・確認できず**：接続や版を確認できない、応答が一部のみ、または上限に達し対象関係を確認できない。
- **出典が不一致**：同じ Snapshot・資料 ID・位置で、関係探索と検索等が返した抜粋が一致しない。内容の意味上の矛盾を自動判定するわけではない。

「不足リストを Markdown で保存」は対象プロジェクト、接続、固定版、検索結果、限定した関係の確認数、出典と次に見る内容を記録する。対象版や入力を変えると旧結果を取り消す。読み取り専用で、Run、調査承認、正式ナレッジには書き込まない。合成検証は `npm run verify:product -- --cis-only` で、完全・正常 0 件・部分取得・取得不可・抜粋不一致の 5 条件を確認する。

## 合成資料で検証

テスト専用 DB に向けた製品起動で、`cis` の `synthetic-readonly` へリポジトリ同梱のアダプターを設定する。Python 3 と Playwright が必要。

```sh
export MIWATASHI_KNOWLEDGE_MCP_BINDINGS="[{\"projectId\":\"cis\",\"refKey\":\"synthetic-readonly\",\"command\":\"$(pwd)/backend/tests/fixtures/knowledge-mcp.py\"}]"
npm run dev
# 別の端末から、必要に応じて CHROMIUM_PATH を指定
node scripts/verify-knowledge-mcp.mjs
```

スクリプトは開発用 `cis` に接続と 4 つの合成 Snapshot を登録し、同じ入力で命中、成功 0 件、取得不可を区別する。固定版と出典位置に加えて、JSP → Java → DB の 2 辺、深さ 1 の制限、関係の無命中、DB 定義が取得できない場合に JSP → Java が残ることを確認する。これで企業データの網羅性、実 KB のグラフ、Run への根拠保存、正式調査からの呼び出しは検証しない。

## 調査 Run に根拠を追加

1. プロジェクトのナレッジ接続を設定し、影響調査を作成する。Run が作成時に固定した接続を Explorer で選ぶ。
2. Explorer で追加先の調査と Snapshot を選び、検索結果または Graph の確認済み関係から「外部根拠を追加」を押す。最初に保存した根拠と異なる Snapshot は、並行操作でも保存されない。
3. サーバーは同じ接続・固定版の検索または Graph 探索を再実行し、資料 ID・位置・抜粋がすべて一致した場合だけ Run に保存する。改変された抜粋、取得エラー、未確認の Graph 関係は追加しない。外部 KB/RAG/Graph に書き込まない。
4. 調査の概要に資料 ID・版・位置・抜粋・ハッシュを表示する。確認済み所見の報告にも引用が含まれる。旧 API からの手動引用は「未検証」として区別し、接続先で再確認した根拠とは扱いを分ける。保存した外部引用は自動でエンジンに送られない。接続モードの調査で明示的に選択する。

検証はループバック環境の合成 MCP で `node scripts/verify-knowledge-mcp.mjs` を実行する。既存の検索・Graph 状態に加え、同一 Run の検索根拠と Graph 根拠の保存・再表示、改変、取得不可、別版、並行書き込みの拒否を確認する。

## 外部根拠を調査エンジンで使用

「実行と所見」で「再確認済みの外部根拠を使用」を選択してから調査を実行する。API の `includeVerifiedExternalEvidence` は既定では false。明示選択時だけ、その Run に登録した同一固定版の再確認済み引用から登録順に最大 8 件を受付で固定する。未検証の手動引用、受付後に追加した引用、別の Run/版の引用は使用しない。接続モードでない場合や再確認済み引用がない場合は実行を拒否する。

Codex 接続は設定済みモデルに抜粋を渡す。外部引用は入力指示でなく資料として扱い、出典照合ではローカル資料と別の識別子を使う。表示された抜粋全体だけを引用できる。所見を保存する前に、引用 ID と、この実行で固定した範囲を照合する。不正な参照を含む結果は保存しない。所見・Run の表示に元資料位置と固定版を残すが、外部 KB を更新しない。

合成の接続実行を検証するには、ループバック開発環境で `MIWATASHI_EXECUTION_ADAPTER=codex` と `MIWATASHI_CODEX_BIN` に `backend/tests/fixtures/external-citations-app-server.py` の絶対パスを設定し、既存の合成 MCP と一緒に起動する。検証スクリプト実行時に `MIWATASHI_VERIFY_EXTERNAL_EXECUTION=1` を指定する。本物のモデルや企業 KB はこの検証では使わない。


## Run から固定 Snapshot を自動検索

「影響調査 → 実行と所見」で「外部 Snapshot を読み取り専用で検索」を明示選択する。既定は「自動検索しない」。調査権限、接続モード、および Run の文脈に固定された外部接続が必要。プロジェクト設定を後から変更しても、その Run は新しい接続を使わない。最初に受け付けた自動検索または保存済み外部根拠で版を固定し、同じ Run への別版追加を拒否する。同じ依頼 ID の再送は同じ実行を返し、版の変更は競合として扱う。別版を調査する場合は新しい Run を作る。

- 実行前に、固定 MCP の読み取り専用 `search_knowledge` に調査目的の先頭 500 文字と Snapshot キーだけを送る。ローカル資料や Agent の指示は検索先に送らない。再確認済み外部引用の手動選択や、別の MCP 照会オプションとは併用しない。
- `matched`：同じ版から返った資料 ID・出典位置・抜粋を、重複を除いて上位 8 件まで Run と実行に固定する。モデルの入力上限に収まる抜粋だけを接続済みモデルに渡す。資料 ID・位置・版・抜粋のハッシュを保持する。旧引用に内容の矛盾があれば上書きしない。
- `no_match`（正常 0 件）と `source_unavailable`（取得不可、版違い、引用の衝突など）は別表示。どちらもモデルを呼ばず、ローカル資料を選択していてもこの実行では所見を作らない。通常のローカル調査は自動検索を選択せず別実行する。
- 結果と失敗理由は Run の実行履歴に保存する。企業ナレッジ／Graph の更新や登録申請は行わない。自動実行は検索のみ。Graph の関係探索は引き続き Explorer から明示実行する。

`npm run verify:product -- --cis-only` は固定した合成接続で、モデルに渡る根拠の出典とハッシュ、正常 0 件、取得不可、応答の版違い、再読込、冪等再送、異なる Snapshot の拒否を確認する。実モデル・企業 KB の精度検証ではない。
