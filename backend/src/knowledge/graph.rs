use std::collections::{HashMap, HashSet, VecDeque};

use axum::{Json, extract::{Path, State}, http::header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{runs::AppState, support};

use super::{KnowledgeError, resolve_snapshot, search::{Binding, Failure, structured_content, valid}};

const MAX_EDGES: usize = 24;
const MAX_DEPTH: usize = 3;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Direction { Incoming, Outgoing, Both }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TraceRequest {
    source_id: String,
    direction: Direction,
    depth: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edge {
    from: String,
    to: String,
    relation: String,
    evidence_source_id: String,
    locator: String,
    excerpt: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gap {
    source_id: String,
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TraceResult {
    snapshot_key: String,
    source_id: String,
    edges: Vec<Edge>,
    gaps: Vec<Gap>,
    truncated: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TraceBody {
    snapshot_id: i64,
    snapshot_key: String,
    source_id: String,
    direction: Direction,
    depth: usize,
    state: &'static str,
    unavailable_reason: Option<&'static str>,
    edges: Vec<Edge>,
    gaps: Vec<Gap>,
    truncated: bool,
}

pub(super) async fn trace_snapshot(
    State(state): State<AppState>,
    Path((project_id, connection_id, snapshot_id)): Path<(String, String, String)>,
    support::JsonBody(request): support::JsonBody<TraceRequest>,
) -> Result<impl axum::response::IntoResponse, KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    let connection_id = support::parse_id(&connection_id, "connectionId")?;
    let snapshot_id = support::parse_id(&snapshot_id, "snapshotId")?;
    let source = request.source_id.trim();
    if !valid_id(source) || !(1..=MAX_DEPTH).contains(&request.depth) {
        return Err(support::invalid_input("sourceId と深さ（1～3）を指定してください。").into());
    }
    let (kind, key, snapshot_key) = resolve_snapshot(&state, &project_id, connection_id, snapshot_id).await?;
    let result = if kind != "external_kb" {
        Err(Failure::Unconfigured)
    } else {
        match Binding::configured(&project_id, &key) {
            Ok(binding) => trace(&binding, &snapshot_key, source, request.direction, request.depth).await,
            Err(error) => Err(error),
        }
    };
    let (state, unavailable_reason, edges, gaps, truncated) = match result {
        Ok(result) if !result.gaps.is_empty() || result.truncated =>
            ("partial", None, result.edges, result.gaps, result.truncated),
        Ok(result) if result.edges.is_empty() => ("no_match", None, result.edges, result.gaps, false),
        Ok(result) => ("matched", None, result.edges, result.gaps, false),
        Err(error) => ("source_unavailable", Some(error.code()), Vec::new(), Vec::new(), false),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(TraceBody {
        snapshot_id, snapshot_key, source_id: source.to_owned(), direction: request.direction, depth: request.depth,
        state, unavailable_reason, edges, gaps, truncated,
    })))
}

pub(super) async fn recheck_evidence(
    binding: &Binding, snapshot: &str, request: &TraceRequest, source_id: &str, locator: &str, excerpt: &str,
) -> Result<bool, KnowledgeError> {
    if !valid_id(&request.source_id) || !(1..=MAX_DEPTH).contains(&request.depth) {
        return Err(support::invalid_input("sourceId と深さ（1～3）を指定してください。").into());
    }
    let result = trace(binding, snapshot, &request.source_id, request.direction, request.depth)
        .await.map_err(super::verification_unavailable)?;
    Ok(result.edges.iter().any(|edge| edge.evidence_source_id == source_id
        && edge.locator == locator && edge.excerpt == excerpt))
}

async fn trace(binding: &Binding, snapshot: &str, source: &str, direction: Direction, depth: usize) -> Result<TraceResult, Failure> {
    let result = binding.call_tool("trace_knowledge", json!({
        "snapshotKey": snapshot, "sourceId": source, "direction": direction, "depth": depth, "limit": MAX_EDGES,
    })).await?;
    validate_trace(result, snapshot, source, direction, depth)
}

fn valid_id(value: &str) -> bool {
    valid(value, 200) && value == value.trim() && !value.chars().any(char::is_control)
}

fn validate_trace(result: Value, snapshot: &str, source: &str, direction: Direction, depth: usize) -> Result<TraceResult, Failure> {
    let output: TraceResult = serde_json::from_value(structured_content(result)?).map_err(|_| Failure::InvalidResponse)?;
    if output.snapshot_key != snapshot || output.source_id != source
        || output.edges.len() > MAX_EDGES || output.gaps.len() > MAX_EDGES
    {
        return Err(Failure::InvalidResponse);
    }
    let mut links = HashSet::new();
    let mut adjacent: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in &output.edges {
        if !valid_id(&edge.from) || !valid_id(&edge.to) || !valid(&edge.relation, 100)
            || !valid_id(&edge.evidence_source_id) || !valid(&edge.locator, 400) || !valid(&edge.excerpt, 1200)
            || !links.insert((&edge.from, &edge.to, &edge.relation, &edge.evidence_source_id, &edge.locator))
        {
            return Err(Failure::InvalidResponse);
        }
        if !matches!(direction, Direction::Incoming) {
            adjacent.entry(&edge.from).or_default().push(&edge.to);
        }
        if !matches!(direction, Direction::Outgoing) {
            adjacent.entry(&edge.to).or_default().push(&edge.from);
        }
    }
    let mut levels = HashMap::from([(source, 0)]);
    let mut queue = VecDeque::from([source]);
    while let Some(node) = queue.pop_front() {
        let level = levels[node];
        if level < depth {
            for next in adjacent.get(node).into_iter().flatten() {
                if !levels.contains_key(next) {
                    levels.insert(next, level + 1);
                    queue.push_back(next);
                }
            }
        }
    }
    let before_limit = |node: &str| levels.get(node).is_some_and(|level| *level < depth);
    if output.edges.iter().any(|edge| match direction {
        Direction::Outgoing => !before_limit(&edge.from),
        Direction::Incoming => !before_limit(&edge.to),
        Direction::Both => !before_limit(&edge.from) && !before_limit(&edge.to),
    }) || output.gaps.iter().any(|gap| !valid_id(&gap.source_id) || !levels.contains_key(gap.source_id.as_str())
        || !valid(&gap.reason, 300))
    {
        return Err(Failure::InvalidResponse);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: &str, to: &str) -> Value {
        json!({"from":from,"to":to,"relation":"参照","evidenceSourceId":from,"locator":"1行","excerpt":"テスト根拠"})
    }
    fn result(edges: Vec<Value>) -> Value {
        json!({"structuredContent":{"snapshotKey":"fixed","sourceId":"jsp","edges":edges,"gaps":[],"truncated":false}})
    }

    #[test]
    fn only_accepts_edges_reachable_with_direction_depth_and_matching_snapshot() {
        let edges = vec![edge("jsp","java"),edge("java","db")];
        assert_eq!(validate_trace(result(edges.clone()), "fixed", "jsp", Direction::Outgoing, 2).unwrap().edges.len(), 2);
        for (snapshot, source, direction, depth) in [
            ("other","jsp",Direction::Outgoing,2), ("fixed","other",Direction::Outgoing,2),
            ("fixed","jsp",Direction::Incoming,2), ("fixed","jsp",Direction::Outgoing,1),
        ] {
            assert!(matches!(validate_trace(result(edges.clone()), snapshot, source, direction, depth), Err(Failure::InvalidResponse)));
        }
        assert!(matches!(validate_trace(result(vec![edge("x","y")]), "fixed", "jsp", Direction::Both, 3), Err(Failure::InvalidResponse)));
    }

    #[test]
    fn partial_keeps_only_verifiable_edges_and_rejects_unscoped_gaps() {
        let mut body = result(vec![edge("jsp","java")]);
        body["structuredContent"]["gaps"] = json!([{"sourceId":"java","reason":"DB 定義は未確認"}]);
        let traced = validate_trace(body.clone(), "fixed", "jsp", Direction::Outgoing, 2).unwrap();
        assert_eq!((traced.edges.len(), traced.gaps.len()), (1, 1));
        body["structuredContent"]["gaps"][0]["sourceId"] = json!("unrelated");
        assert!(matches!(validate_trace(body, "fixed", "jsp", Direction::Outgoing, 2), Err(Failure::InvalidResponse)));
    }
}
