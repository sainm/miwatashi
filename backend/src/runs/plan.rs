use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::Serialize;
use serde_json::Value;

use super::{ApiError, AppState, ProjectQuery, validate_identifier, validate_positive};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InvestigationPlan {
    pub engine_release_id: Option<i64>,
    pub profile_version_id: Option<i64>,
    pub knowledge_connection_id: Option<i64>,
    pub tasks: Vec<PlanTask>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlanTask {
    pub kind: &'static str,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_id: Option<String>,
}

impl InvestigationPlan {
    /// Evals pin the published Engine, not a mutable project profile.
    pub(crate) fn for_eval(objective: &str, engine: &crate::runtime::EngineSpec) -> Self {
        Self::build(objective, Some(engine.release_id), None, None, Some(&engine.content), None)
    }

    fn build(
        objective: &str,
        engine_release_id: Option<i64>,
        profile_version_id: Option<i64>,
        knowledge_connection_id: Option<i64>,
        engine: Option<&Value>,
        profile: Option<&Value>,
    ) -> Self {
        let max_steps = step_limit(engine);
        let reserve_replan = max_steps > 1 && replan_enabled(engine);
        let limit = max_steps - usize::from(reserve_replan);
        let mut ranked = Vec::new();
        let objective = objective.to_lowercase();
        if let Some(domains) = profile.and_then(|value| value.get("domains").or_else(|| value.get("businessAreas"))).and_then(Value::as_array) {
            for domain in domains {
                let (Some(domain_id), Some(domain_name)) = (text_field(domain, "id"), text_field(domain, "name")) else {
                    continue;
                };
                let Some(processes) = domain.get("processes").and_then(Value::as_array) else {
                    continue;
                };
                for process in processes {
                    let (Some(id), Some(name)) = (text_field(process, "id"), text_field(process, "name")) else {
                        continue;
                    };
                    let keyword_match = process.get("keywords").and_then(Value::as_array).is_some_and(|keywords| {
                        keywords.iter().filter_map(Value::as_str)
                            .any(|term| !term.trim().is_empty() && objective.contains(&term.to_lowercase()))
                    });
                    let priority = if objective.contains(&name.to_lowercase()) || keyword_match {
                        0
                    } else if objective.contains(&domain_name.to_lowercase()) {
                        1
                    } else {
                        2
                    };
                    ranked.push((priority, PlanTask {
                        kind: "business_process",
                        label: name.to_owned(),
                        domain_id: Some(domain_id.to_owned()),
                        domain_name: Some(domain_name.to_owned()),
                        process_id: Some(id.to_owned()),
                    }));
                }
            }
        }
        ranked.sort_by_key(|(priority, _)| *priority);
        let viewpoints = engine.and_then(|value| value.get("viewpoints")).and_then(Value::as_array)
            .into_iter().flatten().filter_map(Value::as_str).filter(|value| !value.trim().is_empty())
            .map(|label| PlanTask {
                kind: "engine_viewpoint", label: label.to_owned(), domain_id: None, domain_name: None, process_id: None,
            });
        // Reserve one available step for a published viewpoint when both sources are configured.
        let mut viewpoints = viewpoints.peekable();
        let reserved = usize::from(limit > 1 && viewpoints.peek().is_some());
        let mut tasks: Vec<_> = ranked.into_iter().take(limit - reserved).map(|(_, task)| task).collect();
        let remaining = limit - tasks.len();
        tasks.extend(viewpoints.take(remaining));
        Self { engine_release_id, profile_version_id, knowledge_connection_id, tasks }
    }
}

pub(crate) fn step_limit(engine: Option<&Value>) -> usize {
    engine.and_then(|value| value.get("steps")).and_then(Value::as_u64)
        .unwrap_or(12).clamp(1, 100) as usize
}

pub(crate) fn replan_enabled(engine: Option<&Value>) -> bool {
    engine.and_then(|value| value.get("replan")).and_then(Value::as_bool) == Some(true)
}

fn text_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str).map(str::trim)
        .filter(|text| !text.is_empty() && text.chars().count() <= 200)
}

pub(crate) async fn read(
    pool: &sqlx::PgPool,
    project_id: &str,
    run_id: i64,
    execution_release_id: Option<i64>,
) -> Result<Option<InvestigationPlan>, sqlx::Error> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT r.objective, c.profile_version_id, c.knowledge_connection_id, e.id AS engine_id,
                e.content_json AS engine, p.content_json AS profile
         FROM runs r LEFT JOIN run_contexts c ON c.run_id = r.id
         LEFT JOIN engine_releases e ON e.id = COALESCE($3, c.engine_release_id,
             (SELECT x.engine_release_id FROM run_executions x WHERE x.run_id = r.id AND x.engine_release_id IS NOT NULL
              ORDER BY x.id DESC LIMIT 1))
         LEFT JOIN profile_versions p ON p.id = c.profile_version_id
         WHERE r.id = $1 AND r.project_id = $2",
    )
    .bind(run_id).bind(project_id).bind(execution_release_id).fetch_optional(pool).await?;
    Ok(row.map(|row| {
        let engine: Option<Value> = row.get("engine");
        let profile: Option<Value> = row.get("profile");
        InvestigationPlan::build(
            row.get::<&str, _>("objective"),
            row.get("engine_id"), row.get("profile_version_id"), row.get("knowledge_connection_id"),
            engine.as_ref(), profile.as_ref(),
        )
    }))
}

pub(super) async fn get_plan(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<InvestigationPlan>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    read(state.store.pool(), &query.project_id, run_id, None).await?.map(Json)
        .ok_or_else(|| ApiError::not_found("Run が見つかりません。"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reserves_one_step_for_enabled_replan_without_eliminating_the_initial_plan() {
        for (steps, enabled, expected_tasks) in [(2, true, 1), (2, false, 2), (1, true, 1)] {
            let engine = json!({"steps":steps,"replan":enabled,"viewpoints":["入力","照合"]});
            let plan = InvestigationPlan::build("確認", Some(3), None, None, Some(&engine), None);
            assert_eq!(plan.tasks.len(), expected_tasks);
        }
    }

    #[test]
    fn prioritizes_matching_process_and_keeps_published_viewpoint_within_budget() {
        let profile = json!({"domains":[{"id":"sales","name":"販売","processes":[
            {"id":"billing","name":"請求"},{"id":"order","name":"受付","keywords":["注文"]}
        ]}]});
        let engine = json!({"steps":2,"viewpoints":["連携先を確認する","監査条件を確認する"]});
        let plan = InvestigationPlan::build("注文の入力を変更する", Some(3), Some(5), None, Some(&engine), Some(&profile));
        assert_eq!(plan.tasks.len(), 2);
        assert_eq!(plan.tasks[0].process_id.as_deref(), Some("order"));
        assert_eq!(plan.tasks[0].domain_name.as_deref(), Some("販売"));
        assert_eq!(plan.tasks[1].label, "連携先を確認する");
    }
}
