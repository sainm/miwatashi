use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::knowledge::search::{call_configured, structured_content};

#[derive(Debug)]
pub(crate) struct PublishedMcp {
    pub release_id: i64,
    tools: Vec<Tool>,
}

#[derive(Debug)]
struct Tool {
    name: String,
    input: FlatSchema,
    output: FlatSchema,
}

#[derive(Debug)]
struct FlatSchema {
    fields: BTreeMap<String, (String, bool)>,
}

impl FlatSchema {
    // A deliberately small closed subset: a flat object with scalar values only.
    // Reject unknown validation keywords rather than pretending to enforce them.
    fn parse(json_text: &str) -> Option<Self> {
        let schema: Value = serde_json::from_str(json_text).ok()?;
        let object = schema.as_object()?;
        if object.keys().any(|k| !matches!(k.as_str(), "type" | "properties" | "required" | "additionalProperties"))
            || object.get("type")?.as_str()? != "object" || object.get("additionalProperties") != Some(&Value::Bool(false))
        { return None; }
        let props = object.get("properties")?.as_object()?;
        if props.len() > 12 { return None; }
        let required = match object.get("required") { Some(items) => items.as_array()?.clone(), None => Vec::new() };
        if required.iter().any(|k| k.as_str().is_none_or(|k| !props.contains_key(k))) { return None; }
        let mut fields = BTreeMap::new();
        for (key, property) in props {
            let kind = property.get("type")?.as_str()?;
            if key.is_empty() || key.len() > 64 || property.as_object()?.len() != 1
                || !matches!(kind, "string" | "boolean" | "integer" | "number")
            { return None; }
            fields.insert(key.clone(), (kind.to_owned(), required.iter().any(|entry| entry.as_str() == Some(key))));
        }
        Some(Self { fields })
    }

    fn accepts(&self, value: &Value) -> bool {
        value.as_object().is_some_and(|values| {
            self.fields.iter().all(|(key, (_, required))| !required || values.contains_key(key))
                && values.iter().all(|(key, value)| self.fields.get(key).is_some_and(|(kind, _)| match kind.as_str() {
                    "string" => value.as_str().is_some_and(|s| s.len() <= 4_000),
                    "boolean" => value.is_boolean(),
                    "integer" => value.is_i64() || value.is_u64(),
                    "number" => value.is_number(),
                    _ => false,
                }))
        })
    }
}

