use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{PgPool, Row, postgres::PgConnection, postgres::PgRow};

use super::consent;
use super::draft;
use crate::registry::hash;
use crate::registry::store::{journal_entry, record_request, resolve_asset_release_id};

pub const OPERATION_CREATE_PACKAGE: &str = "market.packages.create";
pub const OPERATION_CREATE_SUBMISSION: &str = "market.submissions.create";
pub const OPERATION_DECIDE_SUBMISSION: &str = "market.submissions.decide";
pub const OPERATION_CREATE_GRANT: &str = "market.grants.create";

const MAX_RELEASES: i64 = 200;

const PACKAGE_COLUMNS: &str =
    "p.id, p.project_id, p.name, p.category, p.semver, p.draft_json, p.revision, p.created_at, p.updated_at";
const PACKAGE_RETURN: &str =
    "id, project_id, name, category, semver, draft_json, revision, created_at, updated_at";
const SUBMISSION_COLUMNS: &str = "s.id, s.package_id, s.revision, s.content_hash, s.state, s.submitted_by, s.reviewer_id, s.comment, s.created_at, s.decided_at";
const SUBMISSION_RETURN: &str =
    "id, package_id, revision, content_hash, state, submitted_by, reviewer_id, comment, created_at, decided_at";
const RELEASE_COLUMNS: &str = "r.id, r.package_id, r.release_no, r.content_hash, r.content_json, r.published_at";
const GRANT_COLUMNS: &str =
    "g.id, g.project_id, g.market_release_id, g.state, g.consent_json, g.revision, g.created_at, g.updated_at";
const GRANT_RETURN: &str =
    "id, project_id, market_release_id, state, consent_json, revision, created_at, updated_at";

pub struct MarketPackageRecord {
    pub id: i64,
    pub project_id: String,
    pub name: String,
    pub category: String,
    pub semver: String,
    pub draft: Value,
    pub revision: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct MarketSubmissionRecord {
    pub id: i64,
    pub package_id: i64,
    pub revision: i32,
    pub content_hash: String,
    pub state: String,
    pub submitted_by: String,
    pub reviewer_id: Option<String>,
    pub comment: Option<String>,
    pub created_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
}

pub struct MarketReleaseRecord {
    pub id: i64,
    pub package_id: i64,
    pub release_no: i32,
    pub content_hash: String,
    pub content: Value,
    pub asset_version_ids: Vec<i64>,
    pub published_at: DateTime<Utc>,
}

pub struct PluginGrantRecord {
    pub id: i64,
    pub project_id: String,
    pub market_release_id: i64,
    pub state: String,
    pub consent: Value,
    pub revision: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub enum PackageOutcome {
    Created(MarketPackageRecord),
    Existing(MarketPackageRecord),
    Conflict,
}

pub enum SubmissionOutcome {
    Created(MarketSubmissionRecord),
    Existing(MarketSubmissionRecord),
    Conflict,
    RevisionConflict,
    Missing,
    InvalidDraft(Vec<String>),
    OpenSubmission,
    Duplicate,
}

pub enum DecisionOutcome {
    Decided(MarketSubmissionRecord),
    Existing(MarketSubmissionRecord),
    Conflict,
    Missing,
    AlreadyDecided,
    DraftChanged,
    UnresolvedAssets,
}

pub enum GrantOutcome {
    Created(PluginGrantRecord),
    Existing(PluginGrantRecord),
    Conflict,
    Missing,
    ConsentRequired(Vec<String>),
}

pub enum GrantUpdateOutcome {
    Updated(PluginGrantRecord),
    Missing,
    RevisionConflict,
    InvalidTransition,
}

pub async fn list_packages(pool: &PgPool, project_id: &str) -> Result<Vec<MarketPackageRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {PACKAGE_COLUMNS} FROM market_packages p WHERE p.project_id = $1 ORDER BY p.updated_at DESC, p.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(package_from_row).collect())
}

