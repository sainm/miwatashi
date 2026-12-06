use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, postgres::PgRow};

use super::validate;
use crate::registry::store::{journal_entry, record_request};

pub const OPERATION_CREATE_ASSET: &str = "assets.create";
pub const OPERATION_CREATE_ASSET_RELEASE: &str = "assets.releases.create";
pub const OPERATION_CREATE_ASSET_SUGGESTION: &str = "assets.suggestions.create";

const ASSET_COLUMNS: &str = "a.id, a.project_id, a.kind, a.name, a.draft_json, a.revision, a.created_at, a.updated_at";
const ASSET_RETURN: &str = "id, project_id, kind, name, draft_json, revision, created_at, updated_at";
const VALIDATION_RETURN: &str = "id, asset_id, revision, content_hash, result, detail_json, created_at";
const TRIAL_RETURN: &str =
    "id, asset_id, revision, content_hash, runtime_profile, result, detail_json, created_at";
const RELEASE_COLUMNS: &str =
    "r.id, r.asset_id, r.release_no, r.revision, r.content_hash, r.content_json, r.published_at";
const RELEASE_RETURN: &str = "id, asset_id, release_no, revision, content_hash, content_json, published_at";
const SUGGESTION_COLUMNS: &str =
    "s.id, s.asset_id, s.base_revision, s.state, s.proposal_json, s.failure_code, s.created_at, s.finished_at";

pub struct AssetRecord {
    pub id: i64,
    pub project_id: String,
    pub kind: String,
    pub name: String,
    pub draft: Value,
    pub revision: i32,
    pub latest_release_id: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct AssetValidationRecord {
    pub id: i64,
    pub asset_id: i64,
    pub revision: i32,
    pub content_hash: String,
    pub result: String,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}

pub struct AssetTrialRecord {
    pub id: i64,
    pub asset_id: i64,
    pub revision: i32,
    pub content_hash: String,
    pub runtime_profile: String,
    pub result: String,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}

pub struct AssetReleaseRecord {
    pub id: i64,
    pub asset_id: i64,
    pub release_no: i32,
    pub revision: i32,
    pub content_hash: String,
    pub content: Value,
    pub dependency_ids: Vec<i64>,
    pub published_at: DateTime<Utc>,
}

pub struct AssetSuggestionRecord {
    pub id: i64,
    pub asset_id: i64,
    pub base_revision: i32,
    pub state: String,
    pub proposal: Option<Value>,
    pub failure_code: Option<String>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

pub enum AssetOutcome {
    Created(AssetRecord),
    Existing(AssetRecord),
    Conflict,
}

pub enum AssetPatchOutcome {
    Updated(AssetRecord),
    Conflict,
    Missing,
}

pub enum ValidationOutcome {
    Saved(AssetValidationRecord),
    Conflict,
    Missing,
}

pub enum TrialOutcome {
    Saved(AssetTrialRecord),
    Conflict,
    Missing,
}

pub enum ReleaseOutcome {
    Created(AssetReleaseRecord),
    Existing(AssetReleaseRecord),
    Conflict,
    RevisionConflict,
    Missing,
    StaleValidation,
    TrialRequired,
    UnknownDependency,
}

pub enum SuggestionOutcome {
    Created(AssetSuggestionRecord),
    Existing(AssetSuggestionRecord),
    Conflict,
    RevisionConflict,
    Missing,
}

pub async fn list_assets(
    pool: &PgPool,
    project_id: &str,
    kind: Option<&str>,
) -> Result<Vec<AssetRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.project_id = $1 AND ($2::text IS NULL OR a.kind = $2) ORDER BY a.updated_at DESC, a.id DESC"
    ))
    .bind(project_id)
    .bind(kind)
    .fetch_all(pool)
    .await?;
    let releases = latest_release_ids(pool, project_id).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut record = asset_from_row(row);
            record.latest_release_id = releases.get(&record.id).copied();
            record
        })
        .collect())
}

