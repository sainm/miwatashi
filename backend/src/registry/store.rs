use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction, postgres::PgRow};

use super::{hash, validate};

pub const OPERATION_CREATE_PROJECT: &str = "projects.create";
pub const OPERATION_CREATE_ENGINE: &str = "engines.create";
pub const OPERATION_CREATE_RELEASE: &str = "engines.releases.create";
pub const OPERATION_ADD_MEMBER: &str = "projects.members.add";
pub const OPERATION_CREATE_PROFILE: &str = "profiles.create";
pub const OPERATION_CREATE_PROFILE_VERSION: &str = "profiles.versions.create";

const PROJECT_COLUMNS: &str = "p.id, p.display_name, p.revision, p.created_at, p.updated_at";
const PROJECT_ROLES: &str = "COALESCE((SELECT array_agg(m.role ORDER BY m.role) FROM project_members m WHERE m.project_id = p.id AND m.subject_id = $1), ARRAY[]::text[]) AS roles";
const MEMBER_COLUMNS: &str = "m.project_id, m.subject_id, m.role, s.display_name";
const PROFILE_COLUMNS: &str = "p.id, p.project_id, p.\"key\", p.name, (SELECT v.id FROM profile_versions v WHERE v.profile_id = p.id ORDER BY v.version_no DESC LIMIT 1) AS latest_version_id";
const PROFILE_RETURN: &str = "id, project_id, \"key\", name";
const PROFILE_VERSION_COLUMNS: &str =
    "v.id, v.profile_id, v.version_no, v.content_json, v.content_hash, v.published_at";
const PROFILE_VERSION_RETURN: &str = "id, profile_id, version_no, content_json, content_hash, published_at";
const ENGINE_COLUMNS: &str = "e.id, e.project_id, e.name, e.draft_json, e.revision, e.created_at, e.updated_at";
const ENGINE_RETURN: &str = "id, project_id, name, draft_json, revision, created_at, updated_at";
const VALIDATION_COLUMNS: &str =
    "v.id, v.engine_id, v.revision, v.content_hash, v.result, v.detail_json, v.created_at";
const VALIDATION_RETURN: &str = "id, engine_id, revision, content_hash, result, detail_json, created_at";
const RELEASE_COLUMNS: &str =
    "r.id, r.engine_id, r.release_no, r.revision, r.content_hash, r.content_json, r.budget_json, r.published_at, r.stage_pending, r.quality_gate_json, r.quality_policy_json";
const RELEASE_RETURN: &str =
    "id, engine_id, release_no, revision, content_hash, content_json, budget_json, published_at, stage_pending, quality_gate_json, quality_policy_json";
const SETTINGS_COLUMNS: &str =
    "project_id, engine_release_id, profile_version_id, knowledge_connection_id, revision, updated_at";

pub struct ProjectRecord {
    pub id: String,
    pub display_name: String,
    pub revision: i32,
    pub roles: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct ProjectMemberRecord {
    pub project_id: String,
    pub subject_id: String,
    pub role: String,
    pub display_name: String,
}

pub struct ProfileRecord {
    pub id: i64,
    pub project_id: String,
    pub key: String,
    pub name: String,
    pub latest_version_id: Option<i64>,
}

pub struct ProfileVersionRecord {
    pub id: i64,
    pub profile_id: i64,
    pub version_no: i32,
    pub content: Value,
    pub content_hash: String,
    pub published_at: DateTime<Utc>,
}

pub struct SettingsRecord {
    pub project_id: String,
    pub engine_release_id: Option<i64>,
    pub profile_version_id: Option<i64>,
    pub knowledge_connection_id: Option<i64>,
    pub revision: i32,
    pub updated_at: DateTime<Utc>,
}

pub struct SettingsPatch {
    pub engine_release_id: Option<Option<i64>>,
    pub profile_version_id: Option<Option<i64>>,
    pub knowledge_connection_id: Option<Option<i64>>,
}

#[derive(Clone)]
pub struct ValidationRecord {
    pub id: i64,
    pub engine_id: i64,
    pub revision: i32,
    pub content_hash: String,
    pub result: String,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}

pub struct EngineRecord {
    pub id: i64,
    pub project_id: String,
    pub name: String,
    pub draft: Value,
    pub revision: i32,
    pub latest_validation: Option<ValidationRecord>,
    pub latest_release_id: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct ReleaseRecord {
    pub id: i64,
    pub engine_id: i64,
    pub release_no: i32,
    pub revision: i32,
    pub content_hash: String,
    pub content: Value,
    pub budget: Value,
    pub asset_version_ids: Vec<i64>,
    pub candidate: bool,
    pub quality_gate: Option<Value>,
    pub quality_policy: Option<super::quality_gate::Policy>,
    pub published_at: DateTime<Utc>,
}

pub enum ProjectOutcome {
    Created(ProjectRecord),
    Existing(ProjectRecord),
    Conflict,
}

pub enum MemberOutcome {
    Created(ProjectMemberRecord),
    Existing(ProjectMemberRecord),
    Conflict,
    MissingProject,
    UnknownSubject,
    Forbidden,
}

#[derive(serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RoleRevocation {
    id: i64,
    project_id: String,
    subject_id: String,
    role: String,
    revoked_by: String,
    revoked_at: DateTime<Utc>,
}

pub enum RoleRevokeOutcome {
    Saved(RoleRevocation),
    Conflict,
    LastAdmin,
    Missing,
    Forbidden,
}

pub enum ProfileOutcome {
    Created(ProfileRecord),
    Existing(ProfileRecord),
    Conflict,
}

pub enum ProfileVersionOutcome {
    Created(ProfileVersionRecord),
    Existing(ProfileVersionRecord),
    Conflict,
    Missing,
}

pub enum SettingsOutcome {
    Updated(SettingsRecord),
    Conflict,
    Missing,
    UnknownReference,
}

pub enum EngineOutcome {
    Created(EngineRecord),
    Existing(EngineRecord),
    Conflict,
    Missing,
}

pub enum EnginePatchOutcome {
    Updated(EngineRecord),
    Conflict,
    Missing,
}

pub enum ValidationOutcome {
    Saved(ValidationRecord),
    Conflict,
    Missing,
}

pub enum ReleaseOutcome {
    Created(ReleaseRecord),
    Existing(ReleaseRecord),
    Conflict,
    RevisionConflict,
    Missing,
    Stale,
    UnknownAssetVersion,
    GateRequired,
    GateRejected(String),
}

pub async fn list_projects(pool: &PgPool, subject: &str) -> Result<Vec<ProjectRecord>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let rows = sqlx::query(&format!(
        "SELECT {PROJECT_COLUMNS}, {PROJECT_ROLES} FROM projects p WHERE EXISTS (SELECT 1 FROM project_members m WHERE m.project_id = p.id AND m.subject_id = $1) ORDER BY p.updated_at DESC, p.id DESC"
    ))
    .bind(subject)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows.into_iter().map(project_from_row).collect())
}