pub async fn create_package(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    name: &str,
    category: &str,
    semver: &str,
    draft: &Value,
) -> Result<PackageOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_PACKAGE, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(PackageOutcome::Conflict);
        }
        let Some(package_id) = resource_id else {
            return Ok(PackageOutcome::Conflict);
        };
        return Ok(match package_record(pool, project_id, package_id).await? {
            Some(record) => PackageOutcome::Existing(record),
            None => PackageOutcome::Conflict,
        });
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO market_packages (project_id, name, category, semver, draft_json) VALUES ($1, $2, $3, $4, $5) RETURNING {PACKAGE_RETURN}"
    ))
    .bind(project_id)
    .bind(name)
    .bind(category)
    .bind(semver)
    .bind(draft)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some("market_packages_project_id_name_semver_key") => {
            transaction.rollback().await?;
            return Ok(PackageOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let record = package_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_PACKAGE,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(PackageOutcome::Created(record))
}

pub async fn create_submission(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    package_id: i64,
    request_id: &str,
    request_hash: &str,
    revision: i32,
) -> Result<SubmissionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_SUBMISSION, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(SubmissionOutcome::Conflict);
        }
        let Some(submission_id) = resource_id else {
            return Ok(SubmissionOutcome::Missing);
        };
        return Ok(match submission_record(pool, project_id, submission_id).await? {
            Some(record) => SubmissionOutcome::Existing(record),
            None => SubmissionOutcome::Missing,
        });
    }
    let Some(row) = sqlx::query(&format!(
        "SELECT {PACKAGE_COLUMNS} FROM market_packages p WHERE p.id = $1 AND p.project_id = $2 FOR UPDATE"
    ))
    .bind(package_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(SubmissionOutcome::Missing);
    };
    let package = package_from_row(row);
    if package.revision != revision {
        transaction.rollback().await?;
        return Ok(SubmissionOutcome::RevisionConflict);
    }
    // 申請中または公開済みのパッケージには新しい申請を作れない。
    let open: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM market_submissions WHERE package_id = $1 AND state IN ('submitted', 'approved'))",
    )
    .bind(package_id)
    .fetch_one(&mut *transaction)
    .await?;
    if open {
        transaction.rollback().await?;
        return Ok(SubmissionOutcome::OpenSubmission);
    }
    let check = draft::inspect(&package.draft);
    let mut problems = check.problems.clone();
    resolve_asset_versions(&mut *transaction, project_id, &check.assets, &mut problems).await?;
    if !problems.is_empty() {
        transaction.rollback().await?;
        return Ok(SubmissionOutcome::InvalidDraft(problems));
    }
    let content_hash = hash::content_hash(&package.draft);
    let inserted = sqlx::query(&format!(
        "INSERT INTO market_submissions (package_id, revision, content_hash, state, submitted_by) VALUES ($1, $2, $3, 'submitted', $4) RETURNING {SUBMISSION_RETURN}"
    ))
    .bind(package_id)
    .bind(revision)
    .bind(&content_hash)
    .bind(subject)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error))
            if error.constraint() == Some("market_submissions_package_id_revision_content_hash_key") =>
        {
            transaction.rollback().await?;
            return Ok(SubmissionOutcome::Duplicate);
        }
        Err(error) => return Err(error),
    };
    let record = submission_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_SUBMISSION,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(SubmissionOutcome::Created(record))
}

