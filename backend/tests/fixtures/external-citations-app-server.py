#!/usr/bin/env python3
"""Loopback-only deterministic app-server peer. Never invokes a remote model."""
import json
import sys

if "--version" in sys.argv:
    print("synthetic-citations-1")
    raise SystemExit(0)


def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)


for frame in sys.stdin:
    req = json.loads(frame)
    method = req["method"]
    if method == "initialize":
        send(id=req["id"], result={})
    elif method == "thread/start":
        assert req["params"]["sandbox"] == "read-only"
        send(id=req["id"], result={"thread": {"id": "synthetic-citations"}})
    elif method == "turn/start":
        prompt = req["params"]["input"][0]["text"]
        quotes = [json.loads(line) for line in prompt.splitlines()
                  if line.startswith('{') and '"contentHash"' in line and '"snapshotKey"' in line]
        refs = [{"sourceId": quote["sourceId"], "line": 1} for quote in quotes]
        assert "MANUAL_ONLY_DO_NOT_USE" not in prompt
        assert all(quote["snapshotKey"] == "synthetic-complete" and quote["sourceId"] < 0
                   and quote["line"] == 1 and len(quote["contentHash"]) == 64 for quote in quotes)
        if "必ず外部引用" in prompt:
            assert {quote["locator"] for quote in quotes} == {"screen.jsp:1", "Check.java:1"}
        if "invalid-external-ref" in prompt and refs:
            refs[0]["line"] = 2  # A quote exposes exactly one citation slot.
        output = {
            "resultKind": "findings_proposed" if refs else "insufficient_evidence",
            "openQuestions": [] if refs else ["外部引用は使用しませんでした。"],
            "evidence": [],
            "findings": [{
                "target": {"kind": "technical_asset", "label": "入力チェックの参照関係"},
                "impactState": "unknown",
                "rationale": "表示された資料の参照箇所を確認した。実際の影響は人が確認する。",
                "openQuestions": ["実データでの影響は未確認。"],
                "evidence": refs,
            }] if refs else [],
        }
        send(id=req["id"], result={})
        send(method="item/started", params={})
        send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
        send(method="turn/completed", params={"turn": {"status": "completed"}})
