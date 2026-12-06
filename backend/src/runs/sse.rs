use std::{convert::Infallible, time::Duration};

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::sse::{Event, KeepAlive, KeepAliveStream, Sse},
};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use super::{ApiError, AppState, EventBody, EventsQuery, validate_identifier, validate_positive};

const BATCH_LIMIT: i64 = 128;
const IDLE_REFRESH: Duration = Duration::from_secs(15);

pub async fn run_events(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<EventsQuery>,
    headers: HeaderMap,
) -> Result<Sse<KeepAliveStream<ReceiverStream<Result<Event, Infallible>>>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    validate_positive(run_id, "Run ID")?;
    let store = state.store;
    if store.get_run(&query.project_id, run_id).await?.is_none() {
        return Err(ApiError::not_found("Run が見つかりません。"));
    }
    let mut cursor = query.after.unwrap_or(0);
    if let Some(value) = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i32>().ok())
    {
        cursor = value;
    }
    let (sender, receiver) = mpsc::channel::<Result<Event, Infallible>>(64);
    let notify = store.subscribe();
    let project_id = query.project_id;
    let subject = crate::identity::subject();
    tokio::spawn(async move {
        loop {
            // A long-lived stream must not keep reading after project access is removed.
            match store.member_roles_for(&project_id, &subject).await {
                Ok(Some(roles)) if crate::support::permitted(&roles, &crate::support::READ_ROLES) => {}
                _ => return,
            }
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let events = match store.events_after(&project_id, run_id, cursor, BATCH_LIMIT).await {
                Ok(Some(events)) => events,
                Ok(None) => return,
                Err(error) => {
                    eprintln!("event stream failure: {error}");
                    return;
                }
            };
            let has_more = events.len() == BATCH_LIMIT as usize;
            for event in events {
                cursor = event.sequence;
                let Ok(payload) = serde_json::to_string(&EventBody::from(event)) else {
                    return;
                };
                let frame = Event::default()
                    .id(cursor.to_string())
                    .event("run.event")
                    .data(payload);
                if sender.send(Ok(frame)).await.is_err() {
                    return;
                }
            }
            if has_more {
                continue;
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(IDLE_REFRESH) => {}
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(receiver)).keep_alive(KeepAlive::new().interval(IDLE_REFRESH)))
}