pub async fn decide_submission(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    submission_id: i64,
    request_id: &str,
    request_hash: &str,
    decision: &str,
    comment: Option<&str>,
) -> Result<DecisionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_DECIDE_SUBMISSION, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(DecisionOutcome::Conflict);
        }
        let Some(recorded_id) = resource_id else {
            return Ok(DecisionOutcome::Missing);
        };
        return Ok(match submission_record(pool, project_id, recorded_id).await? {
            Some(record) => DecisionOutcome::Existing(record),
            None => DecisionOutcome::Missing,
        });
    }
    let Some(row) = sqlx::query(&format!(
        "SELECT {SUBMISSION_COLUMNS} FROM market_submissions s JOIN market_packages p ON p.id = s.package_id WHERE s.id = $1 AND p.project_id = $2 FOR UPDATE OF s"
    ))
    .bind(submission_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(DecisionOutcome::Missing);
    };
    let current = submission_from_row(row);
    if current.state != "submitted" {
        transaction.rollback().await?;
        return Ok(DecisionOutcome::AlreadyDecided);
    }
    if decision == "approved" {
        let Some(row) = sqlx::query(&format!(
            "SELECT {PACKAGE_COLUMNS} FROM market_packages p WHERE p.id = $1 AND p.project_id = $2 FOR UPDATE"
        ))
        .bind(current.package_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?
        else {
            transaction.rollback().await?;
            return Ok(DecisionOutcome::Missing);
        };
        let package = package_from_row(row);
        // 審査した内容と公開する内容が一致することを確認する。
        if package.revision != current.revision || hash::content_hash(&package.draft) != current.content_hash {
            transaction.rollback().await?;
            return Ok(DecisionOutcome::DraftChanged);
        }
        let check = draft::inspect(&package.draft);
        let mut problems = check.problems.clone();
        let asset_version_ids =
            resolve_asset_versions(&mut *transaction, project_id, &check.assets, &mut problems).await?;
        if !problems.is_empty() {
            transaction.rollback().await?;
            return Ok(DecisionOutcome::UnresolvedAssets);
        }
        let content = json!({
            "name": package.name,
            "category": package.category,
            "semver": package.semver,
            "draft": package.draft,
        });
        let content_hash = hash::content_hash(&content);
        let release_no: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(release_no), 0) + 1 FROM market_releases WHERE package_id = $1",
        )
        .bind(package.id)
        .fetch_one(&mut *transaction)
        .await?;
        let release_id: i64 = sqlx::query_scalar(
            "INSERT INTO market_releases (package_id, submission_id, release_no, content_hash, content_json) VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(package.id)
        .bind(current.id)
        .bind(release_no)
        .bind(&content_hash)
        .bind(&content)
        .fetch_one(&mut *transaction)
        .await?;
        for asset_version_id in &asset_version_ids {
            sqlx::query("INSERT INTO market_release_assets (market_release_id, asset_version_id) VALUES ($1, $2)")
                .bind(release_id)
                .bind(asset_version_id)
                .execute(&mut *transaction)
                .await?;
        }
    }
    let updated = sqlx::query(&format!(
        "UPDATE market_submissions SET state = $2, reviewer_id = $3, comment = $4, decided_at = now() WHERE id = $1 AND state = 'submitted' RETURNING {SUBMISSION_RETURN}"
    ))
    .bind(submission_id)
    .bind(decision)
    .bind(subject)
    .bind(comment)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(row) = updated else {
        transaction.rollback().await?;
        return Ok(DecisionOutcome::AlreadyDecided);
    };
    let record = submission_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_DECIDE_SUBMISSION,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(DecisionOutcome::Decided(record))
}

