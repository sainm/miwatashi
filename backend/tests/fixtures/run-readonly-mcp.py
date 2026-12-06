#!/usr/bin/env python3
"""Synthetic read-only stdio peer; no network, filesystem IO, or generated code."""
import json
import sys

for frame in sys.stdin:
    request = json.loads(frame)
    method = request["method"]
    if method == "initialize":
        value = {
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "synth-readonly", "version": "1"},
        }
    elif method == "tools/call":
        assert request["params"]["name"] == "check_metadata"
        args = request["params"]["arguments"]
        assert set(args) == {"objective"}
        assert args["objective"] in {"miwatashi-mcp-synthetic", "miwatashi-mcp-invalid", "studio-combo-trial", "studio-combo-run"}
        payload = {"hint": "SYNTHETIC_METADATA_HINT"}
        if args["objective"] == "miwatashi-mcp-invalid":
            payload["unexpected"] = True
        value = {"content": [], "structuredContent": payload}
    else:
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": value}), flush=True)
