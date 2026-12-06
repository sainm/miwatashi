use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row};

use super::{models::PromoteCandidate, store::ReleaseRecord};

const REJECT_RUN: &str = "この公開候補を比較版として実行した、資料固定済みの完了評価を指定してください。";
const REJECT_CASES: &str = "評価結果のケース版すべてを確認し、確認済みケース版 ID を一致させてください。";
const REJECT_COVERAGE: &str = "正しい出典付きの影響判定と、根拠不足時に断定しないケースが両方必要です。";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicPolicy {
    pub required_case_version_ids: Vec<i64>,
    pub max_latency_ms: u64,
    pub baseline_release_id: Option<i64>,
    pub runtime_profile: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    #[serde(flatten)]
    pub public: PublicPolicy,
    pub runtime_fingerprint: String,
}

struct Case {
    id: i64,
    expected: Value,
    status: Option<String>,
    detail: Option<Value>,
    fingerprint: Option<String>,
}

async fn load_cases(connection: &mut PgConnection, run_id: i64, side: &str) -> Result<Vec<Case>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT c.case_version_id, v.expected_json, e.status, e.detail_json, e.runtime_fingerprint
         FROM eval_run_cases c JOIN eval_case_versions v ON v.id = c.case_version_id
         LEFT JOIN eval_results e ON (e.eval_run_id, e.case_version_id, e.side) = (c.eval_run_id, c.case_version_id, c.side)
         WHERE c.eval_run_id = $1 AND c.side = $2 ORDER BY c.case_version_id",
    ).bind(run_id).bind(side).fetch_all(connection).await?;
    Ok(rows.into_iter().map(|row| Case {
        id: row.get("case_version_id"), expected: row.get("expected_json"),
        status: row.get("status"), detail: row.get("detail_json"), fingerprint: row.get("runtime_fingerprint"),
    }).collect())
}

pub(super) async fn proof(
    connection: &mut PgConnection,
    project_id: &str,
    subject: &str,
    candidate: &ReleaseRecord,
    promotion: &PromoteCandidate,
    current_runtime: Option<(&str, &str)>,
) -> Result<Result<Value, String>, sqlx::Error> {
    let Some(policy) = &candidate.quality_policy else {
        return Ok(Err("この候補には固定した評価方針がありません。新しい候補を登録して再評価してください。".into()));
    };
    if let Err(reason) = verify_live_policy(policy, promotion, current_runtime) {
        return Ok(Err(reason));
    }
    let Some(run) = sqlx::query(
        "SELECT r.baseline_release_id, r.runtime_profile, r.finished_at
         FROM eval_runs r WHERE r.id = $1 AND r.project_id = $2
           AND r.comparison_release_id = $3 AND r.state = 'succeeded' AND r.source_mode = 'local_sources'
           AND r.runtime_profile = $4 AND r.baseline_release_id = $5",
    ).bind(promotion.eval_run_id).bind(project_id).bind(candidate.id)
     .bind(&policy.public.runtime_profile).bind(policy.public.baseline_release_id.unwrap_or(candidate.id))
     .fetch_optional(&mut *connection).await? else {
        return Ok(Err(REJECT_RUN.into()));
    };
    let source_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT source_id FROM eval_run_sources WHERE eval_run_id = $1 ORDER BY source_id",
    ).bind(promotion.eval_run_id).fetch_all(&mut *connection).await?;
    if source_ids.is_empty() {
        return Ok(Err(REJECT_RUN.into()));
    }
    let cases = load_cases(connection, promotion.eval_run_id, "comparison").await?;
    let baseline_cases = load_cases(connection, promotion.eval_run_id, "baseline").await?;
    let baseline_id: i64 = run.get("baseline_release_id");
    let runtime = &policy.public.runtime_profile;
    if cases.iter().chain(&baseline_cases).any(|case| case.fingerprint.as_deref() != Some(policy.runtime_fingerprint.as_str())) {
        return Ok(Err("評価の実行環境が候補の登録時と一致しません。再評価してください。".into()));
    }
    let mut measurements = match inspect(&cases, candidate.id, runtime, &source_ids, promotion) {
        Ok(cases) => cases,
        Err(reason) => return Ok(Err(reason)),
    };
    if baseline_id == candidate.id {
        if let Err(reason) = inspect(&baseline_cases, candidate.id, runtime, &source_ids, promotion) {
            return Ok(Err(format!("同じ候補の基準側: {reason}")));
        }
    } else if let Err(reason) = compare_baseline(&baseline_cases, baseline_id, runtime, &source_ids,
        &policy.public.required_case_version_ids, &mut measurements) {
        return Ok(Err(reason));
    }
    Ok(Ok(json!({
        "evalRunId": promotion.eval_run_id,
        "candidateReleaseId": candidate.id,
        "candidateContentHash": candidate.content_hash,
        "baselineReleaseId": baseline_id,
        "runtimeProfile": runtime,
        "evaluatedAt": run.get::<chrono::DateTime<chrono::Utc>, _>("finished_at"),
        "maxLatencyMs": promotion.max_latency_ms,
        "reviewedBy": subject,
        "reviewedCaseVersionIds": cases.iter().map(|case| case.id).collect::<Vec<_>>(),
        "sourceIds": source_ids,
        "caseResults": measurements,
    })))
}