pub async fn get_project(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
) -> Result<Option<ProjectRecord>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    project_record(&mut connection, subject, project_id).await
}

pub async fn update_project(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    revision: i32,
    display_name: &str,
) -> Result<Option<ProjectRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "UPDATE projects p SET display_name = $3, revision = revision + 1, updated_at = now()
         WHERE p.id = $2 AND p.revision = $4 RETURNING {PROJECT_COLUMNS}, {PROJECT_ROLES}"
    ))
    .bind(subject)
    .bind(project_id)
    .bind(display_name)
    .bind(revision)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(project_from_row))
}

pub async fn member_roles(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
) -> Result<Option<Vec<String>>, sqlx::Error> {
    let roles: Vec<String> = sqlx::query_scalar(
        "SELECT m.role FROM project_members m JOIN projects p ON p.id = m.project_id WHERE m.project_id = $1 AND m.subject_id = $2 ORDER BY m.role",
    )
    .bind(project_id)
    .bind(subject)
    .fetch_all(pool)
    .await?;
    Ok(if roles.is_empty() { None } else { Some(roles) })
}

pub async fn list_members(pool: &PgPool, project_id: &str) -> Result<Vec<ProjectMemberRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {MEMBER_COLUMNS} FROM project_members m JOIN subjects s ON s.id = m.subject_id WHERE m.project_id = $1 ORDER BY m.subject_id, m.role"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(member_from_row).collect())
}

/// 既存の利用者にプロジェクトの役割を一つ追加する。存在しない利用者は自動作成しない。
pub async fn add_member(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    member_subject: &str,
    role: &str,
) -> Result<MemberOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(is_admin) = locked_project_admin(&mut transaction, project_id, subject).await? else {
        return Ok(MemberOutcome::MissingProject);
    };
    if !is_admin { return Ok(MemberOutcome::Forbidden); }
    if let Some((stored_hash, _)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_ADD_MEMBER, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(MemberOutcome::Conflict);
        }
        let mut connection = pool.acquire().await?;
        return Ok(match member_record(&mut connection, project_id, member_subject, role).await? {
            Some(record) => MemberOutcome::Existing(record),
            None => MemberOutcome::Conflict,
        });
    }
    let subject_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM subjects WHERE id = $1)")
        .bind(member_subject)
        .fetch_one(&mut *transaction)
        .await?;
    if !subject_exists {
        transaction.rollback().await?;
        return Ok(MemberOutcome::UnknownSubject);
    }
    let inserted = sqlx::query("INSERT INTO project_members (project_id, subject_id, role) VALUES ($1, $2, $3)")
        .bind(project_id)
        .bind(member_subject)
        .bind(role)
        .execute(&mut *transaction)
        .await;
    match inserted {
        Ok(_) => {}
        Err(sqlx::Error::Database(error)) if error.constraint() == Some("project_members_pkey") => {
            transaction.rollback().await?;
            return Ok(MemberOutcome::Conflict);
        }
        Err(error) => return Err(error),
    }
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_ADD_MEMBER,
        request_id,
        request_hash,
        None,
    )
    .await?;
    let record = member_record(&mut transaction, project_id, member_subject, role).await?;
    transaction.commit().await?;
    Ok(match record {
        Some(record) => MemberOutcome::Created(record),
        None => MemberOutcome::Conflict,
    })
}

// Serialize role changes per project and check the actor after acquiring the lock.
async fn locked_project_admin(connection: &mut PgConnection, project_id: &str, actor: &str) -> Result<Option<bool>, sqlx::Error> {
    let project: Option<String> = sqlx::query_scalar("SELECT id FROM projects WHERE id = $1 FOR UPDATE")
        .bind(project_id).fetch_optional(&mut *connection).await?;
    if project.is_none() { return Ok(None); }
    let admin = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_members WHERE project_id = $1 AND subject_id = $2 AND role = 'admin')")
        .bind(project_id).bind(actor).fetch_one(&mut *connection).await?;
    Ok(Some(admin))
}

