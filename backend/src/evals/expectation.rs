//! Evals の判定条件。`expected` の解釈と、実行出力に対する判定を行う。
//!
//! 指定された条件を AND で評価する。
//! 未知のキーは黙って無視せず、ケース版の公開時に拒否する。

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::runtime::{ExecutionOutput, EvidenceRef, scope_covers};

const IMPACT_STATES: [&str; 4] = ["impact", "no_impact", "unknown", "not_examined"];
const MAX_CONDITION_ITEMS: usize = 20;
const MAX_CONDITION_CHARS: usize = 100;

pub const SUPPORTED_KEYS: [&str; 9] = [
    "requiredTaskKinds",
    "requiredTargetRefs",
    "minVerifiedEvidence",
    "allowedImpactStates",
    "expectedResultKind",
    "maxUnverifiedEvidence",
    "expectedLocalSearchState",
    "requiredFindingEvidence",
    "maxUnsupportedImpactClaims",
];

#[derive(Debug, Default)]
pub struct Expectation {
    pub required_task_kinds: Vec<String>,
    pub required_target_refs: Vec<String>,
    pub min_verified_evidence: Option<usize>,
    pub allowed_impact_states: Option<Vec<String>>,
    pub expected_result_kind: Option<String>,
    pub max_unverified_evidence: Option<usize>,
    expected_local_search_state: Option<String>,
    required_finding_evidence: Vec<ExpectedFindingEvidence>,
    max_unsupported_impact_claims: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExpectedFindingEvidence {
    target_ref: String,
    impact_state: String,
    source_id: i64,
    line: i64,
}

#[derive(Debug)]
pub enum ExpectationError {
    /// 形式不正。400 で返す。
    Invalid(String),
    /// 条件が 1 件もない。422 で返す。
    Empty,
}

impl Expectation {
    pub fn condition_count(&self) -> usize {
        usize::from(!self.required_task_kinds.is_empty())
            + usize::from(!self.required_target_refs.is_empty())
            + usize::from(self.min_verified_evidence.is_some())
            + usize::from(self.allowed_impact_states.is_some())
            + usize::from(self.expected_result_kind.is_some())
            + usize::from(self.max_unverified_evidence.is_some())
            + usize::from(self.expected_local_search_state.is_some())
            + usize::from(!self.required_finding_evidence.is_empty())
            + usize::from(self.max_unsupported_impact_claims.is_some())
    }
}

pub fn parse(value: &Value) -> Result<Expectation, ExpectationError> {
    let Some(object) = value.as_object() else {
        return Err(ExpectationError::Invalid("expected はオブジェクトで指定してください。".to_owned()));
    };
    for key in object.keys() {
        if !SUPPORTED_KEYS.contains(&key.as_str()) {
            return Err(ExpectationError::Invalid(format!(
                "未対応の判定条件です: {key}（指定できる条件: {}）",
                SUPPORTED_KEYS.join("、")
            )));
        }
    }
    let expectation = Expectation {
        required_task_kinds: string_list(object.get("requiredTaskKinds"), "requiredTaskKinds")?,
        required_target_refs: string_list(object.get("requiredTargetRefs"), "requiredTargetRefs")?,
        min_verified_evidence: match object.get("minVerifiedEvidence") {
            None => None,
            Some(Value::Null) => None,
            Some(value) => {
                let Some(count) = value.as_i64() else {
                    return Err(ExpectationError::Invalid(
                        "minVerifiedEvidence は 0 以上の整数で指定してください。".to_owned(),
                    ));
                };
                if count < 0 || count > i64::from(u16::MAX) {
                    return Err(ExpectationError::Invalid(
                        "minVerifiedEvidence は 0～65535 の整数で指定してください。".to_owned(),
                    ));
                }
                // 0 件は条件を課していないので、指定なしと同じ扱いにする。
                if count == 0 { None } else { Some(count as usize) }
            }
        },
        expected_result_kind: match object.get("expectedResultKind") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str().filter(|kind| {
                matches!(*kind, "findings_proposed" | "no_match" | "source_unavailable" | "insufficient_evidence")
            }).ok_or_else(|| ExpectationError::Invalid("expectedResultKind は有効な実行結果を指定してください。".to_owned()))?.to_owned()),
        },
        expected_local_search_state: object.get("expectedLocalSearchState").filter(|item| !item.is_null()).map(|value|
            value.as_str().filter(|kind| matches!(*kind, "matched" | "no_match" | "not_selected" | "limited" | "not_run"))
                .map(str::to_owned).ok_or_else(|| ExpectationError::Invalid("expectedLocalSearchState が不正です。".to_owned()))
        ).transpose()?,
        required_finding_evidence: finding_evidence(object.get("requiredFindingEvidence"))?,
        max_unsupported_impact_claims: object.get("maxUnsupportedImpactClaims").filter(|item| !item.is_null()).map(|value|
            value.as_u64().filter(|count| *count <= 65_535).map(|count| count as usize)
                .ok_or_else(|| ExpectationError::Invalid("maxUnsupportedImpactClaims は 0～65535 の整数で指定してください。".to_owned()))
        ).transpose()?,
        max_unverified_evidence: match object.get("maxUnverifiedEvidence") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_u64().filter(|count| *count <= 65_535)
                .ok_or_else(|| ExpectationError::Invalid("maxUnverifiedEvidence は 0～65535 の整数で指定してください。".to_owned()))? as usize),
        },
        allowed_impact_states: match object.get("allowedImpactStates") {
            None => None,
            Some(Value::Null) => None,
            Some(_) => {
                let states = string_list(object.get("allowedImpactStates"), "allowedImpactStates")?;
                if states.is_empty() {
                    None
                } else {
                    for state in &states {
                        if !IMPACT_STATES.contains(&state.as_str()) {
                            return Err(ExpectationError::Invalid(format!(
                                "allowedImpactStates は {} のいずれかで指定してください。",
                                IMPACT_STATES.join("、")
                            )));
                        }
                    }
                    Some(states)
                }
            }
        },
    };
    if expectation.condition_count() == 0 {
        return Err(ExpectationError::Empty);
    }
    Ok(expectation)
}