impl PublishedMcp {
    pub(crate) fn parse(release_id: i64, content: &Value) -> Option<Self> {
        let candidates = content.get("tools")?.as_array()?;
        if candidates.is_empty() || candidates.len() > 32 { return None; }
        let mut tools = Vec::new();
        for candidate in candidates {
            if candidate.get("readOnly") != Some(&Value::Bool(true)) { continue; }
            let name = candidate.get("name")?.as_str()?;
            if name.is_empty() || name.len() > 64 || !name.chars().next()?.is_ascii_alphabetic()
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
                || tools.iter().any(|tool: &Tool| tool.name == name)
            { return None; }
            tools.push(Tool {
                name: name.to_owned(),
                input: FlatSchema::parse(candidate.get("input")?.as_str()?)?,
                output: FlatSchema::parse(candidate.get("output")?.as_str()?)?,
            });
        }
        if tools.is_empty() { return None; }
        Some(Self { release_id, tools })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Binding {
    project_id: String,
    asset_release_id: i64,
    tool: String,
    command: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    read_only: bool,
    #[serde(default)]
    send_objective: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Hint {
    pub asset_release_id: i64,
    pub tool: String,
    structured_output: Value,
}

impl Binding {
    pub(crate) fn configured(project: &str, release: &PublishedMcp) -> Result<Self, &'static str> {
        let config = std::env::var("MIWATASHI_RUN_MCP_BINDINGS").map_err(|_| "engine_mcp_unconfigured")?;
        Self::resolve(&config, project, release)
    }

    fn resolve(config: &str, project: &str, release: &PublishedMcp) -> Result<Self, &'static str> {
        const UNCONFIGURED: &str = "engine_mcp_unconfigured";
        if config.len() > 32 * 1024 { return Err(UNCONFIGURED); }
        let bindings: Vec<Self> = serde_json::from_str(config).map_err(|_| UNCONFIGURED)?;
        let mut matching = bindings.into_iter().filter(|row| row.project_id == project && row.asset_release_id == release.release_id);
        let binding = matching.next().ok_or(UNCONFIGURED)?;
        if matching.next().is_some() || !binding.read_only || !binding.command.is_absolute() || binding.args.len() > 16
            || !release.tools.iter().any(|tool| tool.name == binding.tool)
        { return Err(UNCONFIGURED); }
        Ok(binding)
    }

    pub(crate) async fn read(&self, release: &PublishedMcp, objective: &str) -> Result<Hint, &'static str> {
        let tool = release.tools.iter().find(|tool| tool.name == self.tool).ok_or("engine_mcp_unconfigured")?;
        let input = if self.send_objective { json!({ "objective": objective }) } else { json!({}) };
        if !tool.input.accepts(&input) { return Err("engine_mcp_invalid_data"); }
        let response = call_configured(&self.command, &self.args, &self.tool, input).await
            .map_err(|error| if error.code() == "mcp_invalid_response" { "engine_mcp_invalid_data" } else { "engine_mcp_unavailable" })?;
        let output = structured_content(response)
            .map_err(|error| if error.code() == "mcp_invalid_response" { "engine_mcp_invalid_data" } else { "engine_mcp_unavailable" })?;
        if !tool.output.accepts(&output) || serde_json::to_vec(&output).map_or(true, |bytes| bytes.len() > 8_000) {
            return Err("engine_mcp_invalid_data");
        }
        Ok(Hint { asset_release_id: self.asset_release_id, tool: self.tool.clone(), structured_output: output })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> PublishedMcp {
        PublishedMcp::parse(77101, &json!({ "tools": [{
            "name": "check_metadata", "readOnly": true,
            "input": json!({"type":"object","additionalProperties":false,"required":["objective"],
                "properties":{"objective":{"type":"string"}}}).to_string(),
            "output": json!({"type":"object","additionalProperties":false,"required":["hint"],
                "properties":{"hint":{"type":"string"}}}).to_string(),
        }]})).unwrap()
    }

    #[tokio::test]
    async fn bounded_operator_binding_and_strict_result() {
        let release = release();
        let command = format!("{}/tests/fixtures/run-readonly-mcp.py", env!("CARGO_MANIFEST_DIR"));
        let row = json!({
            "projectId":"cis","assetReleaseId":77101,"tool":"check_metadata",
            "command":command,"readOnly":true,"sendObjective":true,
        });
        let config = json!([row]).to_string();
        assert!(Binding::resolve(&config, "other", &release).is_err());
        assert!(Binding::resolve(&json!([row, row]).to_string(), "cis", &release).is_err());
        for (key, value) in [("readOnly", json!(false)), ("assetReleaseId", json!(77102)), ("tool", json!("unknown"))] {
            let mut invalid = row.clone();
            invalid[key] = value;
            assert!(Binding::resolve(&json!([invalid]).to_string(), "cis", &release).is_err());
        }
        let binding = Binding::resolve(&config, "cis", &release).unwrap();
        let hint = binding.read(&release, "miwatashi-mcp-synthetic").await.unwrap();
        assert_eq!(hint.structured_output, json!({"hint":"SYNTHETIC_METADATA_HINT"}));
        assert_eq!(binding.read(&release, "miwatashi-mcp-invalid").await.err(), Some("engine_mcp_invalid_data"));
        let mut denied = row;
        denied["sendObjective"] = json!(false);
        let binding = Binding::resolve(&json!([denied]).to_string(), "cis", &release).unwrap();
        assert_eq!(binding.read(&release, "miwatashi-mcp-synthetic").await.err(), Some("engine_mcp_invalid_data"));
    }

    #[test]
    fn schema_is_closed_and_nested_shapes_are_refused() {
        let schema = FlatSchema::parse(r#"{"type":"object","properties":{"k":{"type":"integer"}},"required":["k"],"additionalProperties":false}"#).unwrap();
        assert!(schema.accepts(&json!({"k":1})));
        for value in [json!({}), json!({"k":"1"}), json!({"k":1,"extra":1}), json!({"k":1.5})] {
            assert!(!schema.accepts(&value));
        }
        assert!(FlatSchema::parse(r#"{"type":"object","properties":{"k":{"type":"array"}},"additionalProperties":false}"#).is_none());
        assert!(FlatSchema::parse(r#"{"type":"object","properties":{}}"#).is_none());
    }
}
