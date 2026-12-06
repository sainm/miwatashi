// Bounded keyword retrieval over exactly the local source versions pinned to an execution.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::json;

use crate::runs::{SourceText, plan::PlanTask};

const MAX_TASKS: usize = 16;
const HITS_PER_QUERY: usize = 3;
const MAX_LINE_BYTES: usize = 1600;
const MAX_QUOTE_CHARS: usize = 1200;
const MAX_WITH_CONTEXT: usize = 76_000;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchTrace {
    pub state: &'static str,
    pub source_ids: Vec<i64>,
    pub sources: Vec<SearchedSource>,
    pub queries: Vec<QueryTrace>,
    pub skipped_tasks: usize,
    pub skipped_lines: usize,
    pub context_hits: Vec<Hit>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchedSource {
    source_id: i64,
    name: String,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Hit {
    pub source_id: i64,
    pub line: i64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QueryTrace {
    label: String,
    match_count: usize,
    hits: Vec<Hit>,
}

pub(crate) struct SearchResult {
    pub trace: SearchTrace,
    pub quotes: BTreeMap<(i64, i64), String>,
}

pub(crate) fn unavailable(source_ids: &[i64]) -> SearchTrace {
    SearchTrace {
        state: "source_unavailable", source_ids: source_ids.to_vec(), sources: vec![],
        queries: vec![], skipped_tasks: 0, skipped_lines: 0, context_hits: vec![],
    }
}

struct Query {
    label: String,
    terms: BTreeSet<String>,
    matches: usize,
    best: Vec<(usize, Hit)>,
}

// ASCII identifiers are matched as whole tokens (underscores included). Japanese
// text uses character bigrams/trigrams, not a claim of semantic similarity.
fn terms(text: &str, enhanced: bool) -> BTreeSet<String> {
    let normalized = text.chars().map(|c| match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap().to_ascii_lowercase(),
        _ => c.to_ascii_lowercase(),
    }).collect::<String>();
    let mut terms = BTreeSet::new();
    let mut group = String::new();
    let mut ascii = None;
    let flush = |group: &mut String, ascii: Option<bool>, terms: &mut BTreeSet<String>| {
        if group.is_empty() { return; }
        if ascii == Some(true) {
            if group.len() >= 2 {
                if enhanced {
                    let folded: String = group.chars().filter(|c| *c != '_').collect();
                    if folded.len() >= 5 && !matches!(folded.as_str(), "string" | "return" | "public" | "private" | "select" | "table" | "class" | "java") {
                        terms.insert(format!("id:{folded}"));
                    }
                }
                terms.insert(std::mem::take(group));
            }
        } else {
            let chars: Vec<char> = group.chars().collect();
            for size in 2..=3 {
                for window in chars.windows(size) {
                    terms.insert(window.iter().collect());
                }
            }
        }
        group.clear();
    };
    for c in normalized.chars() {
        let kind = if c.is_ascii_alphanumeric() || c == '_' { Some(true) }
            else if c.is_alphanumeric() { Some(false) } else { None };
        if kind != ascii || kind.is_none() { flush(&mut group, ascii, &mut terms); }
        ascii = kind;
        if kind.is_some() { group.push(c); }
    }
    flush(&mut group, ascii, &mut terms);
    terms
}

#[cfg(test)]
fn search(source_ids: &[i64], sources: &[SourceText], objective: &str, tasks: &[PlanTask], enhanced: bool) -> SearchResult {
    search_while(source_ids, sources, objective, tasks, enhanced, || true).expect("unlimited test search")
}

pub(crate) fn search_while(
    source_ids: &[i64], sources: &[SourceText], objective: &str, tasks: &[PlanTask], enhanced: bool,
    keep_running: impl Fn() -> bool,
) -> Option<SearchResult> {
    if !keep_running() { return None; }
    if source_ids.len() != sources.len() || sources.iter().any(|source| !source_ids.contains(&source.id)) {
        return Some(SearchResult { trace: unavailable(source_ids), quotes: BTreeMap::new() });
    }
    let mut trace = SearchTrace {
        state: "not_selected", source_ids: source_ids.to_vec(),
        sources: sources.iter().map(|source| SearchedSource { source_id: source.id, name: source.name.clone() }).collect(),
        queries: vec![], skipped_lines: 0, skipped_tasks: tasks.len().saturating_sub(MAX_TASKS), context_hits: vec![],
    };
    if sources.is_empty() { return Some(SearchResult { trace, quotes: BTreeMap::new() }); }
    let mut queries: Vec<Query> = std::iter::once(("調査の問い", objective))
        .chain(tasks.iter().take(MAX_TASKS).map(|task| (task.label.as_str(), task.label.as_str())))
        .map(|(label, text)| Query {
            label: label.chars().take(200).collect(),
            terms: terms(&text.chars().take(400).collect::<String>(), enhanced),
            matches: 0, best: vec![],
        }).collect();
    for source in sources {
        for (index, line) in source.content.lines().enumerate() {
            if index % 64 == 0 && !keep_running() { return None; }
            let hit = Hit { source_id: source.id, line: index as i64 + 1 };
            if line.len() > MAX_LINE_BYTES || quote(source, hit.line, line).chars().count() > MAX_QUOTE_CHARS {
                trace.skipped_lines += 1;
                continue;
            }
            let available = terms(line, enhanced);
            for query in &mut queries {
                let score = query.terms.intersection(&available).map(|word| {
                    if word.starts_with("id:") { 14 } else if word.is_ascii() { 4 } else if word.chars().count() == 3 { 3 } else { 1 }
                }).sum::<usize>();
                if score == 0 { continue; }
                query.matches += 1;
                query.best.push((score, hit));
                query.best.sort_by_key(|(score, hit)| (std::cmp::Reverse(*score), hit.source_id, hit.line));
                query.best.truncate(HITS_PER_QUERY);
            }
        }
    }
    trace.queries = queries.into_iter().map(|query| QueryTrace {
        label: query.label, match_count: query.matches,
        hits: query.best.into_iter().map(|(_, hit)| hit).collect(),
    }).collect();

    let mut quotes = BTreeMap::new();
    for source in sources {
        let chosen: BTreeSet<i64> = trace.queries.iter().flat_map(|query| &query.hits)
            .filter(|hit| hit.source_id == source.id).map(|hit| hit.line).collect();
        for (index, line) in source.content.lines().enumerate() {
            if index % 64 == 0 && !keep_running() { return None; }
            let number = index as i64 + 1;
            if chosen.contains(&number) { quotes.insert((source.id, number), quote(source, number, line)); }
        }
    }
    if enhanced {
        let mut budget = MAX_WITH_CONTEXT - quotes.values().map(|line| line.chars().count() + 1).sum::<usize>();
        for source in sources {
            let neighbors: BTreeSet<i64> = quotes.keys().filter(|(id, _)| *id == source.id)
                .flat_map(|(_, line)| [line - 1, line + 1]).filter(|line| *line > 0).collect();
            for (index, line) in source.content.lines().enumerate() {
                if index % 64 == 0 && !keep_running() { return None; }
                let number = index as i64 + 1;
                if !neighbors.contains(&number) || line.trim().is_empty() || line.len() > MAX_LINE_BYTES
                    || quotes.contains_key(&(source.id, number))
                { continue; }
                let entry = quote(source, number, line);
                let cost = entry.chars().count() + 1;
                if cost > budget || cost > MAX_QUOTE_CHARS + 1 { continue; }
                budget -= cost;
                trace.context_hits.push(Hit { source_id: source.id, line: number });
                quotes.insert((source.id, number), entry);
            }
        }
    }
    trace.state = if trace.skipped_lines != 0 || trace.skipped_tasks != 0 { "limited" }
        else if quotes.is_empty() { "no_match" } else { "matched" };
    keep_running().then_some(SearchResult { trace, quotes })
}

fn quote(source: &SourceText, line: i64, text: &str) -> String {
    json!({"sourceId":source.id, "name":source.name, "line":line, "excerpt":text}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_japanese_and_fullwidth_identifiers_without_expanding_source_scope() {
        let sources = vec![SourceText { id: 11, name: "sample.jsp".into(),
            content: "irrelevant\n\n  入力チェック XXX4110G\nother\n".into() }];
        let result = search(&[11], &sources, "ｘｘｘ４１１０Ｇ の入力チェック", &[], false);
        assert_eq!(result.trace.state, "matched");
        assert_eq!(result.quotes.keys().copied().collect::<Vec<_>>(), vec![(11, 3)]);
        assert_eq!(search(&[11], &sources, "absent_key", &[], false).trace.state, "no_match");
        assert_eq!(search(&[], &[], "keyword", &[], false).trace.state, "not_selected");
        assert_eq!(search(&[11], &[], "keyword", &[], false).trace.state, "source_unavailable");
    }

    #[test]
    fn quotes_are_bounded_and_not_truncated() {
        let body = format!("{}\nkeyword\nkeyword\nkeyword\nkeyword", "keyword".repeat(300));
        let sources = vec![SourceText { id: 2, name: "a.md".into(), content: body }];
        let result = search(&[2], &sources, "keyword", &[], false);
        assert_eq!(result.trace.state, "limited");
        assert_eq!(result.trace.skipped_lines, 1);
        assert_eq!(result.trace.queries[0].match_count, 4);
        assert_eq!(result.quotes.keys().copied().collect::<Vec<_>>(), vec![(2, 2), (2, 3), (2, 4)]);
    }
    #[test]
    fn identifier_strategy_bridges_separator_variants_and_marks_context_separately() {
        let source = SourceText { id: 4, name: "CheckRule.java".into(),
            content: "start of the call\nreturn checkRule();\nreturn nextResult;\nunrelated".into() };
        let source = [source];
        assert_eq!(search(&[4], &source, "CHECK_RULE", &[], false).trace.state, "no_match");
        let result = search(&[4], &source, "CHECK_RULE", &[], true);
        assert_eq!(result.trace.state, "matched");
        assert_eq!(result.trace.queries[0].hits[0].line, 2);
        assert_eq!(result.trace.context_hits.iter().map(|hit| hit.line).collect::<Vec<_>>(), vec![1, 3]);
        assert!(!result.quotes.contains_key(&(4, 4)));
    }

}
