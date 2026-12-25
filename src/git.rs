//! Git through the `git` command. Agents never run these: the engine commits and
//! merges for them, and their sandbox keeps the repository itself read-only.
use anyhow::{Context, Result, bail};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};

#[derive(Clone, Debug)]
pub struct Repo {
    /// The user's checkout, or Rolica's own repository for an ordinary folder.
    pub root: PathBuf,
    /// Paths linked in from the user's checkout; never part of the work.
    pub skip: Vec<String>,
    /// The ordinary folder whose contents `root` keeps the history of.
    pub folder: Option<PathBuf>,
}

/// The one branch of a repository that stands for a folder.
pub const FOLDER_BRANCH: &str = "main";

static PROGRAM: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);
/// Which Git to use, when it is not the one on the PATH.
pub fn use_program(p: Option<PathBuf>) {
    *PROGRAM.write().unwrap_or_else(|e| e.into_inner()) = p;
}
fn program() -> Command {
    let mut c = Command::new(PROGRAM.read().unwrap_or_else(|e| e.into_inner()).as_deref().unwrap_or(Path::new("git")));
    crate::os::no_window(&mut c);
    c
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

pub const NO_REPO: &str = tr!("the project's Git repository is gone");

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
    "-c",
    "core.longpaths=true",
];

impl Repo {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Repo { root: root.into(), skip: vec![], folder: None }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = program();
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
        anyhow::ensure!(self.root.join(".git").exists(), tr!("{0} in {1}", NO_REPO, self.root.display()));
        if let Some(f) = &self.folder {
            anyhow::ensure!(f.is_dir(), tr!("{0} in {1}", NO_REPO, f.display()));
        }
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
        let common = self.common_dir().await?;
        let name = wt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let gitdir = common.join("worktrees").join(name);
        if !gitdir.is_dir() {
            bail!("{} is not a worktree of this project", wt.display());
        }
        let mut c = program();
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
        self.object(rev, "commit").await
    }
    /// Only Git 2.30 and later let `rev-parse` be told where the options end.
    async fn object(&self, rev: &str, kind: &str) -> Result<String> {
        anyhow::ensure!(!rev.starts_with('-'), "{rev} names no version");
        self.git(&["rev-parse", "--verify", &format!("{rev}^{{{kind}}}")]).await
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
        let o = self.wt_out(wt, &a, Some(crate::lang::english(message).as_bytes())).await?;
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
        let Ok(dir) = self.common_dir().await else { return vec![] };
        let all = std::fs::read_dir(dir.join("worktrees")).into_iter().flatten().flatten().map(|e| e.path());
        // Written by Git, out of reach for agents.
        let at = |d: &Path| Some(Path::new(std::fs::read_to_string(d.join("gitdir")).ok()?.trim()).parent()?.to_path_buf());
        all.filter_map(|d| at(&d).filter(|wt| wt.starts_with(ours)).map(|wt| (d, wt))).collect()
    }

    async fn common_dir(&self) -> Result<PathBuf> {
        Ok(self.root.join(self.git(&["rev-parse", "--git-common-dir"]).await?))
    }

    /// Locks that a Git process left in our own worktrees and branches when it was ended by force.
    pub async fn stale_locks(&self, ours: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> =
            self.own_worktrees(ours).await.iter().flat_map(|(d, _)| ["index.lock", "HEAD.lock"].map(|l| d.join(l))).collect();
        if let Ok(d) = self.common_dir().await {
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
        let index = wt.join(self.wt(wt, &["rev-parse", "--git-path", "index"]).await?);
        let copy = PathBuf::from(format!("{}.view-{}", index.display(), crate::model::new_id("i")));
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

    /// A file as it was in one version.
    pub async fn blob(&self, rev: &str, path: &str) -> Result<Vec<u8>> {
        self.present()?;
        let mut c = self.cmd(&["cat-file", "blob", &format!("{rev}:{path}")]);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        let o = tokio::time::timeout(Duration::from_secs(60), c.output()).await??;
        anyhow::ensure!(o.status.success(), tr!("there is no file {0}", path));
        Ok(o.stdout)
    }

    pub async fn is_ancestor(&self, a: &str, b: &str) -> Result<bool> {
        let o = self.try_git(&["merge-base", "--is-ancestor", a, b]).await?;
        match o.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => bail!("git merge-base failed: {}", one_of(&o)),
        }
    }

    /// The newest state of what the user has: the tip of a branch, or what is in the folder right now.
    pub async fn base(&self, branch: &str) -> Result<String> {
        if let Some(f) = &self.folder {
            return self.snapshot(f).await;
        }
        self.head(&format!("refs/heads/{branch}")).await
    }

    /// Bring reviewed commit `rev` into `base`. The user's files are only touched
    /// when `base` is checked out, and git refuses if that would lose local edits.
    pub async fn land(&self, base: &str, rev: &str, message: &str) -> Result<String> {
        let before = self.base(base).await?;
        if !self.is_ancestor(&before, rev).await? {
            bail!(tr!("the branch {0} has changed since you looked at the result", base));
        }
        let tree = self.object(rev, "tree").await?;
        let commit = {
            let mut a = self.author().await?;
            a.extend(["commit-tree", &tree, "-p", &before, "-p", rev, "-F", "-"]);
            let o = run(self.cmd(&a), Some(message.as_bytes())).await?;
            if !o.ok {
                bail!("git commit-tree failed: {}", one_of(&o));
            }
            o.stdout.trim().to_string()
        };
        if let Some(f) = &self.folder {
            self.put_out(f, &before, &commit).await?;
            self.git(&["update-ref", "-m", "rolica: finish", &format!("refs/heads/{base}"), &commit, &before]).await?;
        } else if self.current_branch().await?.as_deref() == Some(base) {
            let o = self.try_git(&["merge", "--ff-only", "-q", &commit]).await?;
            if !o.ok {
                bail!(tr!(
                    "the project folder has uncommitted changes in the files of this result; commit them or put them aside, then take it again. Git says: {0}",
                    one_of(&o)
                ));
            }
        } else {
            self.git(&["update-ref", "-m", "rolica: merge", &format!("refs/heads/{base}"), &commit, &before]).await?;
        }
        if self.head(&format!("refs/heads/{base}")).await? != commit {
            bail!(tr!("the project switched to another branch just now; check which branch is open, then take the result again"));
        }
        Ok(commit)
    }
}

