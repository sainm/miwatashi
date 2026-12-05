use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;
use sqlx::{PgConnection, PgPool, Row};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PublishedSkill {
    pub release_id: i64,
    pub name: String,
    pub instruction: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PublishedAgent {
    pub release_id: i64,
    pub name: String,
    pub instruction: String,
    pub model: String,
    pub max_steps: usize,
    pub dependency_ids: Vec<i64>,
}

#[derive(Default)]
pub(crate) struct ResolvedAssets {
    pub skills: Vec<PublishedSkill>,
    pub agent: Option<PublishedAgent>,
    pub mcp: Option<super::readonly_mcp::PublishedMcp>,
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
    Ready(ResolvedAssets),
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
        "SELECT r.id, a.kind, a.name, a.project_id, r.content_json,
                EXISTS (SELECT 1 FROM engine_release_market_assets market WHERE market.release_id = $1
                        AND market.asset_version_id = r.id) AS market_authorized
         FROM (
             SELECT asset_version_id FROM engine_release_assets WHERE release_id = $1
             UNION SELECT asset_version_id FROM engine_release_market_assets WHERE release_id = $1
         ) x JOIN asset_releases r ON r.id = x.asset_version_id JOIN assets a ON a.id = r.asset_id
         ORDER BY r.id LIMIT 33",
    ).bind(release_id).fetch_all(&mut *connection).await?;
    if rows.len() > 32 {
        return Ok(ReleaseAssets::UnsupportedAsset);
    }
    let mut skills = BTreeMap::new();
    let mut resolved = ResolvedAssets::default();
    let mut mcp = BTreeMap::new();
    let mut remaining = 32_000;
    for row in &rows {
        if row.get::<String, _>("project_id") != project_id && !row.get::<bool, _>("market_authorized") {
            return Ok(ReleaseAssets::PluginUnauthorized);
        }
        let id = row.get::<i64, _>("id");
        let name = row.get::<String, _>("name");
        let content = row.get::<Value, _>("content_json");
        match row.get::<String, _>("kind").as_str() {
            "skill" => {
                let Some(instruction) = bounded_instruction(&content, "SKILL.md", &mut remaining) else {
                    return Ok(ReleaseAssets::UnsupportedAsset);
                };
                skills.insert(id, PublishedSkill { release_id: id, name, instruction });
            }
            "mcp" => {
                let Some(asset) = super::readonly_mcp::PublishedMcp::parse(id, &content) else {
                    return Ok(ReleaseAssets::UnsupportedAsset);
                };
                mcp.insert(id, asset);
            }
            "agent" if resolved.agent.is_none() => {
                let owner = row.get::<String, _>("project_id");
                let Some(instruction) = bounded_instruction(&content, "AGENT.md", &mut remaining) else {
                    return Ok(ReleaseAssets::UnsupportedAsset);
                };
                let Some((model, max_steps, expected)) = read_agent_config(&content) else {
                    return Ok(ReleaseAssets::UnsupportedAsset);
                };
                let deps = sqlx::query(
                    "SELECT v.id, v.asset_id, v.release_no, v.content_json, a.kind, a.name, a.project_id
                     FROM asset_release_dependencies d JOIN asset_releases v ON v.id = d.depends_on_release_id
                     JOIN assets a ON a.id = v.asset_id WHERE d.release_id = $1 ORDER BY v.id LIMIT 33",
                ).bind(id).fetch_all(&mut *connection).await?;
                let actual = deps.iter().map(|dep| (dep.get::<i64, _>("asset_id"), i64::from(dep.get::<i32, _>("release_no"))))
                    .collect::<BTreeSet<_>>();
                if actual != expected || deps.len() > 32 {
                    return Ok(ReleaseAssets::UnsupportedAsset);
                }
                let mut dependency_ids = Vec::new();
                for dep in deps {
                    let dependency_id = dep.get::<i64, _>("id");
                    if dep.get::<String, _>("project_id") != owner {
                        return Ok(ReleaseAssets::PluginUnauthorized);
                    }
                    // A market Agent grant covers only the explicitly enabled asset versions.
                    // The package cannot implicitly grant access to the publisher's private Skill.
                    if owner != project_id && !rows.iter().any(|r| r.get::<i64, _>("id") == dependency_id) {
                        return Ok(ReleaseAssets::PluginUnauthorized);
                    }
                    let content = dep.get::<Value, _>("content_json");
                    match dep.get::<String, _>("kind").as_str() {
                        "mcp" => {
                            let Some(asset) = super::readonly_mcp::PublishedMcp::parse(dependency_id, &content) else {
                                return Ok(ReleaseAssets::UnsupportedAsset);
                            };
                            mcp.insert(dependency_id, asset);
                        }
                        "skill" if !rows.iter().any(|r| r.get::<i64, _>("id") == dependency_id) && !skills.contains_key(&dependency_id) => {
                            let Some(instruction) = bounded_instruction(&content, "SKILL.md", &mut remaining) else {
                                return Ok(ReleaseAssets::UnsupportedAsset);
                            };
                            skills.insert(dependency_id, PublishedSkill {
                                release_id: dependency_id, name: dep.get("name"), instruction,
                            });
                        }
                        "skill" => {}
                        _ => return Ok(ReleaseAssets::UnsupportedAsset),
                    }
                    dependency_ids.push(dependency_id);
                }
                resolved.agent = Some(PublishedAgent { release_id: id, name, instruction, model, max_steps, dependency_ids });
            }
            _ => return Ok(ReleaseAssets::UnsupportedAsset),
        }
    }
    if mcp.len() > 1 {
        return Ok(ReleaseAssets::UnsupportedAsset);
    }
    resolved.mcp = mcp.into_values().next();
    resolved.skills = skills.into_values().collect();
    Ok(ReleaseAssets::Ready(resolved))
}

fn read_agent_config(content: &Value) -> Option<(String, usize, BTreeSet<(i64, i64)>)> {
    let agent = content.get("agent")?.as_object()?;
    let model = agent.get("model")?.as_str()?.trim();
    let max_steps = agent.get("maxSteps")?.as_u64().filter(|steps| (1..=100).contains(steps))? as usize;
    if model.is_empty() || model.len() > 160 {
        return None;
    }
    let mut refs = BTreeSet::new();
    match agent.get("refs") {
        None | Some(Value::Null) => {}
        Some(refs_value) => {
            for item in refs_value.as_array()?.iter().take(33) {
                let value = item.get("id")?;
                let id = value.as_i64().or_else(|| value.as_str()?.parse().ok())?;
                let version = item.get("version")?.as_i64()?;
                if id <= 0 || version <= 0 {
                    return None;
                }
                refs.insert((id, version));
            }
            if refs_value.as_array()?.len() > 32 {
                return None;
            }
        }
    }
    Some((model.to_owned(), max_steps, refs))
}

fn bounded_instruction(content: &Value, filename: &str, remaining: &mut usize) -> Option<String> {
    let instruction = content.get("files")?.get(filename)?.as_str()?;
    if instruction.trim().is_empty() || instruction.len() > *remaining {
        return None;
    }
    *remaining -= instruction.len();
    Some(instruction.to_owned())
}
