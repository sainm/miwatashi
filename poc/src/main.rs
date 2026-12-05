mod codex;
mod knowledge;
mod model_fixture;

use anyhow::{Result, bail};
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use codex::{Outcome, Scenario};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};

#[derive(Clone)]
struct LocalPoc {
    codex: PathBuf,
    gate: Arc<Semaphore>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().unwrap_or_default().to_string_lossy().into_owned();
    if mode == "mcp" { return knowledge::serve().await; }
    let Some(path) = args.next() else { bail!("Use smoke|cancel|failure|web /absolute/path/to/codex"); };
    let codex = PathBuf::from(path).canonicalize()?;
    match mode.as_str() {
        "web" => {
            let listener = TcpListener::bind(("127.0.0.1", 4318)).await?;
            let state = LocalPoc { codex, gate: Arc::new(Semaphore::new(1)) };
            println!("Local PoC listening on {}", listener.local_addr()?);
            axum::serve(listener, Router::new().route("/poc/run", post(run)).with_state(state)).await?;
        }
        "smoke" | "cancel" | "failure" => {
            let scenario = match mode.as_str() { "cancel" => Scenario::Cancel, "failure" => Scenario::Fail, _ => Scenario::Complete };
            let result = timeout(Duration::from_secs(45), codex::exercise(&codex, scenario)).await??;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        _ => bail!("Unknown PoC mode"),
    };
    Ok(())
}

async fn run(State(state): State<LocalPoc>) -> Result<Json<Outcome>, (StatusCode, String)> {
    let _permit = state.gate.try_acquire().map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "別の試行を実行中です。".into()))?;
    match timeout(Duration::from_secs(35), codex::exercise(&state.codex, Scenario::Complete)).await {
        Ok(Ok(outcome)) => Ok(Json(outcome)),
        Ok(Err(error)) => {
            eprintln!("PoC connector: {error:#}");
            Err((StatusCode::BAD_GATEWAY, "ローカルの Codex / MCP 試行が失敗しました。".into()))
        }
        Err(_) => Err((StatusCode::GATEWAY_TIMEOUT, "ローカルの Codex / MCP 試行がタイムアウトしました。".into())),
    }
}