pub async fn get_asset(pool: &PgPool, project_id: &str, asset_id: i64) -> Result<Option<AssetRecord>, sqlx::Error> {
    let Some(row) = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    let mut record = asset_from_row(row);
    record.latest_release_id = latest_release_id(pool, asset_id).await?;
    Ok(Some(record))
}

pub async fn create_asset(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    kind: &str,
    name: &str,
    draft: &Value,
) -> Result<AssetOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_ASSET, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(AssetOutcome::Conflict);
        }
        let Some(asset_id) = resource_id else {
            return Ok(AssetOutcome::Conflict);
        };
        return Ok(match get_asset(pool, project_id, asset_id).await? {
            Some(record) => AssetOutcome::Existing(record),
            None => AssetOutcome::Conflict,
        });
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO assets (project_id, kind, name, draft_json) VALUES ($1, $2, $3, $4) RETURNING {ASSET_RETURN}"
    ))
    .bind(project_id)
    .bind(kind)
    .bind(name)
    .bind(draft)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some("assets_project_id_kind_name_key") => {
            transaction.rollback().await?;
            return Ok(AssetOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let record = asset_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_ASSET,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(AssetOutcome::Created(record))
}

pub async fn patch_asset(
    pool: &PgPool,
    project_id: &str,
    asset_id: i64,
    revision: i32,
    draft: &Value,
) -> Result<AssetPatchOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2 FOR UPDATE"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(AssetPatchOutcome::Missing);
    };
    let current = asset_from_row(row);
    if current.revision != revision {
        transaction.rollback().await?;
        return Ok(AssetPatchOutcome::Conflict);
    }
    let updated = sqlx::query(
        "UPDATE assets SET draft_json = $3, revision = revision + 1, updated_at = now() WHERE id = $1 AND project_id = $2 AND revision = $4",
    )
    .bind(asset_id)
    .bind(project_id)
    .bind(draft)
    .bind(revision)
    .execute(&mut *transaction)
    .await?;
    if updated.rows_affected() != 1 {
        transaction.rollback().await?;
        return Ok(AssetPatchOutcome::Conflict);
    }
    let row = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_one(&mut *transaction)
    .await?;
    let mut record = asset_from_row(row);
    record.latest_release_id = latest_release_id(&mut *transaction, asset_id).await?;
    transaction.commit().await?;
    Ok(AssetPatchOutcome::Updated(record))
}

pub async fn create_validation(
    pool: &PgPool,
    project_id: &str,
    asset_id: i64,
    revision: i32,
) -> Result<ValidationOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2 FOR UPDATE"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(ValidationOutcome::Missing);
    };
    let asset = asset_from_row(row);
    if asset.revision != revision {
        transaction.rollback().await?;
        return Ok(ValidationOutcome::Conflict);
    }
    let content_hash = crate::registry::hash::content_hash(&asset.draft);
    let mut check = validate::inspect(&asset.kind, &asset.draft);
    let mut dependency_ids = Vec::new();
    for (dependency_asset_id, release_no) in check.refs.clone() {
        let resolved: Option<i64> = sqlx::query_scalar(
            "SELECT r.id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1 AND a.id = $2 AND r.release_no = $3 AND a.kind IN ('skill', 'mcp')",
        )
        .bind(project_id)
        .bind(dependency_asset_id)
        .bind(release_no)
        .fetch_optional(&mut *transaction)
        .await?;
        match resolved {
            Some(release_id) => dependency_ids.push(release_id),
            None => check
                .problems
                .push("存在する公開版の Skill／MCP を参照してください。".to_owned()),
        }
    }
    dependency_ids.sort_unstable();
    dependency_ids.dedup();
    let result = if check.problems.is_empty() { "passed" } else { "failed" };
    let detail = json!({ "problems": check.problems, "dependencyIds": dependency_ids });
    let row = sqlx::query(&format!(
        "INSERT INTO asset_validations (asset_id, revision, content_hash, result, detail_json) VALUES ($1, $2, $3, $4, $5) ON CONFLICT (asset_id, revision, content_hash) DO UPDATE SET result = EXCLUDED.result, detail_json = EXCLUDED.detail_json RETURNING {VALIDATION_RETURN}"
    ))
    .bind(asset_id)
    .bind(revision)
    .bind(&content_hash)
    .bind(result)
    .bind(&detail)
    .fetch_one(&mut *transaction)
    .await?;
    let record = validation_from_row(row);
    transaction.commit().await?;
    Ok(ValidationOutcome::Saved(record))
}

