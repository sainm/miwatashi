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


EDGES = [
    {"from": "screen.jsp", "to": "Check.java", "relation": "呼出",
     "evidenceSourceId": "screen.jsp", "locator": "screen.jsp:1", "excerpt": HITS[0]["excerpt"]},
    {"from": "Check.java", "to": "schema.sql", "relation": "参照",
     "evidenceSourceId": "Check.java", "locator": "Check.java:1", "excerpt": HITS[1]["excerpt"]},
]


def trace(snapshot, args):
    root = args["sourceId"]
    frontier, seen, selected = {root}, {root}, []
    pool = EDGES[:1] if snapshot in ("synthetic-partial", "synthetic-revised") else EDGES
    if snapshot == "synthetic-source-conflict":
        pool = [EDGES[0], {**EDGES[1], "excerpt": "同じ出典位置ですが別の抜粋です。"}]
    for _ in range(args["depth"]):
        discovered = set()
        for edge in pool:
            if edge["from"] in frontier and args["direction"] != "incoming":
                discovered.add(edge["to"])
            elif edge["to"] in frontier and args["direction"] != "outgoing":
                discovered.add(edge["from"])
            else:
                continue
            if edge not in selected:
                selected.append(edge)
        frontier = discovered - seen
        seen.update(frontier)
    return {"snapshotKey": snapshot, "sourceId": root, "edges": selected, "truncated": False,
            "gaps": [{"sourceId": "Check.java", "reason": "DB 定義を取得できません。"}]
            if snapshot == "synthetic-partial" and "Check.java" in seen else []}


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
        assert initialized
        tool = request["params"]["name"]
        args = request["params"]["arguments"]
        snapshot = args["snapshotKey"]
        if snapshot not in ("synthetic-complete", "synthetic-partial", "synthetic-empty", "synthetic-wrong-snapshot", "synthetic-source-conflict",
                            "synthetic-revised", "synthetic-run-db-unavailable", "synthetic-run-db-empty"):
            send(request, {"isError": True, "content": [{"type": "text", "text": "資料が取得できません。"}]})
        elif tool == "trace_knowledge":
            assert not snapshot.startswith("synthetic-run-db-"), "direct Run partial coverage must originate in search only"
            assert args["limit"] == 24
            output = trace(snapshot, args)
            if snapshot == "synthetic-empty":
                output["edges"] = []
            send(request, {"content": [], "structuredContent": output})
        else:
            assert tool == "search_knowledge" and args["limit"] == 20
            hits = []
            gaps = []
            if "入力チェック" in args["query"]:
                if snapshot in ("synthetic-complete", "synthetic-source-conflict"):
                    hits = HITS
                elif snapshot in ("synthetic-partial", "synthetic-run-db-unavailable"):
                    hits = HITS[:2]
                    if snapshot == "synthetic-run-db-unavailable":
                        gaps = [{"sourceId": "schema.sql", "relatedSourceId": "Check.java", "reason": "source_unavailable"}]
                elif snapshot == "synthetic-run-db-empty":
                    gaps = [{"sourceId": "schema.sql", "reason": "timeout"}]
                elif snapshot == "synthetic-revised":
                    hits = [
                        HITS[0],
                        {**HITS[1], "excerpt": "checkRule は更新された入力条件を参照する。"},
                        {"sourceId": "notes.md", "title": "更新メモ", "locator": "notes.md:1",
                         "excerpt": "入力チェックの判定条件を見直した。"},
                    ]
            send(request, {"content": [], "structuredContent": {
                "snapshotKey": "other-version" if snapshot == "synthetic-wrong-snapshot" else snapshot,
                "hits": hits,
                **({"sourceGaps": gaps} if gaps else {}),
            }})
        break
