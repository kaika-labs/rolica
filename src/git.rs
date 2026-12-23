//! Git through the `git` command. Agents never run these: the engine commits and
//! merges for them, and their sandbox keeps the repository itself read-only.
use anyhow::{Result, bail};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};

#[derive(Clone, Debug)]
pub struct Repo {
    /// The user's checkout.
    pub root: PathBuf,
    /// Paths linked in from the user's checkout; never part of the work.
    pub skip: Vec<String>,
}

pub struct Out {
    pub ok: bool,
    code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

async fn run(mut c: Command, input: Option<&[u8]>) -> Result<Out> {
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("LC_ALL", "C")
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = c.spawn()?;
    let stdin = child.stdin.take();
    let o = tokio::time::timeout(Duration::from_secs(300), async {
        if let (Some(data), Some(mut stdin)) = (input, stdin) {
            stdin.write_all(data).await?;
        }
        child.wait_with_output().await
    })
    .await??;
    Ok(Out {
        ok: o.status.success(),
        code: o.status.code(),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    })
}

pub const NO_REPO: &str = "không thấy kho Git của dự án";

/// Settings that keep a repository from running programs behind our back.
const SAFE: &[&str] = &[
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "commit.gpgsign=false",
    "-c",
    "core.quotePath=false",
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
];

impl Repo {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Repo { root: root.into(), skip: vec![] }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new("git");
        c.args(SAFE).args(args).current_dir(&self.root);
        for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            c.env_remove(v);
        }
        // Were this repository damaged, Git would go on to use one that surrounds it.
        if let Some(up) = self.root.parent() {
            c.env("GIT_CEILING_DIRECTORIES", up);
        }
        c
    }

    pub async fn try_git(&self, args: &[&str]) -> Result<Out> {
        self.present()?;
        run(self.cmd(args), None).await
    }

    /// The user may have moved or unmounted the project's folder.
    pub fn present(&self) -> Result<()> {
        anyhow::ensure!(self.root.join(".git").exists(), "{NO_REPO} ở {}", self.root.display());
        Ok(())
    }

    pub async fn git(&self, args: &[&str]) -> Result<String> {
        let o = self.try_git(args).await?;
        if !o.ok {
            bail!("git {} failed: {}", args.join(" "), one_of(&o));
        }
        Ok(o.stdout.trim_end().to_string())
    }

    /// Run git in a linked worktree. The `.git` file inside it is writable by the
    /// agent, so the real git directory is passed explicitly instead of trusted.
    async fn wt_out(&self, wt: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Out> {
        run(self.wt_cmd(wt, args).await?, input).await
    }
    async fn wt_cmd(&self, wt: &Path, args: &[&str]) -> Result<Command> {
        let common = self.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).await?;
        let name = wt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let gitdir = Path::new(&common).join("worktrees").join(name);
        if !gitdir.is_dir() {
            bail!("{} is not a worktree of this project", wt.display());
        }
        let mut c = Command::new("git");
        c.args(SAFE).args(args).current_dir(wt).env("GIT_DIR", &gitdir).env("GIT_WORK_TREE", wt);
        c.env_remove("GIT_INDEX_FILE");
        Ok(c)
    }
    /// `args -- .` without the linked paths.
    async fn wt_paths(&self, wt: &Path, args: &[&str]) -> Result<String> {
        let skip: Vec<String> = self.skip.iter().map(|s| format!(":(exclude,top){s}")).collect();
        let mut a = args.to_vec();
        a.extend(["--", ":/"]);
        a.extend(skip.iter().map(String::as_str));
        self.wt(wt, &a).await
    }
    async fn wt(&self, wt: &Path, args: &[&str]) -> Result<String> {
        let o = self.wt_out(wt, args, None).await?;
        if !o.ok {
            bail!("git {} failed: {}", args.join(" "), one_of(&o));
        }
        Ok(o.stdout.trim_end().to_string())
    }

    pub async fn head(&self, rev: &str) -> Result<String> {
        self.git(&["rev-parse", "--verify", "--end-of-options", &format!("{rev}^{{commit}}")]).await
    }

    pub async fn current_branch(&self) -> Result<Option<String>> {
        let o = self.try_git(&["symbolic-ref", "--short", "-q", "HEAD"]).await?;
        Ok(o.ok.then(|| o.stdout.trim().to_string()))
    }

    /// Create (or recreate) a worktree at `start`, on a new branch unless `branch` is empty.
    /// The directory name must be unique, because git keys worktrees by it.
    pub async fn add_worktree(&self, dir: &Path, branch: &str, start: &str) -> Result<()> {
        self.remove_worktree(dir).await?;
        let d = dir.to_string_lossy();
        if branch.is_empty() {
            self.git(&["worktree", "add", "-q", "--detach", &d, start]).await?;
        } else {
            self.git(&["worktree", "add", "-q", "--no-track", "-B", branch, &d, start]).await?;
        }
        if let Err(e) = self.fill_submodules(dir).await {
            tracing::warn!("submodules of {}: {e:#}", self.root.display());
        }
        Ok(())
    }

    /// Git leaves submodules empty in a new worktree. Copy in the files of those the user has,
    /// at the commit the project asks for. Without a `.git` of their own Git ignores them,
    /// so agents can build against them and nothing they change there is kept.
    /// Only for a worktree no agent has been in: the paths are followed as they are.
    async fn fill_submodules(&self, wt: &Path) -> Result<()> {
        let links = |s: &str| -> Vec<(String, String)> {
            s.split('\0')
                .filter_map(|l| l.split_once('\t'))
                .filter_map(|(meta, path)| Some((meta.strip_prefix("160000 commit ")?.split(' ').next()?.to_string(), path.to_string())))
                .collect()
        };
        let list = ["ls-tree", "-r", "-z", "--full-tree"];
        let top = self.git(&[&list[..], &[&self.wt_head(wt).await?]].concat()).await?;
        let mut todo: Vec<(PathBuf, String)> = links(&top).into_iter().map(|(sha, p)| (p.into(), sha)).collect();
        while let Some((path, sha)) = todo.pop() {
            let from = self.root.join(&path);
            if self.skip.iter().any(|s| path.starts_with(s)) || !from.join(".git").exists() {
                continue; // linked in, or never checked out by the user
            }
            let sub = Repo::new(&from);
            let to = wt.join(&path);
            std::fs::create_dir_all(&to)?;
            let index = wt.with_extension("submodule-index");
            let _ = std::fs::remove_file(&index);
            let mut failed = None;
            for args in
                [vec!["read-tree".to_string(), sha.clone()], vec!["checkout-index".into(), "-a".into(), format!("--prefix={}/", to.display())]]
            {
                let mut c = sub.cmd(&args.iter().map(String::as_str).collect::<Vec<_>>());
                c.env("GIT_INDEX_FILE", &index);
                let o = run(c, None).await?;
                if !o.ok {
                    failed = Some(one_of(&o));
                    break;
                }
            }
            let _ = std::fs::remove_file(&index);
            if let Some(why) = failed {
                tracing::warn!("submodule {} stays empty: {why}", from.display());
                continue;
            }
            todo.extend(links(&sub.git(&[&list[..], &[&sha]].concat()).await?).into_iter().map(|(sha, p)| (path.join(p), sha)));
        }
        Ok(())
    }

    pub async fn remove_worktree(&self, dir: &Path) -> Result<()> {
        if dir.exists() {
            let _ = self.try_git(&["worktree", "remove", "--force", "--force", &dir.to_string_lossy()]).await;
            if dir.exists() {
                let d = dir.to_path_buf();
                tokio::task::spawn_blocking(move || std::fs::remove_dir_all(d)).await??;
            }
        }
        let _ = self.try_git(&["worktree", "prune"]).await;
        Ok(())
    }

    pub async fn delete_branch(&self, branch: &str) {
        let _ = self.try_git(&["branch", "-D", "-q", "--", branch]).await;
    }

    /// Arguments that name an author where the user never told Git who they are.
    async fn author(&self) -> Result<Vec<&'static str>> {
        let known = self.try_git(&["var", "GIT_AUTHOR_IDENT"]).await?.ok && self.try_git(&["var", "GIT_COMMITTER_IDENT"]).await?.ok;
        Ok(if known { vec![] } else { vec!["-c", "user.name=Rolica", "-c", "user.email=rolica@localhost"] })
    }

    /// Commit everything in the worktree. Returns the commit, or None when nothing changed.
    pub async fn commit_all(&self, wt: &Path, message: &str) -> Result<Option<String>> {
        self.stage(wt, &["add", "-A"]).await?;
        if self.wt_out(wt, &["diff", "--cached", "--quiet"], None).await?.ok && !self.merging(wt).await? {
            return Ok(None);
        }
        let mut a = self.author().await?;
        a.extend(["commit", "-q", "--allow-empty", "-F", "-"]);
        let o = self.wt_out(wt, &a, Some(message.as_bytes())).await?;
        if !o.ok {
            bail!("git commit failed: {}", one_of(&o));
        }
        Ok(Some(self.wt(wt, &["rev-parse", "HEAD"]).await?))
    }

    /// `git add` refuses pathspecs that name ignored files, so linked paths are taken out afterwards.
    async fn stage(&self, wt: &Path, args: &[&str]) -> Result<()> {
        self.wt(wt, args).await?;
        for s in &self.skip {
            self.wt(wt, &["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--", s]).await?;
        }
        Ok(())
    }

    async fn merging(&self, wt: &Path) -> Result<bool> {
        Ok(self.wt_out(wt, &["rev-parse", "-q", "--verify", "MERGE_HEAD"], None).await?.ok)
    }

    pub async fn wt_head(&self, wt: &Path) -> Result<String> {
        self.wt(wt, &["rev-parse", "HEAD"]).await
    }

    /// Merge `rev` into the worktree's branch. On conflict the worktree is left
    /// with markers when `keep_conflicts`, otherwise restored.
    pub async fn merge_into(&self, wt: &Path, rev: &str, message: &str, keep_conflicts: bool) -> Result<Vec<String>> {
        let mut a = self.author().await?;
        a.extend(["merge", "--no-ff", "--no-edit", "-m", message, "--end-of-options", rev]);
        let o = self.wt_out(wt, &a, None).await?;
        if o.ok {
            return Ok(vec![]);
        }
        let files: Vec<String> = self.wt(wt, &["diff", "--name-only", "--diff-filter=U"]).await?.lines().map(String::from).collect();
        if files.is_empty() {
            let _ = self.wt_out(wt, &["merge", "--abort"], None).await;
            bail!("git merge failed: {}", one_of(&o));
        }
        if !keep_conflicts {
            self.wt(wt, &["merge", "--abort"]).await?;
        }
        Ok(files)
    }

    /// Files that still hold conflict markers.
    pub async fn conflict_markers(&self, wt: &Path) -> Result<Vec<String>> {
        let o = self.wt_out(wt, &["grep", "-lzE", "^(<<<<<<<|>>>>>>>) ", "--", "."], None).await?;
        Ok(o.stdout.split('\0').filter(|f| !f.is_empty()).map(String::from).collect())
    }

    /// Show `rev` in the worktree for a while. Its branch keeps pointing at the work, so nothing is lost
    /// if Rolica ends before `back_on`.
    pub async fn look_at(&self, wt: &Path, rev: &str) -> Result<()> {
        // First let go of the branch, then touch files. The other way round, a crash in between
        // leaves the branch checked out with its own work apparently deleted.
        self.wt(wt, &["checkout", "-q", "--detach"]).await?;
        self.reset(wt, rev).await
    }

    pub async fn back_on(&self, wt: &Path, branch: &str) -> Result<()> {
        if self.wt_out(wt, &["symbolic-ref", "-q", "HEAD"], None).await?.ok {
            return Ok(());
        }
        let (head, tip) = (self.wt_head(wt).await?, self.head(branch).await?);
        // Work committed while no branch was there to follow it is kept.
        let how = if head != tip && self.is_ancestor(&tip, &head).await? { "-B" } else { "-f" };
        self.wt(wt, &["checkout", "-q", how, branch, "--"]).await?;
        Ok(())
    }

    /// Git's own folder of each of our worktrees, and where that worktree is.
    async fn own_worktrees(&self, ours: &Path) -> Vec<(PathBuf, PathBuf)> {
        let Some(dir) = self.common_dir().await else { return vec![] };
        let all = std::fs::read_dir(dir.join("worktrees")).into_iter().flatten().flatten().map(|e| e.path());
        // Written by Git, out of reach for agents.
        let at = |d: &Path| Some(Path::new(std::fs::read_to_string(d.join("gitdir")).ok()?.trim()).parent()?.to_path_buf());
        all.filter_map(|d| at(&d).filter(|wt| wt.starts_with(ours)).map(|wt| (d, wt))).collect()
    }

    async fn common_dir(&self) -> Option<PathBuf> {
        self.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).await.ok().map(|d| PathBuf::from(d.trim()))
    }

    /// Locks that a Git process left in our own worktrees and branches when it was ended by force.
    pub async fn stale_locks(&self, ours: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> =
            self.own_worktrees(ours).await.iter().flat_map(|(d, _)| ["index.lock", "HEAD.lock"].map(|l| d.join(l))).collect();
        if let Some(d) = self.common_dir().await {
            found.extend(std::fs::read_dir(d.join("refs/heads/rolica")).into_iter().flatten().flatten().map(|e| e.path()));
        }
        found.retain(|p| p.extension().is_some_and(|x| x == "lock") && p.exists());
        found
    }

    /// Rebuild the index of our worktrees where a power cut damaged it. Files are left as they are.
    pub async fn mend_indexes(&self, ours: &Path) -> Vec<PathBuf> {
        let mut mended = vec![];
        for (dir, wt) in self.own_worktrees(ours).await {
            let (index, broken) = (dir.join("index"), dir.join("index.broken"));
            if !index.exists() || !wt.exists() || self.wt_out(&wt, &["ls-files"], None).await.map_or(true, |o| o.ok || !o.stderr.contains("index")) {
                continue;
            }
            if std::fs::rename(&index, &broken).is_ok() && self.wt(&wt, &["reset", "-q"]).await.is_ok() {
                mended.push(wt);
            }
        }
        mended
    }

    /// Throw away everything in the worktree and move its branch to `rev`.
    pub async fn reset(&self, wt: &Path, rev: &str) -> Result<()> {
        let _ = self.wt_out(wt, &["merge", "--abort"], None).await;
        self.wt(wt, &["reset", "-q", "--hard", rev]).await?;
        let mut a = vec!["clean", "-fdq"];
        for s in &self.skip {
            a.extend(["-e", s]);
        }
        self.wt(wt, &a).await?;
        Ok(())
    }

    pub async fn changed_files(&self, wt: &Path) -> Result<Vec<String>> {
        let s = self.wt_paths(wt, &["status", "--porcelain=v1", "-z", "-uall", "--no-renames"]).await?;
        Ok(s.split('\0').filter_map(|l| l.get(3..)).filter(|f| !f.is_empty()).map(String::from).collect())
    }

    /// Files that differ between two commits.
    pub async fn files_between(&self, from: &str, to: &str) -> Result<Vec<String>> {
        let s = self.git(&["diff", "--name-only", "-z", "--no-renames", "--end-of-options", from, to]).await?;
        Ok(s.split('\0').filter(|f| !f.is_empty()).map(String::from).collect())
    }

    /// Restore paths in the worktree to HEAD (removing them when they are new).
    /// Repositories an agent made inside the worktree become ordinary folders. Git would record
    /// only a pointer to them, or refuse to go on, and the files would be lost either way.
    /// Paths come from Git, which does not look behind symlinks.
    pub async fn unnest(&self, wt: &Path) -> Result<()> {
        for _ in 0..20 {
            let index = self.wt(wt, &["ls-files", "-s", "-z"]).await?;
            let mut found: Vec<PathBuf> = index
                .split('\0')
                .filter_map(|l| l.strip_prefix("160000 ")?.split_once('\t'))
                .map(|(_, p)| wt.join(p))
                .filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir()))
                .collect();
            // A folder listed as a whole, although every file was asked for, is such a repository.
            found.extend(self.changed_files(wt).await?.iter().filter(|f| f.ends_with('/')).map(|f| wt.join(f)));
            found.retain(|p| p.join(".git").symlink_metadata().is_ok());
            if found.is_empty() {
                break;
            }
            tokio::task::spawn_blocking(move || {
                found.iter().map(|p| p.join(".git")).try_for_each(|g| match g.symlink_metadata()?.is_dir() {
                    true => std::fs::remove_dir_all(g),
                    false => std::fs::remove_file(g),
                })
            })
            .await??;
        }
        Ok(())
    }

    pub async fn restore(&self, wt: &Path, files: &[String]) -> Result<()> {
        for f in files {
            let o = self.wt_out(wt, &["checkout", "-q", "HEAD", "--", f], None).await?;
            if !o.ok {
                let _ = self.wt_out(wt, &["rm", "-q", "--cached", "--ignore-unmatch", "--", f], None).await;
                let p = wt.join(f);
                if p.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
                    std::fs::remove_file(p)?;
                }
            }
        }
        Ok(())
    }

    pub async fn diff(&self, from: &str, to: &str) -> Result<String> {
        self.git(&["diff", "--no-ext-diff", "--no-textconv", "-M", "--end-of-options", &format!("{from}...{to}")]).await
    }

    /// Uncommitted work including new files. Uses a copy of the index, because an
    /// agent or the engine may be using the real one at this moment.
    pub async fn wt_diff(&self, wt: &Path) -> Result<String> {
        let index = self.wt(wt, &["rev-parse", "--path-format=absolute", "--git-path", "index"]).await?;
        let copy = PathBuf::from(format!("{index}.view-{}", crate::model::new_id("i")));
        std::fs::copy(&index, &copy)?;
        let out = async {
            for args in [&["add", "-A"][..], &["diff", "--cached", "--no-ext-diff", "--no-textconv", "HEAD"]] {
                let mut a = args.to_vec();
                let skip: Vec<String> = self.skip.iter().map(|s| format!(":(exclude,top){s}")).collect();
                if args[0] == "diff" {
                    a.extend(["--", ":/"]);
                    a.extend(skip.iter().map(String::as_str));
                }
                let mut c = self.wt_cmd(wt, &a).await?;
                c.env("GIT_INDEX_FILE", &copy);
                let o = run(c, None).await?;
                if !o.ok {
                    bail!("git {} failed: {}", args[0], one_of(&o));
                }
                if args[0] == "diff" {
                    return Ok(o.stdout);
                }
            }
            Ok(String::new())
        }
        .await;
        let _ = std::fs::remove_file(&copy);
        out
    }

    pub async fn is_ancestor(&self, a: &str, b: &str) -> Result<bool> {
        let o = self.try_git(&["merge-base", "--is-ancestor", a, b]).await?;
        match o.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => bail!("git merge-base failed: {}", one_of(&o)),
        }
    }

    /// Bring reviewed commit `rev` into `base`. The user's files are only touched
    /// when `base` is checked out, and git refuses if that would lose local edits.
    pub async fn land(&self, base: &str, rev: &str, message: &str) -> Result<String> {
        let before = self.head(&format!("refs/heads/{base}")).await?;
        if !self.is_ancestor(&before, rev).await? {
            bail!("nhánh {base} đã đổi từ lúc bạn review");
        }
        let tree = self.git(&["rev-parse", "--verify", "--end-of-options", &format!("{rev}^{{tree}}")]).await?;
        let commit = {
            let mut a = self.author().await?;
            a.extend(["commit-tree", &tree, "-p", &before, "-p", rev, "-F", "-"]);
            let o = run(self.cmd(&a), Some(message.as_bytes())).await?;
            if !o.ok {
                bail!("git commit-tree failed: {}", one_of(&o));
            }
            o.stdout.trim().to_string()
        };
        if self.current_branch().await?.as_deref() == Some(base) {
            let o = self.try_git(&["merge", "--ff-only", "-q", &commit]).await?;
            if !o.ok {
                bail!(
                    "thư mục dự án có thay đổi chưa commit trùng với phần sắp merge; hãy commit hoặc cất chúng đi rồi merge lại. Git báo: {}",
                    one_of(&o)
                );
            }
        } else {
            self.git(&["update-ref", "-m", "rolica: merge", &format!("refs/heads/{base}"), &commit, &before]).await?;
        }
        if self.head(&format!("refs/heads/{base}")).await? != commit {
            bail!("dự án vừa chuyển sang nhánh khác đúng lúc merge; hãy kiểm tra nhánh đang mở rồi merge lại");
        }
        Ok(commit)
    }
}

