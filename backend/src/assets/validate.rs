use std::collections::HashSet;

use serde_json::{Map, Value};

pub const ASSET_KINDS: [&str; 3] = ["skill", "mcp", "agent"];

const MAX_NAME_CHARS: usize = 160;
const MAX_TEXT_CHARS: usize = 4000;
const MAX_MODEL_CHARS: usize = 200;
const MAX_PATH_CHARS: usize = 200;
const MAX_FILES: usize = 100;
const MAX_TOOLS: usize = 100;
const MAX_TOOL_NAME_CHARS: usize = 64;
const MAX_REFS: usize = 100;

/// 草案の形式検査結果。`refs` は Agent が参照する (asset_id, release_no)。
pub struct DraftCheck {
    pub problems: Vec<String>,
    pub refs: Vec<(i64, i64)>,
}

pub fn inspect(kind: &str, draft: &Value) -> DraftCheck {
    let mut problems = Vec::new();
    let mut refs = Vec::new();
    let Some(object) = draft.as_object() else {
        problems.push("草案はオブジェクトで指定してください。".to_owned());
        return DraftCheck { problems, refs };
    };
    if !text_present(object.get("name"), MAX_NAME_CHARS) {
        problems.push("名前を入力してください。".to_owned());
    }
    if !text_present(object.get("summary"), MAX_TEXT_CHARS) {
        problems.push("概要を入力してください。".to_owned());
    }
    let files = check_files(object.get("files"), &mut problems);
    match kind {
        "skill" => descriptor_frontmatter(&files, "SKILL.md", &mut problems),
        "mcp" => check_mcp(object, &files, &mut problems),
        "agent" => {
            descriptor_frontmatter(&files, "AGENT.md", &mut problems);
            check_agent(object, &mut problems, &mut refs);
        }
        _ => problems.push("kind は skill、mcp、agent のいずれかで指定してください。".to_owned()),
    }
    DraftCheck { problems, refs }
}

fn text_present(value: Option<&Value>, max: usize) -> bool {
    match value {
        Some(Value::String(text)) => !text.trim().is_empty() && text.chars().count() <= max,
        _ => false,
    }
}

fn bounded_integer(value: Option<&Value>, min: i64, max: i64) -> bool {
    match value {
        Some(Value::Number(number)) => number.as_i64().is_some_and(|parsed| (min..=max).contains(&parsed)),
        _ => false,
    }
}

fn check_files(value: Option<&Value>, problems: &mut Vec<String>) -> Vec<(String, String)> {
    let mut files = Vec::new();
    match value {
        None | Some(Value::Null) => problems.push("files を指定してください。".to_owned()),
        Some(Value::Object(map)) => {
            if map.is_empty() {
                problems.push("ファイルを一つ以上追加してください。".to_owned());
            }
            if map.len() > MAX_FILES {
                problems.push(format!("ファイルは {MAX_FILES} 件以内で指定してください。"));
            }
            for (path, content) in map {
                if !valid_path(path) {
                    problems.push(format!("ファイルパス {path} は .. を含まない相対パスで指定してください。"));
                    continue;
                }
                match content.as_str() {
                    Some(text) if !text.trim().is_empty() => files.push((path.clone(), text.to_owned())),
                    _ => problems.push(format!("ファイル {path} の内容を入力してください。")),
                }
            }
        }
        Some(_) => problems.push("files はオブジェクトで指定してください。".to_owned()),
    }
    files
}

fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.chars().count() <= MAX_PATH_CHARS
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && !path
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
}

fn descriptor_frontmatter(files: &[(String, String)], descriptor: &str, problems: &mut Vec<String>) {
    let Some((_, content)) = files.iter().find(|(path, _)| path == descriptor) else {
        problems.push(format!("{descriptor} を追加してください。"));
        return;
    };
    let Some((name, description)) = frontmatter(content) else {
        problems.push(format!(
            "{descriptor} の先頭に --- で囲んだ name と description を記述してください。"
        ));
        return;
    };
    if !valid_descriptor_name(&name) {
        problems.push(format!(
            "{descriptor} の name は英小文字・数字・ハイフンで指定してください。"
        ));
    }
    if description.trim().is_empty() {
        problems.push(format!("{descriptor} の description を入力してください。"));
    }
}

fn frontmatter(content: &str) -> Option<(String, String)> {
    let trimmed = content.trim_start_matches('\u{feff}');
    let rest = trimmed.strip_prefix("---")?;
    let rest = rest.strip_prefix('\n').or_else(|| rest.strip_prefix("\r\n"))?;
    let end = rest.find("\n---")?;
    let mut name = None;
    let mut description = None;
    for line in rest[..end].lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'').to_owned();
        match key.trim() {
            "name" => name = Some(value),
            "description" => description = Some(value),
            _ => {}
        }
    }
    Some((name?, description?))
}

