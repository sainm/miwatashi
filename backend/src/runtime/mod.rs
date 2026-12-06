pub(crate) mod budget;
pub mod codex;
pub mod fixture;
pub(crate) mod local_search;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use crate::runs::Store;

pub const MAX_SOURCES_PER_EXECUTION: usize = 32;
pub const MAX_EXTERNAL_EVIDENCE_PER_EXECUTION: usize = 8;
pub const MAX_FINDINGS: usize = 10;
pub const MAX_EVIDENCE_PER_FINDING: usize = 20;
pub const MAX_OPEN_QUESTIONS: usize = 10;
pub const MAX_RATIONALE_CHARS: usize = 2000;
pub const MAX_OPEN_QUESTION_CHARS: usize = 400;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckEvidence {
    Document,
    RunLog,
    Configuration,
    OwnerConfirmation,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PlanCheck {
    pub question: String,
    pub evidence_needed: CheckEvidence,
}

pub(crate) struct PlanProgress {
    pub task_order: Vec<String>,
    pub proposed_checks: Vec<PlanCheck>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Target {
    pub kind: String,
    pub label: String,
    #[serde(rename = "domainId", skip_serializing_if = "Option::is_none")]
    pub domain_id: Option<String>,
    #[serde(rename = "processId", skip_serializing_if = "Option::is_none")]
    pub process_id: Option<String>,
    #[serde(rename = "roleIds", skip_serializing_if = "Option::is_none")]
    pub role_ids: Option<Vec<String>>,
    #[serde(rename = "assetRef", skip_serializing_if = "Option::is_none")]
    pub asset_ref: Option<String>,
}

#[derive(Clone, Debug)]
pub struct EngineSpec {
    pub release_id: i64,
    pub content: serde_json::Value,
    pub budget: serde_json::Value,
}

pub struct ExecutionInput {
    pub(crate) assets: crate::runs::engine_assets::ResolvedAssets,
    pub(crate) mcp_hint: Option<crate::runs::readonly_mcp::Hint>,
    pub(crate) model_only: bool,
    pub(crate) plan: crate::runs::plan::InvestigationPlan,
    pub run_id: i64,
    pub execution_id: i64,
    pub project_id: String,
    pub title: String,
    pub objective: String,
    pub pinned_source_ids: Vec<i64>,
    pub external_evidence: Vec<PinnedExternalEvidence>,
    pub(crate) external_source_gaps: Vec<crate::knowledge::search::SourceGap>,
    pub engine: Option<EngineSpec>,
}

#[derive(Debug)]
pub struct PinnedExternalEvidence {
    pub id: i64,
    pub snapshot_id: i64,
    pub snapshot_key: String,
    pub source_id: String,
    pub locator: String,
    pub excerpt: String,
    pub content_hash: String,
}

// Internal prompt IDs: positive for a local source version, negative for a
// verified external quote. For external quotes line=1 denotes the whole quote.
#[derive(Clone, Copy)]
pub struct EvidenceRef {
    pub source_id: i64,
    pub line: i64,
}

/// 実際にモデルへ渡した固定資料版と、1 始まりの行範囲。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExaminedScope {
    pub source_id: i64,
    pub first_line: i64,
    pub lines: i64,
}

impl ExaminedScope {
    pub fn full(source_id: i64, content: &str) -> Self {
        Self {
            source_id,
            first_line: 1,
            lines: content.lines().count() as i64,
        }
    }

    pub fn covers(&self, reference: &EvidenceRef) -> bool {
        reference.source_id == self.source_id && reference.line >= self.first_line && reference.line - self.first_line < self.lines
    }
}

pub fn scope_covers(scopes: &[ExaminedScope], reference: &EvidenceRef) -> bool {
    scopes.iter().any(|scope| scope.covers(reference))
}

pub struct FindingDraft {
    pub target: Target,
    pub impact_state: String,
    pub rationale: String,
    pub open_questions: Vec<String>,
    pub evidence_refs: Vec<EvidenceRef>,
}

pub struct ExecutionOutput {
    pub result_kind: String,
    pub findings: Vec<FindingDraft>,
    pub evidence_refs: Vec<EvidenceRef>,
    pub examined_scopes: Vec<String>,
    /// 出典として引用してよい範囲。保存時の再検証に使う。
    pub evidence_scopes: Vec<ExaminedScope>,
    pub open_questions: Vec<String>,
}

#[derive(Debug)]
pub enum ExecutionFailure {
    Unavailable,
    Timeout,
    Interrupted,
    InvalidOutput,
    UnsupportedAsset,
    StorageFailed,
}

impl ExecutionFailure {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unavailable => "engine_unavailable",
            Self::Timeout => "engine_timeout",
            Self::Interrupted => "engine_interrupted",
            Self::InvalidOutput => "engine_invalid_output",
            Self::UnsupportedAsset => "engine_asset_unsupported",
            Self::StorageFailed => "storage_failed",
        }
    }
}