/// 承認済みの配布版だけを検索する。審査前の申請はカタログに出さない。
pub async fn list_releases(
    pool: &PgPool,
    category: Option<&str>,
    query: Option<&str>,
    subject: Option<&str>,
) -> Result<Vec<MarketReleaseRecord>, sqlx::Error> {
    let pattern = query.map(|text| format!("%{}%", escape_like(text)));
    let rows = sqlx::query(&format!(
        "SELECT {RELEASE_COLUMNS} FROM market_releases r \
         JOIN market_packages p ON p.id = r.package_id \
         JOIN market_submissions s ON s.id = r.submission_id \
         WHERE s.state = 'approved' \
           AND ($3::text IS NULL OR EXISTS (SELECT 1 FROM project_members m WHERE m.project_id = p.project_id AND m.subject_id = $3)) \
           AND ($1::text IS NULL OR p.category = $1) \
           AND ($2::text IS NULL OR p.name ILIKE $2 ESCAPE '\\' OR COALESCE(p.draft_json->>'summary', '') ILIKE $2 ESCAPE '\\') \
         ORDER BY r.published_at DESC, r.id DESC \
         LIMIT {MAX_RELEASES}"
    ))
    .bind(category)
    .bind(pattern.as_deref())
    .bind(subject)
    .fetch_all(pool)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.get::<i64, _>("id")).collect();
    let assets = release_asset_ids(pool, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut record = release_from_row(row);
            record.asset_version_ids = assets.get(&record.id).cloned().unwrap_or_default();
            record
        })
        .collect())
}

pub async fn can_see_release(pool: &PgPool, subject: &str, release_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM market_releases r
         JOIN market_submissions s ON s.id = r.submission_id
         JOIN market_packages p ON p.id = r.package_id
         JOIN project_members m ON m.project_id = p.project_id
         WHERE r.id = $1 AND s.state = 'approved' AND m.subject_id = $2)"
    ).bind(release_id).bind(subject).fetch_one(pool).await
}

pub async fn list_grants(pool: &PgPool, project_id: &str) -> Result<Vec<PluginGrantRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {GRANT_COLUMNS} FROM plugin_grants g WHERE g.project_id = $1 ORDER BY g.updated_at DESC, g.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(grant_from_row).collect())
}

/// 承認済みの配布版にプロジェクト単位の利用許可を与える。同意が要求能力を満たさない場合は許可しない。
pub async fn create_grant(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    market_release_id: i64,
    consent: &Value,
) -> Result<GrantOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_GRANT, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(GrantOutcome::Conflict);
        }
        let Some(grant_id) = resource_id else {
            return Ok(GrantOutcome::Missing);
        };
        return Ok(match grant_record(pool, project_id, grant_id).await? {
            Some(record) => GrantOutcome::Existing(record),
            None => GrantOutcome::Missing,
        });
    }
    let content: Option<Value> = sqlx::query_scalar(
        "SELECT r.content_json FROM market_releases r JOIN market_submissions s ON s.id = r.submission_id WHERE r.id = $1 AND s.state = 'approved'",
    )
    .bind(market_release_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(content) = content else {
        transaction.rollback().await?;
        return Ok(GrantOutcome::Missing);
    };
    let required = content
        .get("draft")
        .and_then(|draft| draft.get("permissions"))
        .cloned()
        .unwrap_or(Value::Null);
    let missing = consent::missing_permissions(&required, consent);
    if !missing.is_empty() {
        transaction.rollback().await?;
        return Ok(GrantOutcome::ConsentRequired(missing));
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO plugin_grants (project_id, market_release_id, state, consent_json, granted_by) VALUES ($1, $2, 'enabled', $3, $4) RETURNING {GRANT_RETURN}"
    ))
    .bind(project_id)
    .bind(market_release_id)
    .bind(consent)
    .bind(subject)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error))
            if error.constraint() == Some("plugin_grants_project_id_market_release_id_key") =>
        {
            transaction.rollback().await?;
            return Ok(GrantOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let record = grant_from_row(row);
    sqlx::query("INSERT INTO plugin_grant_events (grant_id, state, actor_id) VALUES ($1, $2, $3)")
        .bind(record.id)
        .bind(&record.state)
        .bind(subject)
        .execute(&mut *transaction)
        .await?;
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_GRANT,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(GrantOutcome::Created(record))
}

/// 許可の状態を変更する。撤回は終端で、同じ状態への変更は受け付けない。
pub async fn update_grant(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    grant_id: i64,
    revision: i32,
    state: &str,
) -> Result<GrantUpdateOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let Some(row) = sqlx::query(&format!(
        "SELECT {GRANT_COLUMNS} FROM plugin_grants g WHERE g.id = $1 AND g.project_id = $2 FOR UPDATE"
    ))
    .bind(grant_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?
    else {
        transaction.rollback().await?;
        return Ok(GrantUpdateOutcome::Missing);
    };
    let current = grant_from_row(row);
    if current.revision != revision {
        transaction.rollback().await?;
        return Ok(GrantUpdateOutcome::RevisionConflict);
    }
    if current.state == "revoked" || current.state == state {
        transaction.rollback().await?;
        return Ok(GrantUpdateOutcome::InvalidTransition);
    }
    let updated = sqlx::query(&format!(
        "UPDATE plugin_grants SET state = $3, revision = revision + 1, updated_at = now() WHERE id = $1 AND project_id = $2 AND revision = $4 RETURNING {GRANT_RETURN}"
    ))
    .bind(grant_id)
    .bind(project_id)
    .bind(state)
    .bind(revision)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(row) = updated else {
        transaction.rollback().await?;
        return Ok(GrantUpdateOutcome::RevisionConflict);
    };
    let record = grant_from_row(row);
    sqlx::query("INSERT INTO plugin_grant_events (grant_id, state, actor_id) VALUES ($1, $2, $3)")
        .bind(record.id)
        .bind(&record.state)
        .bind(subject)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(GrantUpdateOutcome::Updated(record))
}

async fn package_record(
    pool: &PgPool,
    project_id: &str,
    package_id: i64,
) -> Result<Option<MarketPackageRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {PACKAGE_COLUMNS} FROM market_packages p WHERE p.id = $1 AND p.project_id = $2"
    ))
    .bind(package_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(package_from_row))
}