fn verify_live_policy(policy: &Policy, promotion: &PromoteCandidate, current_runtime: Option<(&str, &str)>) -> Result<(), String> {
    if current_runtime != Some((policy.public.runtime_profile.as_str(), policy.runtime_fingerprint.as_str())) {
        return Err("固定した実行環境が現在の構成と一致しません。新しい候補を登録して再評価してください。".into());
    }
    if policy.public.required_case_version_ids != promotion.reviewed_case_version_ids
        || policy.public.max_latency_ms != promotion.max_latency_ms {
        return Err("候補登録時に固定したケース版または実行時間の上限が一致しません。".into());
    }
    Ok(())
}

/// Always require a like-for-like measured baseline. A failing baseline is
/// allowed (a candidate may fix it), but errors/inconclusive cases are not a
/// comparison. A passing baseline permits at most a further 50% or 100 ms, whichever is larger.
fn compare_baseline(baseline: &[Case], baseline_id: i64, runtime: &str, source_ids: &[i64], ids: &[i64], measures: &mut [Value]) -> Result<(), String> {
    if baseline.iter().map(|case| case.id).collect::<Vec<_>>() != ids || baseline.len() != measures.len() {
        return Err(REJECT_CASES.into());
    }
    for (case, measured) in baseline.iter().zip(measures) {
        let fail = |reason: &str| format!("基準版・ケース版 {}: {reason}", case.id);
        let status = case.status.as_deref().filter(|value| matches!(*value, "passed" | "failed"))
            .ok_or_else(|| fail("実行エラーまたは未判定のため比較できません。"))?;
        let detail = case.detail.as_ref().filter(|detail| matching_context(detail, case.id, baseline_id, runtime, source_ids))
            .ok_or_else(|| fail("評価の実行環境・基準版・資料版が一致しません。"))?;
        let old_ms = detail["adapterElapsedMs"].as_u64().filter(|value| *value > 0)
            .ok_or_else(|| fail("実行時間の計測値がありません。"))?;
        let new_ms = measured["adapterElapsedMs"].as_u64().ok_or_else(|| fail("候補の計測値がありません。"))?;
        let limit = old_ms.saturating_add((old_ms / 2).max(100));
        if status == "passed" && new_ms > limit {
            return Err(fail(&format!("候補 {new_ms} ms が基準 {old_ms} ms の許容上限 {limit} ms を超えました。")));
        }
        measured["baselineStatus"] = json!(status);
        measured["baselineElapsedMs"] = json!(old_ms);
    }
    Ok(())
}

