"""Exercise the Rust stdio MCP fixture using JSON-RPC frames and assert provenance."""
import json
import subprocess
import sys


def test_fixture(binary):
    with subprocess.Popen([binary, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as child:
        def write(frame):
            child.stdin.write(json.dumps({"jsonrpc": "2.0", **frame}) + "\n")
            child.stdin.flush()

        def request(number, method, params=None):
            frame = {"id": number, "method": method}
            if params is not None:
                frame["params"] = params
            write(frame)
            answer = json.loads(child.stdout.readline())
            assert answer["id"] == number, answer
            return answer

        try:
            init = request(1, "initialize", {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "investigation-fixture-test", "version": "0.1.0"},
            })
            assert "result" in init, init
            write({"method": "notifications/initialized"})
            tools = request(2, "tools/list")["result"]["tools"]
            assert any(tool["name"] == "read_evidence" for tool in tools), tools
            result = request(3, "tools/call", {"name": "read_evidence", "arguments": {"source_id": "design"}})["result"]
            source = result["structuredContent"]
            assert source["snapshotId"] == "cis-r30" and source["locator"] == "入力仕様!B12:F16", result
            missing = request(4, "tools/call", {"name": "read_evidence", "arguments": {"source_id": "missing"}})
            assert "error" in missing or missing["result"].get("isError"), missing
            print(json.dumps({"mcpProtocol": init["result"]["protocolVersion"], "checks": ["initialize", "tools/list", "tools/call", "unknown source rejected"], "evidence": source}, ensure_ascii=False, indent=2))
        finally:
            child.stdin.close()
            child.wait(timeout=5)


if __name__ == "__main__":
    test_fixture(sys.argv[1])
