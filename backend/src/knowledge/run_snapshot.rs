use sqlx::PgConnection;

use super::search::{Binding, Failure, SourceResults};

pub(crate) struct Snapshot {
    pub id: i64,
    pub key: String,
    ref_key: String,
}

impl Snapshot {
    /// Check the Run's existing fixed connection and project, never the current project default.
    pub(crate) async fn resolve(
        db: &mut PgConnection, project: &str, run: i64, snapshot: i64,
    ) -> Result<Option<Self>, sqlx::Error> {
        let selected: Option<(String, String)> = sqlx::query_as(
            "SELECT s.snapshot_key, c.ref_key FROM knowledge_snapshots s
             JOIN knowledge_connections c ON c.id = s.connection_id
             JOIN run_contexts ctx ON ctx.knowledge_connection_id = c.id AND ctx.project_id = c.project_id
             WHERE ctx.run_id = $1 AND c.project_id = $2 AND s.id = $3 AND c.kind = 'external_kb'",
        ).bind(run).bind(project).bind(snapshot).fetch_optional(db).await?;
        Ok(selected.map(|(key, ref_key)| Self { id: snapshot, key, ref_key }))
    }

    pub(crate) async fn search(&self, project: &str, objective: &str) -> Result<SourceResults, Failure> {
        let query: String = objective.trim().chars().take(500).collect();
        Binding::configured(project, &self.ref_key)?.search(&self.key, &query).await
    }
}

/// Callers holding the Run row lock use the same check for manual and automatic evidence.
pub(crate) async fn conflicts(
    db: &mut PgConnection, run: i64, snapshot: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM run_external_evidence WHERE run_id = $1 AND snapshot_id <> $2)
             OR EXISTS (SELECT 1 FROM run_executions WHERE run_id = $1
                         AND jsonb_typeof(request_spec_json->'externalSnapshotId') = 'number'
                         AND request_spec_json->'externalSnapshotId' <> to_jsonb($2::bigint))",
    ).bind(run).bind(snapshot).fetch_one(db).await
}
