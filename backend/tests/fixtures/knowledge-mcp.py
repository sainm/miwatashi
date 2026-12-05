#!/usr/bin/python3
"""Local read-only MCP example using synthetic snapshots, not a CIS connection."""
import json
import sys

VERSION = "2025-06-18"
HITS = [
    {"sourceId": "screen.jsp", "title": "入力画面 JSP", "locator": "screen.jsp:1",
     "excerpt": "入力チェックを Check.java の checkRule に渡す。"},
    {"sourceId": "Check.java", "title": "入力チェック Java", "locator": "Check.java:1",
     "excerpt": "checkRule は DB の check_rule 定義を参照する。"},
    {"sourceId": "schema.sql", "title": "テーブル定義", "locator": "schema.sql:1",
     "excerpt": "CREATE TABLE check_rule (id INT);"},
]


def send(request, result):
    print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)


initialized = False
for frame in sys.stdin:
    request = json.loads(frame)
    method = request["method"]
    if method == "initialize":
        assert request["params"]["protocolVersion"] == VERSION
        send(request, {"protocolVersion": VERSION, "capabilities": {"tools": {}},
                       "serverInfo": {"name": "synthetic-check-rules", "version": "1"}})
    elif method == "notifications/initialized":
        initialized = True
    elif method == "tools/call":
        assert initialized and request["params"]["name"] == "search_knowledge"
        args = request["params"]["arguments"]
        snapshot = args["snapshotKey"]
        assert args["limit"] == 20
        if snapshot not in ("synthetic-complete", "synthetic-empty", "synthetic-wrong-snapshot"):
            send(request, {"isError": True, "content": [{"type": "text", "text": "資料が取得できません。"}]})
        else:
            hits = HITS if snapshot == "synthetic-complete" and "入力チェック" in args["query"] else []
            send(request, {"content": [], "structuredContent": {
                "snapshotKey": "other-version" if snapshot == "synthetic-wrong-snapshot" else snapshot,
                "hits": hits,
            }})
        break