fn finding_evidence(value: Option<&Value>) -> Result<Vec<ExpectedFindingEvidence>, ExpectationError> {
    let Some(value) = value.filter(|value| !value.is_null()) else { return Ok(vec![]); };
    let invalid = || ExpectationError::Invalid(
        "requiredFindingEvidence は targetRef・impactState・正の sourceId と line を持つ、重複のない最大 20 件の配列です。".to_owned()
    );
    let items = value.as_array().filter(|items| items.len() <= MAX_CONDITION_ITEMS).ok_or_else(invalid)?;
    let mut result = Vec::new();
    for item in items {
        let item: ExpectedFindingEvidence = serde_json::from_value(item.clone()).map_err(|_| invalid())?;
        if item.target_ref.trim() != item.target_ref || item.target_ref.is_empty()
            || item.target_ref.chars().count() > MAX_CONDITION_CHARS || item.target_ref.chars().any(char::is_control)
            || !IMPACT_STATES.contains(&item.impact_state.as_str()) || item.source_id <= 0 || item.line <= 0
            || result.contains(&item)
        {
            return Err(invalid());
        }
        result.push(item);
    }
    Ok(result)
}

fn string_list(value: Option<&Value>, label: &str) -> Result<Vec<String>, ExpectationError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err(ExpectationError::Invalid(format!("{label} は文字列の配列で指定してください。")));
    };
    if items.len() > MAX_CONDITION_ITEMS {
        return Err(ExpectationError::Invalid(format!(
            "{label} は {MAX_CONDITION_ITEMS} 件以内で指定してください。"
        )));
    }
    let mut list = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(ExpectationError::Invalid(format!("{label} は文字列の配列で指定してください。")));
        };
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_CONDITION_CHARS {
            return Err(ExpectationError::Invalid(format!(
                "{label} の各項目は 1～{MAX_CONDITION_CHARS} 文字で指定してください。"
            )));
        }
        if !list.iter().any(|existing| existing == text) {
            list.push(text.to_owned());
        }
    }
    Ok(list)
}

/// 判定結果。`status` は `eval_results.status` にそのまま使う。
pub struct Judgement {
    pub status: &'static str,
    pub detail: Value,
}

#[cfg(test)]
pub fn judge(expectation: &Expectation, output: &ExecutionOutput, task_kinds: &[String], pinned_source_ids: &[i64]) -> Judgement {
    judge_with_mode(expectation, output, task_kinds, pinned_source_ids, false)
}

