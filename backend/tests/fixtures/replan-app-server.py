#!/usr/bin/env python3
"""Scripted JSON-RPC peer for the local investigation adapter test."""
import json
import re
import sys
import time


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def event(method, params):
    send({"method": method, "params": params})


for line in sys.stdin:
    request = json.loads(line)
    method = request["method"]
    if method == "initialize":
        send({"id": request["id"], "result": {}})
    elif method == "config/read":
        send({"id": request["id"], "result": {"config": {}}})
    elif method == "thread/start":
        send({"id": request["id"], "result": {"thread": {"id": "test-thread"}}})
    elif method == "turn/start":
        prompt = request["params"]["input"][0]["text"]
        if prompt.startswith("動的な調査計画の順位付けです。"):
            assert "### 資料" not in prompt and "SYNTHETIC_SOURCE_ONLY" not in prompt
            spec = json.loads(prompt.splitlines()[-1])
            assert [task["label"] for task in spec["tasks"]] == ["画面確認", "DB確認"]
            assert "static-order" not in spec["objective"]
            order = [0, 0] if "invalid-order" in spec["objective"] else [1, 0]
            assert request["params"]["outputSchema"]["required"] == ["order"]
            send({"id": request["id"], "result": {}})
            event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps({"order": order})}})
            event("turn/completed", {"turn": {"status": "completed"}})
            continue
        if "dynamic-order" in prompt or "invalid-order" in prompt or "static-order" in prompt:
            plan = re.search(r"固定した業務工程・調査観点[^\n]+\n([^\n]+)", prompt)
            actual = [item["label"] for item in json.loads(plan.group(1))["tasks"]]
            expected = ["DB確認", "画面確認"] if "dynamic-order" in prompt else ["画面確認", "DB確認"]
            assert actual == expected, (actual, expected)
            assert "SYNTHETIC_SOURCE_ONLY" in prompt
        ids = dict((name, int(source_id)) for source_id, name in
                   re.findall(r"### 資料 ID=(\d+) 名前=(\S+)", prompt))
        assert {"screen.jsp", "Check.java", "schema.sql"} == set(ids)
        second = prompt.startswith("補足調査です。")
        if second and "incomplete-supplement" in prompt:
            sys.exit(2)
        if second and "browser-pending-supplement" in prompt:
            time.sleep(1.5)
        ref = {"sourceId": ids["Check.java"], "line": 1}
        jsp = {"sourceId": ids["screen.jsp"], "line": 2}
        output = {"resultKind": "insufficient_evidence", "evidence": [jsp, ref],
                  "openQuestions": ["DB 定義との関係は未確認。"], "findings": []}
        if second and "no-improvement-supplement" not in prompt:
            assert "DB 定義との関係は未確認。" in prompt
            db = {"sourceId": ids["schema.sql"],
                  "line": 99 if "invalid-supplement" in prompt else 1}
            output = {
                "resultKind": "findings_proposed", "openQuestions": [], "evidence": [jsp, ref],
                "findings": [
                    {"target": {"kind": "technical_asset", "label": "JSP → Java"},
                     "impactState": "unknown", "openQuestions": [],
                     "rationale": "JSP の参照先を Java ファイルと照合した。",
                     "evidence": [jsp, ref]},
                    {"target": {"kind": "technical_asset", "label": "Java → DB"},
                              "impactState": "unknown", "openQuestions": [],
                              "rationale": "Java の参照と DB 定義を確認。変更影響は人が確認する。",
                              "evidence": [ref, db]}],
            }
        send({"id": request["id"], "result": {}})
        event("item/started", {})
        event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps(output)}})
        event("turn/completed", {"turn": {"status": "completed"}})