async fn submission_record(
    pool: &PgPool,
    project_id: &str,
    submission_id: i64,
) -> Result<Option<MarketSubmissionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {SUBMISSION_COLUMNS} FROM market_submissions s JOIN market_packages p ON p.id = s.package_id WHERE s.id = $1 AND p.project_id = $2"
    ))
    .bind(submission_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(submission_from_row))
}

async fn grant_record(
    pool: &PgPool,
    project_id: &str,
    grant_id: i64,
) -> Result<Option<PluginGrantRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {GRANT_COLUMNS} FROM plugin_grants g WHERE g.id = $1 AND g.project_id = $2"
    ))
    .bind(grant_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(grant_from_row))
}

/// 草案の (assetId, releaseNo) を同一プロジェクトの公開版 ID へ解決する。見つからない項目は problems に積む。
async fn resolve_asset_versions(
    connection: &mut PgConnection,
    project_id: &str,
    references: &[(i64, i32)],
    problems: &mut Vec<String>,
) -> Result<Vec<i64>, sqlx::Error> {
    let mut ids = Vec::new();
    for (asset_id, release_no) in references {
        let resolved = resolve_asset_release_id(connection, project_id, *asset_id, *release_no).await?;
        match resolved {
            Some(id) => ids.push(id),
            None => problems.push(format!(
                "公開済みの資産版が見つかりません（assetId={asset_id}, releaseNo={release_no}）。"
            )),
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

async fn release_asset_ids(pool: &PgPool, release_ids: &[i64]) -> Result<HashMap<i64, Vec<i64>>, sqlx::Error> {
    if release_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(
        "SELECT market_release_id, asset_version_id FROM market_release_assets WHERE market_release_id = ANY($1) ORDER BY market_release_id, asset_version_id",
    )
    .bind(release_ids.to_vec())
    .fetch_all(pool)
    .await?;
    let mut assets: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        assets
            .entry(row.get::<i64, _>("market_release_id"))
            .or_default()
            .push(row.get::<i64, _>("asset_version_id"));
    }
    Ok(assets)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn package_from_row(row: PgRow) -> MarketPackageRecord {
    MarketPackageRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        name: row.get("name"),
        category: row.get("category"),
        semver: row.get("semver"),
        draft: row.get("draft_json"),
        revision: row.get("revision"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn submission_from_row(row: PgRow) -> MarketSubmissionRecord {
    MarketSubmissionRecord {
        id: row.get("id"),
        package_id: row.get("package_id"),
        revision: row.get("revision"),
        content_hash: row.get("content_hash"),
        state: row.get("state"),
        submitted_by: row.get("submitted_by"),
        reviewer_id: row.get("reviewer_id"),
        comment: row.get("comment"),
        created_at: row.get("created_at"),
        decided_at: row.get("decided_at"),
    }
}

fn release_from_row(row: PgRow) -> MarketReleaseRecord {
    MarketReleaseRecord {
        id: row.get("id"),
        package_id: row.get("package_id"),
        release_no: row.get("release_no"),
        content_hash: row.get("content_hash"),
        content: row.get("content_json"),
        asset_version_ids: Vec::new(),
        published_at: row.get("published_at"),
    }
}

fn grant_from_row(row: PgRow) -> PluginGrantRecord {
    PluginGrantRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        market_release_id: row.get("market_release_id"),
        state: row.get("state"),
        consent: row.get("consent_json"),
        revision: row.get("revision"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn market_lookup_can_reuse_an_engine_statement_on_the_same_connection() {
        let _guard = crate::runs::TEST_LOCK.lock().await;
        let url = std::env::var("MIWATASHI_TEST_DATABASE_URL").expect("test database URL");
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .expect("connect");
        sqlx::migrate!().run(&pool).await.expect("migrate");
        let project = "market-prepared-statement-test";
        sqlx::query("INSERT INTO projects (id, display_name) VALUES ($1, $1) ON CONFLICT DO NOTHING")
            .bind(project)
            .execute(&pool)
            .await
            .expect("project");
        let asset_id: i64 = sqlx::query_scalar(
            "INSERT INTO assets (project_id, kind, name, draft_json) VALUES ($1, 'skill', 'Release type test', '{}') RETURNING id",
        )
        .bind(project)
        .fetch_one(&pool)
        .await
        .expect("asset");
        let release_id: i64 = sqlx::query_scalar(
            "INSERT INTO asset_releases (asset_id, release_no, revision, content_hash, content_json) VALUES ($1, 1, 1, 'hash', '{}') RETURNING id",
        )
        .bind(asset_id)
        .fetch_one(&pool)
        .await
        .expect("asset release");
        let engine: i64 = sqlx::query_scalar(
            "INSERT INTO engines (project_id, name, draft_json) VALUES ($1, 'Release type test', $2) RETURNING id",
        )
        .bind(project)
        .bind(json!({
            "objective": "検証", "layers": "画面", "relations": "uses", "steps": 1, "depth": 1,
            "viewpoints": ["入力確認"], "evidence": "引用する", "completion": "確認する",
            "refs": [{ "id": asset_id, "version": 1 }],
        }))
        .fetch_one(&pool)
        .await
        .expect("engine");
        assert!(matches!(
            crate::registry::store::create_validation(&pool, project, engine, 1).await.expect("validate"),
            crate::registry::store::ValidationOutcome::Saved(record) if record.result == "passed",
        ));
        let mut problems = Vec::new();
        let resolved = resolve_asset_versions(&mut *pool.acquire().await.expect("same connection"), project,
            &[(asset_id, 1)], &mut problems).await.expect("market lookup");
        assert_eq!(resolved, vec![release_id]);
        assert!(problems.is_empty());
        sqlx::query("DELETE FROM projects WHERE id = $1").bind(project).execute(&pool).await.expect("clean project");
    }

    #[test]
    fn like_patterns_escape_wildcards() {
        assert_eq!(escape_like("100%_a\\b"), "100\\%\\_a\\\\b");
    }
}