#[derive(Default)]
pub(crate) struct TrialDependencies {
    pub skills: Vec<crate::runs::engine_assets::PublishedSkill>,
    pub mcp: Option<crate::runs::readonly_mcp::PublishedMcp>,
    pub ids: Vec<i64>,
}

pub(crate) async fn resolve_trial_dependencies(
    pool: &PgPool, project_id: &str, refs: &[(i64, i64)], mut remaining: usize,
) -> Result<Option<TrialDependencies>, sqlx::Error> {
    let mut deps = TrialDependencies::default();
    for (asset_id, version) in refs {
        let row = sqlx::query(
            "SELECT r.id, a.name, a.kind, r.content_json
             FROM asset_releases r JOIN assets a ON a.id = r.asset_id
             WHERE a.project_id = $1 AND a.id = $2 AND r.release_no = $3 AND a.kind IN ('skill', 'mcp')",
        ).bind(project_id).bind(asset_id).bind(version).fetch_optional(pool).await?;
        let Some(row) = row else { return Ok(None) };
        let id: i64 = row.get("id");
        if deps.ids.contains(&id) { continue; }
        let content: Value = row.get("content_json");
        if row.get::<String, _>("kind") == "skill" {
            let Some(instruction) = content["files"]["SKILL.md"].as_str()
                .filter(|text| !text.trim().is_empty() && text.len() <= remaining)
            else { return Ok(None); };
            remaining -= instruction.len();
            deps.skills.push(crate::runs::engine_assets::PublishedSkill {
                release_id: id, name: row.get("name"), instruction: instruction.to_owned(),
            });
        } else if deps.mcp.is_none() {
            let Some(mcp) = crate::runs::readonly_mcp::PublishedMcp::parse(id, &content) else { return Ok(None) };
            deps.mcp = Some(mcp);
        } else { return Ok(None); }
        deps.ids.push(id);
    }
    deps.ids.sort_unstable();
    deps.skills.sort_by_key(|skill| skill.release_id);
    Ok(Some(deps))
}

/// 試行結果を保存する。実行先の判定は呼び出し側が行う。
pub async fn save_trial(
    pool: &PgPool,
    project_id: &str,
    asset_id: i64,
    revision: i32,
    runtime_profile: &str,
    result: &str,
    detail: &Value,
) -> Result<TrialOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2 FOR UPDATE"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(TrialOutcome::Missing);
    };
    let asset = asset_from_row(row);
    if asset.revision != revision {
        transaction.rollback().await?;
        return Ok(TrialOutcome::Conflict);
    }
    let content_hash = crate::registry::hash::content_hash(&asset.draft);
    let row = sqlx::query(&format!(
        "INSERT INTO asset_trials (asset_id, revision, content_hash, runtime_profile, result, detail_json) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (asset_id, revision, content_hash, runtime_profile) DO UPDATE SET result = EXCLUDED.result, detail_json = EXCLUDED.detail_json, created_at = now() RETURNING {TRIAL_RETURN}"
    ))
    .bind(asset_id)
    .bind(revision)
    .bind(&content_hash)
    .bind(runtime_profile)
    .bind(result)
    .bind(detail)
    .fetch_one(&mut *transaction)
    .await?;
    let record = trial_from_row(row);
    transaction.commit().await?;
    Ok(TrialOutcome::Saved(record))
}