#[derive(Clone)]
pub struct CancellationSignal {
    flag: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl CancellationSignal {
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    pub async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// 実行レコードを持たない呼び出し（Evals）で、報告されたタスク種別を後から読むための記録。
#[derive(Clone, Default)]
pub struct StageLog {
    kinds: Arc<Mutex<Vec<String>>>,
    local_search: Arc<Mutex<Option<local_search::SearchTrace>>>,
}

impl StageLog {
    fn push(&self, stage: &str) {
        self.kinds
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(stage.to_owned());
    }

    /// 報告されたタスク種別を報告順に重複を除いて返す。
    pub fn kinds(&self) -> Vec<String> {
        let mut kinds = self.kinds.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        kinds.dedup();
        kinds
    }
    pub(crate) fn local_search(&self) -> Option<local_search::SearchTrace> {
        self.local_search.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

}

enum Sink {
    Execution {
        store: Store,
        run_id: i64,
        execution_id: i64,
    },
    Recording {
        stages: StageLog,
    },
}

pub struct ProgressSink {
    sink: Sink,
    cancellation: CancellationSignal,
}

impl ProgressSink {
    pub fn new(store: Store, input: &ExecutionInput, cancellation: CancellationSignal) -> Self {
        Self {
            sink: Sink::Execution {
                store,
                run_id: input.run_id,
                execution_id: input.execution_id,
            },
            cancellation,
        }
    }

    /// 実行レコードを作らない呼び出し用。進捗は保存せず、停止要求だけを見る。
    pub fn recording(cancellation: CancellationSignal) -> (Self, StageLog) {
        let stages = StageLog::default();
        (
            Self {
                sink: Sink::Recording {
                    stages: stages.clone(),
                },
                cancellation,
            },
            stages,
        )
    }

    pub async fn report(&self, stage: &str, message: &str) -> Result<(), ExecutionFailure> {
        self.report_details(stage, message, None, None, None).await
    }

    pub(crate) async fn report_plan_order(
        &self, stage: &str, message: &str, tasks: &[crate::runs::plan::PlanTask], checks: &[PlanCheck],
    ) -> Result<(), ExecutionFailure> {
        let plan = PlanProgress {
            task_order: tasks.iter().map(|task| task.label.chars().take(200).collect()).collect(),
            proposed_checks: checks.to_vec(),
        };
        self.report_details(stage, message, Some(&plan), None, None).await
    }

    pub(crate) async fn report_local_search(
        &self, trace: &local_search::SearchTrace,
    ) -> Result<(), ExecutionFailure> {
        let message = match trace.state {
            "matched" => "固定したローカル資料で該当行を検出しました。",
            "no_match" => "固定したローカル資料を検索し、該当行は 0 件でした。",
            "not_selected" => "検索対象のローカル資料は選択されていません。",
            "limited" => "固定資料を検索しましたが、一部の行または観点は上限のため対象外です。",
            _ => "固定したローカル資料を取得できません。",
        };
        self.report_details("local_search", message, None, Some(trace), None).await
    }

    pub(crate) async fn report_budget(
        &self, message: &str, trace: &budget::BudgetTrace,
    ) -> Result<(), ExecutionFailure> {
        self.report_details("runtime_budget", message, None, None, Some(trace)).await
    }

    async fn report_details(
        &self, stage: &str, message: &str, plan: Option<&PlanProgress>, search: Option<&local_search::SearchTrace>, budget: Option<&budget::BudgetTrace>,
    ) -> Result<(), ExecutionFailure> {
        if self.cancellation.is_cancelled() {
            return Err(ExecutionFailure::Interrupted);
        }
        match &self.sink {
            Sink::Execution {
                store,
                run_id,
                execution_id,
            } => {
                let status = store
                    .execution_status(*execution_id)
                    .await
                    .map_err(|_| ExecutionFailure::StorageFailed)?;
                if status.as_deref() != Some("running") {
                    return Err(ExecutionFailure::Interrupted);
                }
                store
                    .append_execution_progress(*run_id, *execution_id, stage, message, plan, search, budget)
                    .await
                    .map_err(|_| ExecutionFailure::StorageFailed)
            }
            Sink::Recording { stages } => {
                stages.push(stage);
                if let Some(search) = search {
                    *stages.local_search.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(search.clone());
                }
                Ok(())
            }
        }
    }
}

#[derive(Clone)]
pub enum Adapter {
    Fixture(fixture::FixtureAdapter),
    Failures(fixture::FailureAdapter),
    Codex(codex::CodexAdapter),
}

impl Adapter {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Fixture(_) => "fixture",
            Self::Failures(_) => "fixture-failures",
            Self::Codex(_) => "codex-app-server",
        }
    }

    pub fn version(&self) -> String {
        match self {
            Self::Fixture(_) | Self::Failures(_) => "1".to_owned(),
            Self::Codex(adapter) => adapter.version().to_owned(),
        }
    }

    /// Internal release-proof identity, never written to client-visible JSON.
    pub(crate) fn gate_fingerprint(&self) -> Option<String> {
        match self {
            Self::Codex(adapter) => adapter.gate_fingerprint(),
            // Explicitly synthetic. It can never match a Codex proof.
            Self::Fixture(_) => Some("fixture-v1".to_owned()),
            Self::Failures(_) => None,
        }
    }

    pub fn mode(&self) -> &'static str {
        match self {
            Self::Fixture(_) | Self::Failures(_) => "fixture",
            Self::Codex(_) => "connected",
        }
    }