// ---- ordinary folders -------------------------------------------------------

/// Files larger than this are not copied for agents; they read the original.
const BIG: u64 = 100 << 20;
/// Beyond this a folder is no project but a disk.
const MOST_FILES: usize = 60_000;
const MOST_BYTES: u64 = 4 << 30;
/// Made by programs and made again by them. Copying these takes long and helps nobody.
const JUNK: &[&str] = &["node_modules", ".venv", "venv", "__pycache__", ".DS_Store", "Thumbs.db", "desktop.ini", "$RECYCLE.BIN", ".Trash"];
/// Where Git keeps what it knows about the user's folder, apart from the index of `root` itself.
const FOLDER_INDEX: &str = "folder-index";
const LEFT_OUT: &str = "rolica-left-out";

/// What of a folder stays out of the copies: large files, and repositories that lie in it.
#[derive(Default)]
struct Survey {
    files: usize,
    bytes: u64,
    out: Vec<String>,
}

fn survey(root: &Path, dir: &Path, s: &mut Survey) -> Result<()> {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name());
        let name = name.to_string_lossy();
        if name == ".git" || JUNK.contains(&&*name) {
            continue;
        }
        let Ok(meta) = path.symlink_metadata() else { continue };
        let rel = || path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if meta.is_dir() {
            match path.join(".git").exists() {
                true => s.out.push(format!("{}/", rel())),
                false => survey(root, &path, s)?,
            }
        } else if meta.len() > BIG {
            s.out.push(rel());
        } else {
            s.files += 1;
            s.bytes += if meta.is_file() { meta.len() } else { 0 };
            if s.files > MOST_FILES || s.bytes > MOST_BYTES {
                bail!(tr!(
                    "this folder is too large for a team to work in (more than {0} files or {1} GB); choose a smaller folder inside it",
                    MOST_FILES,
                    MOST_BYTES >> 30
                ));
            }
        }
    }
    Ok(())
}

/// A line for Git's exclude file that means exactly this path.
fn exclude_line(path: &str) -> String {
    let mut s = String::from("/");
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | '\\' | ' ') {
            s.push('\\');
        }
        s.push(c);
    }
    s
}

