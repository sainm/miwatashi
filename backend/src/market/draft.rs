use serde_json::Value;

pub const MAX_ASSETS: usize = 100;
pub const MAX_PERMISSIONS: usize = 100;
const MAX_SUMMARY_CHARS: usize = 2000;
const MAX_PERMISSION_CHARS: usize = 200;

/// 申請できる草案かどうかの検査結果。`assets` は (assetId, releaseNo) の重複を除いた一覧。
pub struct SubmissionCheck {
    pub problems: Vec<String>,
    pub assets: Vec<(i64, i32)>,
}

/// 市場パッケージの草案を検査する。草案は自由形式だが、申請には説明・要求能力の形式・収録版が必要。
pub fn inspect(draft: &Value) -> SubmissionCheck {
    let mut problems = Vec::new();
    let mut assets = Vec::new();
    let Some(object) = draft.as_object() else {
        problems.push("草案はオブジェクトで指定してください。".to_owned());
        return SubmissionCheck { problems, assets };
    };
    match object.get("summary").and_then(Value::as_str) {
        Some(summary) if summary.trim().is_empty() => problems.push("summary を指定してください。".to_owned()),
        Some(summary) if summary.chars().count() > MAX_SUMMARY_CHARS => {
            problems.push(format!("summary は {MAX_SUMMARY_CHARS} 文字以内で指定してください。"));
        }
        Some(_) => {}
        None => problems.push("summary を指定してください。".to_owned()),
    }
    if let Some(permissions) = object.get("permissions") {
        match permissions.as_array() {
            Some(items) if items.len() > MAX_PERMISSIONS => {
                problems.push(format!("permissions は {MAX_PERMISSIONS} 件以内で指定してください。"));
            }
            Some(items) => {
                let valid = items.iter().all(|item| {
                    item.as_str()
                        .is_some_and(|text| !text.trim().is_empty() && text.chars().count() <= MAX_PERMISSION_CHARS)
                });
                if !valid {
                    problems.push(format!(
                        "permissions の各項目は 1～{MAX_PERMISSION_CHARS} 文字の文字列で指定してください。"
                    ));
                }
            }
            None => problems.push("permissions は配列で指定してください。".to_owned()),
        }
    }
    match object.get("assets") {
        Some(Value::Array(items)) if items.is_empty() => {
            problems.push("収録する公開版を 1 件以上指定してください。".to_owned());
        }
        Some(Value::Array(items)) if items.len() > MAX_ASSETS => {
            problems.push(format!("収録する公開版は {MAX_ASSETS} 件以内で指定してください。"));
        }
        Some(Value::Array(items)) => {
            for item in items {
                let asset_id = item.get("assetId").and_then(Value::as_i64);
                let release_no = item.get("releaseNo").and_then(Value::as_i64);
                match (asset_id, release_no) {
                    (Some(asset_id), Some(release_no))
                        if asset_id > 0 && release_no > 0 && release_no <= i64::from(i32::MAX) =>
                    {
                        let entry = (asset_id, release_no as i32);
                        if !assets.contains(&entry) {
                            assets.push(entry);
                        }
                    }
                    _ => {
                        problems.push(
                            "assets の各項目は assetId と releaseNo を正の整数で指定してください。".to_owned(),
                        );
                        break;
                    }
                }
            }
        }
        Some(_) => problems.push("assets は配列で指定してください。".to_owned()),
        None => problems.push("収録する公開版を 1 件以上指定してください。".to_owned()),
    }
    SubmissionCheck { problems, assets }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn draft() -> Value {
        json!({
            "summary": "受付番号の任意化を調べるプラグイン",
            "permissions": ["ナレッジの読み取り"],
            "assets": [{ "assetId": 12, "releaseNo": 1 }]
        })
    }

    #[test]
    fn accepts_a_complete_draft() {
        let check = inspect(&draft());
        assert!(check.problems.is_empty(), "{:?}", check.problems);
        assert_eq!(check.assets, vec![(12, 1)]);
    }

    #[test]
    fn requires_summary_and_assets() {
        let mut missing_summary = draft();
        missing_summary.as_object_mut().expect("object").remove("summary");
        assert!(!inspect(&missing_summary).problems.is_empty());

        let mut blank_summary = draft();
        blank_summary["summary"] = json!("  ");
        assert!(!inspect(&blank_summary).problems.is_empty());

        let mut no_assets = draft();
        no_assets["assets"] = json!([]);
        assert!(!inspect(&no_assets).problems.is_empty());

        let mut wrong_type = draft();
        wrong_type["assets"] = json!("all");
        assert!(!inspect(&wrong_type).problems.is_empty());

        assert!(!inspect(&json!([])).problems.is_empty());
    }

    #[test]
    fn permissions_are_optional_but_must_be_strings() {
        let mut without = draft();
        without.as_object_mut().expect("object").remove("permissions");
        assert!(inspect(&without).problems.is_empty());

        let mut invalid = draft();
        invalid["permissions"] = json!([1]);
        assert!(!inspect(&invalid).problems.is_empty());

        let mut blank = draft();
        blank["permissions"] = json!([" "]);
        assert!(!inspect(&blank).problems.is_empty());
    }

    #[test]
    fn asset_references_must_be_positive_and_are_deduplicated() {
        let mut duplicated = draft();
        duplicated["assets"] = json!([{ "assetId": 12, "releaseNo": 1 }, { "assetId": 12, "releaseNo": 1 }]);
        assert_eq!(inspect(&duplicated).assets, vec![(12, 1)]);

        let mut zero = draft();
        zero["assets"] = json!([{ "assetId": 0, "releaseNo": 1 }]);
        assert!(!inspect(&zero).problems.is_empty());

        let mut missing = draft();
        missing["assets"] = json!([{ "assetId": 12 }]);
        assert!(!inspect(&missing).problems.is_empty());
    }
}