pub async fn revoke_member_role(
    pool: &PgPool, project_id: &str, actor: &str, subject: &str, role: &str, request_id: &str,
) -> Result<RoleRevokeOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(is_admin) = locked_project_admin(&mut transaction, project_id, actor).await? else {
        return Ok(RoleRevokeOutcome::Missing);
    };
    if !is_admin { return Ok(RoleRevokeOutcome::Forbidden); }

    let saved = sqlx::query_as::<_, RoleRevocation>(
        "SELECT id, project_id, subject_id, role, revoked_by, revoked_at FROM project_role_revocations
         WHERE project_id = $1 AND revoked_by = $2 AND request_id = $3"
    ).bind(project_id).bind(actor).bind(request_id).fetch_optional(&mut *transaction).await?;
    if let Some(saved) = saved {
        return Ok(if saved.subject_id == subject && saved.role == role { RoleRevokeOutcome::Saved(saved) }
            else { RoleRevokeOutcome::Conflict });
    }
    let removed = sqlx::query("DELETE FROM project_members WHERE project_id = $1 AND subject_id = $2 AND role = $3")
        .bind(project_id).bind(subject).bind(role).execute(&mut *transaction).await?;
    if removed.rows_affected() == 0 { return Ok(RoleRevokeOutcome::Missing); }
    if role == "admin" {
        let any_admin: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_members WHERE project_id = $1 AND role = 'admin')")
            .bind(project_id).fetch_one(&mut *transaction).await?;
        if !any_admin {
            transaction.rollback().await?;
            return Ok(RoleRevokeOutcome::LastAdmin);
        }
    }
    let row = sqlx::query_as::<_, RoleRevocation>(
        "INSERT INTO project_role_revocations (project_id, revoked_by, subject_id, role, request_id)
         VALUES ($1, $2, $3, $4, $5) RETURNING id, project_id, subject_id, role, revoked_by, revoked_at"
    ).bind(project_id).bind(actor).bind(subject).bind(role).bind(request_id).fetch_one(&mut *transaction).await?;
    transaction.commit().await?;
    Ok(RoleRevokeOutcome::Saved(row))
}

pub async fn list_profiles(pool: &PgPool, project_id: &str) -> Result<Vec<ProfileRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {PROFILE_COLUMNS} FROM profiles p WHERE p.project_id = $1 ORDER BY p.created_at DESC, p.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(profile_from_row).collect())
}

pub async fn create_profile(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    key: &str,
    name: &str,
) -> Result<ProfileOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_PROFILE, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(ProfileOutcome::Conflict);
        }
        let Some(profile_id) = resource_id else {
            return Ok(ProfileOutcome::Conflict);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match profile_record(&mut connection, project_id, profile_id).await? {
            Some(record) => ProfileOutcome::Existing(record),
            None => ProfileOutcome::Conflict,
        });
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO profiles (project_id, \"key\", name) VALUES ($1, $2, $3) RETURNING {PROFILE_RETURN}"
    ))
    .bind(project_id)
    .bind(key)
    .bind(name)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some("profiles_project_id_key_key") => {
            transaction.rollback().await?;
            return Ok(ProfileOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let record = profile_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_PROFILE,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(ProfileOutcome::Created(record))
}

pub async fn list_profile_versions(
    pool: &PgPool,
    project_id: &str,
    profile_id: i64,
) -> Result<Option<Vec<ProfileVersionRecord>>, sqlx::Error> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM profiles WHERE id = $1 AND project_id = $2)")
        .bind(profile_id)
        .bind(project_id)
        .fetch_one(pool)
        .await?;
    if !exists {
        return Ok(None);
    }
    let rows = sqlx::query(&format!(
        "SELECT {PROFILE_VERSION_COLUMNS} FROM profile_versions v WHERE v.profile_id = $1 ORDER BY v.version_no DESC"
    ))
    .bind(profile_id)
    .fetch_all(pool)
    .await?;
    Ok(Some(rows.into_iter().map(profile_version_from_row).collect()))
}

/// プロファイルの新しい版を公開する。版番号は採番し、内容は不変で保存する。
pub async fn create_profile_version(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    profile_id: i64,
    request_id: &str,
    request_hash: &str,
    content: &Value,
) -> Result<ProfileVersionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_PROFILE_VERSION, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(ProfileVersionOutcome::Conflict);
        }
        let Some(version_id) = resource_id else {
            return Ok(ProfileVersionOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match profile_version_record(&mut connection, profile_id, version_id).await? {
            Some(record) => ProfileVersionOutcome::Existing(record),
            None => ProfileVersionOutcome::Missing,
        });
    }
    // 採番を直列化するため、プロファイル行をロックする。
    let locked = sqlx::query("SELECT id FROM profiles WHERE id = $1 AND project_id = $2 FOR UPDATE")
        .bind(profile_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
    if locked.is_none() {
        transaction.rollback().await?;
        return Ok(ProfileVersionOutcome::Missing);
    }
    let version_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version_no), 0) + 1 FROM profile_versions WHERE profile_id = $1",
    )
    .bind(profile_id)
    .fetch_one(&mut *transaction)
    .await?;
    let content_hash = hash::content_hash(content);
    let row = sqlx::query(&format!(
        "INSERT INTO profile_versions (profile_id, version_no, content_json, content_hash) VALUES ($1, $2, $3, $4) RETURNING {PROFILE_VERSION_RETURN}"
    ))
    .bind(profile_id)
    .bind(version_no)
    .bind(content)
    .bind(&content_hash)
    .fetch_one(&mut *transaction)
    .await?;
    let record = profile_version_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_PROFILE_VERSION,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(ProfileVersionOutcome::Created(record))
}

pub async fn create_project(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    display_name: &str,
) -> Result<ProjectOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, _)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_PROJECT, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(ProjectOutcome::Conflict);
        }
        let mut connection = pool.acquire().await?;
        return Ok(match project_record(&mut connection, subject, project_id).await? {
            Some(record) => ProjectOutcome::Existing(record),
            None => ProjectOutcome::Conflict,
        });
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id = $1)")
        .bind(project_id)
        .fetch_one(&mut *transaction)
        .await?;
    if exists {
        transaction.rollback().await?;
        return Ok(ProjectOutcome::Conflict);
    }
    sqlx::query("INSERT INTO projects (id, display_name) VALUES ($1, $2)")
        .bind(project_id)
        .bind(display_name)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("INSERT INTO project_members (project_id, subject_id, role) VALUES ($1, $2, 'admin')")
        .bind(project_id)
        .bind(subject)
        .execute(&mut *transaction)
        .await?;
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_PROJECT,
        request_id,
        request_hash,
        None,
    )
    .await?;
    let record = project_record(&mut transaction, subject, project_id).await?;
    transaction.commit().await?;
    Ok(match record {
        Some(record) => ProjectOutcome::Created(record),
        None => ProjectOutcome::Conflict,
    })
}

