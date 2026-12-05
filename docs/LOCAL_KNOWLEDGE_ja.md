# ローカル資料（Knowledge）

Run に引用できるローカル資料の管理。取り込み、一覧、検索、引用の四操作。

## 1. 取り込み

`POST /api/local-sources` に `{projectId,name,content}` を送る。

- 対象は UTF-8 の `.txt`、`.md`、`.diff`、`.patch`、`.csv`、`.java`、`.jsp`、`.jspx`、`.sql`。1 件 256 KiB、1 行 4,000 文字まで。
- 同じ project・同じ name で内容が一致すれば最新版を 200 で返す。内容が違えば新しい版を 201 で作成する。
- 旧版の ID と、旧版を引用したイベントの原文は保持する。
- JSP はタグやディレクティブを含む原文として扱う。HTML として描画せず、SQL やプログラムも実行しない。UTF-8 以外のファイルは変換してから読み込む。

## 2. 一覧

`GET /api/local-sources?projectId=…` は同じ name の最新版のみを返す。

## 3. 検索

`GET /api/local-sources/search?projectId=…&q=…`

- 検索語は 1〜120 文字。大文字・小文字を区別しない行単位の部分一致、行番号は 1 始まり。
- 最新版を横断して最大 40 行。打ち切った場合は `truncated: true`。
- 応答は `{hits:[{source:{id,name,line},text}],truncated}`。

## 4. 引用

`POST /api/runs/{id}/evidence?projectId=…` に `{sourceId,line}` を送る。

- 原文はリクエストから受け取らず、サーバーが該当版・行を再取得して保存する。
- 同じ Run／資料版／行の再送は 200。行が存在しなければ 400。他プロジェクトの資料は 404。
- 保存は [ローカル調査](LOCAL_RUNS_ja.md) のイベント `run.evidence_added` として SSE に流れる。

## 5. 検証

| 項目 | 結果 |
|---|---|
| Rust 回帰テスト | 大文字・小文字を区別しない検索、40 行上限、資料版の保持、引用の重複排除を確認 |
| API 実測 | 取り込み 201／同一内容 200、検索、引用 201／再送 200／行外 400 を確認 |
| 画面 | 製品モード（`?mode=product`）の `#/local-knowledge` は実 API に接続済み。デモモードはブラウザー内データ |
