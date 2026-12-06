mod assets;
mod conversations;
mod evals;
mod identity;
mod knowledge;
mod market;
mod primary_instance;
mod registry;
mod runs;
mod runtime;
mod support;

#[cfg(test)]
mod api_tests;

use std::{env, future::IntoFuture, io, time::Duration};

use axum::{Json, Router, http::header, response::IntoResponse, routing::get};
use serde::Serialize;
use tokio::{net::TcpListener, signal, sync::watch, time};

const LOCAL_API_ADDR: &str = "127.0.0.1:4320";
const DEFAULT_DATABASE_URL: &str = "postgres://sainm@127.0.0.1:5432/miwatashi";
const SHUTDOWN_GRACE: Duration = Duration::from_secs(6);

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let database_url = env::var("MIWATASHI_DATABASE_URL").unwrap_or_else(|_| DEFAULT_DATABASE_URL.to_owned());
    let mut primary = primary_instance::PrimaryInstance::acquire(&database_url).await?;
    // Even with a separate database, a process that cannot bind must never start workers.
    let listener = TcpListener::bind(LOCAL_API_ADDR).await?;
    let store = runs::Store::connect(&database_url).await
        .map_err(|_| io::Error::other("PostgreSQL に接続できません。"))?;
    let identity = identity::Identity::from_env(store.pool().clone())?;
    store.initialize().await.map_err(|error| io::Error::other(format!("マイグレーションに失敗しました: {error}")))?;
    primary.verify().await?;
    recover_startup(&store).await.map_err(|error| io::Error::other(format!("起動時の回復に失敗しました: {error}")))?;
    primary.verify().await?;
    let adapter = runtime::adapter_from_env(store.clone());
    let state = runs::AppState { store, adapter };
    let (stop, mut stop_http) = watch::channel(false);
    let mut workers = [
        runs::spawn_worker(state.clone(), stop.subscribe()),
        evals::spawn_worker(state.clone(), stop.subscribe()),
        conversations::spawn_worker(state.clone(), stop.subscribe()),
        assets::spawn_worker(state.clone(), stop.subscribe()),
    ];
    let protected = Router::new()
        .merge(runs::router(state.clone()))
        .merge(registry::router(state.clone()))
        .merge(assets::router(state.clone()))
        .merge(market::router(state.clone()))
        .merge(conversations::router(state.clone()))
        .merge(knowledge::router(state.clone()))
        .merge(evals::router(state));
    let api = Router::new().route("/api/health", get(health)).merge(identity.protect(protected));

    println!("Investigation API: http://{}", listener.local_addr()?);
    let http = axum::serve(listener, api).with_graceful_shutdown(async move {
        let _ = stop_http.wait_for(|signal| *signal).await;
    }).into_future();
    let monitor = primary.until_lost();
    tokio::pin!(http, monitor);
    let cause = tokio::select! {
        result = &mut http => StopCause::Http(result),
        result = &mut monitor => StopCause::Database(result),
        result = shutdown_signal() => StopCause::Signal(result),
    };
    stop.send_replace(true);
    let result = match cause {
        StopCause::Signal(Ok(())) => {
            tokio::select! {
                result = &mut monitor => result,
                result = time::timeout(SHUTDOWN_GRACE, async {
                    let response = (&mut http).await;
                    for worker in &mut workers { let _ = worker.await; }
                    response
                }) => match result {
                    Ok(response) => response,
                    Err(_) => {
                        eprintln!("Graceful shutdown reached its deadline; remaining jobs are recovered on next start.");
                        Ok(())
                    }
                }
            }
        }
        StopCause::Http(result) | StopCause::Database(result) | StopCause::Signal(result) => result,
    };
    // Keep the dedicated DB session while stopping the worker tasks. Do not wait
    // for an idle SSE connection or for an unbounded engine call on shutdown.
    for worker in &workers { worker.abort(); }
    for worker in &mut workers {
        if !worker.is_finished() { let _ = worker.await; }
    }
    result
}

enum StopCause {
    Http(io::Result<()>),
    Database(io::Result<()>),
    Signal(io::Result<()>),
}

async fn recover_startup(store: &runs::Store) -> Result<(), sqlx::Error> {
    store.recover_interrupted().await?;
    evals::recover_interrupted(store.pool()).await?;
    conversations::recover_interrupted(store.pool()).await?;
    assets::recover_interrupted(store.pool()).await?;
    Ok(())
}

async fn health() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(Health {
            status: "ok",
            service: env!("CARGO_PKG_NAME"),
            version: env!("CARGO_PKG_VERSION"),
        }),
    )
}

async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        signal::ctrl_c().await
    }
}
