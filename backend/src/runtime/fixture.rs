use super::{
    CancellationSignal, ExaminedScope, ExecutionFailure, ExecutionInput, ExecutionOutput, FindingDraft,
    LocalEvidenceRef, MAX_EVIDENCE_PER_FINDING, MAX_RATIONALE_CHARS, ProgressSink, Target,
};
use crate::runs::{SourceText, Store};

const PROFILE: [(&str, &str, &str); 1] = [("受付番号", "受付内容の入力", "受付担当")];
const MATCH_MIN_CHARS: usize = 3;
const SCAN_CHARS: usize = 200;

#[derive(Clone)]
pub struct FixtureAdapter {
    store: Store,
}

struct Match {
    source_id: i64,
    name: String,
    line: i64,
    text: String,
    keyword: String,
}

impl FixtureAdapter {
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    pub async fn execute(
        &self,
        input: &ExecutionInput,
        progress: &ProgressSink,
        _cancellation: &CancellationSignal,
    ) -> Result<ExecutionOutput, ExecutionFailure> {
        progress.report("plan", "調査計画を確認する").await?;
        let sources = self
            .store
            .read_source_versions(&input.project_id, &input.pinned_source_ids)
            .await
            .map_err(|_| ExecutionFailure::StorageFailed)?;
        let scopes = sources.iter().map(|source| source.name.clone()).collect::<Vec<_>>();
        // fixture は全行を読むので、引用できる範囲は資料版そのまま。
        let evidence_scopes = sources
            .iter()
            .map(|source| ExaminedScope::full(source.id, &source.content))
            .collect::<Vec<_>>();
        if sources.is_empty() {
            return Ok(plain(
                "source_unavailable",
                scopes,
                evidence_scopes,
                vec!["利用できる資料版がありません。資料を取り込むか、実行対象を選択してください。".to_owned()],
            ));
        }
        progress.report("search", "固定した資料版を検索する").await?;
        let matched = matched_lines(&input.objective, &sources);
        if matched.is_empty() {
            return Ok(plain(
                "no_match",
                scopes,
                evidence_scopes,
                vec!["指定した範囲に目的の記述が見つかりませんでした。".to_owned()],
            ));
        }
        progress.report("verify", "出典の行を照合する").await?;
        let refs = matched
            .iter()
            .map(|item| LocalEvidenceRef {
                source_id: item.source_id,
                line: item.line,
            })
            .collect::<Vec<_>>();
        if matched.len() < 2 {
            return Ok(ExecutionOutput {
                result_kind: "insufficient_evidence".to_owned(),
                findings: Vec::new(),
                evidence_refs: refs,
                examined_scopes: scopes,
                evidence_scopes,
                open_questions: vec![
                    "入力条件の根拠は取得できたが、対象工程との関係を確認できない。".to_owned(),
                ],
            });
        }
        progress.report("findings", "所見案を作成する").await?;
        let keyword = matched
            .iter()
            .max_by_key(|item| item.keyword.chars().count())
            .map(|item| item.keyword.clone())
            .unwrap_or_default();
        let (label, role_ids) = match profile_for(&keyword) {
            Some((process, role)) => (process.to_owned(), Some(vec![role.to_owned()])),
            None => (input.title.clone(), None),
        };
        let process = input.plan.tasks.iter().find(|task| task.kind == "business_process"
            && matched.iter().any(|item| item.text.contains(&task.label)));
        let quotes = matched
            .iter()
            .map(|item| format!("「{}」（{} {} 行目）", item.text, item.name, item.line))
            .collect::<Vec<_>>()
            .join("、");
        let rationale: String = format!("確認できた出典：{quotes}。対象工程への影響は人の確認が必要です。")
            .chars()
            .take(MAX_RATIONALE_CHARS)
            .collect();
        Ok(ExecutionOutput {
            result_kind: "findings_proposed".to_owned(),
            findings: vec![FindingDraft {
                target: Target {
                    kind: "business_process".to_owned(),
                    label,
                    domain_id: process.and_then(|task| task.domain_id.clone()),
                    process_id: process.and_then(|task| task.process_id.clone()),
                    role_ids,
                    asset_ref: None,
                },
                impact_state: "impact".to_owned(),
                rationale,
                open_questions: vec![
                    "後続工程への影響は未確認。".to_owned(),
                    "対象工程と担当の確定は人の確認が必要。".to_owned(),
                ],
                evidence_refs: refs.clone(),
            }],
            evidence_refs: refs,
            examined_scopes: scopes,
            evidence_scopes,
            open_questions: Vec::new(),
        })
    }
}

#[derive(Clone)]
pub struct FailureAdapter {
    store: Store,
    scenario: String,
}

impl FailureAdapter {
    pub fn new(store: Store, scenario: String) -> Self {
        Self { store, scenario }
    }

