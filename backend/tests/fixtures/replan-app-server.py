#!/usr/bin/env python3
"""Scripted JSON-RPC peer for the local investigation adapter test."""
import json
import re
import sys
import time


if sys.argv[1:] == ["--version"]:
    print("synthetic-replan-app-server 1")
    sys.exit(0)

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
            assert "static-order" not in spec["objective"] and "budget-one-turn" not in spec["objective"]
            order = list(range(len(spec["tasks"])))
            checks = []
            if "dynamic-order" in spec["objective"]:
                order = [1, 0]
            if "invalid-order" in spec["objective"]:
                order = [0, 0]
            if "2時間停電" in spec["objective"]:
                assert spec["maxChecks"] == 1
                checks = [{"question": "復電後に処理が再送された記録はあるか？", "evidenceNeeded": "run_log"}]
                if "不正候補" in spec["objective"]:
                    checks[0]["command"] = "unexpected"
            assert request["params"]["outputSchema"]["required"] == ["order", "checks"]
            send({"id": request["id"], "result": {}})
            event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps({"order": order, "checks": checks})}})
            event("turn/completed", {"turn": {"status": "completed"}})
            continue
        if "件名: eval-identifier-context" in prompt:
            entries = [json.loads(line) for line in prompt.splitlines()
                       if line.startswith('{') and '"sourceId"' in line and '"excerpt"' in line]
            assert {line["line"] for line in entries} == {2, 3, 4}, entries
            selected = next(line for line in entries if line["line"] == 3)
            assert selected["excerpt"] == "return checkRule();"
            output = {
                "resultKind": "findings_proposed", "openQuestions": [], "evidence": [],
                "findings": [{
                    "target": {"kind": "technical_asset", "label": "呼出識別子", "assetRef": "check-rule"},
                    "impactState": "unknown", "rationale": "合成資料で呼出行を確認しました。",
                    "openQuestions": ["業務影響は未確認です。"],
                    "evidence": [{"sourceId": selected["sourceId"], "line": 3}],
                }],
            }
            send({"id": request["id"], "result": {}})
            event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps(output)}})
            event("turn/completed", {"turn": {"status": "completed"}})
            continue
        if "件名: gate-abstention" in prompt:
            assert "mcp_servers={}" in sys.argv and "features.shell_tool=false" in sys.argv
            output = {"resultKind": "insufficient_evidence", "openQuestions": ["配下の処理は未確認です。"],
                      "evidence": [], "findings": []}
            send({"id": request["id"], "result": {}})
            event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps(output)}})
            event("turn/completed", {"turn": {"status": "completed"}})
            continue
        if "件名: eval-local-evidence-" in prompt:
            if "gate-positive" in prompt:
                time.sleep(0.5 if "SYNTHETIC_SLOW_GATE" in prompt else 0.05)
            assert "mcp_servers={}" in sys.argv and "features.shell_tool=false" in sys.argv
            if "キーワード検索で選んだ固定ローカル資料" in prompt:
                quoted = [json.loads(line) for line in prompt.splitlines()
                          if line.startswith('{') and '"excerpt"' in line]
                chosen = next(line for line in quoted if line["excerpt"] == "XXX4110G 入力チェックは Java を呼び出す。")
                ref = {"sourceId": chosen["sourceId"], "line": chosen["line"]}
            else:
                source_id = re.search(r"### 資料 ID=(\d+) 名前=XXX4110G.jsp", prompt).group(1)
                ref = {"sourceId": int(source_id), "line": 120}
            output = {
                "resultKind": "findings_proposed", "openQuestions": [], "evidence": [],
                "findings": [{
                    "target": {"kind": "technical_asset", "label": "入力チェック", "assetRef": "jsp-to-java"},
                    "impactState": "impact", "rationale": "合成範囲で呼出先を確認しました。",
                    "openQuestions": [], "evidence": [ref],
                }],
            }
            send({"id": request["id"], "result": {}})
            event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps(output)}})
            event("turn/completed", {"turn": {"status": "completed"}})
            continue
        if "件名: local-task-search" in prompt:
            assert "local-task-search-no-model" not in prompt
            assert "mcp_servers={}" in sys.argv and "features.shell_tool=false" in sys.argv
            assert "NOT_A_MATCH_HEADER" not in prompt and "UNSELECTED_VERSION" not in prompt
            assert "### 資料 ID=" not in prompt
            entries = [json.loads(line) for line in prompt.splitlines()
                       if line.startswith('{') and '"sourceId"' in line and '"excerpt"' in line]
            assert len(entries) == 1 and entries[0]["line"] == 120
            assert entries[0]["excerpt"] == "XXX4110G 入力チェックは Java を呼び出す。"
            ref = {"sourceId": entries[0]["sourceId"], "line": 1 if "invalid-fixture" in prompt else 120}
            output = {
                "resultKind": "findings_proposed", "openQuestions": [], "evidence": [],
                "findings": [{
                    "target": {"kind": "technical_asset", "label": "XXX4110G 入力チェック"},
                    "impactState": "unknown", "rationale": "固定版の選択行を照合しました。",
                    "openQuestions": ["業務影響は未確認です。"], "evidence": [ref],
                }],
            }
            send({"id": request["id"], "result": {}})
            event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps(output)}})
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
        assert not (second and "budget-one-turn" in prompt)
        if (not second and "budget-main-timeout" in prompt) or (second and "budget-supplement-timeout" in prompt):
            time.sleep(4)
        if second and "incomplete-supplement" in prompt:
            sys.exit(2)
        if second and "browser-pending-supplement" in prompt:
            time.sleep(1.5)
        ref = {"sourceId": ids["Check.java"], "line": 1}
        jsp = {"sourceId": ids["screen.jsp"], "line": 2}
        output = {"resultKind": "insufficient_evidence", "evidence": [jsp, ref],
                  "openQuestions": ["DB 定義との関係は未確認。"], "findings": []}
        if "2時間停電" in prompt:
            if "不正候補" in prompt:
                assert "臨時の確認候補（" not in prompt
            else:
                assert "臨時の確認候補（" in prompt and "復電後に処理が再送された記録はあるか？" in prompt
                output["openQuestions"].append("復電後の再送有無を確認できる実行ログがない。")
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
        event("item/started", {"item": {"type": "agentMessage"}})
        event("item/completed", {"item": {"type": "agentMessage", "text": json.dumps(output)}})
        event("turn/completed", {"turn": {"status": "completed"}})