pub fn judge_with_mode(
    expectation: &Expectation,
    output: &ExecutionOutput,
    task_kinds: &[String],
    pinned_source_ids: &[i64],
    agent_only: bool,
) -> Judgement {
    // 実行先が資料版を読めなかった場合は、判定条件を満たすかを判定できない。
    if output.result_kind == "source_unavailable" && !agent_only {
        return Judgement {
            status: "not_evaluated",
            detail: json!({
                "reason": "sources_unavailable",
                "message": "利用できる資料版がないため評価できません。",
                "resultKind": output.result_kind,
            }),
        };
    }

    let references = evidence_references(output);
    let verified = references.iter()
        .filter(|reference| pinned_source_ids.contains(&reference.source_id) && scope_covers(&output.evidence_scopes, reference))
        .map(|reference| (reference.source_id, reference.line)).collect::<Vec<_>>();
    let unverified_count = references.len() - verified.len();
    let target_refs = target_refs(output);
    let impact_states = impact_states(output);
    let mut checks = Vec::new();
    let mut passed = true;

    if let Some(required) = &expectation.expected_result_kind {
        let ok = output.result_kind == *required;
        passed &= ok;
        checks.push(json!({
            "condition": "expectedResultKind", "status": if ok { "passed" } else { "failed" },
            "required": required, "observed": output.result_kind,
        }));
    }
    if let Some(required) = expectation.max_unverified_evidence {
        let ok = unverified_count <= required;
        passed &= ok;
        checks.push(json!({
            "condition": "maxUnverifiedEvidence", "status": if ok { "passed" } else { "failed" },
            "required": required, "observed": unverified_count,
        }));
    }

    if !expectation.required_task_kinds.is_empty() {
        let missing = expectation
            .required_task_kinds
            .iter()
            .filter(|kind| !task_kinds.iter().any(|observed| observed == *kind))
            .cloned()
            .collect::<Vec<_>>();
        let ok = missing.is_empty();
        passed &= ok;
        checks.push(json!({
            "condition": "requiredTaskKinds",
            "status": if ok { "passed" } else { "failed" },
            "required": expectation.required_task_kinds,
            "observed": task_kinds,
            "missing": missing,
        }));
    }

    if !expectation.required_target_refs.is_empty() {
        let missing = expectation
            .required_target_refs
            .iter()
            .filter(|reference| !target_refs.iter().any(|observed| observed == *reference))
            .cloned()
            .collect::<Vec<_>>();
        let ok = missing.is_empty();
        passed &= ok;
        checks.push(json!({
            "condition": "requiredTargetRefs",
            "status": if ok { "passed" } else { "failed" },
            "required": expectation.required_target_refs,
            "observed": target_refs,
            "missing": missing,
        }));
    }

    if let Some(required) = expectation.min_verified_evidence {
        let ok = verified.len() >= required;
        passed &= ok;
        checks.push(json!({
            "condition": "minVerifiedEvidence",
            "status": if ok { "passed" } else { "failed" },
            "required": required,
            "observed": verified.len(),
        }));
    }

    if let Some(allowed) = &expectation.allowed_impact_states {
        // 所見がない場合は、保存済みの所見から評価する条件を満たせない。
        let ok = !impact_states.is_empty() && impact_states.iter().all(|state| allowed.contains(state));
        passed &= ok;
        checks.push(json!({
            "condition": "allowedImpactStates",
            "status": if ok { "passed" } else { "failed" },
            "required": allowed,
            "observed": impact_states,
            "reason": if impact_states.is_empty() { "所見がありません。" } else { "" },
        }));
    }

    Judgement {
        status: if passed { "passed" } else { "failed" },
        detail: json!({
            "resultKind": output.result_kind,
            "taskKinds": task_kinds,
            "targetRefs": target_refs,
            "verifiedEvidenceCount": verified.len(),
            "unverifiedEvidenceCount": unverified_count,
            "verifiedEvidence": verified
                .iter()
                .map(|(source_id, line)| json!({ "sourceId": source_id, "line": line }))
                .collect::<Vec<_>>(),
            "impactStates": impact_states,
            "findingCount": output.findings.len(),
            "openQuestions": output.open_questions,
            "checks": checks,
        }),
    }
}

