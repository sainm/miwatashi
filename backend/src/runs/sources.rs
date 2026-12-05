pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
pub const MAX_LINE_CHARS: usize = 4000;
pub const MAX_SEARCH_HITS: usize = 40;

const ALLOWED_EXTENSIONS: [&str; 7] = ["txt", "md", "diff", "patch", "csv", "java", "sql"];

pub fn validate(name: &str, content: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("資料名を指定してください。");
    }
    let extension = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
        return Err("取り込める資料は txt、md、diff、patch、csv、java、sql です。");
    }
    if content.len() > MAX_SOURCE_BYTES {
        return Err("資料は 256 KiB 以下にしてください。");
    }
    if content.lines().any(|line| line.chars().count() > MAX_LINE_CHARS) {
        return Err("1 行は 4,000 文字以下にしてください。");
    }
    Ok(())
}

pub fn line_text(content: &str, line: i64) -> Option<String> {
    if line < 1 {
        return None;
    }
    content.lines().nth((line - 1) as usize).map(str::to_owned)
}

pub fn search(content: &str, query: &str) -> (Vec<(i64, String)>, bool) {
    let needle = query.to_lowercase();
    let mut hits = Vec::new();
    let mut truncated = false;
    for (index, line) in content.lines().enumerate() {
        if !line.to_lowercase().contains(&needle) {
            continue;
        }
        if hits.len() == MAX_SEARCH_HITS {
            truncated = true;
            break;
        }
        hits.push(((index + 1) as i64, line.to_owned()));
    }
    (hits, truncated)
}
