//! The session's earlier answers, kept beside its page so a new answer does not wipe out the ones before it.
//!
//! In `overwrite` mode a session has one page that every turn rewrites, which used to mean an answer was gone the moment the next one landed. Each answer is now also stored here, already rendered, and the page lists the earlier ones below the newest.
//!
//! Storing the rendered HTML rather than the markdown keeps the per-turn cost flat: the hook renders only the answer it was called for, however long the session has run.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// One earlier answer, as the page shows it.
pub struct Entry {
    /// Identifies the turn, so a turn that ends twice (a Stop hook that sent Claude back to work, say) replaces its entry rather than adding a second one.
    pub id: String,
    pub epoch_ms: u64,
    /// The human message that started the turn, as plain text, which the collapsed heading quotes.
    pub prompt: Option<String>,
    /// The answer rendered to HTML, prompt and all, exactly as it appeared when it was the newest.
    pub html: String,
}

/// Where a session's history lives. The server serves and lists only `.html` files, so this is never reachable over HTTP.
pub fn path(dir: &Path, session_slug: &str) -> PathBuf {
    dir.join(format!("{session_slug}.history.json"))
}

/// Reads a session's history, newest first. A missing or unreadable file is an empty history, never an error.
pub fn load(path: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    items
        .iter()
        .filter_map(|v| {
            Some(Entry {
                id: v["id"].as_str()?.to_string(),
                epoch_ms: v["epoch_ms"].as_u64().unwrap_or(0),
                prompt: v["prompt"].as_str().map(str::to_string),
                html: v["html"].as_str()?.to_string(),
            })
        })
        .collect()
}

/// Writes the history through a temporary file, so a hook killed halfway cannot leave a truncated one behind.
pub fn save(path: &Path, entries: &[Entry]) -> std::io::Result<()> {
    let items: Vec<Value> = entries
        .iter()
        .map(|e| json!({ "id": e.id, "epoch_ms": e.epoch_ms, "prompt": e.prompt, "html": e.html }))
        .collect();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string()))?;
    std::fs::rename(&tmp, path)
}

/// The answers that came before the turn `current_id`, newest first and at most `keep` of them.
///
/// The turn's own stored entry, if it has one, is left out: it is about to be shown as the newest answer, not as a previous one.
pub fn earlier(mut stored: Vec<Entry>, current_id: &str, keep: usize) -> Vec<Entry> {
    stored.retain(|e| e.id != current_id);
    stored.truncate(keep);
    stored
}

/// Saves the current answer on top of the ones shown beneath it, which is exactly what the next turn needs to read back.
pub fn record(path: &Path, current: Entry, earlier: Vec<Entry>) -> std::io::Result<()> {
    let mut next = Vec::with_capacity(earlier.len() + 1);
    next.push(current);
    next.extend(earlier);
    save(path, &next)
}

/// The first line of a prompt, cut down to something that fits in a heading.
pub fn headline(prompt: &str, max_chars: usize) -> String {
    let line = prompt.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    if line.chars().count() <= max_chars {
        return line.to_string();
    }
    let cut: String = line.chars().take(max_chars).collect();
    format!("{}\u{2026}", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Entry {
        Entry { id: id.to_string(), epoch_ms: 1, prompt: Some(format!("q {id}")), html: format!("<p>{id}</p>") }
    }

    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn a_new_turn_shows_everything_before_it() {
        assert_eq!(ids(&earlier(vec![entry("b"), entry("a")], "c", 10)), vec!["b", "a"]);
    }

    #[test]
    fn a_turn_that_ends_twice_is_not_listed_under_itself() {
        assert_eq!(ids(&earlier(vec![entry("b"), entry("a")], "b", 10)), vec!["a"]);
    }

    #[test]
    fn only_the_configured_number_is_kept() {
        assert_eq!(ids(&earlier(vec![entry("c"), entry("b"), entry("a")], "d", 2)), vec!["c", "b"]);
        assert!(earlier(vec![entry("a")], "b", 0).is_empty());
    }

    #[test]
    fn three_turns_and_a_repeat_build_the_history_newest_first() {
        let path = std::env::temp_dir().join(format!("c2md-history-turns-{}.history.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        for id in ["a", "b", "c", "c"] {
            let shown = earlier(load(&path), id, 10);
            record(&path, entry(id), shown).unwrap();
        }
        assert_eq!(ids(&load(&path)), vec!["c", "b", "a"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn history_round_trips_through_the_file() {
        let path = std::env::temp_dir().join(format!("c2md-history-{}.history.json", std::process::id()));
        save(&path, &[entry("b"), Entry { prompt: None, ..entry("a") }]).unwrap();
        let back = load(&path);
        assert_eq!(ids(&back), vec!["b", "a"]);
        assert_eq!(back[0].html, "<p>b</p>");
        assert_eq!(back[1].prompt, None);
        let _ = std::fs::remove_file(&path);

        assert!(load(&path).is_empty(), "a missing file is an empty history");
    }

    #[test]
    fn headlines_take_the_first_real_line_and_cut_it_short() {
        assert_eq!(headline("\n  fix the bug  \nmore detail", 40), "fix the bug");
        assert_eq!(headline("abcdefghij", 4), "abcd\u{2026}");
        assert_eq!(headline("", 4), "");
    }
}