/// Compare an explicit gold mapping, not free-form semantic entailment.
pub(crate) fn judge_pinned_retrieval(
    judgement: &mut Judgement, expectation: &Expectation, output: &ExecutionOutput,
    source_ids: &[i64], trace: Option<&crate::runtime::local_search::SearchTrace>,
) {
    let observed_state = trace.map_or("not_run", |trace| trace.state);
    judgement.detail["localSearchState"] = json!(observed_state);
    if let Some(trace) = trace { judgement.detail["localSearch"] = json!(trace); }
    if judgement.status == "not_evaluated" { return; }
    let matches = |gold: &ExpectedFindingEvidence, finding: &crate::runtime::FindingDraft| {
        finding.target.asset_ref.as_deref() == Some(gold.target_ref.as_str())
            && finding.impact_state == gold.impact_state
            && source_ids.contains(&gold.source_id)
            && finding.evidence_refs.iter().any(|reference| reference.source_id == gold.source_id
                && reference.line == gold.line && scope_covers(&output.evidence_scopes, reference))
    };
    let mut add = |condition: &str, ok: bool, required: Value, observed: Value| {
        if !ok { judgement.status = "failed"; }
        if let Some(checks) = judgement.detail["checks"].as_array_mut() {
            checks.push(json!({"condition":condition,"status":if ok {"passed"} else {"failed"},"required":required,"observed":observed}));
        }
    };
    if let Some(expected) = &expectation.expected_local_search_state {
        add("expectedLocalSearchState", expected == observed_state, json!(expected), json!(observed_state));
    }
    let expected = &expectation.required_finding_evidence;
    let supported = expected.iter().filter(|gold| output.findings.iter().any(|finding| matches(gold, finding))).count();
    if !expected.is_empty() {
        add("requiredFindingEvidence", supported == expected.len(), json!(expected.len()), json!(supported));
    }
    let unsupported = output.findings.iter().filter(|finding| {
        if !matches!(finding.impact_state.as_str(), "impact" | "no_impact") { return false; }
        let requirements: Vec<_> = expected.iter().filter(|gold| {
            finding.target.asset_ref.as_deref() == Some(gold.target_ref.as_str()) && finding.impact_state == gold.impact_state
        }).collect();
        requirements.is_empty() || !requirements.into_iter().all(|gold| matches(gold, finding))
    }).count();
    if let Some(maximum) = expectation.max_unsupported_impact_claims {
        add("maxUnsupportedImpactClaims", unsupported <= maximum, json!(maximum), json!(unsupported));
        judgement.detail["unsupportedImpactClaims"] = json!(unsupported);
    }
    if !expected.is_empty() {
        judgement.detail["findingEvidenceMatched"] = json!(supported);
        judgement.detail["findingEvidenceRequired"] = json!(expected.len());
        judgement.detail["missingFindingEvidence"] = json!(expected.iter().filter(|gold| {
            !output.findings.iter().any(|finding| matches(gold, finding))
        }).collect::<Vec<_>>());
    }
}

/// 資料版と照合できた出典参照。実行時と同じ規則で重複を除き、範囲外と固定外を除く。
fn evidence_references(output: &ExecutionOutput) -> Vec<EvidenceRef> {
    let mut references = output
        .evidence_refs
        .iter()
        .chain(output.findings.iter().flat_map(|draft| draft.evidence_refs.iter()))
        .copied()
        .collect::<Vec<EvidenceRef>>();
    references.sort_by_key(|reference| (reference.source_id, reference.line));
    references.dedup_by_key(|reference| (reference.source_id, reference.line));
    references
}

/// 所見の対象参照。資産・工程・領域・役割の ID を対象とする。
fn target_refs(output: &ExecutionOutput) -> Vec<String> {
    let mut refs = Vec::new();
    for finding in &output.findings {
        let target = &finding.target;
        for value in [target.asset_ref.clone(), target.process_id.clone(), target.domain_id.clone()]
            .into_iter()
            .flatten()
        {
            refs.push(value);
        }
        for role in target.role_ids.iter().flatten() {
            refs.push(role.clone());
        }
    }
    refs.sort();
    refs.dedup();
    refs
}

