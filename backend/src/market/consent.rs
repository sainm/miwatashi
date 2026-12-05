use serde_json::Value;

/// 配布版が要求する能力のうち、同意に含まれていないものを返す。
///
/// 要求能力は承認時に `market_releases.content_json` の `draft.permissions` へ固定される。同意の
/// `permissions` がそれを満たさない場合は許可を与えない。
pub fn missing_permissions(required: &Value, consent: &Value) -> Vec<String> {
    let Some(required_items) = required.as_array() else {
        return Vec::new();
    };
    let granted: Vec<&str> = consent
        .get("permissions")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    required_items
        .iter()
        .filter_map(Value::as_str)
        .filter(|item| !granted.contains(item))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn consent_covering_every_requirement_is_accepted() {
        let required = json!(["ナレッジの読み取り", "確定済み調査の読み取り"]);
        let consent = json!({ "permissions": ["ナレッジの読み取り", "確定済み調査の読み取り"], "note": "確認済み" });
        assert!(missing_permissions(&required, &consent).is_empty());
    }

    #[test]
    fn missing_capabilities_are_reported() {
        let required = json!(["ナレッジの読み取り", "確定済み調査の読み取り"]);
        let partial = json!({ "permissions": ["ナレッジの読み取り"] });
        assert_eq!(missing_permissions(&required, &partial), vec!["確定済み調査の読み取り"]);
        let none = json!({ "note": "確認済み" });
        assert_eq!(missing_permissions(&required, &none).len(), 2);
        let wrong_type = json!({ "permissions": "すべて" });
        assert_eq!(missing_permissions(&required, &wrong_type).len(), 2);
    }

    #[test]
    fn releases_without_requirements_need_no_permissions() {
        assert!(missing_permissions(&json!([]), &json!({})).is_empty());
        assert!(missing_permissions(&Value::Null, &json!({})).is_empty());
    }
}