impl Repo {
    /// An empty repository on this branch. Git before 2.28 cannot name it while it makes one.
    async fn init(&self, branch: &str) -> Result<()> {
        let o = run(self.cmd(&["init", "-q"]), None).await?;
        anyhow::ensure!(o.ok, "git init failed: {}", one_of(&o));
        self.git(&["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")]).await.map(|_| ())
    }

    /// Prepare Rolica's own repository for a folder.
    pub async fn open_folder(&self) -> Result<()> {
        let folder = self.folder.as_ref().context("not a folder")?;
        anyhow::ensure!(folder.is_dir(), tr!("there is no folder {0}", folder.display()));
        if !self.root.join(".git/HEAD").exists() {
            std::fs::create_dir_all(&self.root)?;
            self.init(FOLDER_BRANCH).await?;
            for (k, v) in [
                // The user's own Git settings are about their repositories. Here every file must come back as it was.
                ("core.excludesFile", "rolica-none"),
                ("core.attributesFile", "rolica-none"),
                ("core.autocrlf", "false"),
                ("core.safecrlf", "false"),
                ("core.longpaths", "true"),
                ("user.name", "Rolica"),
                ("user.email", "rolica@localhost"),
            ] {
                self.git(&["config", k, v]).await?;
            }
        }
        self.snapshot(folder).await.map(|_| ())
    }

    /// Git on the user's folder, with its data kept in our repository.
    async fn folder_git(&self, folder: &Path, args: &[&str]) -> Result<Out> {
        let git = self.root.join(".git");
        let mut c = program();
        c.args(SAFE).args(["-c", "core.bare=false"]).args(args).current_dir(folder);
        c.env("GIT_DIR", &git).env("GIT_WORK_TREE", folder).env("GIT_INDEX_FILE", git.join(FOLDER_INDEX));
        run(c, None).await
    }

    /// Record what is in the folder now, if anything changed since the last time.
    async fn snapshot(&self, folder: &Path) -> Result<String> {
        self.present()?;
        let git = self.root.join(".git");
        let at = folder.to_path_buf();
        let found = tokio::task::spawn_blocking(move || {
            let mut s = Survey::default();
            survey(&at, &at, &mut s).map(|_| s)
        })
        .await??;
        let lines: String = JUNK.iter().map(|j| format!("{j}\n")).chain(found.out.iter().map(|p| format!("{}\n", exclude_line(p)))).collect();
        std::fs::create_dir_all(git.join("info"))?;
        std::fs::write(git.join("info/exclude"), lines)?;
        std::fs::write(git.join(LEFT_OUT), found.out.join("\n"))?;
        let _ = std::fs::remove_file(git.join(format!("{FOLDER_INDEX}.lock"))); // the caller holds the lock of this project
        let o = self.folder_git(folder, &["add", "-A", "--ignore-errors", "--", "."]).await?;
        // One means that some files could not be read, such as those another program has open.
        if !o.ok && o.code != Some(1) {
            bail!("git add failed: {}", one_of(&o));
        }
        let tree = self.folder_git(folder, &["write-tree"]).await?;
        anyhow::ensure!(tree.ok, "git write-tree failed: {}", one_of(&tree));
        let tree = tree.stdout.trim();
        let tip = format!("refs/heads/{FOLDER_BRANCH}");
        let old = self.head(&tip).await.ok();
        if let Some(old) = &old
            && self.git(&["rev-parse", &format!("{old}^{{tree}}")]).await? == tree
        {
            return Ok(old.clone());
        }
        let mut a = vec!["commit-tree", tree, "-m", "What was in the folder"];
        if let Some(old) = &old {
            a.extend(["-p", old]);
        }
        let commit = self.git(&a).await?;
        self.git(&["update-ref", &tip, &commit]).await?;
        Ok(commit)
    }

    /// Paths of the folder that agents do not have in their copies.
    pub fn left_out(&self) -> Vec<String> {
        let s = std::fs::read_to_string(self.root.join(".git").join(LEFT_OUT)).unwrap_or_default();
        if self.folder.is_some() { s.lines().map(String::from).collect() } else { vec![] }
    }

    /// Turn the user's folder from commit `from`, which it matches, into commit `to`.
    async fn put_out(&self, folder: &Path, from: &str, to: &str) -> Result<()> {
        let added = self.git(&["diff", "--name-only", "-z", "--no-renames", "--diff-filter=A", from, to]).await?;
        // Git would overwrite what it was told to leave out.
        let there: Vec<&str> = added.split('\0').filter(|f| !f.is_empty() && folder.join(f).symlink_metadata().is_ok()).take(5).collect();
        if !there.is_empty() {
            bail!(tr!("the folder already has: {0}. Rename them or put them aside, then try again", there.join(", ")));
        }
        let o = self.folder_git(folder, &["read-tree", "-m", "-u", from, to]).await?;
        if !o.ok {
            bail!(tr!("a file in the folder was just changed or is open in another program; close it and try again. Git says: {0}", one_of(&o)));
        }
        Ok(())
    }

    /// A commit that takes `merged` back out of `base`, or the files that changed too much since then.
    /// `dir` is a place for a temporary worktree.
    pub async fn take_back(&self, base: &str, merged: &str, dir: &Path) -> Result<std::result::Result<String, Vec<String>>> {
        let tip = self.base(base).await?;
        self.add_worktree(dir, "", &tip).await?;
        let r = async {
            let mut a = self.author().await?;
            a.extend(["revert", "--no-edit", "-m", "1", "--end-of-options", merged]);
            let o = self.wt_out(dir, &a, None).await?;
            if o.ok {
                return Ok(Ok(self.wt_head(dir).await?));
            }
            let files: Vec<String> = self.wt(dir, &["diff", "--name-only", "--diff-filter=U"]).await?.lines().map(String::from).collect();
            anyhow::ensure!(!files.is_empty(), "git revert failed: {}", one_of(&o));
            Ok(Err(files))
        }
        .await;
        let _ = self.remove_worktree(dir).await;
        r
    }
}

