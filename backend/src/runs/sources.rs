pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
pub const MAX_LINE_CHARS: usize = 4000;
pub const MAX_SEARCH_HITS: usize = 40;

const ALLOWED_EXTENSIONS: &[&str] = &["txt", "md", "diff", "patch", "csv", "java", "jsp", "jspx", "sql"];

pub fn validate(name: &str, content: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("資料名を指定してください。");
    }
    let extension = name.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
        return Err("取り込める資料は txt、md、diff、patch、csv、java、jsp、jspx、sql です。");
    }
    if content.contains('\0') {
        return Err("資料は NUL 文字を含まない UTF-8 テキストにしてください。");
    }
    if content.len() > MAX_SOURCE_BYTES {
        return Err("資料は 256 KiB 以下にしてください。");
    }
    if content.lines().any(|line| line.chars().count() > MAX_LINE_CHARS) {
        return Err("1 行は 4,000 文字以下にしてください。");
    }
    Ok(())
}

pub fn validate_design_diff(name: &str, content: &str) -> Result<(), &'static str> {
    validate(name, content)?;
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    if !matches!(extension.as_deref(), Some("diff" | "patch" | "txt" | "md")) {
        return Err("差分ファイルは diff、patch、txt、md で指定してください。");
    }
    if content.trim().is_empty() {
        return Err("差分ファイルにはテキストを入力してください。");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_jsp_as_plain_text_with_original_line_numbers() {
        let body = "<%@ page pageEncoding=\"UTF-8\" %>\r\n<form action=\"/受付\">\r\n</form>\r\n";
        for name in ["受付.jsp", "screen.JSPX"] {
            assert_eq!(validate(name, body), Ok(()));
        }
        assert_eq!(line_text(body, 2).as_deref(), Some("<form action=\"/受付\">"));
        assert_eq!(search(body, "受付").0, vec![(2, "<form action=\"/受付\">".to_owned())]);
        for name in ["screen.jsp.html", ".jsp", "jsp"] {
            assert!(validate(name, body).is_err());
        }
        assert!(validate("screen.jsp", "not text\0").is_err());
        assert!(validate("screen.jsp", &"あ".repeat(MAX_LINE_CHARS + 1)).is_err());
        assert!(validate("screen.jsp", &"a\n".repeat(MAX_SOURCE_BYTES / 2 + 1)).is_err());
    }
}
