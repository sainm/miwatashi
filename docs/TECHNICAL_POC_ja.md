# 技術 PoC

日文 UI の利用と独立した確認用ツールです。既定の原型は Rust や Codex を起動する必要がありません。

## 実測結果

| 経路 | 結果 |
|---|---|
| Rust 1.90.0 / Axum 0.8.9 / rmcp 3.12.1 | 固定依存でビルド成功。MCP の initialize、tools/list、tools/call、未知の資料を拒否するケースを確認。 |
| Codex App Server 0.125.0 | JSON-RPC の初期化、MCP ツールの検出、thread/start、直接 MCP 読み取り、turn/start、turn 内の MCP 呼び出し、テキスト差分通知、turn/completed、thread/read を一連で実測。 |
| ブラウザー・OpenUI | Chromium でローカル PoC 画面の操作から Rust に送信し、Codex 0.125.0 が読み出した資料のタイトルと位置を `Renderer` が表示するまで確認。 |
| Codex App Server 0.174.0 | 初期化と MCP ツールの検出を確認。Work の Linux 環境では thread/start が bubblewrap の NETLINK_ROUTE 権限エラーで停止。互換確認のために 0.125.0 を追加した。 |
| 外部モデルと正式ナレッジ | 未接続。ローカルの Responses サンプルサーバーが、固定された MCP 呼び出しと回答を返す。取得する根拠は合成資料。 |
| 再接続・復旧 | 同一セッションでの thread/read まで確認。キャンセルと失敗注入のコマンドは用意し、今回の受入は正常系を対象とした。プロセス再起動後の復元と本番 SSE 再送は未検証。 |

Codex が実際に使う MCP ツールは読み取り専用の `read_evidence` 一つ。モデル・MCP はローカルのみ。用意したエビデンスの位置は `入力仕様!B12:F16`、Snapshot は `cis-r30`。SDK の設定として stdio を使用し、リクエストと通知の型は二つの固定 Codex 版からローカルで生成した JSON Schema を参照した。ツール呼び出しは MCP プロセスからの応答が返った後に終端を検査する。企業の認証情報、ユーザープロンプト、公開ネットワークを入力しない。

Codex 0.125.0 の実行時にローカル設定未信頼と rollout 記録に関するログが出た。プロジェクトの信頼設定は変更していない。出典のある固定サンプルの完了と同一セッションでの読み戻しは確認できた。プロセスをまたぐ永続化の品質評価には使用しない。

## ローカルで再現

Rust 1.90.0、Node.js、必要に応じて Python 3 を用意します。npm でバージョンを固定した Codex を別のディレクトリにインストールします。

```sh
npm install --prefix /path/to/poc-codex --save-exact @openai/codex@0.125.0
cd poc
cargo build --locked
python3 tests/test_mcp.py target/debug/miwatashi-codex-poc
cargo run --locked -- smoke /path/to/poc-codex/node_modules/.bin/codex
```

Web からサンプルを試す場合は、同じ `poc/` で `cargo run --locked -- web /path/to/poc-codex/node_modules/.bin/codex` を起動し、別のターミナルでリポジトリルートの `npm run dev:poc` を起動します。ローカル URL の末尾に `#/chat?poc=1` を指定します。画面は固定質問だけを送信し、結果を型チェックしてテキストと OpenUI の根拠カードに表示します。Web 層の PoC は一括結果を受け取ります。実運用想定の UI 向け SSE ブリッジは詳細設計で扱います。

## 参照

- [OpenUI React](https://github.com/thesysdev/openui)
- [Codex App Server](https://learn.chatgpt.com/docs/app-server)
- [MCP Rust SDK](https://github.com/modelcontextprotocol/rust-sdk)