pub async fn list_releases(
    pool: &PgPool,
    project_id: &str,
    asset_id: i64,
) -> Result<Option<Vec<AssetReleaseRecord>>, sqlx::Error> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM assets WHERE id = $1 AND project_id = $2)")
        .bind(asset_id)
        .bind(project_id)
        .fetch_one(pool)
        .await?;
    if !exists {
        return Ok(None);
    }
    let rows = sqlx::query(&format!(
        "SELECT {RELEASE_COLUMNS} FROM asset_releases r WHERE r.asset_id = $1 ORDER BY r.release_no DESC"
    ))
    .bind(asset_id)
    .fetch_all(pool)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.get::<i64, _>("id")).collect();
    let dependencies = release_dependency_ids(pool, &ids).await?;
    Ok(Some(
        rows.into_iter()
            .map(|row| {
                let mut record = release_from_row(row);
                record.dependency_ids = dependencies.get(&record.id).cloned().unwrap_or_default();
                record
            })
            .collect(),
    ))
}

pub async fn create_release(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    asset_id: i64,
    request_id: &str,
    request_hash: &str,
    revision: i32,
    dependency_ids: &[i64],
) -> Result<ReleaseOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_ASSET_RELEASE, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(ReleaseOutcome::Conflict);
        }
        let Some(release_id) = resource_id else {
            return Ok(ReleaseOutcome::Missing);
        };
        return Ok(match release_record(pool, asset_id, release_id).await? {
            Some(record) => ReleaseOutcome::Existing(record),
            None => ReleaseOutcome::Missing,
        });
    }
    let Some(row) = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2 FOR UPDATE"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::Missing);
    };
    let asset = asset_from_row(row);
    if asset.revision != revision {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::RevisionConflict);
    }
    let content_hash = crate::registry::hash::content_hash(&asset.draft);
    // 公開は検証と試行の両方が同じ revision・同じ内容で成功していることを再検査する。
    let validation: Option<Value> = sqlx::query_scalar(
        "SELECT detail_json FROM asset_validations WHERE asset_id = $1 AND revision = $2 AND content_hash = $3 AND result = 'passed'",
    )
    .bind(asset_id)
    .bind(revision)
    .bind(&content_hash)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(validation) = validation else {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::StaleValidation);
    };
    let trialed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM asset_trials WHERE asset_id = $1 AND revision = $2 AND content_hash = $3 AND result = 'passed')",
    )
    .bind(asset_id)
    .bind(revision)
    .bind(&content_hash)
    .fetch_one(&mut *transaction)
    .await?;
    if !trialed {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::TrialRequired);
    }
    let mut ids = dependency_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if !ids.is_empty() {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1 AND r.id = ANY($2)",
        )
        .bind(project_id)
        .bind(ids.clone())
        .fetch_one(&mut *transaction)
        .await?;
        if count as usize != ids.len() {
            transaction.rollback().await?;
            return Ok(ReleaseOutcome::UnknownDependency);
        }
    }
    if asset.kind == "agent" {
        let expected = validation.get("dependencyIds").and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_i64).collect::<Vec<_>>());
        if expected.as_deref() != Some(ids.as_slice()) {
            transaction.rollback().await?;
            return Ok(ReleaseOutcome::StaleValidation);
        }
        let has_mcp: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM asset_releases r JOIN assets a ON a.id = r.asset_id
                           WHERE r.id = ANY($1) AND a.kind = 'mcp')",
        ).bind(&ids).fetch_one(&mut *transaction).await?;
        if has_mcp {
            let combined_trial: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM asset_trials
                               WHERE asset_id = $1 AND revision = $2 AND content_hash = $3 AND result = 'passed'
                               AND detail_json->>'trialMode' = 'agent_readonly_mcp'
                               AND detail_json->'dependencyIds' = $4)",
            ).bind(asset_id).bind(revision).bind(&content_hash).bind(json!(ids)).fetch_one(&mut *transaction).await?;
            if !combined_trial {
                transaction.rollback().await?;
                return Ok(ReleaseOutcome::TrialRequired);
            }
        }
    }
    let release_no: i32 =
        sqlx::query_scalar("SELECT COALESCE(MAX(release_no), 0) + 1 FROM asset_releases WHERE asset_id = $1")
            .bind(asset_id)
            .fetch_one(&mut *transaction)
            .await?;
    let row = sqlx::query(&format!(
        "INSERT INTO asset_releases (asset_id, release_no, revision, content_hash, content_json) VALUES ($1, $2, $3, $4, $5) RETURNING {RELEASE_RETURN}"
    ))
    .bind(asset_id)
    .bind(release_no)
    .bind(revision)
    .bind(&content_hash)
    .bind(&asset.draft)
    .fetch_one(&mut *transaction)
    .await?;
    let mut record = release_from_row(row);
    for dependency_id in &ids {
        sqlx::query("INSERT INTO asset_release_dependencies (release_id, depends_on_release_id) VALUES ($1, $2)")
            .bind(record.id)
            .bind(dependency_id)
            .execute(&mut *transaction)
            .await?;
    }
    record.dependency_ids = ids;
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_ASSET_RELEASE,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(ReleaseOutcome::Created(record))
}