    pub(crate) fn accepts_agent_model(&self, name: &str) -> bool {
        match self {
            Self::Codex(adapter) => adapter.accepts_agent_model(name),
            _ => false,
        }
    }

    pub async fn generate_json(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
    ) -> Result<serde_json::Value, ExecutionFailure> {
        match self {
            Self::Codex(adapter) => adapter.generate_json(prompt, schema, false).await,
            Self::Fixture(_) | Self::Failures(_) => Err(ExecutionFailure::Unavailable),
        }
    }

    pub(crate) async fn generate_text_only_json(
        &self, prompt: &str, schema: &serde_json::Value,
    ) -> Result<serde_json::Value, ExecutionFailure> {
        match self {
            Self::Codex(adapter) => adapter.generate_json(prompt, schema, true).await,
            _ => Err(ExecutionFailure::Unavailable),
        }
    }

    pub async fn execute(
        &self,
        input: &ExecutionInput,
        progress: &ProgressSink,
        cancellation: &CancellationSignal,
    ) -> Result<ExecutionOutput, ExecutionFailure> {
        if input.assets.agent.is_some() && !matches!(self, Self::Codex(_)) {
            return Err(ExecutionFailure::UnsupportedAsset);
        }
        match self {
            Self::Fixture(adapter) => adapter.execute(input, progress, cancellation).await,
            Self::Failures(adapter) => adapter.execute(input, progress, cancellation).await,
            Self::Codex(adapter) => adapter.execute(input, progress, cancellation).await,
        }
    }
}

pub fn adapter_from_env(store: Store) -> Option<Adapter> {
    match std::env::var("MIWATASHI_EXECUTION_ADAPTER").ok().as_deref() {
        Some("fixture") => Some(Adapter::Fixture(fixture::FixtureAdapter::new(store))),
        Some("fixture-failures") => {
            let scenario = std::env::var("MIWATASHI_FIXTURE_FAILURE").unwrap_or_else(|_| "timeout".to_owned());
            Some(Adapter::Failures(fixture::FailureAdapter::new(store, scenario)))
        }
        Some("codex") => Some(Adapter::Codex(codex::CodexAdapter::from_env(store))),
        _ => None,
    }
}
