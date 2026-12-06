use axum::{Json, Router, extract::{Path, Query, State}, http::header, routing::get};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;

use super::{ApiError, AppState, ProjectQuery, source_history};
use crate::support;

const LIMIT: usize = 500;
const COLUMNS: &str = "id, before_id, after_id, source_id, source_line, source_name, excerpt, evidence_sequence, candidate_id, candidate_revision, candidate_label, candidate_state, candidate_rationale, decision, reason, reviewer_id, reviewed_at";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairQuery {
    project_id: String,
    before_id: i64,
    after_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecordDecision {
    before_id: i64,
    after_id: i64,
    source_id: i64,
    source_line: i32,
    candidate_id: i64,
    candidate_revision: i32,
    decision: String,
    reason: String,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Review {
    id: i64,
    before_id: i64,
    after_id: i64,
    source_id: i64,
    source_line: i32,
    source_name: String,
    excerpt: String,
    evidence_sequence: i32,
    candidate_id: i64,
    candidate_revision: i32,
    candidate_label: String,
    candidate_state: String,
    candidate_rationale: String,
    decision: String,
    reason: String,
    reviewer_id: String,
    reviewed_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct ReviewList {
    reviews: Vec<Review>,
    truncated: bool,
}

fn validate_scope(project: &str, run: i64, before: i64, after: i64) -> Result<(), ApiError> {
    support::validate_identifier(project, "projectId")?;
    for (id, label) in [(run, "Run ID"), (before, "比較元の版"), (after, "比較先の版")] {
        support::validate_positive(id, label)?;
    }
    if before == after { return Err(support::invalid_input("異なる 2 つの資料版を選んでください。")); }
    Ok(())
}

async fn list(State(state): State<AppState>, Path(run_id): Path<i64>, Query(q): Query<PairQuery>)
    -> Result<impl axum::response::IntoResponse, ApiError> {
    validate_scope(&q.project_id, run_id, q.before_id, q.after_id)?;
    support::authorize_run(&state, &q.project_id, &support::READ_ROLES).await?;
    if state.store.get_run(&q.project_id, run_id).await?.is_none() {
        return Err(support::not_found("調査が見つかりません。"));
    }
    let same_name: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM local_sources a JOIN local_sources b ON a.project_id = b.project_id AND a.name = b.name
         WHERE a.project_id = $1 AND a.id = $2 AND b.id = $3)"
    ).bind(&q.project_id).bind(q.before_id).bind(q.after_id).fetch_one(state.store.pool()).await?;
    if !same_name { return Err(support::not_found("同じ資料名の版が見つかりません。")); }
    let mut reviews = sqlx::query_as::<_, Review>(&format!(
        "SELECT {COLUMNS} FROM run_change_reviews WHERE run_id = $1 AND before_id = $2 AND after_id = $3 ORDER BY id DESC LIMIT $4"
    )).bind(run_id).bind(q.before_id).bind(q.after_id).bind((LIMIT + 1) as i64).fetch_all(state.store.pool()).await?;
    let truncated = reviews.len() > LIMIT;
    reviews.truncate(LIMIT);
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(ReviewList { reviews, truncated })))
}

async fn record(State(state): State<AppState>, Path(run_id): Path<i64>, Query(q): Query<ProjectQuery>,
    support::JsonBody(input): support::JsonBody<RecordDecision>) -> Result<Json<Review>, ApiError> {
    validate_scope(&q.project_id, run_id, input.before_id, input.after_id)?;
    support::validate_positive(i64::from(input.source_line), "行番号")?;
    support::validate_positive(input.candidate_id, "影響候補 ID")?;
    support::validate_revision(input.candidate_revision)?;
    support::validate_choice(&input.decision, &["confirmed", "rejected", "needs_more_evidence"], "decision")?;
    let reason = input.reason.trim();
    support::validate_required_text(reason, 2000, "reason")?;
    if input.source_id != input.before_id && input.source_id != input.after_id {
        return Err(support::invalid_input("変更行は比較した資料版から選んでください。"));
    }
    support::authorize_run(&state, &q.project_id, &support::REVIEWER_ROLES).await?;
    if state.store.get_run(&q.project_id, run_id).await?.is_none() {
        return Err(support::not_found("調査が見つかりません。"));
    }
    let pair = source_history::compare_pair(&state, &q.project_id, input.before_id, input.after_id).await?;
    if pair.diff.algorithm != "line_lcs" {
        return Err(support::invalid_input("照合できない置換ブロックは行単位で審査できません。"));
    }
    if !pair.diff.rows.iter().any(|row| row.source_id == input.source_id && row.line == input.source_line as usize) {
        return Err(support::invalid_input("差分に表示された変更行を指定してください。"));
    }
    let mut tx = state.store.pool().begin().await?;
    let Some((target, impact_state, rationale, revision)) = sqlx::query_as::<_, (Value, String, String, i32)>(
        "SELECT target_json, impact_state, rationale, revision FROM run_candidates WHERE run_id = $1 AND id = $2 FOR UPDATE"
    ).bind(run_id).bind(input.candidate_id).fetch_optional(&mut *tx).await? else {
        return Err(support::not_found("調査の影響候補が見つかりません。"));
    };
    if let Some(old) = sqlx::query_as::<_, Review>(&format!(
        "SELECT {COLUMNS} FROM run_change_reviews WHERE run_id = $1 AND before_id = $2 AND after_id = $3 AND source_id = $4 AND source_line = $5 AND candidate_id = $6 AND candidate_revision = $7"
    )).bind(run_id).bind(input.before_id).bind(input.after_id).bind(input.source_id).bind(input.source_line)
        .bind(input.candidate_id).bind(input.candidate_revision).fetch_optional(&mut *tx).await? {
        return if old.decision == input.decision && old.reason == reason { Ok(Json(old)) }
            else { Err(support::invalid_transition("この候補版と変更行の判定は記録済みです。候補を更新して再審査してください。")) };
    }
    if revision != input.candidate_revision { return Err(support::revision_conflict()); }

    let Some((sequence, excerpt, name)) = sqlx::query_as::<_, (i32, String, String)>(
        "SELECT e.sequence, e.text, s.name FROM run_events e JOIN local_sources s ON s.id = e.source_id
         WHERE e.run_id = $1 AND e.source_id = $2 AND e.source_line = $3 AND e.kind = 'run.evidence_added' ORDER BY e.sequence LIMIT 1"
    ).bind(run_id).bind(input.source_id).bind(input.source_line).fetch_optional(&mut *tx).await? else {
        return Err(support::invalid_transition("先にこの変更行を調査の根拠に追加してください。"));
    };
    let fallback = format!("候補 #{}", input.candidate_id);
    let label = target.get("label").or_else(|| target.get("name")).and_then(Value::as_str)
        .filter(|label| !label.trim().is_empty()).unwrap_or(&fallback);
    let saved = sqlx::query_as::<_, Review>(&format!(
        "INSERT INTO run_change_reviews
         (run_id, before_id, after_id, source_id, source_line, source_name, excerpt, evidence_sequence,
          candidate_id, candidate_revision, candidate_label, candidate_state, candidate_rationale, decision, reason, reviewer_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) RETURNING {COLUMNS}"
    )).bind(run_id).bind(input.before_id).bind(input.after_id).bind(input.source_id).bind(input.source_line)
        .bind(name).bind(excerpt).bind(sequence).bind(input.candidate_id).bind(revision).bind(label)
        .bind(impact_state).bind(rationale).bind(input.decision).bind(reason).bind(crate::identity::subject()).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/runs/{id}/change-reviews", get(list).post(record))
}