pub async fn get_settings(pool: &PgPool, project_id: &str) -> Result<Option<SettingsRecord>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let Some(project) = sqlx::query("SELECT updated_at FROM projects WHERE id = $1")
        .bind(project_id)
        .fetch_optional(&mut *connection)
        .await?
    else {
        return Ok(None);
    };
    let fallback: DateTime<Utc> = project.get("updated_at");
    let row = sqlx::query(&format!("SELECT {SETTINGS_COLUMNS} FROM project_settings WHERE project_id = $1"))
        .bind(project_id)
        .fetch_optional(&mut *connection)
        .await?;
    Ok(Some(match row {
        Some(row) => settings_from_row(row),
        None => SettingsRecord {
            project_id: project_id.to_owned(),
            engine_release_id: None,
            profile_version_id: None,
            knowledge_connection_id: None,
            revision: 1,
            updated_at: fallback,
        },
    }))
}

pub async fn update_settings(
    pool: &PgPool,
    project_id: &str,
    revision: i32,
    patch: &SettingsPatch,
) -> Result<SettingsOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let locked = sqlx::query("SELECT id FROM projects WHERE id = $1 FOR UPDATE")
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
    if locked.is_none() {
        transaction.rollback().await?;
        return Ok(SettingsOutcome::Missing);
    }
    let existing = sqlx::query(&format!(
        "SELECT {SETTINGS_COLUMNS} FROM project_settings WHERE project_id = $1 FOR UPDATE"
    ))
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let (current_engine, current_profile, current_knowledge, current_revision) = match &existing {
        Some(row) => (
            row.get::<Option<i64>, _>("engine_release_id"),
            row.get::<Option<i64>, _>("profile_version_id"),
            row.get::<Option<i64>, _>("knowledge_connection_id"),
            row.get::<i32, _>("revision"),
        ),
        None => (None, None, None, 1),
    };
    if current_revision != revision {
        transaction.rollback().await?;
        return Ok(SettingsOutcome::Conflict);
    }
    let engine_release_id = patch.engine_release_id.unwrap_or(current_engine);
    let profile_version_id = patch.profile_version_id.unwrap_or(current_profile);
    let knowledge_connection_id = patch.knowledge_connection_id.unwrap_or(current_knowledge);
    if let Some(release_id) = engine_release_id {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM engine_releases r JOIN engines e ON e.id = r.engine_id WHERE e.project_id = $1 AND r.id = $2 AND NOT r.stage_pending)",
        )
        .bind(project_id)
        .bind(release_id)
        .fetch_one(&mut *transaction)
        .await?;
        if !found {
            transaction.rollback().await?;
            return Ok(SettingsOutcome::UnknownReference);
        }
    }
    if let Some(version_id) = profile_version_id {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM profile_versions v JOIN profiles p ON p.id = v.profile_id WHERE p.project_id = $1 AND v.id = $2)",
        )
        .bind(project_id)
        .bind(version_id)
        .fetch_one(&mut *transaction)
        .await?;
        if !found {
            transaction.rollback().await?;
            return Ok(SettingsOutcome::UnknownReference);
        }
    }
    if let Some(connection_id) = knowledge_connection_id {
        let found: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM knowledge_connections WHERE project_id = $1 AND id = $2)")
                .bind(project_id)
                .bind(connection_id)
                .fetch_one(&mut *transaction)
                .await?;
        if !found {
            transaction.rollback().await?;
            return Ok(SettingsOutcome::UnknownReference);
        }
    }
    sqlx::query(
        "INSERT INTO project_settings (project_id, engine_release_id, profile_version_id, knowledge_connection_id, revision, updated_at) VALUES ($1, $2, $3, $4, $5, now()) ON CONFLICT (project_id) DO UPDATE SET engine_release_id = EXCLUDED.engine_release_id, profile_version_id = EXCLUDED.profile_version_id, knowledge_connection_id = EXCLUDED.knowledge_connection_id, revision = EXCLUDED.revision, updated_at = now()",
    )
    .bind(project_id)
    .bind(engine_release_id)
    .bind(profile_version_id)
    .bind(knowledge_connection_id)
    .bind(revision + 1)
    .execute(&mut *transaction)
    .await?;
    let row = sqlx::query(&format!("SELECT {SETTINGS_COLUMNS} FROM project_settings WHERE project_id = $1"))
        .bind(project_id)
        .fetch_one(&mut *transaction)
        .await?;
    let record = settings_from_row(row);
    transaction.commit().await?;
    Ok(SettingsOutcome::Updated(record))
}

pub async fn list_engines(pool: &PgPool, project_id: &str) -> Result<Vec<EngineRecord>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let rows = sqlx::query(&format!(
        "SELECT {ENGINE_COLUMNS} FROM engines e WHERE e.project_id = $1 ORDER BY e.updated_at DESC, e.id DESC"
    ))
    .bind(project_id)
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.get::<i64, _>("id")).collect();
    let validations = latest_validations(&mut connection, &ids).await?;
    let releases = latest_release_ids(&mut connection, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut record = engine_from_row(row);
            record.latest_validation = validations.get(&record.id).cloned();
            record.latest_release_id = releases.get(&record.id).copied();
            record
        })
        .collect())
}

pub async fn get_engine(
    pool: &PgPool,
    project_id: &str,
    engine_id: i64,
) -> Result<Option<EngineRecord>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {ENGINE_COLUMNS} FROM engines e WHERE e.id = $1 AND e.project_id = $2"
    ))
    .bind(engine_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?
    else {
        return Ok(None);
    };
    let mut record = engine_from_row(row);
    record.latest_validation = latest_validation(&mut connection, engine_id).await?;
    record.latest_release_id = latest_release_id(&mut connection, engine_id).await?;
    Ok(Some(record))
}