/// Make a new repository with a first commit.
pub async fn create(root: &Path, name: &str) -> Result<()> {
    let r = Repo::new(root);
    r.init("main").await?;
    std::fs::write(root.join("README.md"), format!("# {name}\n"))?;
    r.git(&["add", "README.md"]).await?;
    let mut a = r.author().await?;
    a.extend(["commit", "-q", "-m", "First commit"]);
    r.git(&a).await?;
    Ok(())
}

/// The repository that a folder is part of, if any. One that ignores the folder, or that is still
/// empty, only happens to lie around it.
pub async fn around(path: &Path) -> Option<PathBuf> {
    let ask = async |args: &[&str]| {
        // Here the search through the parent folders is wanted.
        let mut c = Repo::new(path).cmd(args);
        c.env_remove("GIT_CEILING_DIRECTORIES");
        run(c, None).await.ok().filter(|o| o.ok).map(|o| o.stdout.trim().to_string())
    };
    let root = PathBuf::from(ask(&["rev-parse", "--show-toplevel"]).await.filter(|r| !r.is_empty())?);
    let itself = crate::os::real(&root).ok() == crate::os::real(path).ok();
    if !itself && (ask(&["check-ignore", "-q", "."]).await.is_some() || ask(&["rev-parse", "-q", "--verify", "HEAD"]).await.is_none()) {
        return None;
    }
    Some(root)
}

fn one_of(o: &Out) -> String {
    let s = if o.stderr.trim().is_empty() { &o.stdout } else { &o.stderr };
    s.trim().chars().take(600).collect()
}

