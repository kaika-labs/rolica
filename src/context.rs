//! Shared project knowledge: Markdown notes in `.rolica/context/`, versioned with the code.
use crate::git::Repo;
use anyhow::Result;
use serde::Serialize;
use std::path::Path;

pub const DIR: &str = ".rolica/context";

#[derive(Clone, Debug, Serialize)]
pub struct Note {
    pub file: String,
    pub title: String,
    pub sources: Vec<String>,
    pub verified: String,
    /// Source files changed since the note was last checked.
    pub stale: Vec<String>,
    pub body: String,
}

fn field<'a>(head: &'a str, key: &str) -> &'a str {
    head.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')).unwrap_or("").trim()
}

pub fn parse(file: &str, text: &str) -> Note {
    let text = &*crate::roles::plain_text(text);
    let (head, body) = text
        .strip_prefix("---\n")
        .and_then(|r| r.split_once("\n---"))
        .map(|(h, b)| (h, b.trim_start_matches('-').trim()))
        .unwrap_or(("", text.trim()));
    let title = match field(head, "title") {
        "" => body.lines().find(|l| !l.trim().is_empty()).unwrap_or(file).trim_start_matches('#').trim(),
        t => t,
    };
    Note {
        file: file.into(),
        title: title.trim_matches('"').into(),
        sources: field(head, "sources")
            .trim_matches(['[', ']'])
            .split(',')
            .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        verified: field(head, "verified").into(),
        stale: vec![],
        body: body.into(),
    }
}

/// Record the commit a note was checked against.
pub fn stamp(text: &str, commit: &str) -> String {
    let text = &*crate::roles::plain_text(text);
    if let Some((head, rest)) = text.strip_prefix("---\n").and_then(|r| r.split_once("\n---")) {
        let mut lines: Vec<&str> = head.lines().filter(|l| !l.starts_with("verified:")).collect();
        let v = format!("verified: {commit}");
        lines.push(&v);
        return format!("---\n{}\n---{rest}", lines.join("\n"));
    }
    format!("---\nverified: {commit}\n---\n\n{text}")
}

/// Notes as of `rev`, with staleness worked out from Git history.
pub async fn load(repo: &Repo, rev: &str) -> Result<Vec<Note>> {
    let names = repo.try_git(&["ls-tree", "--name-only", rev, &format!("{DIR}/")]).await?;
    let mut out = vec![];
    for path in names.stdout.lines().filter(|l| l.ends_with(".md")) {
        let text = repo.git(&["show", &format!("{rev}:{path}")]).await?;
        let mut n = parse(path.rsplit('/').next().unwrap_or(path), &text);
        if !n.verified.is_empty() && !n.sources.is_empty() && n.verified.bytes().all(|b| b.is_ascii_hexdigit()) {
            let range = format!("{}..{rev}", n.verified);
            let mut args = vec!["diff", "--name-only", &range, "--"];
            args.extend(n.sources.iter().map(String::as_str));
            let o = repo.try_git(&args).await?;
            n.stale = if o.ok { o.stdout.lines().take(20).map(String::from).collect() } else { vec!["(history rewritten)".into()] };
        }
        out.push(n);
    }
    Ok(out)
}

/// What every agent is told: the overview in full, the rest as an index to read on demand.
pub fn brief(app: &str, notes: &[Note]) -> String {
    let mut s = String::new();
    if !app.trim().is_empty() {
        s.push_str(&format!("### Standing preferences\n{}\n\n", crate::harness::clip(app.trim(), 4000)));
    }
    if notes.is_empty() {
        s.push_str("This project has no recorded context yet. What you learn that would help the next agent belongs in your report's `learnings`.\n");
        return s;
    }
    if let Some(o) = notes.iter().find(|n| n.file == "overview.md") {
        s.push_str(&format!("### Project overview\n{}\n\n", crate::harness::clip(&o.body, 6000)));
    }
    s.push_str(&format!("### Notes in `{DIR}/` (read the ones your task touches)\n"));
    for n in notes {
        s.push_str(&format!("- `{}`: {}", n.file, n.title));
        if !n.sources.is_empty() {
            s.push_str(&format!(" (covers {})", n.sources.join(", ")));
        }
        if !n.stale.is_empty() {
            s.push_str(&format!(" **may be outdated**: {} changed since it was checked", n.stale.join(", ")));
        }
        s.push('\n');
    }
    s.push_str("The code is the authority. If a note contradicts it, trust the code and say so in `learnings`.\n");
    s
}

pub fn size(root: &Path) -> u64 {
    std::fs::read_dir(root.join(DIR)).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn header_round_trip() {
        let n = parse("a.md", &stamp("---\ntitle: How it works\nsources: src/a.rs, src/b\n---\n\nBody\n", "abc123"));
        assert_eq!((n.title.as_str(), n.verified.as_str(), n.body.as_str()), ("How it works", "abc123", "Body"));
        assert_eq!(n.sources, ["src/a.rs", "src/b"]);
        let again = stamp(&stamp("# X\ntext", "aaa"), "bbb");
        assert_eq!(again.matches("verified:").count(), 1);
        assert_eq!(parse("x.md", &again).title, "X");
    }
}