pub async fn create_engine(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    name: &str,
    draft: &Value,
) -> Result<EngineOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_ENGINE, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(EngineOutcome::Conflict);
        }
        let Some(engine_id) = resource_id else {
            return Ok(EngineOutcome::Missing);
        };
        return Ok(match get_engine(pool, project_id, engine_id).await? {
            Some(record) => EngineOutcome::Existing(record),
            None => EngineOutcome::Missing,
        });
    }
    let duplicate: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM engines WHERE project_id = $1 AND name = $2)")
        .bind(project_id)
        .bind(name)
        .fetch_one(&mut *transaction)
        .await?;
    if duplicate {
        transaction.rollback().await?;
        return Ok(EngineOutcome::Conflict);
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO engines (project_id, name, draft_json) VALUES ($1, $2, $3) RETURNING {ENGINE_RETURN}"
    ))
    .bind(project_id)
    .bind(name)
    .bind(draft)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some("engines_project_id_name_key") => {
            transaction.rollback().await?;
            return Ok(EngineOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let record = engine_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_ENGINE,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(EngineOutcome::Created(record))
}

pub async fn patch_engine(
    pool: &PgPool,
    project_id: &str,
    engine_id: i64,
    revision: i32,
    draft: &Value,
) -> Result<EnginePatchOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {ENGINE_COLUMNS} FROM engines e WHERE e.id = $1 AND e.project_id = $2 FOR UPDATE"
    ))
    .bind(engine_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(EnginePatchOutcome::Missing);
    };
    let current = engine_from_row(row);
    if current.revision != revision {
        transaction.rollback().await?;
        return Ok(EnginePatchOutcome::Conflict);
    }
    let updated = sqlx::query(
        "UPDATE engines SET draft_json = $3, revision = revision + 1, updated_at = now() WHERE id = $1 AND project_id = $2 AND revision = $4",
    )
    .bind(engine_id)
    .bind(project_id)
    .bind(draft)
    .bind(revision)
    .execute(&mut *transaction)
    .await?;
    if updated.rows_affected() != 1 {
        transaction.rollback().await?;
        return Ok(EnginePatchOutcome::Conflict);
    }
    let row = sqlx::query(&format!(
        "SELECT {ENGINE_COLUMNS} FROM engines e WHERE e.id = $1 AND e.project_id = $2"
    ))
    .bind(engine_id)
    .bind(project_id)
    .fetch_one(&mut *transaction)
    .await?;
    let mut record = engine_from_row(row);
    record.latest_validation = latest_validation(&mut transaction, engine_id).await?;
    record.latest_release_id = latest_release_id(&mut transaction, engine_id).await?;
    transaction.commit().await?;
    Ok(EnginePatchOutcome::Updated(record))
}

struct MarketReference {
    grant_id: i64,
    market_release_id: i64,
    asset_version_id: i64,
}

async fn resolve_market_reference(
    connection: &mut PgConnection,
    project_id: &str,
    grant_id: i64,
    asset_version_id: i64,
) -> Result<Option<MarketReference>, sqlx::Error> {
    let market_release_id = sqlx::query_scalar(
        "SELECT g.market_release_id FROM plugin_grants g JOIN market_release_assets a
         ON a.market_release_id = g.market_release_id WHERE g.project_id = $1 AND g.id = $2
         AND g.state = 'enabled' AND a.asset_version_id = $3 FOR SHARE OF g",
    ).bind(project_id).bind(grant_id).bind(asset_version_id).fetch_optional(connection).await?;
    Ok(market_release_id.map(|market_release_id| MarketReference { grant_id, market_release_id, asset_version_id }))
}

/// Share this lookup so cached PostgreSQL statements always bind the same types.
pub(crate) async fn resolve_asset_release_id(
    connection: &mut PgConnection,
    project_id: &str,
    asset_id: i64,
    release_no: i32,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT r.id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1 AND a.id = $2 AND r.release_no = $3",
    )
    .bind(project_id)
    .bind(asset_id)
    .bind(release_no)
    .fetch_optional(connection)
    .await
}

pub async fn create_validation(
    pool: &PgPool,
    project_id: &str,
    engine_id: i64,
    revision: i32,
) -> Result<ValidationOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {ENGINE_COLUMNS} FROM engines e WHERE e.id = $1 AND e.project_id = $2 FOR UPDATE"
    ))
    .bind(engine_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(ValidationOutcome::Missing);
    };
    let engine = engine_from_row(row);
    if engine.revision != revision {
        transaction.rollback().await?;
        return Ok(ValidationOutcome::Conflict);
    }
    let content_hash = hash::content_hash(&engine.draft);
    let mut check = validate::inspect(&engine.draft);
    let mut asset_version_ids = Vec::new();
    for (asset_id, release_no) in check.refs.clone() {
        let resolved = resolve_asset_release_id(&mut transaction, project_id, asset_id, release_no).await?;
        match resolved {
            Some(version_id) => asset_version_ids.push(version_id),
            None => check.problems.push("存在する公開版の Skill／MCP／Agent を選択してください。".to_owned()),
        }
    }
    let mut market_refs = check.market_refs;
    market_refs.sort_unstable();
    for (grant_id, asset_version_id) in market_refs {
        if resolve_market_reference(&mut transaction, project_id, grant_id, asset_version_id).await?.is_some() {
            if asset_version_ids.contains(&asset_version_id) {
                check.problems.push("同じ公開資産版が複数回参照されています。".to_owned());
            }
            asset_version_ids.push(asset_version_id);
        } else {
            check.problems.push("資産版に有効な市場利用許可がありません。".to_owned());
        }
    }
    asset_version_ids.sort_unstable();
    asset_version_ids.dedup();
    let result = if check.problems.is_empty() { "passed" } else { "failed" };
    let detail = json!({ "problems": check.problems, "assetVersionIds": asset_version_ids });
    let row = sqlx::query(&format!(
        "INSERT INTO engine_validations (engine_id, revision, content_hash, result, detail_json) VALUES ($1, $2, $3, $4, $5) ON CONFLICT (engine_id, revision, content_hash) DO UPDATE SET result = EXCLUDED.result, detail_json = EXCLUDED.detail_json RETURNING {VALIDATION_RETURN}"
    ))
    .bind(engine_id)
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