fn valid_descriptor_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .split('-')
            .all(|segment| !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

fn check_mcp(object: &Map<String, Value>, files: &[(String, String)], problems: &mut Vec<String>) {
    let mode = match object.get("mode") {
        None | Some(Value::Null) => "author",
        Some(Value::String(text)) => text.as_str(),
        Some(_) => {
            problems.push("mode は author または connection で指定してください。".to_owned());
            return;
        }
    };
    match mode {
        "connection" => {
            if !text_present(object.get("endpoint"), MAX_TEXT_CHARS) {
                problems.push("接続先の参照名を入力してください。".to_owned());
            }
        }
        "author" => {
            match object.get("tools") {
                Some(Value::Array(items)) => {
                    if items.is_empty() {
                        problems.push("重複しない Tool を一つ以上定義してください。".to_owned());
                    }
                    if items.len() > MAX_TOOLS {
                        problems.push(format!("Tool は {MAX_TOOLS} 件以内で定義してください。"));
                    }
                    let mut seen = HashSet::new();
                    for item in items {
                        let Some(tool) = item.as_object() else {
                            problems.push("Tool はオブジェクトで指定してください。".to_owned());
                            continue;
                        };
                        let name = tool.get("name").and_then(Value::as_str).unwrap_or_default();
                        if !valid_tool_name(name) {
                            problems.push(
                                "Tool の名前は英字で始まり、英数字・_・.・- で指定してください。".to_owned(),
                            );
                        } else if !seen.insert(name.to_owned()) {
                            problems.push(format!("Tool 名 {name} が重複しています。"));
                        }
                        if !text_present(tool.get("description"), MAX_TEXT_CHARS) {
                            problems.push(format!("Tool {name} の説明を入力してください。"));
                        }
                        if tool.get("readOnly").is_some_and(|value| !value.is_boolean()) {
                            problems.push(format!("Tool {name} の readOnly は真偽値で指定してください。"));
                        }
                        if tool.get("readOnly") == Some(&Value::Bool(true))
                            && crate::runs::readonly_mcp::PublishedMcp::parse(1, &serde_json::json!({"tools": [item]})).is_none()
                        {
                            problems.push(format!("Tool {name} の調査用スキーマは additionalProperties: false のフラットな object とし、項目の type は string／integer／number／boolean に限定してください。"));
                        }
                        for key in ["input", "output"] {
                            if let Err(message) = object_schema(tool.get(key)) {
                                problems.push(format!("Tool {name} の {key} スキーマ: {message}"));
                            }
                        }
                    }
                }
                _ => problems.push("tools は配列で指定してください。".to_owned()),
            }
            if !files.iter().any(|(path, _)| path.starts_with("src/")) {
                problems.push("src/ に実装ファイルを追加してください。".to_owned());
            }
            // 起動の宣言は任意。宣言がある場合だけ形を検査する。
            if let Some(runtime) = object.get("runtime").filter(|value| !value.is_null()) {
                if let Err(message) = check_runtime(runtime, &files) {
                    problems.push(format!("runtime: {message}"));
                }
            }
        }
        _ => problems.push("mode は author または connection で指定してください。".to_owned()),
    }
}

/// 隔離試行の起動宣言。宣言されたときだけ検査する。
fn check_runtime(value: &Value, files: &[(String, String)]) -> Result<(), String> {
    const MAX_RUNTIME_ARGS: usize = 20;
    let Some(object) = value.as_object() else {
        return Err("オブジェクトで指定してください。".to_owned());
    };
    for key in object.keys() {
        if key != "command" && key != "args" {
            return Err(format!("未対応の項目です: {key}"));
        }
    }
    let Some(command) = object.get("command").and_then(Value::as_str) else {
        return Err("command を指定してください。".to_owned());
    };
    if !super::trial::ALLOWED_COMMANDS.contains(&command) {
        return Err(format!(
            "command は {} のいずれかで指定してください。",
            super::trial::ALLOWED_COMMANDS.join("、")
        ));
    }
    let Some(args) = object.get("args").and_then(Value::as_array) else {
        return Err("args を配列で指定してください。".to_owned());
    };
    if args.is_empty() || args.len() > MAX_RUNTIME_ARGS {
        return Err(format!("args は 1～{MAX_RUNTIME_ARGS} 件で指定してください。"));
    }
    for (index, argument) in args.iter().enumerate() {
        let Some(text) = argument.as_str() else {
            return Err("args は文字列の配列で指定してください。".to_owned());
        };
        if !super::trial::safe_argument(text) {
            return Err("args は絶対パスや .. を含まない 200 文字以内の文字列で指定してください。".to_owned());
        }
        if index == 0 && !files.iter().any(|(path, _)| path == text) {
            return Err(format!("args の先頭には files にある起動ファイルを指定してください（{text}）。"));
        }
    }
    Ok(())
}

fn valid_tool_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    name.chars().count() <= MAX_TOOL_NAME_CHARS
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '.' || character == '-')
}

