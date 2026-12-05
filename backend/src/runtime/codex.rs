use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use super::{
    CancellationSignal, ExecutionFailure, ExecutionInput, ExecutionOutput, FindingDraft, LocalEvidenceRef,
    ProgressSink, Target, MAX_EVIDENCE_PER_FINDING, MAX_FINDINGS, MAX_OPEN_QUESTIONS, MAX_OPEN_QUESTION_CHARS,
    MAX_RATIONALE_CHARS,
};
use crate::runs::{SourceText, Store};

const PROMPT_SOURCE_CHARS: usize = 120_000;
const PROMPT_LINE_CHARS: usize = 4000;
const RESULT_KINDS: [&str; 4] = ["findings_proposed", "insufficient_evidence", "no_match", "source_unavailable"];
const TARGET_KINDS: [&str; 3] = ["business_process", "business_rule", "technical_asset"];
const IMPACT_STATES: [&str; 4] = ["impact", "no_impact", "unknown", "not_examined"];

#[derive(Clone)]
pub struct CodexAdapter {
    store: Store,
    binary: String,
    model: Option<String>,
    home: Option<String>,
    version: String,
    timeout: Duration,
}

impl CodexAdapter {
    pub fn from_env(store: Store) -> Self {
        let binary = std::env::var("MIWATASHI_CODEX_BIN").unwrap_or_else(|_| "codex".to_owned());
        let model = std::env::var("MIWATASHI_CODEX_MODEL")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let home = std::env::var("MIWATASHI_CODEX_HOME")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let timeout = std::env::var("MIWATASHI_CODEX_TIMEOUT_SECS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .map(Duration::from_secs)
            .unwrap_or(Duration::from_secs(300));
        let version = detect_version(&binary);
        Self {
            store,
            binary,
            model,
            home,
            version,
            timeout,
        }
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub async fn execute(
        &self,
        input: &ExecutionInput,
        progress: &ProgressSink,
        _cancellation: &CancellationSignal,
    ) -> Result<ExecutionOutput, ExecutionFailure> {
        progress.report("plan", "調査計画を作成する").await?;
        let sources = self
            .store
            .read_source_versions(&input.project_id, &input.pinned_source_ids)
            .await
            .map_err(|_| ExecutionFailure::StorageFailed)?;
        let (prompt, scopes) = build_prompt(input, &sources);
        let schema = output_schema();
        let message = match tokio::time::timeout(self.timeout, self.run_turn(&prompt, &schema, progress)).await {
            Ok(result) => result?,
            Err(_) => return Err(ExecutionFailure::Timeout),
        };
        progress.report("verify", "出典の行を照合する").await?;
        let output = parse_output(&message, &sources, scopes)?;
        progress.report("findings", "所見案を確定する").await?;
        Ok(output)
    }

    async fn run_turn(
        &self,
        prompt: &str,
        schema: &Value,
        progress: &ProgressSink,
    ) -> Result<String, ExecutionFailure> {
        let mut session = Session::spawn(&self.binary, self.home.as_deref()).await?;
        session.initialize().await?;
        let thread_id = session.start_thread(self.model.as_deref()).await?;
        session.start_turn(&thread_id, prompt, schema).await?;
        session.await_agent_message(progress).await
    }
}

struct Session {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    stdout: Lines<BufReader<ChildStdout>>,
    next_id: i64,
}

impl Session {
    async fn spawn(binary: &str, home: Option<&str>) -> Result<Self, ExecutionFailure> {
        let mut command = Command::new(binary);
        command
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(home) = home {
            command.env("CODEX_HOME", home);
        }
        let mut child = command.spawn().map_err(|error| {
            eprintln!("codex app-server spawn failure: {error}");
            ExecutionFailure::Unavailable
        })?;
        let stdin = child.stdin.take().ok_or(ExecutionFailure::Unavailable)?;
        let stdout = child.stdout.take().ok_or(ExecutionFailure::Unavailable)?;
        Ok(Self {
            child,
            stdin: BufWriter::new(stdin),
            stdout: BufReader::new(stdout).lines(),
            next_id: 1,
        })
    }

    async fn send(&mut self, value: &Value) -> Result<(), ExecutionFailure> {
        let mut line = serde_json::to_string(value).map_err(|_| ExecutionFailure::InvalidOutput)?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| ExecutionFailure::Unavailable)?;
        self.stdin.flush().await.map_err(|_| ExecutionFailure::Unavailable)
    }

    async fn read(&mut self) -> Result<Value, ExecutionFailure> {
        loop {
            let Some(line) = self.stdout.next_line().await.map_err(|_| ExecutionFailure::Unavailable)? else {
                eprintln!("codex app-server closed the connection");
                return Err(ExecutionFailure::Unavailable);
            };
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(&line) {
                return Ok(value);
            }
        }
    }

    async fn reject(&mut self, id: &Value) -> Result<(), ExecutionFailure> {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": "unsupported" }
        }))
        .await
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, ExecutionFailure> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        loop {
            let message = self.read().await?;
            if message.get("id").and_then(Value::as_i64) == Some(id) {
                if let Some(error) = message.get("error") {
                    eprintln!("codex app-server {method} error: {error}");
                    return Err(ExecutionFailure::Unavailable);
                }
                return message.get("result").cloned().ok_or(ExecutionFailure::Unavailable);
            }
            if message.get("method").is_some() {
                if let Some(request_id) = message.get("id") {
                    let request_id = request_id.clone();
                    self.reject(&request_id).await?;
                }
            }
        }
    }

    async fn initialize(&mut self) -> Result<(), ExecutionFailure> {
        self.call(
            "initialize",
            json!({ "clientInfo": { "name": "miwatashi", "version": env!("CARGO_PKG_VERSION") } }),
        )
        .await?;
        self.send(&json!({ "jsonrpc": "2.0", "method": "initialized" })).await
    }

    async fn start_thread(&mut self, model: Option<&str>) -> Result<String, ExecutionFailure> {
        let mut params = json!({
            "ephemeral": true,
            "sandbox": "read-only",
            "approvalPolicy": "never",
            "cwd": working_directory(),
        });
        if let Some(model) = model {
            params["model"] = Value::String(model.to_owned());
        }
        let result = self.call("thread/start", params).await?;
        result
            .get("thread")
            .and_then(|thread| thread.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(ExecutionFailure::Unavailable)
    }

    async fn start_turn(&mut self, thread_id: &str, prompt: &str, schema: &Value) -> Result<(), ExecutionFailure> {
        self.call(
            "turn/start",
            json!({
                "threadId": thread_id,
                "input": [{ "type": "text", "text": prompt }],
                "outputSchema": schema,
            }),
        )
        .await?;
        Ok(())
    }

    async fn await_agent_message(&mut self, progress: &ProgressSink) -> Result<String, ExecutionFailure> {
        let mut message = None;
        let mut reported = false;
        loop {
            let value = self.read().await?;
            if value.get("method").is_none() {
                continue;
            }
            if let Some(request_id) = value.get("id") {
                let request_id = request_id.clone();
                self.reject(&request_id).await?;
                continue;
            }
            let method = value.get("method").and_then(Value::as_str).unwrap_or_default();
            let params = value.get("params").cloned().unwrap_or(Value::Null);
            match method {
                "item/started" => {
                    if !reported {
                        reported = true;
                        progress.report("search", "資料の範囲を読み取る").await?;
                    }
                }
                "item/completed" => {
                    let item = params.get("item");
                    if item.and_then(|item| item.get("type")).and_then(Value::as_str) == Some("agentMessage") {
                        if let Some(text) = item.and_then(|item| item.get("text")).and_then(Value::as_str) {
                            message = Some(text.to_owned());
                        }
                    }
                }
                "error" => {
                    if !params.get("willRetry").and_then(Value::as_bool).unwrap_or(false) {
                        eprintln!("codex app-server turn error: {}", params.get("error").unwrap_or(&Value::Null));
                        return Err(ExecutionFailure::Unavailable);
                    }
                }
                "turn/completed" => {
                    let status = params
                        .get("turn")
                        .and_then(|turn| turn.get("status"))
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if status != "completed" {
                        eprintln!("codex app-server turn finished with status {status}");
                        return Err(ExecutionFailure::Unavailable);
                    }
                    break;
                }
                _ => {}
            }
        }
        let _ = self.child.start_kill();
        message.ok_or(ExecutionFailure::InvalidOutput)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    result_kind: String,
    #[serde(default)]
    open_questions: Vec<String>,
    #[serde(default)]
    evidence: Vec<EvidencePayload>,
    #[serde(default)]
    findings: Vec<FindingPayload>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvidencePayload {
    source_id: i64,
    line: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FindingPayload {
    target: Target,
    impact_state: String,
    rationale: String,
    #[serde(default)]
    open_questions: Vec<String>,
    #[serde(default)]
    evidence: Vec<EvidencePayload>,
}

fn detect_version(binary: &str) -> String {
    std::process::Command::new(binary)
        .arg("--version")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn working_directory() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

fn build_prompt(input: &ExecutionInput, sources: &[SourceText]) -> (String, Vec<String>) {
    let mut prompt = String::new();
    prompt.push_str("あなたは業務影響調査のアシスタントです。次の問いについて、与えた資料だけを根拠に調査結果を JSON で返してください。\n\n");
    prompt.push_str(&format!("件名: {}\n問い: {}\n", input.title, input.objective));
    if let Some(engine) = &input.engine {
        prompt.push_str(&format!(
            "調査方針 (Engine 版 {}): {}\n予算: {}\n",
            engine.release_id, engine.content, engine.budget
        ));
    }
    prompt.push_str("\n規則:\n");
    prompt.push_str("- 出力は JSON のみ。説明文やコードフェンスを付けない。\n");
    prompt.push_str("- 出典は下の資料の ID と行番号だけを使う。読んでいない行を引用しない。\n");
    prompt.push_str("- 業務影響を確認できない場合は impactState を unknown または not_examined にし、確認できない点を openQuestions に残す。\n");
    prompt.push_str("- 資料にない内容を断定しない。\n");
    prompt.push_str("- findings の各項目には evidence を 1 件以上付ける。\n");
    prompt.push_str("- 資料が足りない場合は resultKind を source_unavailable または insufficient_evidence にする。\n");
    let mut scopes = Vec::new();
    let mut budget = PROMPT_SOURCE_CHARS;
    for source in sources {
        if budget == 0 {
            break;
        }
        let mut block = format!("\n### 資料 ID={} 名前={}\n", source.id, source.name);
        for (index, line) in source.content.lines().enumerate() {
            if budget == 0 {
                break;
            }
            let text: String = line.chars().take(PROMPT_LINE_CHARS).collect();
            let entry = format!("{}: {}\n", index + 1, text);
            let cost = entry.chars().count();
            if cost > budget {
                break;
            }
            budget -= cost;
            block.push_str(&entry);
        }
        scopes.push(source.name.clone());
        prompt.push_str(&block);
    }
    (prompt, scopes)
}

fn output_schema() -> Value {
    let evidence = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["sourceId", "line"],
        "properties": {
            "sourceId": { "type": "integer" },
            "line": { "type": "integer", "minimum": 1 }
        }
    });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["resultKind", "openQuestions", "evidence", "findings"],
        "properties": {
            "resultKind": { "type": "string", "enum": RESULT_KINDS },
            "openQuestions": { "type": "array", "items": { "type": "string" } },
            "evidence": { "type": "array", "items": evidence.clone() },
            "findings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["target", "impactState", "rationale", "openQuestions", "evidence"],
                    "properties": {
                        "target": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["kind", "label"],
                            "properties": {
                                "kind": { "type": "string", "enum": TARGET_KINDS },
                                "label": { "type": "string" },
                                "domainId": { "type": ["string", "null"] },
                                "processId": { "type": ["string", "null"] },
                                "roleIds": { "type": ["array", "null"], "items": { "type": "string" } },
                                "assetRef": { "type": ["string", "null"] }
                            }
                        },
                        "impactState": { "type": "string", "enum": IMPACT_STATES },
                        "rationale": { "type": "string" },
                        "openQuestions": { "type": "array", "items": { "type": "string" } },
                        "evidence": { "type": "array", "items": evidence }
                    }
                }
            }
        }
    })
}