pub async fn create_suggestion(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    asset_id: i64,
    request_id: &str,
    request_hash: &str,
    base_revision: i32,
    state: &str,
    failure_code: Option<&str>,
    instruction: &str,
) -> Result<SuggestionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_ASSET_SUGGESTION, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(SuggestionOutcome::Conflict);
        }
        let Some(suggestion_id) = resource_id else {
            return Ok(SuggestionOutcome::Missing);
        };
        return Ok(match suggestion_record(pool, project_id, asset_id, suggestion_id).await? {
            Some(record) => SuggestionOutcome::Existing(record),
            None => SuggestionOutcome::Missing,
        });
    }
    let Some(row) = sqlx::query(&format!(
        "SELECT {ASSET_COLUMNS} FROM assets a WHERE a.id = $1 AND a.project_id = $2 FOR UPDATE"
    ))
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(SuggestionOutcome::Missing);
    };
    let asset = asset_from_row(row);
    if asset.revision != base_revision {
        transaction.rollback().await?;
        return Ok(SuggestionOutcome::RevisionConflict);
    }
    let terminal = state == "failed";
    let row = sqlx::query(
        "INSERT INTO asset_suggestions (asset_id, base_revision, state, failure_code, finished_at, instruction) VALUES ($1, $2, $3, $4, CASE WHEN $5 THEN now() ELSE NULL END, $6) RETURNING id, asset_id, base_revision, state, proposal_json, failure_code, created_at, finished_at",
    )
    .bind(asset_id)
    .bind(base_revision)
    .bind(state)
    .bind(failure_code)
    .bind(terminal)
    .bind(instruction)
    .fetch_one(&mut *transaction)
    .await?;
    let record = suggestion_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_ASSET_SUGGESTION,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(SuggestionOutcome::Created(record))
}

pub async fn get_suggestion(
    pool: &PgPool,
    project_id: &str,
    asset_id: i64,
    suggestion_id: i64,
) -> Result<Option<AssetSuggestionRecord>, sqlx::Error> {
    suggestion_record(pool, project_id, asset_id, suggestion_id).await
}

async fn suggestion_record(
    pool: &PgPool,
    project_id: &str,
    asset_id: i64,
    suggestion_id: i64,
) -> Result<Option<AssetSuggestionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {SUGGESTION_COLUMNS} FROM asset_suggestions s JOIN assets a ON a.id = s.asset_id WHERE s.id = $1 AND s.asset_id = $2 AND a.project_id = $3"
    ))
    .bind(suggestion_id)
    .bind(asset_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(suggestion_from_row))
}