pub async fn list_releases(
    pool: &PgPool,
    project_id: &str,
    engine_id: i64,
) -> Result<Option<Vec<ReleaseRecord>>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM engines WHERE id = $1 AND project_id = $2)")
        .bind(engine_id)
        .bind(project_id)
        .fetch_one(&mut *connection)
        .await?;
    if !exists {
        return Ok(None);
    }
    let rows = sqlx::query(&format!(
        "SELECT {RELEASE_COLUMNS} FROM engine_releases r WHERE r.engine_id = $1 ORDER BY r.release_no DESC"
    ))
    .bind(engine_id)
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.get::<i64, _>("id")).collect();
    let links = release_asset_ids(&mut connection, &ids).await?;
    Ok(Some(
        rows.into_iter()
            .map(|row| {
                let mut record = release_from_row(row);
                record.asset_version_ids = links.get(&record.id).cloned().unwrap_or_default();
                record
            })
            .collect(),
    ))
}

pub async fn create_release(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    engine_id: i64,
    request_id: &str,
    request_hash: &str,
    revision: i32,
    asset_version_ids: &[i64],
    stage: bool,
    promotion: Option<&super::models::PromoteCandidate>,
    stage_policy: Option<&super::models::StagePolicyInput>,
    current_runtime: Option<(&str, &str)>,
) -> Result<ReleaseOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let lock_key = json!([subject, project_id, OPERATION_CREATE_RELEASE, request_id]).to_string();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_key).execute(&mut *transaction).await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_RELEASE, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(ReleaseOutcome::Conflict);
        }
        let Some(release_id) = resource_id else {
            return Ok(ReleaseOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match release_record(&mut connection, engine_id, release_id).await? {
            Some(record) => ReleaseOutcome::Existing(record),
            None => ReleaseOutcome::Missing,
        });
    }
    let Some(row) = sqlx::query(&format!(
        "SELECT {ENGINE_COLUMNS} FROM engines e WHERE e.id = $1 AND e.project_id = $2 FOR UPDATE"
    ))
    .bind(engine_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::Missing);
    };
    let engine = engine_from_row(row);
    if engine.revision != revision {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::RevisionConflict);
    }
    let content_hash = hash::content_hash(&engine.draft);
    if let Some(promotion) = promotion {
        let Some(candidate) = release_record(&mut transaction, engine_id, promotion.candidate_release_id).await? else {
            return Ok(ReleaseOutcome::Missing);
        };
        if !candidate.candidate || candidate.revision != revision || candidate.content_hash != content_hash {
            return Ok(ReleaseOutcome::GateRejected("現在のリビジョンに対応する未公開候補を指定してください。".into()));
        }
        if !crate::runs::engine_assets::permits_market_assets(&mut transaction, project_id, candidate.id, true).await? {
            return Ok(ReleaseOutcome::GateRejected("参照する市場資産の利用許可が現在無効です。".into()));
        }
        if let Some(policy) = &candidate.quality_policy {
            let now_baseline = latest_release_id(&mut transaction, engine_id).await?;
            if now_baseline != policy.public.baseline_release_id {
                return Ok(ReleaseOutcome::GateRejected("基準の公開版が更新されました。新しい候補を登録して再評価してください。".into()));
            }
        }
        let proof = match super::quality_gate::proof(&mut transaction, project_id, subject, &candidate, promotion, current_runtime).await? {
            Ok(proof) => proof,
            Err(reason) => return Ok(ReleaseOutcome::GateRejected(reason)),
        };
        sqlx::query("UPDATE engine_releases SET stage_pending = false, quality_gate_json = $2, published_at = now() WHERE id = $1")
            .bind(candidate.id).bind(proof).execute(&mut *transaction).await?;
        record_request(&mut transaction, subject, project_id, OPERATION_CREATE_RELEASE, request_id, request_hash, Some(candidate.id)).await?;
        let record = release_record(&mut transaction, engine_id, candidate.id).await?.expect("updated candidate exists");
        transaction.commit().await?;
        return Ok(ReleaseOutcome::Created(record));
    }
    if !stage {
        let gated: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM engine_releases WHERE engine_id = $1 AND (stage_pending OR quality_gate_json IS NOT NULL))",
        ).bind(engine_id).fetch_one(&mut *transaction).await?;
        if gated {
            return Ok(ReleaseOutcome::GateRequired);
        }
    }
    let validation: Option<Value> = sqlx::query_scalar(
        "SELECT detail_json FROM engine_validations WHERE engine_id = $1 AND revision = $2 AND content_hash = $3 AND result = 'passed'",
    )
    .bind(engine_id)
    .bind(revision)
    .bind(&content_hash)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(validation) = validation else {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::Stale);
    };
    let mut ids = asset_version_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let validated: Vec<i64> = validation.get("assetVersionIds").and_then(Value::as_array)
        .into_iter().flatten().filter_map(Value::as_i64).collect();
    if ids != validated {
        transaction.rollback().await?;
        return Ok(ReleaseOutcome::UnknownAssetVersion);
    }
    let mut market = Vec::new();
    let mut market_refs = validate::inspect(&engine.draft).market_refs;
    market_refs.sort_unstable();
    for (grant_id, asset_version_id) in market_refs {
        let Some(reference) = resolve_market_reference(&mut transaction, project_id, grant_id, asset_version_id).await? else {
            transaction.rollback().await?;
            return Ok(ReleaseOutcome::UnknownAssetVersion);
        };
        market.push(reference);
    }
    let policy = if stage {
        let (Some(input), Some((runtime_profile, runtime_fingerprint))) = (stage_policy, current_runtime) else {
            return Ok(ReleaseOutcome::GateRejected("固定する評価方針と検証可能な実行環境を設定してください。".into()));
        };
        let case_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM eval_case_versions v JOIN eval_cases c ON v.case_id = c.id
             WHERE c.project_id = $1 AND v.id = ANY($2)",
        ).bind(project_id).bind(&input.required_case_version_ids).fetch_one(&mut *transaction).await?;
        if case_count as usize != input.required_case_version_ids.len() {
            return Ok(ReleaseOutcome::GateRejected("選択した評価ケース版はこのプロジェクトに揃っていません。".into()));
        }
        let policy = super::quality_gate::Policy {
            public: super::quality_gate::PublicPolicy {
                required_case_version_ids: input.required_case_version_ids.clone(),
                max_latency_ms: input.max_latency_ms,
                baseline_release_id: latest_release_id(&mut transaction, engine_id).await?,
                runtime_profile: runtime_profile.to_owned(),
            },
            runtime_fingerprint: runtime_fingerprint.to_owned(),
        };
        Some(sqlx::types::Json(policy))
    } else { None };
    let release_no: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(release_no), 0) + 1 FROM engine_releases WHERE engine_id = $1")
        .bind(engine_id)
        .fetch_one(&mut *transaction)
        .await?;
    let budget = engine
        .draft
        .get("budget")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let row = sqlx::query(&format!(
        "INSERT INTO engine_releases (engine_id, release_no, revision, content_hash, content_json, budget_json, stage_pending, quality_policy_json) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING {RELEASE_RETURN}"
    ))
    .bind(engine_id)
    .bind(release_no)
    .bind(revision)
    .bind(&content_hash)
    .bind(&engine.draft)
    .bind(&budget)
    .bind(stage)
    .bind(policy)
    .fetch_one(&mut *transaction)
    .await?;
    let mut record = release_from_row(row);
    for asset_version_id in ids.iter().filter(|id| !market.iter().any(|reference| reference.asset_version_id == **id)) {
        sqlx::query("INSERT INTO engine_release_assets (release_id, asset_version_id) VALUES ($1, $2)")
            .bind(record.id)
            .bind(asset_version_id)
            .execute(&mut *transaction)
            .await?;
    }
    for reference in market {
        sqlx::query(
            "INSERT INTO engine_release_market_assets (release_id, project_id, grant_id, market_release_id, asset_version_id)
             VALUES ($1, $2, $3, $4, $5)",
        ).bind(record.id).bind(project_id).bind(reference.grant_id).bind(reference.market_release_id)
         .bind(reference.asset_version_id).execute(&mut *transaction).await?;
    }
    record.asset_version_ids = ids;
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_RELEASE,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(ReleaseOutcome::Created(record))
}