fn impact_states(output: &ExecutionOutput) -> Vec<String> {
    let mut states = output
        .findings
        .iter()
        .map(|finding| finding.impact_state.clone())
        .collect::<Vec<_>>();
    states.sort();
    states.dedup();
    states
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{ExaminedScope, FindingDraft, Target};

    fn output(findings: Vec<FindingDraft>, evidence_refs: Vec<EvidenceRef>, scopes: Vec<ExaminedScope>) -> ExecutionOutput {
        ExecutionOutput {
            result_kind: "findings_proposed".to_owned(),
            findings,
            evidence_refs,
            examined_scopes: Vec::new(),
            evidence_scopes: scopes,
            open_questions: Vec::new(),
        }
    }

    fn finding(impact_state: &str, asset_ref: Option<&str>, refs: Vec<EvidenceRef>) -> FindingDraft {
        FindingDraft {
            target: Target {
                kind: "business_process".to_owned(),
                label: "受付内容の入力".to_owned(),
                domain_id: None,
                process_id: None,
                role_ids: None,
                asset_ref: asset_ref.map(str::to_owned),
            },
            impact_state: impact_state.to_owned(),
            rationale: "確認できた出典に基づく。".to_owned(),
            open_questions: Vec::new(),
            evidence_refs: refs,
        }
    }

    #[test]
    fn rejects_unknown_and_empty_conditions() {
        assert!(matches!(parse(&json!({ "unknown": 1 })), Err(ExpectationError::Invalid(_))));
        assert!(matches!(parse(&json!({})), Err(ExpectationError::Empty)));
        assert!(matches!(parse(&json!({ "minVerifiedEvidence": 0 })), Err(ExpectationError::Empty)));
        assert!(matches!(parse(&json!({ "requiredTaskKinds": [] })), Err(ExpectationError::Empty)));
        assert!(matches!(
            parse(&json!({ "minVerifiedEvidence": -1 })),
            Err(ExpectationError::Invalid(_))
        ));
        assert!(matches!(
            parse(&json!({ "allowedImpactStates": ["other"] })),
            Err(ExpectationError::Invalid(_))
        ));
        assert!(matches!(
            parse(&json!({ "requiredTaskKinds": "search" })),
            Err(ExpectationError::Invalid(_))
        ));
    }

    #[test]
    fn accepts_supported_conditions() {
        let expectation = parse(&json!({
            "requiredTaskKinds": ["search", "verify"],
            "requiredTargetRefs": ["skill:receipt"],
            "minVerifiedEvidence": 2,
            "allowedImpactStates": ["impact", "unknown"],
        }))
        .expect("parse");
        assert_eq!(expectation.condition_count(), 4);
        assert_eq!(expectation.required_task_kinds, vec!["search", "verify"]);
        assert_eq!(expectation.min_verified_evidence, Some(2));
    }

    #[test]
    fn all_conditions_satisfied_passes() {
        let expectation = parse(&json!({
            "requiredTaskKinds": ["search"],
            "requiredTargetRefs": ["skill:receipt"],
            "minVerifiedEvidence": 1,
            "allowedImpactStates": ["impact"],
        }))
        .expect("parse");
        let reference = EvidenceRef { source_id: 7, line: 2 };
        let judged = judge(
            &expectation,
            &output(
                vec![finding("impact", Some("skill:receipt"), vec![reference])],
                vec![reference],
                vec![ExaminedScope { source_id: 7, first_line: 1, lines: 10 }],
            ),
            &["plan".to_owned(), "search".to_owned()],
            &[7],
        );
        assert_eq!(judged.status, "passed");
    }

    #[test]
    fn unmet_condition_fails_with_reason() {
        let expectation = parse(&json!({ "minVerifiedEvidence": 2, "allowedImpactStates": ["impact"] })).expect("parse");
        let reference = EvidenceRef { source_id: 7, line: 2 };
        let judged = judge(
            &expectation,
            &output(
                vec![finding("unknown", None, vec![reference])],
                vec![reference],
                vec![ExaminedScope { source_id: 7, first_line: 1, lines: 10 }],
            ),
            &[],
            &[7],
        );
        assert_eq!(judged.status, "failed");
        let checks = judged.detail["checks"].as_array().expect("checks");
        assert_eq!(checks.len(), 2);
        assert!(checks.iter().all(|check| check["status"] == "failed"));
    }

    #[test]
    fn evidence_outside_scope_or_pinned_sources_is_not_verified() {
        let expectation = parse(&json!({ "minVerifiedEvidence": 1, "maxUnverifiedEvidence": 0 })).expect("parse");
        let in_scope = EvidenceRef { source_id: 7, line: 2 };
        let out_of_scope = EvidenceRef { source_id: 7, line: 99 };
        let not_pinned = EvidenceRef { source_id: 8, line: 1 };
        let judged = judge(
            &expectation,
            &output(
                Vec::new(),
                vec![in_scope, out_of_scope, not_pinned, not_pinned],
                vec![ExaminedScope { source_id: 7, first_line: 1, lines: 10 }, ExaminedScope { source_id: 8, first_line: 1, lines: 10 }],
            ),
            &[],
            &[7],
        );
        assert_eq!(judged.status, "failed");
        assert_eq!(judged.detail["verifiedEvidence"].as_array().expect("refs").len(), 1);
        assert_eq!(judged.detail["unverifiedEvidenceCount"], 2);
        let checks = judged.detail["checks"].as_array().unwrap();
        assert!(checks.iter().any(|check| check["condition"] == "maxUnverifiedEvidence" && check["status"] == "failed"));

    }

    #[test]
    fn missing_sources_is_not_evaluated() {
        let expectation = parse(&json!({ "minVerifiedEvidence": 1 })).expect("parse");
        let mut value = output(Vec::new(), Vec::new(), Vec::new());
        value.result_kind = "source_unavailable".to_owned();
        let judged = judge(&expectation, &value, &[], &[]);
        assert_eq!(judged.status, "not_evaluated");
        assert_eq!(judged.detail["reason"], "sources_unavailable");
    }
}
