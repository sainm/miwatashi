use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, path::Path, process::Stdio, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines}, process::{Child, ChildStdin, ChildStdout, Command}, time::timeout};

use crate::{knowledge::Source, model_fixture};

const VERIFIED_PINS: [&str; 2] = ["codex-cli 0.125.0", "codex-cli 0.174.0"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scenario { Complete, Fail, Cancel }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    codex_version: &'static str,
    thread_id: String,
    turn_id: String,
    status: String,
    text: String,
    evidence: Source,
    notifications: Vec<String>,
    mcp_registered: bool,
    turn_called_mcp: bool,
    thread_read: bool,
    demo: bool,
}

struct Connection {
    _child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    pending: VecDeque<Value>,
    request_id: u64,
}

impl Connection {
    fn start(codex: &Path, home: &Path, version: &str) -> Result<Self> {
        let mut command = Command::new(codex);
        if std::env::var("INVESTIGATION_POC_USE_LEGACY_LANDLOCK").as_deref() == Ok("1") {
            command.args(["--enable", "use_legacy_landlock"]);
        }
        if version == VERIFIED_PINS[1] {
            command.args(["--disable", "code_mode_host"]);
        }
        let mut child = command.args(["--disable", "shell_tool", "--disable", "unified_exec"]).arg("app-server").args(["--listen", "stdio://"])
            .current_dir(home).env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit())
            .kill_on_drop(true).spawn().context("start pinned Codex App Server")?;
        let input = child.stdin.take().context("Codex stdin")?;
        let output = BufReader::new(child.stdout.take().context("Codex stdout")?).lines();
        Ok(Self { _child: child, input, output, pending: VecDeque::new(), request_id: 0 })
    }

    async fn send(&mut self, frame: Value) -> Result<()> {
        self.input.write_all(format!("{frame}\n").as_bytes()).await?;
        self.input.flush().await?;
        Ok(())
    }

    async fn next(&mut self) -> Result<Value> {
        let line = timeout(Duration::from_secs(20), self.output.next_line()).await.context("Codex message timed out")??
            .context("Codex disconnected")?;
        let frame: Value = serde_json::from_str(&line).context("invalid JSON-RPC frame")?;
        if let (Some(method), Some(id)) = (frame.get("method"), frame.get("id")) {
            self.send(json!({"id":id,"error":{"code":-32601,"message":"PoC denies server-initiated requests"}})).await?;
            bail!("Unexpected server request: {method}");
        }
        Ok(frame)
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.request_id += 1;
        let id = self.request_id;
        self.send(json!({"method":method,"id":id,"params":params})).await?;
        loop {
            let frame = self.next().await?;
            if frame["id"] == id {
                if let Some(err) = frame.get("error") { bail!("{method}: {err}"); }
                return frame.get("result").cloned().with_context(|| format!("{method}: result missing"));
            }
            self.pending.push_back(frame);
        }
    }

    async fn event(&mut self) -> Result<Value> {
        match self.pending.pop_front() {
            Some(frame) => Ok(frame),
            None => self.next().await,
        }
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);
impl Drop for AbortOnDrop { fn drop(&mut self) { self.0.abort(); } }

pub async fn exercise(codex: &Path, scenario: Scenario) -> Result<Outcome> {
    let actual = Command::new(codex).arg("--version").output().await.context("read Codex version")?;
    let out = String::from_utf8_lossy(&actual.stdout);
    let version = VERIFIED_PINS.into_iter().find(|pin| *pin == out.trim())
        .context("Use Codex CLI 0.125.0 or 0.174.0")?;
    ensure!(actual.status.success(), "Codex version check failed");
    let home = tempfile::Builder::new().prefix(".poc-session-").tempdir_in(std::env::current_dir()?)?;
    let (model_addr, model_task) = model_fixture::start().await?;
    let _abort = AbortOnDrop(model_task.abort_handle());
    session(codex, home.path(), model_addr, scenario, version).await
}

