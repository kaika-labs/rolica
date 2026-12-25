//! Bringing finished work together. Nothing else puts files into a mission.
use crate::{
    checks::{self, Change},
    context,
    db::blocking,
    engine::Engine,
    harness::clip,
    model::*,
    roles::Role,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

impl Engine {
    pub async fn integrate(self: &Arc<Self>, p: &Project, m: &Mission, t: &Task, role: &Role, run: &Run) -> Result<()> {
        let repo = self.repo(p);
        let wt = PathBuf::from(&t.worktree);
        let mission_wt = PathBuf::from(&m.part(&p.id).context("this mission does not work in that project")?.worktree);
        let lock = self.repo_lock(&p.id);
        let rounds = self.cfg.max_review_rounds;

        repo.unnest(&wt).await?;
        if !role.paths.is_empty() {
            let out: Vec<String> = repo.changed_files(&wt).await?.into_iter().filter(|f| !role.paths.iter().any(|a| under(f, a))).collect();
            if !out.is_empty() {
                repo.restore(&wt, &out).await?;
                let lost = format!(
                    "The role `{}` may only change {}, so these changes were taken back: {}.",
                    role.name,
                    role.paths.join(", "),
                    out.join(", ")
                );
                self.db.log(&run.id, "notice", &tr!("Changes outside the role's area were taken back: {0}", out.join(", ")), Value::Null)?;
                // Whoever continues must not count on files that are gone.
                if repo.changed_files(&wt).await?.is_empty() {
                    return self.block(
                        t,
                        &format!("{lost} Nothing is left of the work."),
                        &tr!("Only files outside this role's area were changed, so that part was taken back: {0}.", out.join(", ")),
                    );
                }
                self.db.update::<Task>(&t.id, |t| {
                    if let Some(r) = &mut t.report {
                        r.summary = format!("{lost}\n\n{}", r.summary);
                    }
                })?;
            }
        }
        let marked = repo.conflict_markers(&wt).await?;
        let changed = repo.changed_files(&wt).await?;
        if marked.iter().any(|f| changed.contains(f)) {
            return self.rework(t, format!("Conflict markers are still in: {}", marked.join(", ")), rounds);
        }
        // In a repository large files are nearly always a mistake; elsewhere they may be the result.
        let largest = if p.kind == Kind::Git { 20_000_000 } else { 100_000_000 };
        if let Some(problem) = blocking(|| risky(&wt, &changed, largest)) {
            return self.rework(t, problem, rounds);
        }
        if role.name == "context-keeper" {
            if context::size(&wt) > 60_000 {
                return self.rework(t, "The project context is over 60 KB. Condense it to what a newcomer needs.".into(), rounds);
            }
            let base = repo.wt_head(&mission_wt).await?;
            // A note it was asked to check and left alone still holds, so it counts as checked too.
            let stale =
                context::load(&repo, &base).await?.into_iter().filter(|n| !n.stale.is_empty()).map(|n| format!("{}/{}", context::DIR, n.file));
            let checked: HashSet<String> =
                changed.iter().filter(|f| f.starts_with(context::DIR) && f.ends_with(".md")).cloned().chain(stale).collect();
            let real = wt.canonicalize()?;
            for f in &checked {
                // The engine is not confined, so it must not follow links an agent made, in any part of the path.
                if !wt.join(f).canonicalize().is_ok_and(|p| p == real.join(f) && p.is_file()) {
                    continue;
                }
                if let Ok(s) = std::fs::read_to_string(wt.join(f)) {
                    std::fs::write(wt.join(f), context::stamp(&s, &base))?;
                }
            }
        }
        let summary = t.report.as_ref().map(|r| clip(r.summary.trim(), 1500)).unwrap_or_default();
        let msg = format!("{}\n\n{}\n\nRolica-Mission: {}\nRolica-Role: {} ({})\n", t.title, summary, m.title, t.role, run.harness);
        repo.commit_all(&wt, &msg).await?;
        self.db.update::<Task>(&t.id, |t| t.committed = true)?;

        let landing = self.landing.lock().unwrap().entry(p.id.clone()).or_default().clone();
        for n in 0..6 {
            // Two quick tries; after that the task waits for a turn in which nothing else lands.
            let _turn = if n >= 2 { Some(landing.write().await) } else { None };
            // Bring in what others merged, then test exactly what would land.
            let (head, mine) = {
                let _g = lock.lock().await;
                let head = repo.wt_head(&mission_wt).await?;
                if !repo.is_ancestor(&head, &repo.wt_head(&wt).await?).await? {
                    let files = repo.merge_into(&wt, &head, "Merge concurrent work", true).await?;
                    if !files.is_empty() {
                        return self.rework(t, format!("Your work conflicts with work merged in the meantime, in: {}", files.join(", ")), rounds);
                    }
                }
                (head, repo.wt_head(&wt).await?)
            };
            if mine == head {
                return self.task_done(&t.id, ""); // nothing to change is a valid result
            }
            // Judged by all that would land, not only by what this round touched.
            let only_notes = repo.files_between(&head, &mine).await?.iter().all(|f| f.starts_with(".rolica/"));
            if !only_notes && !p.checks.is_empty() {
                self.db.update::<Task>(&t.id, |t| t.waiting = tr!("running the project's checks").into())?;
                let mut doubts = String::new();
                let wanted = || self.is(&t.id, TaskStatus::Integrating);
                for c in &p.checks {
                    let bad = match self.shell_all(p, &wt, std::slice::from_ref(c), &run.id, wanted).await?.pop() {
                        Some(r) if !r.ok => r,
                        _ => continue,
                    };
                    // Is it this work that breaks the check, or was it broken all along?
                    let known = self.db.get::<Mission>(&m.id)?;
                    if known.part(&p.id).and_then(|k| k.old_failures.get(c)).is_some_and(|old| checks::compare(old, &bad.failures) == Change::Same) {
                        continue;
                    }
                    if self.db.get::<Task>(&t.id)?.status != TaskStatus::Integrating {
                        return Ok(());
                    }
                    repo.look_at(&wt, &head).await?;
                    let before = self.shell_all(p, &wt, std::slice::from_ref(c), &run.id, wanted).await;
                    repo.back_on(&wt, &t.branch).await?;
                    if !wanted() {
                        return Ok(());
                    }
                    let before = before?.pop().context("the check did not run")?;
                    if before.ok {
                        return self.rework(t, format!("The project check `{c}` fails with your change:\n```\n{}\n```", bad.output), rounds);
                    }
                    self.broken_before(p, m, &before)?;
                    let old: Vec<u32> = before.failures.keys().copied().collect();
                    match checks::compare(&old, &bad.failures) {
                        Change::Same => {}
                        Change::Worse(new) => {
                            let text = format!(
                                "The project check `{c}` was failing before, but your change adds failures:\n```\n{}\n```\nFix these; the older failures are not yours. The end of the output:\n```\n{}\n```",
                                clip(&new.join("\n"), 3000),
                                bad.output
                            );
                            return self.rework(t, text, rounds);
                        }
                        Change::Unclear(new) => doubts.push_str(&if new.is_empty() {
                            format!("- `{c}` fails before and after this work, but its output names no failures that could be compared.\n")
                        } else {
                            format!(
                                "- `{c}` fails before and after this work, but not in the same way. New in its output:\n```\n{}\n```\n",
                                clip(&new.join("\n"), 2000)
                            )
                        }),
                    }
                }
                self.db.update::<Task>(&t.id, |t| t.doubts = doubts)?;
            }
            repo.reset(&wt, &mine).await?;
            let _others = if n >= 2 { None } else { Some(landing.read().await) };
            let _g = lock.lock().await;
            if self.db.get::<Task>(&t.id)?.status != TaskStatus::Integrating {
                return Ok(());
            }
            if repo.wt_head(&mission_wt).await? != head {
                continue;
            }
            let files = repo.merge_into(&mission_wt, &mine, &format!("Merge: {}", t.title), false).await?;
            ensure!(files.is_empty(), "unexpected conflict in {}", files.join(", "));
            return self.task_done(&t.id, &mine);
        }
        bail!("other work kept landing first; trying again")
    }

    /// A check that fails without the team's work says nothing about that work. Remember it and tell the user once.
    fn broken_before(&self, p: &Project, m: &Mission, bad: &CheckResult) -> Result<()> {
        let mut new = false;
        self.update_part(&m.id, &p.id, |part| {
            new = !part.broken_before.contains(&bad.command);
            if new {
                part.broken_before.push(bad.command.clone());
                part.old_failures.insert(bad.command.clone(), bad.failures.keys().copied().collect());
            }
        })?;
        if new {
            let text = tr!(
                "The check `{0}` failed before the team changed anything. The team goes on and does not hold old failures against a task. New failures still send it back, and where old and new cannot be told apart the checker decides.",
                bad.command
            );
            self.say(&m.project, &m.id, "system", "notice", &text, Value::Null)?;
        }
        Ok(())
    }
}

/// Whether a link at `file` (relative to the repository) points out of the repository.
fn leaves(file: &str, target: &Path) -> bool {
    use std::path::Component;
    let mut depth = Path::new(file).components().count() as i64 - 1;
    for c in target.components() {
        match c {
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            _ => return true,
        }
        if depth < 0 {
            return true;
        }
    }
    false
}

/// Whether `file` is `area`, lies in it, or fits it as a pattern such as `**/*.md`.
fn under(file: &str, area: &str) -> bool {
    let area = area.trim_start_matches("./");
    if area.contains('*') {
        return crate::hooks::like_path(area, file);
    }
    file.strip_prefix(area.trim_end_matches('/')).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Things that should never be committed by an agent.
fn risky(wt: &Path, files: &[String], largest: u64) -> Option<String> {
    static KEYS: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| {
        regex::bytes::Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|\bghp_[A-Za-z0-9]{36}\b|\bgithub_pat_[A-Za-z0-9_]{60,}|\bsk-ant-[A-Za-z0-9_-]{40,}|\bAKIA[0-9A-Z]{16}\b|\bxox[bp]-[A-Za-z0-9-]{20,}").unwrap()
    });
    for f in files {
        let p = wt.join(f);
        let Ok(meta) = p.symlink_metadata() else { continue };
        if meta.is_symlink() {
            if std::fs::read_link(&p).is_ok_and(|l| leaves(f, &l)) {
                return Some(format!("`{f}` is a symlink that points outside the repository. Remove it or point it at a file inside."));
            }
            continue;
        }
        if meta.len() > largest {
            return Some(format!(
                "`{f}` is {} MB, and at most {} MB can be handed over. Remove build output and temporary data, or make the file smaller.",
                meta.len() / 1_000_000,
                largest / 1_000_000
            ));
        }
        if std::fs::read(&p).is_ok_and(|b| KEYS.is_match(&b)) {
            return Some(format!("`{f}` contains what looks like a real credential. Remove it."));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_out_of_the_repository() {
        for (f, t) in [("a", "/etc/passwd"), ("a", "../x"), ("d/a", "../../x"), ("d/a", "../b/../../x")] {
            assert!(leaves(f, Path::new(t)), "{f} -> {t}");
        }
        for (f, t) in [("a", "b"), ("d/a", "../b"), ("d/e/a", "./../../b/c")] {
            assert!(!leaves(f, Path::new(t)), "{f} -> {t}");
        }
    }
    #[test]
    fn areas() {
        assert!(under("docs/a.md", "docs/") && under("docs/a.md", "docs") && under("README.md", "README.md"));
        assert!(under("a.md", "**/*.md") && under("docs/x/a.md", "docs/**") && !under("a.py", "**/*.md") && !under("src/a", "docs/*"));
        assert!(!under("docs.rs", "docs") && !under("docs2/a", "docs/"));
    }
    #[test]
    fn risky_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("k"), format!("x ghp_{} y", "a".repeat(36))).unwrap();
        std::fs::write(d.path().join("ok"), "ghp_short").unwrap();
        assert!(risky(d.path(), &["ok".into()], 100).is_none());
        assert!(risky(d.path(), &["k".into()], 100).is_some());
    }
}
