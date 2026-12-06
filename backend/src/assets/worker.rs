use std::time::Duration;

use serde_json::{Value, json};
use sqlx::Row;

use crate::runs::AppState;

pub(crate) async fn recover_interrupted(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
            "UPDATE asset_suggestions SET state = 'failed', failure_code = 'interrupted', finished_at = now()
             WHERE state = 'running'",
        )
        .execute(pool)
        .await?;
    Ok(())
}

pub fn spawn_worker(state: AppState, mut stop: tokio::sync::watch::Receiver<bool>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while !*stop.borrow() {
            if let Err(error) = generate_next(&state).await {
                eprintln!("assets worker failure: {error}");
            }
            tokio::select! {
                _ = stop.wait_for(|value| *value) => break,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
    })
}

async fn generate_next(state: &AppState) -> Result<(), sqlx::Error> {
    let pool = state.store.pool();
    let Some(row) = sqlx::query(
        "WITH next AS (SELECT id FROM asset_suggestions WHERE state = 'queued' ORDER BY id FOR UPDATE SKIP LOCKED LIMIT 1)
         UPDATE asset_suggestions s SET state = 'running' FROM next, assets a
         WHERE s.id = next.id AND a.id = s.asset_id
         RETURNING s.id, s.instruction, s.base_revision, a.revision, a.draft_json, a.kind",
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let id: i64 = row.get("id");
    let result = if row.get::<i32, _>("revision") != row.get::<i32, _>("base_revision") {
        Err("stale_revision")
    } else if let (Some(adapter), Some(instruction)) = (state.adapter.as_ref(), row.get::<Option<String>, _>("instruction")) {
        let draft = row.get::<Value, _>("draft_json");
        let kind = row.get::<String, _>("kind");
        let prompt = format!(
            "日本語で {kind} の編集用草案を作成してください。ファイルやツールを実行せず、現在の草案と同じ形の完全な JSON を draftJson 文字列に入れてください。型を維持し、変更不要な設定を保持してください。\n要件: {instruction}\n現在の草案: {draft}"
        );
        let schema = json!({
            "type": "object", "properties": { "draftJson": { "type": "string" } },
            "required": ["draftJson"], "additionalProperties": false
        });
        adapter.generate_json(&prompt, &schema).await.map_err(|error| error.code())
            .and_then(|value| {
                value.get("draftJson").and_then(Value::as_str)
                    .filter(|text| text.len() <= super::MAX_DRAFT_BYTES)
                    .and_then(|text| serde_json::from_str::<Value>(text).ok())
                    .filter(Value::is_object)
                    .ok_or("engine_invalid_output")
            })
    } else {
        Err("runtime_unconfigured")
    };
    let (status, proposal, failure) = match result {
        Ok(proposal) => ("succeeded", Some(proposal), None),
        Err(code) => ("failed", None, Some(code)),
    };
    sqlx::query(
        "UPDATE asset_suggestions SET state = $2, proposal_json = $3, failure_code = $4, finished_at = now()
         WHERE id = $1 AND state = 'running'",
    )
    .bind(id)
    .bind(status)
    .bind(proposal)
    .bind(failure)
    .execute(pool)
    .await?;
    Ok(())
}
