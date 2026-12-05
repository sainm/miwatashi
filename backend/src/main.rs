use axum::{Json, Router, http::header, response::IntoResponse, routing::get};
use serde::Serialize;
use std::io;
use tokio::{net::TcpListener, signal};

const LOCAL_API_ADDR: &str = "127.0.0.1:4320";

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let listener = TcpListener::bind(LOCAL_API_ADDR).await?;
    let api = Router::new().route("/api/health", get(health));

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
