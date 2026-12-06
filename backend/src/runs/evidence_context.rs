use axum::{
    Json,
    extract::{Path, Query, State},
    http::header,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use super::{ApiError, AppState, SourceBody, timestamp, validate_identifier, validate_positive};
use crate::support;

const CONTEXT_RADIUS: usize = 5;
const MAX_PREVIEW_CHARS: usize = 1_200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ContextQuery {
    project_id: String,
    archive_id: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextBody {
    source: SourceBody,
    anchor_line: i32,
    lines: Vec<ContextLine>,
    omitted_before: bool,
    omitted_after: bool,
}

#[derive(Serialize)]
struct ContextLine {
    line: usize,
    text: String,
    clipped: bool,
}

pub(super) async fn get_context(
    State(state): State<AppState>,
    Path((run_id, sequence)): Path<(i64, i32)>,
    Query(query): Query<ContextQuery>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(sequence.into(), "根拠番号")?;
    if let Some(archive_id) = query.archive_id {
        validate_positive(archive_id, "アーカイブ ID")?;
    }
    support::authorize_run(&state, &query.project_id, &support::READ_ROLES).await?;

    // Resolve only a saved evidence event and its pinned local source ID. An archive
    // request must also match the frozen source, line and quote, not only the live Run.
    let row = sqlx::query(
        "SELECT s.id, s.name, s.imported_at, s.content, e.source_line, e.text
         FROM runs r JOIN run_events e ON e.run_id = r.id
         JOIN local_sources s ON s.id = e.source_id AND s.project_id = r.project_id
         WHERE r.project_id = $1 AND r.id = $2 AND e.sequence = $3 AND e.kind = 'run.evidence_added'
         AND ($4::bigint IS NULL OR EXISTS (
             SELECT 1 FROM run_archives a
             CROSS JOIN LATERAL jsonb_array_elements(
                 CASE WHEN jsonb_typeof(a.report_json->'evidence') = 'array'
                 THEN a.report_json->'evidence' ELSE '[]'::jsonb END
             ) AS frozen(item)
             WHERE a.id = $4 AND a.run_id = r.id
             AND frozen.item @> jsonb_build_object('sequence', e.sequence, 'kind', 'run.evidence_added',
                 'source', jsonb_build_object('id', s.id, 'line', e.source_line), 'text', e.text)
         ))",
    )
    .bind(&query.project_id)
    .bind(run_id)
    .bind(sequence)
    .bind(query.archive_id)
    .fetch_optional(state.store.pool())
    .await?;
    let unavailable = || support::not_found("保存済みの根拠に対応する固定資料を確認できません。");
    let row = row.ok_or_else(unavailable)?;
    let content: String = row.try_get("content")?;
    let quote: String = row.try_get("text")?;
    let anchor_line: i32 = row.try_get("source_line")?;
    let (lines, omitted_before, omitted_after) = window(&content, anchor_line, &quote).ok_or_else(unavailable)?;
    let source = SourceBody {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        imported_at: timestamp(row.try_get::<DateTime<Utc>, _>("imported_at")?),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(ContextBody { source, anchor_line, lines, omitted_before, omitted_after })))
}

fn window(content: &str, anchor_line: i32, quote: &str) -> Option<(Vec<ContextLine>, bool, bool)> {
    let anchor = usize::try_from(anchor_line).ok()?.checked_sub(1)?;
    let start = anchor.saturating_sub(CONTEXT_RADIUS);
    let end = anchor + CONTEXT_RADIUS;
    let mut iter = content.lines().skip(start).enumerate();
    let mut lines = Vec::new();
    let mut matched = false;
    let mut omitted_after = false;
    for (offset, text) in iter.by_ref() {
        let index = start + offset;
        if index > end {
            omitted_after = true;
            break;
        }
        if index == anchor {
            if text != quote { return None; }
            matched = true;
        }
        let preview: String = text.chars().take(MAX_PREVIEW_CHARS).collect();
        let clipped = preview.len() != text.len();
        lines.push(ContextLine { line: index + 1, text: preview, clipped });
    }
    matched.then_some((lines, start > 0, omitted_after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_is_bounded_and_does_not_guess_a_missing_or_changed_anchor() {
        let entries: Vec<_> = (1..=15).map(|index| format!("line {index}")).collect();
        let content = entries.join("\r\n") + "\r\n";
        let (lines, omitted_before, omitted_after) = window(&content, 8, "line 8").unwrap();
        assert_eq!(lines.len(), 11);
        assert_eq!((lines[0].line, lines[5].line, lines[10].line), (3, 8, 13));
        assert!(omitted_before && omitted_after);
        assert!(window(&content, 8, "line 9").is_none());
        assert!(window(&content, 16, "").is_none());
    }

    #[tokio::test]
    async fn access_denies_a_project_without_membership_even_for_a_valid_sequence() {
        use axum::{http::StatusCode, response::IntoResponse};
        use super::super::{Store, TEST_LOCK, WriteOutcome};

        let _guard = TEST_LOCK.lock().await;
        let url = std::env::var("MIWATASHI_TEST_DATABASE_URL").expect("test database URL");
        let store = Store::connect(&url).await.expect("connect");
        store.initialize().await.expect("migrate");
        let project_id = "evidence-context-private";
        store.seed_project_for_tests(project_id).await.expect("project without members");
        let (WriteOutcome::Created(run) | WriteOutcome::Existing(run)) = store
            .create_run(project_id, "context-access", "固定版", "文脈を確認")
            .await.expect("run") else { panic!("run not set up") };
        let (WriteOutcome::Created(source) | WriteOutcome::Existing(source)) = store
            .import_source(project_id, "private.txt", "前\n根拠\n後")
            .await.expect("source") else { panic!("source not set up") };
        let (WriteOutcome::Created(evidence) | WriteOutcome::Existing(evidence)) = store
            .add_evidence(project_id, run.id, source.id, 2).await.expect("saved evidence")
            else { panic!("evidence not set up") };
        let result = get_context(State(AppState { store, adapter: None }), Path((run.id, evidence.sequence)),
            Query(ContextQuery { project_id: project_id.into(), archive_id: None })).await;
        let Err(error) = result else { panic!("unauthorized context was returned") };
        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn clip_is_unicode_safe_and_file_boundaries_keep_original_line_numbers() {
        let long = "あ".repeat(MAX_PREVIEW_CHARS + 1);
        let (_, omitted_before, omitted_after) = window("前\r\n根拠\r\n", 2, "根拠").unwrap();
        assert!(!omitted_before && !omitted_after);
        let (lines, _, _) = window(&long, 1, &long).unwrap();
        assert_eq!(lines[0].text.chars().count(), MAX_PREVIEW_CHARS);
        assert!(lines[0].clipped);
    }
}