fn object_schema(value: Option<&Value>) -> Result<(), String> {
    let Some(Value::String(source)) = value else {
        return Err("JSON 文字列で指定してください。".to_owned());
    };
    let parsed: Value = serde_json::from_str(source).map_err(|_| "JSON として解析できません。".to_owned())?;
    let Some(object) = parsed.as_object() else {
        return Err("type が object の JSON Schema を指定してください。".to_owned());
    };
    if object.get("type").and_then(Value::as_str) != Some("object") {
        return Err("type が object の JSON Schema を指定してください。".to_owned());
    }
    let Some(properties) = object.get("properties").and_then(Value::as_object) else {
        return Err("properties を指定してください。".to_owned());
    };
    if let Some(required) = object.get("required") {
        let Some(items) = required.as_array() else {
            return Err("required は配列で指定してください。".to_owned());
        };
        for item in items {
            match item.as_str() {
                Some(key) if properties.contains_key(key) => {}
                _ => return Err("required は properties に存在する項目を指定してください。".to_owned()),
            }
        }
    }
    Ok(())
}

fn check_agent(object: &Map<String, Value>, problems: &mut Vec<String>, refs: &mut Vec<(i64, i64)>) {
    let Some(agent) = object.get("agent").and_then(Value::as_object) else {
        problems.push("agent の設定を指定してください。".to_owned());
        return;
    };
    if !text_present(agent.get("model"), MAX_MODEL_CHARS) {
        problems.push("モデル名を入力してください。".to_owned());
    }
    if !bounded_integer(agent.get("maxSteps"), 1, 100) {
        problems.push("最大ステップ数は 1〜100 を指定してください。".to_owned());
    }
    match agent.get("refs") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_REFS {
                problems.push(format!("参照する資産版は {MAX_REFS} 件以内で指定してください。"));
            }
            for item in items {
                match parse_ref(item) {
                    Some(reference) => refs.push(reference),
                    None => problems.push("参照する資産版の形式が不正です。".to_owned()),
                }
            }
        }
        Some(_) => problems.push("参照する資産版の形式が不正です。".to_owned()),
    }
}