/// Locate the repository that contains `path`, refusing linked worktrees.
pub async fn discover(path: &Path) -> Result<(PathBuf, String)> {
    // Here the search through the parent folders is wanted.
    let mut c = Repo::new(path).cmd(&["rev-parse", "--show-toplevel"]);
    c.env_remove("GIT_CEILING_DIRECTORIES");
    let o = run(c, None).await?;
    if !o.ok {
        bail!(tr!("{0} is not a Git repository; run `git init` and make a first commit", path.display()));
    }
    let root = PathBuf::from(o.stdout.trim());
    let r = Repo::new(&root);
    if root.join(r.git(&["rev-parse", "--git-dir"]).await?) != r.common_dir().await? {
        bail!(tr!("{0} is a secondary worktree; add the project's main folder instead", root.display()));
    }
    let Some(branch) = r.current_branch().await? else {
        bail!(tr!("{0} is on no branch; switch to the branch that should receive the work", root.display()));
    };
    if r.head("HEAD").await.is_err() {
        bail!(tr!("{0} has no commit yet; make a first one", root.display()));
    }
    Ok((root, branch))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name that is awkward for Git, as far as the system allows one.
    const ODD: &str = if cfg!(windows) { "trong/b [1].txt" } else { "trong/b *.txt" };

    fn folder() -> (tempfile::TempDir, Repo) {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("Ảnh cưới");
        std::fs::create_dir_all(f.join("trong")).unwrap();
        std::fs::write(f.join("a.txt"), "a\r\n").unwrap();
        std::fs::write(f.join(ODD), "b").unwrap();
        let r = Repo { root: t.path().join("history"), skip: vec![], folder: Some(f) };
        (t, r)
    }

    #[tokio::test]
    async fn a_folder_gets_results_and_gives_them_back() {
        let (t, r) = folder();
        let f = r.folder.clone().unwrap();
        r.open_folder().await.unwrap();
        let base = r.base("main").await.unwrap();
        assert_eq!(r.base("main").await.unwrap(), base, "nothing changed");
        let wt = t.path().join("w1");
        r.add_worktree(&wt, "rolica/1", &base).await.unwrap();
        assert_eq!(std::fs::read(wt.join("a.txt")).unwrap(), b"a\r\n");
        std::fs::write(wt.join("a.txt"), "new").unwrap();
        std::fs::write(wt.join("c.txt"), "c").unwrap();
        std::fs::remove_file(wt.join(ODD)).unwrap();
        let rev = r.commit_all(&wt, "work").await.unwrap().unwrap();

        // The user changed something in between: that must come first.
        std::fs::write(f.join("mine.txt"), "mine").unwrap();
        assert!(r.land("main", &rev, "done").await.is_err());
        let base = r.base("main").await.unwrap();
        assert!(r.merge_into(&wt, &base, "sync", false).await.unwrap().is_empty());
        let rev = r.wt_head(&wt).await.unwrap();
        let done = r.land("main", &rev, "done").await.unwrap();
        assert_eq!(std::fs::read_to_string(f.join("a.txt")).unwrap(), "new");
        assert!(f.join("c.txt").exists() && f.join("mine.txt").exists() && !f.join("trong").exists());

        std::fs::write(f.join("later.txt"), "x").unwrap();
        let back = r.take_back("main", &done, &t.path().join("undo")).await.unwrap().unwrap();
        r.land("main", &back, "undo").await.unwrap();
        assert_eq!(std::fs::read(f.join("a.txt")).unwrap(), b"a\r\n");
        assert!(!f.join("c.txt").exists() && f.join("mine.txt").exists() && f.join("later.txt").exists() && f.join(ODD).exists());

        // What the user changed since cannot be undone without them.
        std::fs::write(f.join("a.txt"), "again").unwrap();
        let again = r.take_back("main", &r.head("main").await.unwrap(), &t.path().join("undo")).await.unwrap();
        assert_eq!(again.unwrap_err(), ["a.txt"]);
    }

    #[tokio::test]
    async fn what_stays_out_of_the_copies() {
        let (_t, r) = folder();
        let f = r.folder.clone().unwrap();
        std::fs::File::create(f.join("trong/film [1].mkv")).unwrap().set_len(BIG + 1).unwrap();
        std::fs::create_dir_all(f.join("code/.git")).unwrap();
        std::fs::create_dir_all(f.join("node_modules/x")).unwrap();
        std::fs::write(f.join("node_modules/x/y"), "").unwrap();
        r.open_folder().await.unwrap();
        let mut out = r.left_out();
        out.sort();
        assert_eq!(out, ["code/", "trong/film [1].mkv"]);
        let files = r.git(&["ls-tree", "-r", "--name-only", "-z", "main"]).await.unwrap();
        assert_eq!(files.split('\0').filter(|f| !f.is_empty()).collect::<Vec<_>>(), ["a.txt", ODD]);
        // A result of the same name never replaces it.
        let wt = _t.path().join("w");
        r.add_worktree(&wt, "x", "main").await.unwrap();
        std::fs::write(wt.join("trong/film [1].mkv"), "small").unwrap();
        r.wt(&wt, &["add", "-f", "-A"]).await.unwrap();
        let rev = r.commit_all(&wt, "w").await.unwrap().unwrap();
        assert!(r.land("main", &rev, "m").await.unwrap_err().to_string().contains("film [1].mkv"));
    }
}