fn strip_fence(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let body = rest.split_once('\n').map(|(_, value)| value).unwrap_or(rest);
        return body.trim().trim_end_matches("```").trim();
    }
    trimmed
}

fn valid_questions(questions: &[String]) -> bool {
    questions.len() <= MAX_OPEN_QUESTIONS
        && questions
            .iter()
            .all(|question| !question.trim().is_empty() && question.chars().count() <= MAX_OPEN_QUESTION_CHARS)
}

fn resolve(items: &[EvidencePayload], sources: &[SourceText]) -> Result<Vec<LocalEvidenceRef>, ExecutionFailure> {
    let mut refs: Vec<LocalEvidenceRef> = Vec::new();
    for item in items {
        let source = sources
            .iter()
            .find(|source| source.id == item.source_id)
            .ok_or(ExecutionFailure::InvalidOutput)?;
        let total = source.content.lines().count() as i64;
        if item.line < 1 || item.line > total {
            return Err(ExecutionFailure::InvalidOutput);
        }
        if refs
            .iter()
            .any(|existing| existing.source_id == item.source_id && existing.line == item.line)
        {
            continue;
        }
        refs.push(LocalEvidenceRef {
            source_id: item.source_id,
            line: item.line,
        });
    }
    Ok(refs)
}

pub fn parse_output(
    text: &str,
    sources: &[SourceText],
    scopes: Vec<String>,
) -> Result<ExecutionOutput, ExecutionFailure> {
    let payload: Payload = serde_json::from_str(strip_fence(text)).map_err(|_| ExecutionFailure::InvalidOutput)?;
    if !RESULT_KINDS.contains(&payload.result_kind.as_str()) || !valid_questions(&payload.open_questions) {
        return Err(ExecutionFailure::InvalidOutput);
    }
    if payload.findings.len() > MAX_FINDINGS {
        return Err(ExecutionFailure::InvalidOutput);
    }
    let mut evidence_refs = resolve(&payload.evidence, sources)?;
    let mut findings = Vec::new();
    for item in &payload.findings {
        if !TARGET_KINDS.contains(&item.target.kind.as_str())
            || item.target.label.trim().is_empty()
            || !IMPACT_STATES.contains(&item.impact_state.as_str())
            || item.rationale.trim().is_empty()
            || item.rationale.chars().count() > MAX_RATIONALE_CHARS
            || !valid_questions(&item.open_questions)
        {
            return Err(ExecutionFailure::InvalidOutput);
        }
        let refs = resolve(&item.evidence, sources)?;
        if refs.is_empty() || refs.len() > MAX_EVIDENCE_PER_FINDING {
            return Err(ExecutionFailure::InvalidOutput);
        }
        for reference in &refs {
            if !evidence_refs
                .iter()
                .any(|existing| existing.source_id == reference.source_id && existing.line == reference.line)
            {
                evidence_refs.push(*reference);
            }
        }
        findings.push(FindingDraft {
            target: item.target.clone(),
            impact_state: item.impact_state.clone(),
            rationale: item.rationale.clone(),
            open_questions: item.open_questions.clone(),
            evidence_refs: refs,
        });
    }
    Ok(ExecutionOutput {
        result_kind: payload.result_kind,
        findings,
        evidence_refs,
        examined_scopes: scopes,
        open_questions: payload.open_questions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> Vec<SourceText> {
        vec![SourceText {
            id: 7,
            name: "受付.txt".to_owned(),
            content: "受付番号の入力\n担当の確認\n締切の記録\n".to_owned(),
        }]
    }

    fn scopes() -> Vec<String> {
        vec!["受付.txt".to_owned()]
    }

    fn payload() -> String {
        json!({
            "resultKind": "findings_proposed",
            "openQuestions": ["後続工程への影響は未確認。"],
            "evidence": [{ "sourceId": 7, "line": 2 }],
            "findings": [{
                "target": { "kind": "business_process", "label": "受付内容の入力" },
                "impactState": "unknown",
                "rationale": "担当の確認が必要。",
                "openQuestions": ["担当の確定は人の確認が必要。"],
                "evidence": [{ "sourceId": 7, "line": 2 }]
            }]
        })
        .to_string()
    }

    #[test]
    fn accepts_verified_payload() {
        let output = parse_output(&payload(), &sources(), scopes()).expect("valid payload");
        assert_eq!(output.result_kind, "findings_proposed");
        assert_eq!(output.findings.len(), 1);
        assert_eq!(output.findings[0].evidence_refs.len(), 1);
        assert_eq!(output.evidence_refs.len(), 1);
        assert_eq!(output.examined_scopes, scopes());
    }

    #[test]
    fn strips_code_fence() {
        let text = format!("```json\n{}\n```", payload());
        let output = parse_output(&text, &sources(), scopes()).expect("fenced payload");
        assert_eq!(output.findings.len(), 1);
    }

    #[test]
    fn rejects_unknown_source() {
        let text = payload().replace("\"sourceId\":7", "\"sourceId\":99");
        assert!(matches!(
            parse_output(&text, &sources(), scopes()),
            Err(ExecutionFailure::InvalidOutput)
        ));
    }

    #[test]
    fn rejects_line_out_of_range() {
        let text = payload().replace("\"line\":2", "\"line\":9");
        assert!(matches!(
            parse_output(&text, &sources(), scopes()),
            Err(ExecutionFailure::InvalidOutput)
        ));
    }

    #[test]
    fn rejects_finding_without_evidence() {
        let text = json!({
            "resultKind": "findings_proposed",
            "openQuestions": [],
            "evidence": [{ "sourceId": 7, "line": 2 }],
            "findings": [{
                "target": { "kind": "business_process", "label": "受付内容の入力" },
                "impactState": "unknown",
                "rationale": "担当の確認が必要。",
                "openQuestions": [],
                "evidence": []
            }]
        })
        .to_string();
        assert!(matches!(
            parse_output(&text, &sources(), scopes()),
            Err(ExecutionFailure::InvalidOutput)
        ));
    }

    #[test]
    fn rejects_too_many_findings() {
        let single = json!({
            "target": { "kind": "business_process", "label": "受付内容の入力" },
            "impactState": "unknown",
            "rationale": "担当の確認が必要。",
            "openQuestions": [],
            "evidence": [{ "sourceId": 7, "line": 1 }]
        });
        let findings: Vec<Value> = (0..(MAX_FINDINGS + 1)).map(|_| single.clone()).collect();
        let text = json!({
            "resultKind": "findings_proposed",
            "openQuestions": [],
            "evidence": [{ "sourceId": 7, "line": 1 }],
            "findings": findings
        })
        .to_string();
        assert!(matches!(
            parse_output(&text, &sources(), scopes()),
            Err(ExecutionFailure::InvalidOutput)
        ));
    }

    #[test]
    fn rejects_unknown_result_kind() {
        let text = payload().replace("findings_proposed", "impact_confirmed");
        assert!(matches!(
            parse_output(&text, &sources(), scopes()),
            Err(ExecutionFailure::InvalidOutput)
        ));
    }

    #[test]
    fn prompt_carries_line_numbers_and_engine() {
        let input = ExecutionInput {
            run_id: 1,
            execution_id: 2,
            project_id: "p".to_owned(),
            title: "件名".to_owned(),
            objective: "問い".to_owned(),
            pinned_source_ids: vec![7],
            engine: Some(super::super::EngineSpec {
                release_id: 3,
                content: json!({ "perspectives": ["業務工程"] }),
                budget: json!({ "maxFindings": 10 }),
            }),
        };
        let (prompt, scopes) = build_prompt(&input, &sources());
        assert!(prompt.contains("1: 受付番号の入力"));
        assert!(prompt.contains("3: 締切の記録"));
        assert!(prompt.contains("調査方針"));
        assert_eq!(scopes, vec!["受付.txt".to_owned()]);
    }
}
