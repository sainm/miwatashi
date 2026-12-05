use axum::{Json, Router, extract::Path, http::{StatusCode, header}, response::IntoResponse, routing::{get, post}};
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub async fn start() -> anyhow::Result<(std::net::SocketAddr, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let service = Router::new().route("/v1/responses", post(respond))
        .route("/v1/models", get(|| async { Json(json!({"object":"list","data":[]})) }))
        .route("/v1/models/{name}", get(|Path(name): Path<String>| async move { Json(json!({"id":name,"object":"model"})) }));
    let task = tokio::spawn(async move { let _ = axum::serve(listener, service).await; });
    Ok((addr, task))
}

async fn respond(Json(request): Json<Value>) -> impl IntoResponse {
    let inputs = request.get("input").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let input = request.to_string();
    if input.contains("DEMO_CANCEL") {
        tokio::time::sleep(std::time::Duration::from_secs(25)).await;
    }
    if input.contains("DEMO_FAIL") {
        return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json")], json!({"error":{"message":"Intentional local fixture failure","type":"invalid_request_error","code":"fixture_failure"}}).to_string());
    }
    let has_fixture_result = inputs.iter().any(|item| {
        item["type"] == "function_call_output" && item.to_string().contains("cis-r30")
    });
    let (id, output, delta) = if has_fixture_result {
        let text = "サンプル資料で顧客コードの必須チェックと共通処理の参照を確認しました。";
        ("resp_demo_2", json!({"id":"msg_demo","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":text,"annotations":[]}]}), Some(text))
    } else {
        let tools = request["tools"].as_array().map(Vec::as_slice).unwrap_or_default();
        let flat = tools.iter().find_map(|item| item["name"].as_str().filter(|name| *name == "mcp__investigation_demo__read_evidence").map(|name| (name, None)));
        let namespaced = tools.iter().find_map(|item| {
            let namespace = item["name"].as_str().filter(|name| *name == "mcp__investigation_demo__")?;
            let found = item["tools"].as_array()?.iter().any(|tool| tool["name"] == "read_evidence");
            found.then_some(("read_evidence", Some(namespace)))
        });
        let Some((name, namespace)) = flat.or(namespaced) else {
            return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json")], json!({"error":{"message":"The synthetic MCP tool was not advertised.","type":"invalid_request_error"}}).to_string());
        };
        let mut call = json!({"type":"function_call","id":"fc_demo","status":"completed","call_id":"call_demo","name":name,"arguments":"{\"source_id\":\"design\"}"});
        if let Some(namespace) = namespace { call["namespace"] = json!(namespace); }
        ("resp_demo_1", call, None)
    };
    let mut events = vec![
        ("response.created", json!({"response":{"id":id,"object":"response","status":"in_progress","output":[]}})),
        ("response.output_item.added", json!({"output_index":0,"item":output})),
    ];
    if let Some(text) = delta {
        events.push(("response.output_text.delta", json!({"output_index":0,"content_index":0,"item_id":"msg_demo","delta":text})));
    }
    events.push(("response.output_item.done", json!({"output_index":0,"item":output})));
    events.push(("response.completed", json!({"response":{"id":id,"object":"response","status":"completed","output":[output],"usage":{"input_tokens":10,"output_tokens":10,"total_tokens":20}}})));
    let body = events.into_iter().enumerate().map(|(index,(name, mut data))| {
        data["type"] = json!(name);
        data["sequence_number"] = json!(index);
        format!("event: {name}\ndata: {data}\n\n")
    }).collect::<String>();
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/event-stream")], body)
}
