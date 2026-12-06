use serde_json::Value;

const MAX_TEXT_CHARS: usize = 4000;
const MAX_VIEWPOINT_CHARS: usize = 400;
const MAX_VIEWPOINTS: usize = 100;
const MAX_REFS: usize = 100;

pub struct DraftCheck {
    pub problems: Vec<String>,
    pub refs: Vec<(i64, i32)>,
    pub market_refs: Vec<(i64, i64)>,
}

pub fn inspect(draft: &Value) -> DraftCheck {
    let mut problems = Vec::new();
    let mut refs = Vec::new();
    let mut market_refs = Vec::new();
    if !draft.is_object() {
        problems.push("草案はオブジェクトで指定してください。".to_owned());
        return DraftCheck { problems, refs, market_refs };
    }
    if !text_present(draft.get("objective")) {
        problems.push("調査目的を入力してください。".to_owned());
    }
    if !text_present(draft.get("layers")) || !text_present(draft.get("relations")) {
        problems.push("レイヤーと関係種別を入力してください。".to_owned());
    }
    if !bounded_integer(draft.get("steps")) || !bounded_integer(draft.get("depth")) {
        problems.push("調査上限と探索深度は 1〜100 を指定してください。".to_owned());
    }
    if !viewpoints_present(draft.get("viewpoints")) {
        problems.push("調査観点を一つ以上追加してください。".to_owned());
    }
    if !text_present(draft.get("evidence")) || !text_present(draft.get("completion")) {
        problems.push("根拠ルールと完了条件を入力してください。".to_owned());
    }
    if draft.get("localSearch").is_some_and(|value| !value.is_boolean()) {
        problems.push("ローカル資料検索の有効化は true または false で指定してください。".to_owned());
    }
    if draft.get("localSearchStrategy").is_some_and(|value| {
        !matches!(value.as_str(), Some("keyword" | "identifier_context"))
    }) {
        problems.push("ローカル資料検索方式が不正です。".to_owned());
    }
    if let Some(budget) = draft.get("budget") {
        if !budget.is_object() {
            problems.push("予算はオブジェクトで指定してください。".to_owned());
        } else {
            for (key, maximum) in [
                ("timeoutSeconds", crate::runtime::budget::MAX_TIMEOUT_SECONDS),
                ("maxModelTurns", crate::runtime::budget::MAX_MODEL_TURNS),
            ] {
                if budget.get(key).is_some_and(|value| !value.as_u64().is_some_and(|num| (1..=maximum).contains(&num))) {
                    problems.push(format!("予算 {key} は 1～{maximum} の整数を指定してください。"));
                }
            }
        }
    }
    match draft.get("refs") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_REFS {
                problems.push("参照する資産版は 100 件以内で指定してください。".to_owned());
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
    if let Some(value) = draft.get("marketRefs") {
        if let Some(items) = value.as_array().filter(|items| items.len() + refs.len() <= MAX_REFS) {
            for item in items {
                let grant = item.get("grantId").and_then(Value::as_i64).filter(|id| *id > 0);
                let asset = item.get("assetVersionId").and_then(Value::as_i64).filter(|id| *id > 0);
                if let (Some(grant), Some(asset)) = (grant, asset) {
                    market_refs.push((grant, asset));
                } else {
                    problems.push("市場の許可と資産版の指定が不正です。".to_owned());
                }
            }
        } else {
            problems.push("市場の参照は資産版と合わせて 100 件以内で指定してください。".to_owned());
        }
    }
    DraftCheck { problems, refs, market_refs }
}

fn text_present(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(text)) => !text.trim().is_empty() && text.chars().count() <= MAX_TEXT_CHARS,
        _ => false,
    }
}

fn bounded_integer(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Number(number)) => number.as_i64().is_some_and(|parsed| (1..=100).contains(&parsed)),
        _ => false,
    }
}

fn viewpoints_present(value: Option<&Value>) -> bool {
    let Some(Value::Array(items)) = value else {
        return false;
    };
    !items.is_empty()
        && items.len() <= MAX_VIEWPOINTS
        && items.iter().all(|item| match item {
            Value::String(text) => !text.trim().is_empty() && text.chars().count() <= MAX_VIEWPOINT_CHARS,
            _ => false,
        })
}

fn parse_ref(item: &Value) -> Option<(i64, i32)> {
    let object = item.as_object()?;
    let id = match object.get("id")? {
        Value::Number(number) => number.as_i64()?,
        Value::String(text) => text.parse::<i64>().ok()?,
        _ => return None,
    };
    let version = i32::try_from(object.get("version")?.as_i64()?).ok()?;
    if id < 1 || version < 1 {
        return None;
    }
    Some((id, version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn complete_draft() -> Value {
        json!({
            "objective": "受付番号の任意化による影響",
            "layers": "画面、API、DB",
            "relations": "depends_on",
            "dynamic": true,
            "replan": false,
            "steps": 12,
            "depth": 3,
            "viewpoints": ["入力工程", "後続工程"],
            "evidence": "原文の引用を必須にする。",
            "completion": "全ての観点が判定済みになること。",
            "refs": [{ "id": 4, "version": 1 }]
        })
    }

    #[test]
    fn complete_draft_has_no_problems() {
        let check = inspect(&complete_draft());
        assert!(check.problems.is_empty());
        assert_eq!(check.refs, vec![(4, 1)]);
    }

    #[test]
    fn incomplete_draft_reports_every_problem() {
        let check = inspect(&json!({ "steps": 0, "viewpoints": [], "refs": [{ "id": "x" }] }));
        assert_eq!(check.problems.len(), 6);
        assert!(check.refs.is_empty());
        assert!(inspect(&json!([])).problems.len() == 1);
    }

    #[test]
    fn asset_release_numbers_must_fit_the_database_column() {
        let mut draft = complete_draft();
        draft["refs"] = json!([{ "id": 7, "version": i32::MAX }]);
        assert_eq!(inspect(&draft).refs, vec![(7, i32::MAX)]);
        draft["refs"] = json!([{ "id": 7, "version": i64::from(i32::MAX) + 1 }]);
        let check = inspect(&draft);
        assert!(check.refs.is_empty());
        assert_eq!(check.problems.len(), 1);
    }

    #[test]
    fn string_asset_ids_are_accepted() {
        let mut draft = complete_draft();
        draft["refs"] = json!([{ "id": "7", "version": 2 }]);
        let check = inspect(&draft);
        assert!(check.problems.is_empty());
        assert_eq!(check.refs, vec![(7, 2)]);
    }
}