async fn session(codex: &Path, home: &Path, model: std::net::SocketAddr, scenario: Scenario, version: &'static str) -> Result<Outcome> {
    let program = serde_json::to_string(&std::env::current_exe()?.display().to_string())?;
    std::fs::write(home.join("config.toml"), format!(r#"
model = "gpt-5.4"
model_provider = "demo_fixture"
approval_policy = "never"
sandbox_mode = "read-only"
web_search = "disabled"
check_for_update_on_startup = false

[analytics]
enabled = false

[model_providers.demo_fixture]
name = "Local Responses fixture"
base_url = "http://{model}/v1"
wire_api = "responses"
requires_openai_auth = false
request_max_retries = 0
stream_max_retries = 0
stream_idle_timeout_ms = 8000

[mcp_servers.investigation_demo]
command = {program}
args = ["mcp"]
required = true
startup_timeout_sec = 8.0
tool_timeout_sec = 8.0
"#))?;
    let mut conn = initialized_connection(codex, home, version).await?;
    let mcp = conn.call("mcpServerStatus/list", json!({"detail":"toolsAndAuthOnly","serverName":"investigation_demo"})).await?;
    let listed = has_tool(&mcp);
    ensure!(listed, "fixture MCP tool is absent: {mcp}");
    eprintln!("PoC checkpoint: initialize and Codex MCP tool discovery succeeded.");
    let thread = conn.call("thread/start", json!({"cwd":home,"approvalPolicy":"never","sandbox":"read-only","ephemeral":false})).await?;
    let thread_id = thread.pointer("/thread/id").and_then(Value::as_str).context("thread ID")?;
    let direct = conn.call("mcpServer/tool/call", json!({"threadId":thread_id,"server":"investigation_demo","tool":"read_evidence","arguments":{"source_id":"design"}})).await?;
    ensure!(direct["isError"] != true, "direct MCP read failed: {direct}");
    let source: Source = if let Some(content) = direct.get("structuredContent") {
        serde_json::from_value(content.clone())?
    } else {
        serde_json::from_str(direct.pointer("/content/0/text").and_then(Value::as_str).context("MCP content")?)?
    };
    ensure!(source.source_id == "design" && source.snapshot_id == "cis-r30", "fixture version mismatch");

    let prompt = match scenario {
        Scenario::Complete => "サンプルの入力チェック設計書を読み取り、根拠を確認してください。",
        Scenario::Cancel => "DEMO_CANCEL",
        Scenario::Fail => "DEMO_FAIL",
    };
    let turn = conn.call("turn/start", json!({"threadId":thread_id,"input":[{"type":"text","text":prompt,"text_elements":[]}]})).await?;
    let turn_id = turn.pointer("/turn/id").and_then(Value::as_str).context("turn ID")?;
    if scenario == Scenario::Cancel {
        conn.call("turn/interrupt", json!({"threadId":thread_id,"turnId":turn_id})).await?;
    }
    let mut text = String::new();
    let mut notifications = Vec::new();
    let mut called = false;
    let mut errors = Vec::new();
    let status = loop {
        let event = conn.event().await?;
        match event["method"].as_str() {
            Some(method) => {
                if !notifications.iter().any(|seen| seen == method) { notifications.push(method.to_owned()); }
                if method == "item/agentMessage/delta" && event.pointer("/params/turnId").and_then(Value::as_str) == Some(turn_id) {
                    text.push_str(event.pointer("/params/delta").and_then(Value::as_str).unwrap_or_default());
                }
                if method == "item/completed" && event.pointer("/params/turnId").and_then(Value::as_str) == Some(turn_id)
                    && event.pointer("/params/item/type").and_then(Value::as_str) == Some("mcpToolCall")
                    && event.pointer("/params/item/tool").and_then(Value::as_str) == Some("read_evidence") {
                    called = true;
                }
                if method == "error" { errors.push(event.pointer("/params/error").cloned().unwrap_or(Value::Null)); }
                if method == "turn/completed" && event.pointer("/params/turn/id").and_then(Value::as_str) == Some(turn_id) {
                    break event.pointer("/params/turn/status").and_then(Value::as_str).unwrap_or("unknown").to_owned();
                }
            }
            None => continue,
        }
    };
    let read = conn.call("thread/read", json!({"threadId":thread_id,"includeTurns":true})).await?;
    let thread_read = read.pointer("/thread/id").and_then(Value::as_str) == Some(thread_id);
    let expected = match scenario { Scenario::Complete => "completed", Scenario::Fail => "failed", Scenario::Cancel => "interrupted" };
    ensure!(status == expected, "turn ended in {status}, expected {expected}; observed {notifications:?}; errors: {errors:?}");
    if scenario == Scenario::Complete && (!called || text.is_empty()) {
        return Err(anyhow!("fixture turn must call MCP and stream text; observed {notifications:?}"));
    }
    Ok(Outcome { codex_version: version, thread_id: thread_id.into(), turn_id: turn_id.into(),
        status, text, evidence: source, notifications, mcp_registered: listed, turn_called_mcp: called, thread_read, demo: true })
}

fn has_tool(status: &Value) -> bool {
    status["data"].as_array().is_some_and(|servers| servers.iter().any(|server| {
        server["name"] == "investigation_demo" && server["tools"].get("read_evidence").is_some()
    }))
}

async fn initialized_connection(codex: &Path, home: &Path, version: &str) -> Result<Connection> {
    let mut connection = Connection::start(codex, home, version)?;
    connection.call("initialize", json!({"clientInfo":{"name":"investigation_platform_poc","title":"Investigation Platform PoC","version":"0.1.0"},"capabilities":{"experimentalApi":true}})).await?;
    connection.send(json!({"method":"initialized"})).await?;
    Ok(connection)
}
