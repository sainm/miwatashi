use axum::{Json, extract::{Path, State}};
use serde::Serialize;
use sqlx::Row;

use super::{ApiError, AppState, validate_identifier};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Dashboard {
    awaiting_review: i64,
    outstanding_questions: i64,
    areas: Vec<Area>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Area {
    domain_id: Option<String>,
    process_id: Option<String>,
    findings: i64,
    awaiting_review: i64,
    run_ids: Vec<i64>,
}

pub(super) async fn get_dashboard(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Dashboard>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    crate::support::authorize_run(&state, &project_id, &crate::support::READ_ROLES).await?;
    let rows = sqlx::query(
        "WITH latest AS (
             SELECT DISTINCT ON (e.run_id) e.id FROM run_executions e JOIN runs r ON r.id = e.run_id
             WHERE r.project_id = $1 AND e.status = 'succeeded' ORDER BY e.run_id, e.id DESC
         )
         SELECT NULLIF(f.target_json ->> 'domainId', '') AS domain_id,
                NULLIF(f.target_json ->> 'processId', '') AS process_id,
                count(*) AS findings, count(*) FILTER (WHERE f.review_state = 'draft') AS awaiting_review,
                sum(jsonb_array_length(f.open_questions_json)) AS outstanding_questions,
                array_agg(DISTINCT f.run_id ORDER BY f.run_id DESC) AS run_ids
         FROM run_findings f JOIN latest ON latest.id = f.execution_id
         GROUP BY domain_id, process_id ORDER BY domain_id NULLS LAST, process_id NULLS LAST",
    ).bind(&project_id).fetch_all(state.store.pool()).await?;
    let mut dashboard = Dashboard { awaiting_review: 0, outstanding_questions: 0, areas: Vec::new() };
    for row in rows {
        let awaiting_review = row.get("awaiting_review");
        dashboard.awaiting_review += awaiting_review;
        dashboard.outstanding_questions += row.get::<i64, _>("outstanding_questions");
        dashboard.areas.push(Area {
            domain_id: row.get("domain_id"), process_id: row.get("process_id"),
            findings: row.get("findings"), awaiting_review, run_ids: row.get("run_ids"),
        });
    }
    Ok(Json(dashboard))
}