fn parse_ref(item: &Value) -> Option<(i64, i64)> {
    let object = item.as_object()?;
    let id = match object.get("id")? {
        Value::Number(number) => number.as_i64()?,
        Value::String(text) => text.parse::<i64>().ok()?,
        _ => return None,
    };
    let version = object.get("version")?.as_i64()?;
    if id < 1 || version < 1 {
        return None;
    }
    Some((id, version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn skill_draft() -> Value {
        json!({
            "name": "受付スキル",
            "summary": "受付番号の根拠を整理する。",
            "files": {
                "SKILL.md": "---\nname: acceptance-skill\ndescription: 調査根拠を整理する。\n---\n\n# 調査スキル\n",
                "references/観点.md": "# 確認観点\n"
            }
        })
    }

    fn mcp_draft() -> Value {
        json!({
            "name": "資料参照 MCP",
            "summary": "資料版を参照する。",
            "mode": "author",
            "tools": [{
                "name": "lookup_source",
                "description": "資料の該当行を返す。",
                "input": "{\"type\":\"object\",\"properties\":{\"query\":{\"type\":\"string\"}},\"required\":[\"query\"]}",
                "output": "{\"type\":\"object\",\"properties\":{\"matches\":{\"type\":\"array\"}}}"
            }],
            "files": { "src/server.ts": "export const server = {};\n" }
        })
    }

    fn agent_draft() -> Value {
        json!({
            "name": "調査エージェント",
            "summary": "資料を調べて所見を出す。",
            "agent": { "model": "fixture-v1", "maxSteps": 12, "refs": [{ "id": 4, "version": 1 }] },
            "files": {
                "AGENT.md": "---\nname: investigation-agent\ndescription: 調査を行う。\n---\n\n# 調査エージェント\n"
            }
        })
    }

    #[test]
    fn complete_drafts_have_no_problems() {
        assert!(inspect("skill", &skill_draft()).problems.is_empty());
        assert!(inspect("mcp", &mcp_draft()).problems.is_empty());
        let agent = inspect("agent", &agent_draft());
        assert!(agent.problems.is_empty());
        assert_eq!(agent.refs, vec![(4, 1)]);
    }

    #[test]
    fn incomplete_draft_reports_every_problem() {
        let check = inspect("skill", &json!({ "files": { "../escape.md": "x" } }));
        assert_eq!(check.problems.len(), 4);
        assert!(inspect("skill", &json!([])).problems.len() == 1);
    }

    #[test]
    fn descriptor_requires_frontmatter() {
        let mut draft = skill_draft();
        draft["files"]["SKILL.md"] = json!("# 見出しだけ\n");
        assert!(inspect("skill", &draft).problems.iter().any(|problem| problem.contains("name と description")));
        let mut named = skill_draft();
        named["files"]["SKILL.md"] = json!("---\nname: Acceptance_Skill\ndescription: 説明\n---\n");
        assert!(inspect("skill", &named).problems.iter().any(|problem| problem.contains("英小文字")));
    }

    #[test]
    fn mcp_tools_are_checked() {
        let mut draft = mcp_draft();
        draft["tools"][0]["name"] = json!("1invalid");
        draft["tools"][0]["input"] = json!("{\"type\":\"array\"}");
        let mut duplicated = mcp_draft();
        duplicated["tools"] = json!([
            { "name": "lookup_source", "description": "a", "input": "{\"type\":\"object\",\"properties\":{}}", "output": "{\"type\":\"object\",\"properties\":{}}" },
            { "name": "lookup_source", "description": "b", "input": "{\"type\":\"object\",\"properties\":{}}", "output": "{\"type\":\"object\",\"properties\":{}}" }
        ]);
        let problems = inspect("mcp", &draft).problems;
        assert!(problems.iter().any(|problem| problem.contains("Tool の名前")));
        assert!(problems.iter().any(|problem| problem.contains("input スキーマ")));
        assert!(inspect("mcp", &duplicated).problems.iter().any(|problem| problem.contains("重複")));
        let mut missing_source = mcp_draft();
        missing_source["files"] = json!({ "README.md": "説明\n" });
        assert!(inspect("mcp", &missing_source).problems.iter().any(|problem| problem.contains("src/")));
    }

    #[test]
    fn connection_mode_requires_endpoint() {
        let mut draft = mcp_draft();
        draft["mode"] = json!("connection");
        draft["files"] = json!({ "README.md": "説明\n" });
        let problems = inspect("mcp", &draft).problems;
        assert_eq!(problems, vec!["接続先の参照名を入力してください。".to_owned()]);
    }

    #[test]
    fn agent_requires_model_steps_and_valid_refs() {
        let mut draft = agent_draft();
        draft["agent"] = json!({ "model": "", "maxSteps": 0, "refs": [{ "id": "x" }] });
        let check = inspect("agent", &draft);
        assert!(check.problems.iter().any(|problem| problem.contains("モデル名")));
        assert!(check.problems.iter().any(|problem| problem.contains("最大ステップ数")));
        assert!(check.problems.iter().any(|problem| problem.contains("形式が不正")));
        assert!(check.refs.is_empty());
    }

    #[test]
    fn runtime_declaration_is_checked_when_present() {
        let mut draft = mcp_draft();
        // 宣言なしは従来どおり通る。
        assert!(inspect("mcp", &draft).problems.is_empty());

        draft["runtime"] = json!({ "command": "python3", "args": ["src/server.ts", "--stdio"] });
        assert!(inspect("mcp", &draft).problems.is_empty());

        draft["runtime"] = json!({ "command": "sh", "args": ["src/server.ts"] });
        assert!(inspect("mcp", &draft).problems.iter().any(|problem| problem.contains("command は")));

        draft["runtime"] = json!({ "command": "node", "args": ["../escape.js"] });
        assert!(inspect("mcp", &draft).problems.iter().any(|problem| problem.contains("絶対パス")));

        draft["runtime"] = json!({ "command": "node", "args": ["src/missing.js"] });
        assert!(inspect("mcp", &draft).problems.iter().any(|problem| problem.contains("起動ファイル")));

        draft["runtime"] = json!({ "command": "node", "args": ["src/server.ts"], "env": {} });
        assert!(inspect("mcp", &draft).problems.iter().any(|problem| problem.contains("未対応の項目")));
    }

    #[test]
    fn unknown_kind_is_rejected() {
        assert!(inspect("plugin", &skill_draft()).problems.iter().any(|problem| problem.contains("kind は")));
    }
}
