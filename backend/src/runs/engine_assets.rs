use serde::Serialize;
use sqlx::{PgConnection, PgPool, Row};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PublishedSkill {
    pub release_id: i64,
    pub name: String,
    pub instruction: String,
}

pub(crate) async fn permits_market_assets(
    connection: &mut PgConnection,
    project_id: &str,
    release_id: i64,
    lock_grants: bool,
) -> Result<bool, sqlx::Error> {
    // At admission, hold shared locks until the queued execution commits.
    let query = "SELECT g.state, g.project_id, g.market_release_id = x.market_release_id AS same_release,
                       EXISTS (SELECT 1 FROM market_release_assets a WHERE a.market_release_id = x.market_release_id
                               AND a.asset_version_id = x.asset_version_id) AS same_asset
                 FROM engine_release_market_assets x JOIN plugin_grants g ON g.id = x.grant_id
                 WHERE x.release_id = $1 ORDER BY g.id";
    let sql = if lock_grants { format!("{query} FOR SHARE OF g") } else { query.to_owned() };
    let rows = sqlx::query(&sql).bind(release_id).fetch_all(connection).await?;
    Ok(rows.into_iter().all(|row| row.get::<String, _>("state") == "enabled"
        && row.get::<String, _>("project_id") == project_id && row.get::<bool, _>("same_release") && row.get::<bool, _>("same_asset")))
}

pub(crate) enum ReleaseAssets {
    Ready(Vec<PublishedSkill>),
    PluginUnauthorized,
    UnsupportedAsset,
}

pub(crate) async fn load(
    pool: &PgPool,
    project_id: &str,
    release_id: i64,
) -> Result<ReleaseAssets, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    if !permits_market_assets(&mut connection, project_id, release_id, false).await? {
        return Ok(ReleaseAssets::PluginUnauthorized);
    }
    let rows = sqlx::query(
        "SELECT r.id, a.kind, a.name, r.content_json #>> '{files,SKILL.md}' AS instruction
         FROM (
             SELECT asset_version_id FROM engine_release_assets WHERE release_id = $1
             UNION SELECT asset_version_id FROM engine_release_market_assets WHERE release_id = $1
         ) x JOIN asset_releases r ON r.id = x.asset_version_id JOIN assets a ON a.id = r.asset_id
         ORDER BY r.id",
    ).bind(release_id).fetch_all(&mut *connection).await?;
    let mut skills = Vec::new();
    let mut remaining = 32000;
    for row in rows {
        if row.get::<String, _>("kind") != "skill" {
            return Ok(ReleaseAssets::UnsupportedAsset);
        }
        let Some(instruction): Option<String> = row.get("instruction") else {
            return Ok(ReleaseAssets::UnsupportedAsset);
        };
        if instruction.trim().is_empty() || instruction.len() > remaining {
            return Ok(ReleaseAssets::UnsupportedAsset);
        }
        remaining -= instruction.len();
        skills.push(PublishedSkill { release_id: row.get("id"), name: row.get("name"), instruction });
    }
    Ok(ReleaseAssets::Ready(skills))
}
