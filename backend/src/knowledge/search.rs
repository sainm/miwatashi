use std::{path::PathBuf, process::Stdio, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Semaphore,
};

const VERSION: &str = "2025-06-18";
const MAX_FRAME: usize = 128 * 1024;
const MAX_HITS: usize = 20;
static SLOTS: Semaphore = Semaphore::const_new(4);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Binding {
    project_id: String,
    ref_key: String,
    command: PathBuf,
    #[serde(default)]
    args: Vec<String>,
}

impl Binding {
    pub(super) fn configured(project: &str, key: &str) -> Result<Self, Failure> {
        let config = std::env::var("MIWATASHI_KNOWLEDGE_MCP_BINDINGS")
            .map_err(|_| Failure::Unconfigured)?;
        Self::resolve(&config, project, key)
    }

    fn resolve(config: &str, project: &str, key: &str) -> Result<Self, Failure> {
        if config.len() > 32 * 1024 {
            return Err(Failure::Unconfigured);
        }
        let entries: Vec<Self> = serde_json::from_str(config).map_err(|_| Failure::Unconfigured)?;
        let mut matching = entries.into_iter().filter(|item| item.project_id == project && item.ref_key == key);
        let binding = matching.next().ok_or(Failure::Unconfigured)?;
        if matching.next().is_some() || !binding.command.is_absolute() || binding.args.len() > 16 {
            return Err(Failure::Unconfigured);
        }
        Ok(binding)
    }

    pub(super) async fn search(&self, snapshot: &str, query: &str) -> Result<SourceResults, Failure> {
        let result = self.call_tool("search_knowledge", json!({
            "snapshotKey": snapshot, "query": query, "limit": MAX_HITS,
        })).await?;
        validate_result(result, snapshot)
    }

    pub(super) async fn call_tool(&self, tool: &str, arguments: Value) -> Result<Value, Failure> {
        call_configured(&self.command, &self.args, tool, arguments).await
    }
}

pub(crate) async fn call_configured(
    executable: &std::path::Path, args: &[String], tool: &str, arguments: Value,
) -> Result<Value, Failure> {
    let _permit = SLOTS.try_acquire().map_err(|_| Failure::Busy)?;
    tokio::time::timeout(Duration::from_secs(5), request(executable, args, tool, arguments))
        .await.map_err(|_| Failure::Timeout)?
}

async fn request(executable: &std::path::Path, args: &[String], tool: &str, arguments: Value) -> Result<Value, Failure> {
    // Only an operator-configured program can run; requests cannot change executable or args.
    let mut command = Command::new(executable);
    command.args(args).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::null()).kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| Failure::Unavailable)?;
    let mut rpc = Session {
        input: child.stdin.take().ok_or(Failure::Unavailable)?,
        output: BufReader::new(child.stdout.take().ok_or(Failure::Unavailable)?),
        _child: child,
    };
    let info = rpc.call(1, "initialize", json!({
        "protocolVersion": VERSION, "capabilities": {},
        "clientInfo": {"name": "miwatashi", "version": env!("CARGO_PKG_VERSION")}
    })).await?;
    if info.get("protocolVersion").and_then(Value::as_str) != Some(VERSION)
        || !info.pointer("/capabilities/tools").is_some_and(Value::is_object)
    {
        return Err(Failure::InvalidResponse);
    }
    rpc.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await?;
    rpc.call(2, "tools/call", json!({"name":tool,"arguments":arguments})).await
}

struct Session {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    _child: Child,
}

impl Session {
    async fn send(&mut self, request: Value) -> Result<(), Failure> {
        let mut bytes = serde_json::to_vec(&request).map_err(|_| Failure::InvalidResponse)?;
        bytes.push(b'\n');
        self.input.write_all(&bytes).await.map_err(|_| Failure::Unavailable)?;
        self.input.flush().await.map_err(|_| Failure::Unavailable)
    }

    async fn frame(&mut self) -> Result<Value, Failure> {
        let mut bytes = Vec::new();
        loop {
            let available = self.output.fill_buf().await.map_err(|_| Failure::Unavailable)?;
            if available.is_empty() {
                return Err(Failure::Unavailable);
            }
            let end = available.iter().position(|byte| *byte == b'\n');
            let used = end.map_or(available.len(), |index| index + 1);
            if bytes.len() + used > MAX_FRAME {
                return Err(Failure::InvalidResponse);
            }
            bytes.extend_from_slice(&available[..used]);
            self.output.consume(used);
            if end.is_some() {
                return serde_json::from_slice(&bytes).map_err(|_| Failure::InvalidResponse);
            }
        }
    }

