mod assets;
mod conversations;
mod evals;
mod identity;
mod knowledge;
mod market;
mod registry;
mod runs;
mod runtime;
mod support;

#[cfg(test)]
mod api_tests;

use std::{env, io};

use axum::{Json, Router, http::header, response::IntoResponse, routing::get};
use serde::Serialize;
use tokio::{net::TcpListener, signal};

const LOCAL_API_ADDR: &str = "127.0.0.1:4320";
const DEFAULT_DATABASE_URL: &str = "postgres://sainm@127.0.0.1:5432/miwatashi";

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let database_url = env::var("MIWATASHI_DATABASE_URL").unwrap_or_else(|_| DEFAULT_DATABASE_URL.to_owned());
    let store = runs::Store::connect(&database_url)
        .await
        .map_err(|error| io::Error::other(format!("PostgreSQL に接続できません: {error}")))?;
    let identity = identity::Identity::from_env(store.pool().clone())?;
    store
        .initialize()
        .await
        .map_err(|error| io::Error::other(format!("マイグレーションに失敗しました: {error}")))?;
    let adapter = runtime::adapter_from_env(store.clone());
    let state = runs::AppState { store, adapter };
    runs::spawn_worker(state.clone());
    evals::spawn_worker(state.clone());
    conversations::spawn_worker(state.clone());
    assets::spawn_worker(state.clone());
    let listener = TcpListener::bind(LOCAL_API_ADDR).await?;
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
    axum::serve(listener, api)
        .with_graceful_shutdown(shutdown())
        .await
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

async fn shutdown() {
    if let Err(error) = signal::ctrl_c().await {
        eprintln!("Could not install Ctrl+C handler: {error}");
        std::future::pending::<()>().await;
    }
}
