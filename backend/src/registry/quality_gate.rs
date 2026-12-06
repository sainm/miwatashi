use serde_json::{Value, json};
use sqlx::{PgConnection, Row};

use super::{models::PromoteCandidate, store::ReleaseRecord};

const REJECT_RUN: &str = "この公開候補を比較版として実行した、資料固定済みの完了評価を指定してください。";
const REJECT_CASES: &str = "評価結果のケース版すべてを確認し、確認済みケース版 ID を一致させてください。";
const REJECT_COVERAGE: &str = "正しい出典付きの影響判定と、根拠不足時に断定しないケースが両方必要です。";

struct Case {
    id: i64,
    expected: Value,
    status: Option<String>,
    detail: Option<Value>,
}

pub(super) async fn proof(
    connection: &mut PgConnection,
    project_id: &str,
    subject: &str,
    candidate: &ReleaseRecord,
    promotion: &PromoteCandidate,
) -> Result<Result<Value, String>, sqlx::Error> {
    let Some(run) = sqlx::query(
        "SELECT r.baseline_release_id, r.runtime_profile, r.finished_at
         FROM eval_runs r WHERE r.id = $1 AND r.project_id = $2
           AND r.comparison_release_id = $3 AND r.state = 'succeeded' AND r.source_mode = 'local_sources'",
    ).bind(promotion.eval_run_id).bind(project_id).bind(candidate.id)
     .fetch_optional(&mut *connection).await? else {
        return Ok(Err(REJECT_RUN.into()));
    };
    let source_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT source_id FROM eval_run_sources WHERE eval_run_id = $1 ORDER BY source_id",
    ).bind(promotion.eval_run_id).fetch_all(&mut *connection).await?;
    if source_ids.is_empty() {
        return Ok(Err(REJECT_RUN.into()));
    }
    let rows = sqlx::query(
        "SELECT c.case_version_id, v.expected_json, e.status, e.detail_json
         FROM eval_run_cases c JOIN eval_case_versions v ON v.id = c.case_version_id
         LEFT JOIN eval_results e ON (e.eval_run_id, e.case_version_id, e.side) = (c.eval_run_id, c.case_version_id, c.side)
         WHERE c.eval_run_id = $1 AND c.side = 'comparison' ORDER BY c.case_version_id",
    ).bind(promotion.eval_run_id).fetch_all(&mut *connection).await?;
    let cases: Vec<Case> = rows.into_iter().map(case_from_row).collect();
    let baseline_id: i64 = run.get("baseline_release_id");
    if baseline_id == candidate.id {
        let baseline_rows = sqlx::query(
            "SELECT c.case_version_id, v.expected_json, e.status, e.detail_json
             FROM eval_run_cases c JOIN eval_case_versions v ON v.id = c.case_version_id
             LEFT JOIN eval_results e ON (e.eval_run_id, e.case_version_id, e.side) = (c.eval_run_id, c.case_version_id, c.side)
             WHERE c.eval_run_id = $1 AND c.side = 'baseline' ORDER BY c.case_version_id",
        ).bind(promotion.eval_run_id).fetch_all(&mut *connection).await?;
        let baseline_cases: Vec<Case> = baseline_rows.into_iter().map(case_from_row).collect();
        let runtime: String = run.get("runtime_profile");
        if let Err(reason) = inspect(&baseline_cases, candidate.id, &runtime, &source_ids, promotion) {
            return Ok(Err(format!("同じ候補の基準側: {reason}")));
        }
    }
    let runtime: String = run.get("runtime_profile");
    let measurements = match inspect(&cases, candidate.id, &runtime, &source_ids, promotion) {
        Ok(cases) => cases,
        Err(reason) => return Ok(Err(reason)),
    };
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

fn case_from_row(row: sqlx::postgres::PgRow) -> Case {
    Case { id: row.get("case_version_id"), expected: row.get("expected_json"), status: row.get("status"), detail: row.get("detail_json") }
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
        if detail["engineReleaseId"].as_i64() != Some(candidate_id)
            || detail["caseVersionId"].as_i64() != Some(case.id)
            || detail["runtimeProfile"].as_str() != Some(runtime)
            || detail["adapter"].as_str() != Some(runtime)
            || detail["runtimeMismatch"].as_bool() != Some(false)
            || detail["adapterVersion"].as_str().is_none_or(str::is_empty)
            || detail["sourceMode"].as_str() != Some("local_sources")
            || detail["sourceIds"] != json!(source_ids)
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
        Case { id, expected, status: Some("passed".into()), detail: Some(detail) }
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