    pub async fn execute(
        &self,
        input: &ExecutionInput,
        progress: &ProgressSink,
        cancellation: &CancellationSignal,
    ) -> Result<ExecutionOutput, ExecutionFailure> {
        progress.report("plan", "調査計画を確認する").await?;
        let _ = self
            .store
            .read_source_versions(&input.project_id, &input.pinned_source_ids)
            .await
            .map_err(|_| ExecutionFailure::StorageFailed)?;
        match self.scenario.as_str() {
            "unavailable" => Err(ExecutionFailure::Unavailable),
            "timeout" => Err(ExecutionFailure::Timeout),
            "interrupted" => {
                cancellation.wait().await;
                Err(ExecutionFailure::Interrupted)
            }
            "invalid_output" => {
                let source_id = input.pinned_source_ids.first().copied().unwrap_or_default();
                Ok(draft_output(input, source_id, 999_999))
            }
            "unauthorized_source" => Ok(draft_output(input, 999_999, 1)),
            "over_limit" => {
                let source_id = input.pinned_source_ids.first().copied().unwrap_or_default();
                let findings = (0..(super::MAX_FINDINGS + 1))
                    .map(|index| FindingDraft {
                        target: Target {
                            kind: "business_process".to_owned(),
                            label: format!("工程 {index}"),
                            domain_id: None,
                            process_id: None,
                            role_ids: None,
                            asset_ref: None,
                        },
                        impact_state: "impact".to_owned(),
                        rationale: "上限超過の検証用".to_owned(),
                        open_questions: Vec::new(),
                        evidence_refs: vec![LocalEvidenceRef { source_id, line: 1 }],
                    })
                    .collect::<Vec<_>>();
                Ok(ExecutionOutput {
                    result_kind: "findings_proposed".to_owned(),
                    findings,
                    evidence_refs: Vec::new(),
                    examined_scopes: Vec::new(),
                    evidence_scopes: Vec::new(),
                    open_questions: Vec::new(),
                })
            }
            _ => Err(ExecutionFailure::InvalidOutput),
        }
    }
}

fn draft_output(input: &ExecutionInput, source_id: i64, line: i64) -> ExecutionOutput {
    ExecutionOutput {
        result_kind: "findings_proposed".to_owned(),
        findings: vec![FindingDraft {
            target: Target {
                kind: "business_process".to_owned(),
                label: input.title.clone(),
                domain_id: None,
                process_id: None,
                role_ids: None,
                asset_ref: None,
            },
            impact_state: "impact".to_owned(),
            rationale: "出典の検証用".to_owned(),
            open_questions: Vec::new(),
            evidence_refs: vec![LocalEvidenceRef { source_id, line }],
        }],
        evidence_refs: Vec::new(),
        examined_scopes: Vec::new(),
        evidence_scopes: Vec::new(),
        open_questions: Vec::new(),
    }
}

fn plain(
    result_kind: &str,
    scopes: Vec<String>,
    evidence_scopes: Vec<ExaminedScope>,
    questions: Vec<String>,
) -> ExecutionOutput {
    ExecutionOutput {
        result_kind: result_kind.to_owned(),
        findings: Vec::new(),
        evidence_refs: Vec::new(),
        examined_scopes: scopes,
        evidence_scopes,
        open_questions: questions,
    }
}

fn profile_for(keyword: &str) -> Option<(&'static str, &'static str)> {
    PROFILE
        .iter()
        .find(|(key, _, _)| keyword.contains(key))
        .map(|(_, process, role)| (*process, *role))
}

fn matched_lines(objective: &str, sources: &[SourceText]) -> Vec<Match> {
    let objective_chars = objective.chars().take(SCAN_CHARS).collect::<Vec<_>>();
    let mut matched = Vec::new();
    for source in sources {
        for (index, line) in source.content.lines().enumerate() {
            let line_chars = line.chars().take(SCAN_CHARS).collect::<Vec<_>>();
            let (length, keyword) = longest_common(&objective_chars, &line_chars);
            if length >= MATCH_MIN_CHARS {
                matched.push(Match {
                    source_id: source.id,
                    name: source.name.clone(),
                    line: (index + 1) as i64,
                    text: line.to_owned(),
                    keyword,
                });
            }
        }
    }
    matched.sort_by_key(|item| (item.source_id, item.line));
    matched.truncate(MAX_EVIDENCE_PER_FINDING);
    matched
}

fn longest_common(left: &[char], right: &[char]) -> (usize, String) {
    if left.is_empty() || right.is_empty() {
        return (0, String::new());
    }
    let mut previous = vec![0usize; right.len() + 1];
    let mut best = 0usize;
    let mut best_end = 0usize;
    for (left_index, left_char) in left.iter().enumerate() {
        let mut current = vec![0usize; right.len() + 1];
        for (right_index, right_char) in right.iter().enumerate() {
            if left_char == right_char {
                current[right_index + 1] = previous[right_index] + 1;
                if current[right_index + 1] > best {
                    best = current[right_index + 1];
                    best_end = left_index + 1;
                }
            }
        }
        previous = current;
    }
    let keyword = left[best_end - best..best_end].iter().collect::<String>();
    (best, keyword)
}
