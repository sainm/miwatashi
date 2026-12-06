use std::collections::HashMap;

use axum::{Json, extract::{Query, State}, http::header};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use super::{ApiError, AppState, SourceBody, timestamp, validate_identifier, validate_positive};
use crate::support;

const MAX_VERSIONS: usize = 100;
const MAX_DIFF_CELLS: usize = 1_000_000;
const MAX_PREVIEW_ROWS: usize = 160;
const MAX_PREVIEW_CHARS: usize = 1200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VersionsQuery {
    project_id: String,
    source_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CompareQuery {
    project_id: String,
    before_id: i64,
    after_id: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VersionsBody {
    versions: Vec<SourceBody>,
    truncated: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CompareBody {
    before: SourceBody,
    after: SourceBody,
    pub(super) diff: Diff,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Diff {
    pub(super) algorithm: &'static str,
    additions: usize,
    removals: usize,
    omitted_rows: usize,
    pub(super) rows: Vec<DiffRow>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DiffRow {
    kind: &'static str,
    pub(super) source_id: i64,
    pub(super) line: usize,
    text: String,
    clipped: bool,
}

pub(super) async fn versions(
    State(state): State<AppState>,
    Query(query): Query<VersionsQuery>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(query.source_id, "資料 ID")?;
    support::authorize_run(&state, &query.project_id, &support::READ_ROLES).await?;
    // Resolve the filename via a project-scoped version ID, never by untrusted path.
    let rows = sqlx::query(
        "SELECT v.id, v.name, v.imported_at FROM local_sources anchor
         JOIN local_sources v ON v.project_id = anchor.project_id AND v.name = anchor.name
         WHERE anchor.id = $1 AND anchor.project_id = $2 ORDER BY v.id DESC LIMIT $3",
    ).bind(query.source_id).bind(&query.project_id).bind((MAX_VERSIONS + 1) as i64)
        .fetch_all(state.store.pool()).await?;
    if rows.is_empty() { return Err(support::not_found("資料版が見つかりません。")); }
    let truncated = rows.len() > MAX_VERSIONS;
    let versions = rows.iter().take(MAX_VERSIONS).map(metadata).collect();
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(VersionsBody { versions, truncated })))
}

pub(super) async fn compare(
    State(state): State<AppState>,
    Query(query): Query<CompareQuery>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(query.before_id, "比較元の資料版 ID")?;
    validate_positive(query.after_id, "比較先の資料版 ID")?;
    support::authorize_run(&state, &query.project_id, &support::READ_ROLES).await?;
    let result = compare_pair(&state, &query.project_id, query.before_id, query.after_id).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

pub(super) async fn compare_pair(state: &AppState, project_id: &str, before_id: i64, after_id: i64) -> Result<CompareBody, ApiError> {
    if before_id == after_id {
        return Err(support::invalid_input("異なる 2 つの資料版を選んでください。"));
    }
    let rows = sqlx::query(
        "SELECT id, name, imported_at, content FROM local_sources WHERE project_id = $1 AND id = ANY($2)",
    ).bind(project_id).bind([before_id, after_id].as_slice())
        .fetch_all(state.store.pool()).await?;
    let before = rows.iter().find(|row| row.get::<i64, _>("id") == before_id);
    let after = rows.iter().find(|row| row.get::<i64, _>("id") == after_id);
    let (Some(before), Some(after)) = (before, after) else { return Err(support::not_found("資料版が見つかりません。")); };
    let before_meta = metadata(before);
    let after_meta = metadata(after);
    if before_meta.name != after_meta.name {
        return Err(support::invalid_input("同じ資料名の版を選んでください。"));
    }
    let (a, b) = (before.get::<String, _>("content"), after.get::<String, _>("content"));
    let diff = tokio::task::spawn_blocking(move || changes(before_id, &a, after_id, &b))
        .await.map_err(|_| ApiError::internal("資料の差分を計算できません。"))?;
    Ok(CompareBody { before: before_meta, after: after_meta, diff })
}

fn metadata(row: &sqlx::postgres::PgRow) -> SourceBody {
    SourceBody { id: row.get("id"), name: row.get("name"), imported_at: timestamp(row.get::<DateTime<Utc>, _>("imported_at")) }
}

fn changes(before_id: i64, before: &str, after_id: i64, after: &str) -> Diff {
    let before: Vec<_> = before.lines().collect();
    let after: Vec<_> = after.lines().collect();
    let start = before.iter().zip(&after).take_while(|(left, right)| left == right).count();
    let suffix = before[start..].iter().rev().zip(after[start..].iter().rev())
        .take_while(|(left, right)| left == right).count();
    let before = &before[start..before.len()-suffix];
    let after = &after[start..after.len()-suffix];
    let mut diff = Diff { algorithm: "line_lcs", additions: 0, removals: 0, omitted_rows: 0, rows: vec![] };
    let mut emit = |kind, source_id, index: usize, text: &str| {
        if kind == "removed" { diff.removals += 1 } else { diff.additions += 1 };
        if diff.rows.len() == MAX_PREVIEW_ROWS { diff.omitted_rows += 1; return; }
        let preview: String = text.chars().take(MAX_PREVIEW_CHARS).collect();
        let clipped = preview.len() != text.len();
        diff.rows.push(DiffRow { kind, source_id, line: start + index + 1, text: preview, clipped });
    };
    let (height, width) = (before.len() + 1, after.len() + 1);
    // Large blocks are shown honestly as unaligned replacements rather than
    // spending unbounded time/memory or inventing matching line pairs.
    if before.is_empty() || after.is_empty() || height.saturating_mul(width) > MAX_DIFF_CELLS {
        for (index, line) in before.iter().enumerate() { emit("removed", before_id, index, line); }
        for (index, line) in after.iter().enumerate() { emit("added", after_id, index, line); }
        if !before.is_empty() && !after.is_empty() { diff.algorithm = "replacement_block"; }
        return diff;
    }
    let mut keys = HashMap::new();
    let mut next = 0u32;
    let mut intern = |line| *keys.entry(line).or_insert_with(|| { next += 1; next });
    let left: Vec<_> = before.iter().map(|line| intern(*line)).collect();
    let right: Vec<_> = after.iter().map(|line| intern(*line)).collect();
    let mut lcs = vec![0u32; height * width];
    for i in (0..left.len()).rev() {
        for j in (0..right.len()).rev() {
            lcs[i * width + j] = if left[i] == right[j] { 1 + lcs[(i+1) * width + j+1] }
                else { lcs[(i+1) * width + j].max(lcs[i * width + j+1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < left.len() || j < right.len() {
        if i < left.len() && j < right.len() && left[i] == right[j] { i += 1; j += 1; }
        else if i < left.len() && (j == right.len() || lcs[(i+1) * width + j] >= lcs[i * width + j+1]) {
            emit("removed", before_id, i, before[i]); i += 1;
        } else {
            emit("added", after_id, j, after[j]); j += 1;
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifted_replacement_keeps_original_line_numbers() {
        let diff = changes(10, "画面\n入力上限: 20\n終端\n", 20, "画面\n\n入力上限: 30\n終端\n");
        assert_eq!((diff.removals, diff.additions, diff.omitted_rows), (1, 2, 0));
        assert_eq!(diff.rows.iter().map(|row| (row.kind, row.source_id, row.line)).collect::<Vec<_>>(),
            vec![("removed", 10, 2), ("added", 20, 2), ("added", 20, 3)]);
        assert!(changes(10, "a\r\nb\r\n", 11, "a\nb\n").rows.is_empty());
    }

    #[test]
    fn very_large_disjoint_middle_is_bounded() {
        let diff = changes(1, &"a\n".repeat(1500), 2, &"b\n".repeat(1500));
        assert_eq!(diff.algorithm, "replacement_block");
        assert_eq!(diff.rows.len(), MAX_PREVIEW_ROWS);
        assert_eq!(diff.omitted_rows, 3000 - MAX_PREVIEW_ROWS);
    }
}