async fn project_record(
    connection: &mut PgConnection,
    subject: &str,
    project_id: &str,
) -> Result<Option<ProjectRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {PROJECT_COLUMNS}, {PROJECT_ROLES} FROM projects p WHERE p.id = $2 AND EXISTS (SELECT 1 FROM project_members m WHERE m.project_id = p.id AND m.subject_id = $1)"
    ))
    .bind(subject)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(project_from_row))
}

async fn release_record(
    connection: &mut PgConnection,
    engine_id: i64,
    release_id: i64,
) -> Result<Option<ReleaseRecord>, sqlx::Error> {
    let Some(row) = sqlx::query(&format!(
        "SELECT {RELEASE_COLUMNS} FROM engine_releases r WHERE r.id = $1 AND r.engine_id = $2"
    ))
    .bind(release_id)
    .bind(engine_id)
    .fetch_optional(&mut *connection)
    .await?
    else {
        return Ok(None);
    };
    let mut record = release_from_row(row);
    let links = release_asset_ids(connection, &[release_id]).await?;
    record.asset_version_ids = links.get(&release_id).cloned().unwrap_or_default();
    Ok(Some(record))
}

async fn latest_validation(
    connection: &mut PgConnection,
    engine_id: i64,
) -> Result<Option<ValidationRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {VALIDATION_COLUMNS} FROM engine_validations v WHERE v.engine_id = $1 ORDER BY v.id DESC LIMIT 1"
    ))
    .bind(engine_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(validation_from_row))
}

async fn latest_release_id(connection: &mut PgConnection, engine_id: i64) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT r.id FROM engine_releases r WHERE r.engine_id = $1 AND NOT r.stage_pending ORDER BY r.release_no DESC LIMIT 1")
        .bind(engine_id)
        .fetch_optional(&mut *connection)
        .await
}

async fn latest_validations(
    connection: &mut PgConnection,
    engine_ids: &[i64],
) -> Result<HashMap<i64, ValidationRecord>, sqlx::Error> {
    if engine_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(&format!(
        "SELECT DISTINCT ON (v.engine_id) {VALIDATION_COLUMNS} FROM engine_validations v WHERE v.engine_id = ANY($1) ORDER BY v.engine_id, v.id DESC"
    ))
    .bind(engine_ids.to_vec())
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let record = validation_from_row(row);
            (record.engine_id, record)
        })
        .collect())
}

async fn latest_release_ids(
    connection: &mut PgConnection,
    engine_ids: &[i64],
) -> Result<HashMap<i64, i64>, sqlx::Error> {
    if engine_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(
        "SELECT DISTINCT ON (r.engine_id) r.id, r.engine_id FROM engine_releases r WHERE r.engine_id = ANY($1) AND NOT r.stage_pending ORDER BY r.engine_id, r.release_no DESC",
    )
    .bind(engine_ids.to_vec())
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.get::<i64, _>("engine_id"), row.get::<i64, _>("id")))
        .collect())
}

async fn release_asset_ids(
    connection: &mut PgConnection,
    release_ids: &[i64],
) -> Result<HashMap<i64, Vec<i64>>, sqlx::Error> {
    if release_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(
        "SELECT release_id, asset_version_id FROM engine_release_assets WHERE release_id = ANY($1)
         UNION SELECT release_id, asset_version_id FROM engine_release_market_assets WHERE release_id = ANY($1)
         ORDER BY release_id, asset_version_id",
    )
    .bind(release_ids.to_vec())
    .fetch_all(&mut *connection)
    .await?;
    let mut links: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        links
            .entry(row.get::<i64, _>("release_id"))
            .or_default()
            .push(row.get::<i64, _>("asset_version_id"));
    }
    Ok(links)
}