fn matching_context(detail: &Value, case_id: i64, release_id: i64, runtime: &str, source_ids: &[i64]) -> bool {
    detail["engineReleaseId"].as_i64() == Some(release_id)
        && detail["caseVersionId"].as_i64() == Some(case_id)
        && detail["runtimeProfile"].as_str() == Some(runtime)
        && detail["adapter"].as_str() == Some(runtime)
        && detail["runtimeMismatch"].as_bool() == Some(false)
        && detail["adapterVersion"].as_str().is_some_and(|value| !value.is_empty())
        && detail["sourceMode"].as_str() == Some("local_sources")
        && detail["sourceIds"] == json!(source_ids)
}

fn inspect(
    cases: &[Case], candidate_id: i64, runtime: &str, source_ids: &[i64], promotion: &PromoteCandidate,
) -> Result<Vec<Value>, String> {
    if cases.len() < 2 || cases.iter().map(|case| case.id).collect::<Vec<_>>() != promotion.reviewed_case_version_ids {
        return Err(REJECT_CASES.into());
    }
    let mut has_citations = false;
    let mut has_abstention = false;
    let mut results = Vec::with_capacity(cases.len());
    for case in cases {
        let fail = |reason: &str| format!("ケース版 {}: {reason}", case.id);
        if case.status.as_deref() != Some("passed") {
            return Err(fail("評価結果が合格していません。"));
        }
        let detail = case.detail.as_ref().ok_or_else(|| fail("評価結果がありません。"))?;
        if !matching_context(detail, case.id, candidate_id, runtime, source_ids)
        {
            return Err(fail("候補・評価ケース・実行環境・固定資料版の記録が一致しません。"));
        }
        if case.expected["maxUnsupportedImpactClaims"].as_u64() != Some(0)
            || detail["unsupportedImpactClaims"].as_u64() != Some(0)
            || detail["unverifiedEvidenceCount"].as_u64() != Some(0)
        {
            return Err(fail("根拠のない影響断定と未検証の出典が 0 件であることを確認してください。"));
        }
        let Some(elapsed) = detail["adapterElapsedMs"].as_u64().filter(|value| *value > 0) else {
            return Err(fail("実行時間の計測値がありません。"));
        };
        if elapsed > promotion.max_latency_ms {
            return Err(fail(&format!("実行時間 {elapsed} ms が上限 {} ms を超えました。", promotion.max_latency_ms)));
        }
        let expected_citations = case.expected["requiredFindingEvidence"].as_array();
        let citation_count = expected_citations.map_or(0, Vec::len) as u64;
        let citation_case = expected_citations.is_some_and(|items| items.iter().any(|item|
            matches!(item["impactState"].as_str(), Some("impact" | "no_impact"))))
            && detail["findingEvidenceMatched"].as_u64() == Some(citation_count)
            && detail["findingEvidenceRequired"].as_u64() == Some(citation_count)
            && detail["resultKind"].as_str() == Some("findings_proposed");
        let abstention_case = matches!(case.expected["expectedResultKind"].as_str(), Some("no_match" | "insufficient_evidence"))
            && case.expected["expectedResultKind"] == detail["resultKind"] && citation_count == 0;
        has_citations |= citation_case;
        has_abstention |= abstention_case;
        results.push(json!({
            "caseVersionId": case.id,
            "adapterVersion": detail["adapterVersion"],
            "adapterElapsedMs": elapsed,
            "citationCase": citation_case,
            "abstentionCase": abstention_case,
            "matchedFindingEvidence": if citation_case { citation_count } else { 0 },
            "unsupportedImpactClaims": 0,
            "unverifiedEvidenceCount": 0,
        }));
    }
    if !has_citations || !has_abstention {
        return Err(REJECT_COVERAGE.into());
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(id: i64, positive: bool) -> Case {
        let mut expected = json!({ "maxUnsupportedImpactClaims": 0 });
        let mut detail = json!({
            "engineReleaseId": 3, "caseVersionId": id, "runtimeProfile": "fixture", "adapter": "fixture",
            "runtimeMismatch": false, "adapterVersion": "test-1", "sourceMode": "local_sources", "sourceIds": [9],
            "unsupportedImpactClaims": 0, "unverifiedEvidenceCount": 0, "adapterElapsedMs": 20,
        });
        if positive {
            expected["requiredFindingEvidence"] = json!([{ "targetRef": "X", "impactState": "impact", "sourceId": 9, "line": 1 }]);
            detail["findingEvidenceMatched"] = json!(1);
            detail["findingEvidenceRequired"] = json!(1);
            detail["resultKind"] = json!("findings_proposed");
        } else {
            expected["expectedResultKind"] = json!("no_match");
            detail["resultKind"] = json!("no_match");
        }
        Case { id, expected, status: Some("passed".into()), detail: Some(detail), fingerprint: None }
    }

    fn policy() -> PromoteCandidate {
        PromoteCandidate { candidate_release_id: 3, eval_run_id: 5, max_latency_ms: 20, reviewed_case_version_ids: vec![1, 2] }
    }

    #[test]
    fn requires_reviewed_exact_case_set_and_both_positive_and_abstention() {
        let mut promotion = policy();
        assert!(inspect(&[case(1, true), case(2, false)], 3, "fixture", &[9], &promotion).is_ok());
        assert!(inspect(&[case(1, true), case(2, true)], 3, "fixture", &[9], &promotion).is_err());
        promotion.reviewed_case_version_ids = vec![1, 99];
        assert!(inspect(&[case(1, true), case(2, false)], 3, "fixture", &[9], &promotion).is_err());
    }

    #[test]
    fn a_changed_or_missing_runtime_and_policy_edits_fail_closed() {
        let frozen = Policy {
            public: PublicPolicy { required_case_version_ids: vec![1, 2], max_latency_ms: 20,
                baseline_release_id: None, runtime_profile: "codex-app-server".into() },
            runtime_fingerprint: "previous-fingerprint".into(),
        };
        assert!(verify_live_policy(&frozen, &policy(), Some(("codex-app-server", "previous-fingerprint"))).is_ok());
        assert!(verify_live_policy(&frozen, &policy(), Some(("codex-app-server", "changed-fingerprint"))).is_err());
        assert!(verify_live_policy(&frozen, &policy(), Some(("fixture", "previous-fingerprint"))).is_err());
        assert!(verify_live_policy(&frozen, &policy(), None).is_err());
        let mut edited = policy();
        edited.max_latency_ms = 21;
        assert!(verify_live_policy(&frozen, &edited, Some(("codex-app-server", "previous-fingerprint"))).is_err());
    }

    #[test]
    fn distinct_baseline_requires_comparable_results_and_rejects_regression() {
        let old = case(1, true);
        let measure = |ms| vec![json!({ "adapterElapsedMs": ms })];
        assert!(compare_baseline(&[old], 3, "fixture", &[9], &[1], &mut measure(120)).is_ok());
        assert!(compare_baseline(&[case(1, true)], 3, "fixture", &[9], &[1], &mut measure(121)).is_err());
        let mut failed = case(1, true);
        failed.status = Some("failed".into());
        assert!(compare_baseline(&[failed], 3, "fixture", &[9], &[1], &mut measure(121)).is_ok());
        let mut error = case(1, true);
        error.status = Some("not_evaluated".into());
        assert!(compare_baseline(&[error], 3, "fixture", &[9], &[1], &mut measure(40)).is_err());
    }

    #[test]
    fn fails_closed_on_missing_wrong_or_slow_measurements_and_result_status() {
        let promotion = policy();
        for (field, val) in [
            ("adapterElapsedMs", Value::Null), ("adapterElapsedMs", json!(21)),
            ("engineReleaseId", json!(99)), ("sourceIds", json!([98])),
            ("unsupportedImpactClaims", json!(1)), ("unverifiedEvidenceCount", json!(1)),
            ("findingEvidenceMatched", json!(0)),
        ] {
            let mut positive = case(1, true);
            positive.detail.as_mut().unwrap()[field] = val;
            assert!(inspect(&[positive, case(2, false)], 3, "fixture", &[9], &promotion).is_err(), "{field}");
        }
        let mut abstention = case(2, false);
        abstention.status = Some("not_evaluated".into());
        assert!(inspect(&[case(1, true), abstention], 3, "fixture", &[9], &promotion).is_err());
    }
}