    async fn call(&mut self, id: i64, method: &str, params: Value) -> Result<Value, Failure> {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await?;
        loop {
            let mut frame = self.frame().await?;
            if frame.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
                return Err(Failure::InvalidResponse);
            }
            if let Some(method) = frame.get("method").and_then(Value::as_str) {
                if let Some(request_id) = frame.get("id") {
                    let mut reply = json!({"jsonrpc":"2.0","id":request_id});
                    if method == "ping" {
                        reply["result"] = json!({});
                    } else {
                        reply["error"] = json!({"code":-32601,"message":"Unsupported client method"});
                    }
                    self.send(reply).await?;
                }
                continue;
            }
            if frame.get("id").and_then(Value::as_i64) != Some(id) {
                return Err(Failure::InvalidResponse);
            }
            if frame.get("error").is_some() {
                return Err(Failure::Unavailable);
            }
            return frame.as_object_mut().and_then(|record| record.remove("result"))
                .ok_or(Failure::InvalidResponse);
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Hit {
    pub(crate) source_id: String,
    title: String,
    pub(crate) locator: String,
    pub(crate) excerpt: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceResults {
    snapshot_key: String,
    pub(crate) hits: Vec<Hit>,
    #[serde(default)]
    pub(crate) source_gaps: Vec<SourceGap>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceGap {
    pub(crate) source_id: String,
    pub(crate) related_source_id: Option<String>,
    pub(crate) reason: SourceGapReason,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceGapReason {
    SourceUnavailable,
    Timeout,
    PermissionDenied,
}

impl SourceGapReason {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::SourceUnavailable => "取得不可",
            Self::Timeout => "取得時間切れ",
            Self::PermissionDenied => "利用権限なし",
        }
    }
}

pub(crate) fn structured_content(result: Value) -> Result<Value, Failure> {
    match result.get("isError") {
        Some(Value::Bool(true)) => return Err(Failure::Unavailable),
        Some(Value::Bool(false)) | None => {}
        _ => return Err(Failure::InvalidResponse),
    }
    result.get("structuredContent").cloned().ok_or(Failure::InvalidResponse)
}

fn validate_result(result: Value, snapshot: &str) -> Result<SourceResults, Failure> {
    let contents = structured_content(result)?;
    let output: SourceResults = serde_json::from_value(contents).map_err(|_| Failure::InvalidResponse)?;
    if output.snapshot_key != snapshot || output.hits.len() > MAX_HITS || output.hits.iter().any(|hit| {
        !valid(&hit.source_id, 200) || !valid(&hit.title, 200)
            || !valid(&hit.locator, 400) || !valid(&hit.excerpt, 4000)
    }) {
        return Err(Failure::InvalidResponse);
    }
    // A partial response cannot declare the same source both retrieved and unavailable.
    // A related source identifies the available side of an unconfirmed relationship.
    let mut unavailable = std::collections::HashSet::new();
    if output.source_gaps.len() > 8 || output.source_gaps.iter().any(|gap| {
        !valid_source_scope(&gap.source_id)
            || !unavailable.insert(gap.source_id.as_str())
            || output.hits.iter().any(|hit| hit.source_id == gap.source_id)
            || gap.related_source_id.as_ref().is_some_and(|id| {
                !valid_source_scope(id) || !output.hits.iter().any(|hit| &hit.source_id == id)
            })
    }) {
        return Err(Failure::InvalidResponse);
    }
    Ok(output)
}

fn valid_source_scope(value: &str) -> bool {
    valid(value, 120) && value == value.trim() && !value.chars().any(char::is_control)
}

pub(super) fn valid(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max
        && !value.chars().any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unconfigured,
    Unavailable,
    Timeout,
    InvalidResponse,
    Busy,
}

impl Failure {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Unconfigured => "mcp_unconfigured",
            Self::Unavailable => "mcp_unavailable",
            Self::Timeout => "mcp_timeout",
            Self::InvalidResponse => "mcp_invalid_response",
            Self::Busy => "mcp_busy",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_requires_project_and_key_match_absolute_path_and_no_duplicates() {
        let config = r#"[{"projectId":"cis","refKey":"docs","command":"/opt/knowledge"}]"#;
        assert!(Binding::resolve(config, "cis", "docs").is_ok());
        for (config, project, key) in [
            (config, "other", "docs"), (config, "cis", "other"),
            (r#"[{"projectId":"cis","refKey":"docs","command":"knowledge"}]"#, "cis", "docs"),
        ] {
            assert!(matches!(Binding::resolve(config, project, key), Err(Failure::Unconfigured)));
        }
        let duplicate = format!("[{0},{0}]", config.trim_matches(|ch| ch == '[' || ch == ']'));
        assert!(matches!(Binding::resolve(&duplicate, "cis", "docs"), Err(Failure::Unconfigured)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_peer_distinguishes_found_zero_hits_and_unavailable_for_the_same_query() {
        let binding = Binding {
            project_id: "cis".into(), ref_key: "local".into(),
            command: PathBuf::from(format!("{}/tests/fixtures/knowledge-mcp.py", env!("CARGO_MANIFEST_DIR"))),
            args: Vec::new(),
        };
        let query = "入力チェックはどこですか。";
        let hits = binding.search("synthetic-complete", query).await.unwrap();
        assert_eq!(hits.hits.len(), 3);
        assert_eq!(hits.hits[0].locator, "screen.jsp:1");
        assert!(binding.search("synthetic-empty", query).await.unwrap().hits.is_empty());
        assert!(matches!(binding.search("synthetic-unavailable", query).await, Err(Failure::Unavailable)));
        assert!(matches!(binding.search("synthetic-wrong-snapshot", query).await, Err(Failure::InvalidResponse)));
    }

    #[test]
    fn partial_search_preserves_hits_and_rejects_inconsistent_coverage() {
        let mut outcome = json!({"structuredContent":{
            "snapshotKey":"r1", "hits":[{"sourceId":"Check.java","title":"Java","locator":"Check.java:1","excerpt":"call"}],
            "sourceGaps":[{"sourceId":"schema.sql","relatedSourceId":"Check.java","reason":"source_unavailable"}]
        }});
        let valid = validate_result(outcome.clone(), "r1").unwrap();
        assert_eq!(valid.hits.len(), 1);
        assert_eq!(valid.source_gaps[0].source_id, "schema.sql");
        let root = &mut outcome["structuredContent"];
        let valid_gap = root["sourceGaps"][0].clone();
        root["sourceGaps"] = json!([valid_gap.clone(), valid_gap.clone()]);
        assert!(matches!(validate_result(outcome.clone(), "r1"), Err(Failure::InvalidResponse)));
        outcome["structuredContent"]["sourceGaps"] = json!([valid_gap]);
        outcome["structuredContent"]["sourceGaps"][0]["sourceId"] = json!("Check.java");
        assert!(matches!(validate_result(outcome.clone(), "r1"), Err(Failure::InvalidResponse)));
        outcome["structuredContent"]["sourceGaps"][0]["sourceId"] = json!("schema.sql");
        outcome["structuredContent"]["sourceGaps"][0]["relatedSourceId"] = json!("missing.java");
        assert!(matches!(validate_result(outcome.clone(), "r1"), Err(Failure::InvalidResponse)));
        outcome["structuredContent"]["sourceGaps"][0]["relatedSourceId"] = Value::Null;
        outcome["structuredContent"]["hits"] = json!([]);
        let no_hits = validate_result(outcome, "r1").unwrap();
        assert!(no_hits.hits.is_empty());
        assert_eq!(no_hits.source_gaps.len(), 1);
    }

    #[test]
    fn invalid_snapshot_and_failed_calls_do_not_become_zero_hits() {
        let result = json!({"structuredContent":{"snapshotKey":"r1","hits":[]}});
        assert!(validate_result(result.clone(), "r1").unwrap().hits.is_empty());
        assert!(matches!(validate_result(result, "r2"), Err(Failure::InvalidResponse)));
        assert!(matches!(validate_result(json!({"isError":true}), "r1"), Err(Failure::Unavailable)));
    }
}