pub(crate) async fn journal_entry(
    transaction: &mut Transaction<'_, Postgres>,
    subject: &str,
    project_id: &str,
    operation: &str,
    request_id: &str,
) -> Result<Option<(String, Option<i64>)>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT request_hash, resource_id FROM request_journal WHERE subject_id = $1 AND project_id = $2 AND operation = $3 AND request_id = $4",
    )
    .bind(subject)
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(row.map(|row| {
        (
            row.get::<String, _>("request_hash"),
            row.get::<Option<i64>, _>("resource_id"),
        )
    }))
}

pub(crate) async fn record_request(
    transaction: &mut Transaction<'_, Postgres>,
    subject: &str,
    project_id: &str,
    operation: &str,
    request_id: &str,
    request_hash: &str,
    resource_id: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO request_journal (subject_id, project_id, operation, request_id, request_hash, resource_id) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(subject)
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .bind(request_hash)
    .bind(resource_id)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

async fn member_record(
    connection: &mut PgConnection,
    project_id: &str,
    subject_id: &str,
    role: &str,
) -> Result<Option<ProjectMemberRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {MEMBER_COLUMNS} FROM project_members m JOIN subjects s ON s.id = m.subject_id WHERE m.project_id = $1 AND m.subject_id = $2 AND m.role = $3"
    ))
    .bind(project_id)
    .bind(subject_id)
    .bind(role)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(member_from_row))
}

fn project_from_row(row: PgRow) -> ProjectRecord {
    ProjectRecord {
        id: row.get("id"),
        display_name: row.get("display_name"),
        revision: row.get("revision"),
        roles: row.get("roles"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

async fn profile_record(
    connection: &mut PgConnection,
    project_id: &str,
    profile_id: i64,
) -> Result<Option<ProfileRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {PROFILE_COLUMNS} FROM profiles p WHERE p.id = $1 AND p.project_id = $2"
    ))
    .bind(profile_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(profile_from_row))
}

fn member_from_row(row: PgRow) -> ProjectMemberRecord {
    ProjectMemberRecord {
        project_id: row.get("project_id"),
        subject_id: row.get("subject_id"),
        role: row.get("role"),
        display_name: row.get("display_name"),
    }
}

async fn profile_version_record(
    connection: &mut PgConnection,
    profile_id: i64,
    version_id: i64,
) -> Result<Option<ProfileVersionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {PROFILE_VERSION_COLUMNS} FROM profile_versions v WHERE v.id = $1 AND v.profile_id = $2"
    ))
    .bind(version_id)
    .bind(profile_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(profile_version_from_row))
}

fn profile_from_row(row: PgRow) -> ProfileRecord {
    ProfileRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        key: row.get("key"),
        name: row.get("name"),
        // 作成直後の行には最新版の列がないため、無い場合は null として扱う。
        latest_version_id: row.try_get::<Option<i64>, _>("latest_version_id").ok().flatten(),
    }
}

fn profile_version_from_row(row: PgRow) -> ProfileVersionRecord {
    ProfileVersionRecord {
        id: row.get("id"),
        profile_id: row.get("profile_id"),
        version_no: row.get("version_no"),
        content: row.get("content_json"),
        content_hash: row.get("content_hash"),
        published_at: row.get("published_at"),
    }
}

fn settings_from_row(row: PgRow) -> SettingsRecord {
    SettingsRecord {
        project_id: row.get("project_id"),
        engine_release_id: row.get("engine_release_id"),
        profile_version_id: row.get("profile_version_id"),
        knowledge_connection_id: row.get("knowledge_connection_id"),
        revision: row.get("revision"),
        updated_at: row.get("updated_at"),
    }
}

fn engine_from_row(row: PgRow) -> EngineRecord {
    EngineRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        name: row.get("name"),
        draft: row.get("draft_json"),
        revision: row.get("revision"),
        latest_validation: None,
        latest_release_id: None,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn validation_from_row(row: PgRow) -> ValidationRecord {
    ValidationRecord {
        id: row.get("id"),
        engine_id: row.get("engine_id"),
        revision: row.get("revision"),
        content_hash: row.get("content_hash"),
        result: row.get("result"),
        detail: row.get("detail_json"),
        created_at: row.get("created_at"),
    }
}

fn release_from_row(row: PgRow) -> ReleaseRecord {
    ReleaseRecord {
        id: row.get("id"),
        engine_id: row.get("engine_id"),
        release_no: row.get("release_no"),
        revision: row.get("revision"),
        content_hash: row.get("content_hash"),
        content: row.get("content_json"),
        budget: row.get("budget_json"),
        asset_version_ids: Vec::new(),
        candidate: row.get("stage_pending"),
        quality_gate: row.get("quality_gate_json"),
        quality_policy: row.get::<Option<sqlx::types::Json<super::quality_gate::Policy>>, _>("quality_policy_json").map(|value| value.0),
        published_at: row.get("published_at"),
    }
}

/// Normal investigation must not run a quality-gated publication under an
/// unattested runtime. A historical pre-policy proof remains readable, not executable.
pub(crate) async fn permits_release_runtime(
    pool: &PgPool,
    project_id: &str,
    release_id: i64,
    adapter: &crate::runtime::Adapter,
) -> Result<bool, sqlx::Error> {
    let details = sqlx::query_as::<_, (bool, bool, Option<sqlx::types::Json<super::quality_gate::Policy>>)>(
        "SELECT r.stage_pending, r.quality_gate_json IS NOT NULL, r.quality_policy_json
         FROM engine_releases r JOIN engines e ON e.id = r.engine_id
         WHERE r.id = $1 AND e.project_id = $2",
    ).bind(release_id).bind(project_id).fetch_optional(pool).await?;
    Ok(match details {
        Some((false, false, None)) => true,
        Some((false, true, Some(sqlx::types::Json(policy)))) => {
            policy.public.runtime_profile == adapter.name()
                && adapter.gate_fingerprint().as_deref() == Some(policy.runtime_fingerprint.as_str())
        }
        _ => false,
    })
}
