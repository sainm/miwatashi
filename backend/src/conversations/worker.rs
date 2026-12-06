use std::time::Duration;

use serde_json::{Value, json};
use sqlx::Row;

use crate::runs::AppState;
use crate::runtime::ExecutionFailure;

pub(crate) async fn recover_interrupted(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
            "UPDATE messages SET status = 'failed', text = '応答が中断されました。' WHERE role = 'assistant' AND status = 'running'",
        )
        .execute(pool)
        .await?;
    Ok(())
}

pub fn spawn_worker(state: AppState, mut stop: tokio::sync::watch::Receiver<bool>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while !*stop.borrow() {
            if let Err(error) = answer_next(&state).await {
                eprintln!("conversations worker failure: {error}");
            }
            tokio::select! {
                _ = stop.wait_for(|value| *value) => break,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
    })
}

async fn answer_next(state: &AppState) -> Result<(), sqlx::Error> {
    let pool = state.store.pool();
    let Some(job) = sqlx::query(
        "WITH next AS (SELECT id FROM messages WHERE role = 'assistant' AND status = 'queued'
         ORDER BY id FOR UPDATE SKIP LOCKED LIMIT 1)
         UPDATE messages m SET status = 'running' FROM next WHERE m.id = next.id
         RETURNING m.id, m.thread_id",
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let id: i64 = job.get("id");
    let thread: i64 = job.get("thread_id");
    let history = sqlx::query(
        "SELECT role, text FROM messages WHERE thread_id = $1 AND id < $2 AND status = 'completed'
         AND mode = 'question' ORDER BY id DESC LIMIT 30",
    )
    .bind(thread)
    .bind(id)
    .fetch_all(pool)
    .await;
    let result = match (state.adapter.as_ref(), history) {
        (Some(adapter), Ok(history)) => {
            let transcript: Vec<_> = history.iter().rev()
                .map(|row| json!({ "role": row.get::<String, _>("role"), "text": row.get::<String, _>("text") }))
                .collect();
            adapter
                .generate_json(
                    &format!("日本語の会話アシスタントです。この会話に回答してください。調査を開始したり、未接続のナレッジを参照したと主張したりしないでください。ツールを使わずに回答してください。会話: {transcript:?}"),
                    &json!({
                        "type": "object", "properties": { "answer": { "type": "string" } },
                        "required": ["answer"], "additionalProperties": false
                    }),
                )
                .await
                .and_then(|value| {
                    value.get("answer").and_then(Value::as_str)
                        .filter(|text| !text.trim().is_empty())
                        .map(|text| text.chars().take(12_000).collect::<String>())
                        .ok_or(ExecutionFailure::InvalidOutput)
                })
        }
        (_, Err(_)) => Err(ExecutionFailure::StorageFailed),
        _ => Err(ExecutionFailure::Unavailable),
    };
    let (status, text) = match result {
        Ok(text) => ("completed", text),
        Err(error) => ("failed", format!("応答を生成できませんでした（{}）。", error.code())),
    };
    sqlx::query("UPDATE messages SET status = $2, text = $3 WHERE id = $1 AND status = 'running'")
        .bind(id)
        .bind(status)
        .bind(&text)
        .execute(pool)
        .await?;
    Ok(())
}