async fn release_record(
    pool: &PgPool,
    asset_id: i64,
    release_id: i64,
) -> Result<Option<AssetReleaseRecord>, sqlx::Error> {
    let Some(row) = sqlx::query(&format!(
        "SELECT {RELEASE_COLUMNS} FROM asset_releases r WHERE r.id = $1 AND r.asset_id = $2"
    ))
    .bind(release_id)
    .bind(asset_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    let mut record = release_from_row(row);
    let dependencies = release_dependency_ids(pool, &[release_id]).await?;
    record.dependency_ids = dependencies.get(&release_id).cloned().unwrap_or_default();
    Ok(Some(record))
}

async fn latest_release_id<'e, E>(executor: E, asset_id: i64) -> Result<Option<i64>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    sqlx::query_scalar("SELECT r.id FROM asset_releases r WHERE r.asset_id = $1 ORDER BY r.release_no DESC LIMIT 1")
        .bind(asset_id)
        .fetch_optional(executor)
        .await
}

async fn latest_release_ids(pool: &PgPool, project_id: &str) -> Result<HashMap<i64, i64>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT DISTINCT ON (r.asset_id) r.id, r.asset_id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1 ORDER BY r.asset_id, r.release_no DESC",
    )
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.get::<i64, _>("asset_id"), row.get::<i64, _>("id")))
        .collect())
}

async fn release_dependency_ids(pool: &PgPool, release_ids: &[i64]) -> Result<HashMap<i64, Vec<i64>>, sqlx::Error> {
    if release_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(
        "SELECT release_id, depends_on_release_id FROM asset_release_dependencies WHERE release_id = ANY($1) ORDER BY release_id, depends_on_release_id",
    )
    .bind(release_ids.to_vec())
    .fetch_all(pool)
    .await?;
    let mut dependencies: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        dependencies
            .entry(row.get::<i64, _>("release_id"))
            .or_default()
            .push(row.get::<i64, _>("depends_on_release_id"));
    }
    Ok(dependencies)
}

fn asset_from_row(row: PgRow) -> AssetRecord {
    AssetRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        kind: row.get("kind"),
        name: row.get("name"),
        draft: row.get("draft_json"),
        revision: row.get("revision"),
        latest_release_id: None,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn validation_from_row(row: PgRow) -> AssetValidationRecord {
    AssetValidationRecord {
        id: row.get("id"),
        asset_id: row.get("asset_id"),
        revision: row.get("revision"),
        content_hash: row.get("content_hash"),
        result: row.get("result"),
        detail: row.get("detail_json"),
        created_at: row.get("created_at"),
    }
}

fn trial_from_row(row: PgRow) -> AssetTrialRecord {
    AssetTrialRecord {
        id: row.get("id"),
        asset_id: row.get("asset_id"),
        revision: row.get("revision"),
        content_hash: row.get("content_hash"),
        runtime_profile: row.get("runtime_profile"),
        result: row.get("result"),
        detail: row.get("detail_json"),
        created_at: row.get("created_at"),
    }
}

fn release_from_row(row: PgRow) -> AssetReleaseRecord {
    AssetReleaseRecord {
        id: row.get("id"),
        asset_id: row.get("asset_id"),
        release_no: row.get("release_no"),
        revision: row.get("revision"),
        content_hash: row.get("content_hash"),
        content: row.get("content_json"),
        dependency_ids: Vec::new(),
        published_at: row.get("published_at"),
    }
}

fn suggestion_from_row(row: PgRow) -> AssetSuggestionRecord {
    AssetSuggestionRecord {
        id: row.get("id"),
        asset_id: row.get("asset_id"),
        base_revision: row.get("base_revision"),
        state: row.get("state"),
        proposal: row.get("proposal_json"),
        failure_code: row.get("failure_code"),
        created_at: row.get("created_at"),
        finished_at: row.get("finished_at"),
    }
}
