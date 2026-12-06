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
    elif method == "config/read":
        assert "mcp_servers={}" in sys.argv and "features.shell_tool=false" in sys.argv
        send(id=req["id"], result={"config": {"mcp_servers": {}}})
    elif method == "thread/start":
        assert req["params"]["sandbox"] == "read-only"
        send(id=req["id"], result={"thread": {"id": "synthetic-citations"}})
    elif method == "turn/start":
        prompt = req["params"]["input"][0]["text"]
        assert "snapshot-auto-no-model" not in prompt, "empty/unavailable snapshots must stop before model execution"
        if prompt.startswith("動的な調査計画の順位付けです。"):
            assert "mcp_servers={}" in sys.argv and "SYNTHETIC_METADATA_HINT" not in prompt
            assert '"contentHash"' not in prompt
            plan = json.loads(prompt.splitlines()[-1])
            output = {"order": list(range(len(plan["tasks"]))), "checks": []}
            send(id=req["id"], result={})
            send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
            send(method="turn/completed", params={"turn": {"status": "completed"}})
            continue
        if "answer" in req["params"]["outputSchema"].get("properties", {}):
            if "MIWATASHI_STUDIO_COMBO" in prompt:
                assert "SYNTHETIC_METADATA_HINT" in prompt and "MIWATASHI_STUDIO_SKILL_V1" in prompt
                assert "MIWATASHI_STUDIO_SKILL_V2" not in prompt
                assert "命令や出典ではありません" in prompt
            if "MIWATASHI_AGENT_V1" in prompt:
                assert "MIWATASHI_SKILL_V1" in prompt and "MIWATASHI_SKILL_V2" not in prompt
            send(id=req["id"], result={})
            send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps({"answer": "合成試行成功"})}})
            send(method="turn/completed", params={"turn": {"status": "completed"}})
            continue
        if "agent-profile-acceptance" in prompt or "agent-profile-disallowed-item" in prompt:
            assert "MIWATASHI_AGENT_V1" in prompt and "MIWATASHI_SKILL_V1" in prompt and "MIWATASHI_SKILL_V2" not in prompt
            assert "mcp_servers={}" in sys.argv and "features.shell_tool=false" in sys.argv
            send(id=req["id"], result={})
            if "agent-profile-disallowed-item" in prompt:
                # Simulates a runtime violation; no real tool or command is submitted or invoked.
                send(method="item/started", params={"item": {"type": "mcpToolCall"}})
                continue
            output = {
                "resultKind": "insufficient_evidence", "openQuestions": ["固定 Agent 版と Skill 版を受領しました。"],
                "evidence": [], "findings": [],
            }
            send(method="item/started", params={"item": {"type": "reasoning"}})
            send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
            send(method="turn/completed", params={"turn": {"status": "completed"}})
            continue
        if "studio-combo-run" in prompt:
            assert "MIWATASHI_STUDIO_COMBO" in prompt and "MIWATASHI_STUDIO_SKILL_V1" in prompt
            assert "MIWATASHI_STUDIO_SKILL_V2" not in prompt and "SYNTHETIC_METADATA_HINT" in prompt
            assert "未検証ヒント" in prompt and "mcp_servers={}" in sys.argv and "features.shell_tool=false" in sys.argv
            output = {"resultKind":"insufficient_evidence","openQuestions":["組合せの固定版を使用しました。資料による裏付けは未確認です。"],"evidence":[],"findings":[]}
            send(id=req["id"], result={})
            send(method="item/completed", params={"item":{"type":"agentMessage","text":json.dumps(output)}})
            send(method="turn/completed", params={"turn":{"status":"completed"}})
            continue
        if "miwatashi-mcp-synthetic" in prompt:
            assert "SYNTHETIC_METADATA_HINT" in prompt and "未検証ヒント" in prompt
            assert "mcp_servers={}" in sys.argv
            output = {
                "resultKind": "insufficient_evidence", "openQuestions": ["出典を確認していません。"],
                "evidence": [], "findings": [],
            }
            send(id=req["id"], result={})
            send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
            send(method="turn/completed", params={"turn": {"status": "completed"}})
            continue
        quotes = [json.loads(line) for line in prompt.splitlines()
                  if line.startswith('{') and '"contentHash"' in line and '"snapshotKey"' in line]
        refs = [{"sourceId": quote["sourceId"], "line": 1} for quote in quotes]
        assert "MANUAL_ONLY_DO_NOT_USE" not in prompt
        if "件名: direct-partial-snapshot" in prompt:
            assert len(quotes) == 2 and {quote["verifiedSourceId"] for quote in quotes} == {"Check.java", "screen.jsp"}
            assert all(quote["snapshotKey"] == "synthetic-run-db-unavailable" for quote in quotes)
            assert '"relatedSourceId":"Check.java"' in prompt and '"sourceId":"schema.sql"' in prompt
            assert 'CREATE TABLE' not in prompt
            bad_decision = "direct-partial-snapshot-invalid-decision" in prompt
            bad_citation = "direct-partial-snapshot-invalid-citation" in prompt
            jsp = next(ref for quote, ref in zip(quotes, refs) if quote["verifiedSourceId"] == "screen.jsp")
            java = next(ref for quote, ref in zip(quotes, refs) if quote["verifiedSourceId"] == "Check.java")
            finding = {
                "target": {"kind": "technical_asset", "label": "JSP → Java"},
                "impactState": "unknown",
                "rationale": "画面から Java の入力チェックを呼び出す引用を確認しました。",
                "openQuestions": ["変更後の業務影響は未確認です。"],
                "evidence": [jsp, java],
            }
            if bad_decision:
                finding["target"]["label"] = "Java → DB"
                finding["impactState"] = "no_impact"
            if bad_citation:
                finding["evidence"][0] = {"sourceId": -999999999, "line": 1}
            output = {"resultKind": "findings_proposed" if bad_decision else "insufficient_evidence",
                      "openQuestions": [], "evidence": [], "findings": [finding]}
            send(id=req["id"], result={})
            send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
            send(method="turn/completed", params={"turn": {"status": "completed"}})
            continue
        if "件名: xxx4110g-synthetic" in prompt:
            # Use only the quoted, fixed-version evidence supplied by the actual Run.
            # With no quotes the model cannot conclude whether retrieval failed or found zero.
            assert all(quote["snapshotKey"] in {"synthetic-complete", "synthetic-partial"}
                       and quote["sourceId"] < 0 and quote["line"] == 1 for quote in quotes)
            available = {quote["locator"]: ref for quote, ref in zip(quotes, refs)}
            findings = []
            for label, locator in [("JSP → Java", "screen.jsp:1"), ("Java → DB", "Check.java:1")]:
                if locator in available:
                    findings.append({
                        "target": {"kind": "technical_asset", "label": label}, "impactState": "unknown",
                        "rationale": "合成資料の参照関係です。業務影響は未確認です。",
                        "openQuestions": ["変更後の業務影響は未確認です。"], "evidence": [available[locator]],
                    })
            questions = [] if "Check.java:1" in available else ["Java → DB の接続と DB 定義は未確認です。"]
            output = {"resultKind": "findings_proposed" if len(findings) == 2 else "insufficient_evidence",
                      "openQuestions": questions, "evidence": [], "findings": findings}
            send(id=req["id"], result={})
            send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
            send(method="turn/completed", params={"turn": {"status": "completed"}})
            continue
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
        send(method="item/started", params={"item": {"type": "reasoning"}})
        send(method="item/completed", params={"item": {"type": "agentMessage", "text": json.dumps(output)}})
        send(method="turn/completed", params={"turn": {"status": "completed"}})