fn one_of(o: &Out) -> String {
    let s = if o.stderr.trim().is_empty() { &o.stdout } else { &o.stderr };
    s.trim().chars().take(600).collect()
}

/// Locate the repository that contains `path`, refusing linked worktrees.
pub async fn discover(path: &Path) -> Result<(PathBuf, String)> {
    // Here the search through the parent folders is wanted.
    let mut c = Repo::new(path).cmd(&["rev-parse", "--path-format=absolute", "--show-toplevel"]);
    c.env_remove("GIT_CEILING_DIRECTORIES");
    let o = run(c, None).await?;
    if !o.ok {
        bail!("{} không phải kho Git; hãy chạy `git init` và tạo commit đầu tiên", path.display());
    }
    let root = PathBuf::from(o.stdout.trim());
    let r = Repo::new(&root);
    let git_dir = r.git(&["rev-parse", "--path-format=absolute", "--git-dir"]).await?;
    if git_dir != r.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).await? {
        bail!("{} là một worktree phụ; hãy thêm thư mục chính của dự án", root.display());
    }
    let Some(branch) = r.current_branch().await? else {
        bail!("{} đang không ở nhánh nào; hãy chuyển sang nhánh sẽ nhận code", root.display());
    };
    if r.head("HEAD").await.is_err() {
        bail!("{} chưa có commit nào; hãy tạo commit đầu tiên", root.display());
    }
    Ok((root, branch))
}
