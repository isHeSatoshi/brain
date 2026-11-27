use serde::Serialize;
use std::process::Command;

use crate::platform::hide_console;

/// Git-backed safety net taken before a write-capable run; nothing in the repo is touched to create it.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub repo: String,
    pub commit: String,
    pub untracked: Vec<String>,
}

fn git(repo: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new("git");
    hide_console(&mut c);
    let out = c.arg("-C").arg(repo).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn untracked(repo: &str) -> Vec<String> {
    git(repo, &["ls-files", "--others", "--exclude-standard"])
        .map(|s| s.lines().map(String::from).collect())
        .unwrap_or_default()
}

pub fn take(cwd: &str) -> Option<Snapshot> {
    let repo = git(cwd, &["rev-parse", "--show-toplevel"])?;
    // `stash create` records tracked changes without modifying the worktree; empty output means clean.
    let commit = git(&repo, &["stash", "create"])
        .filter(|s| !s.is_empty())
        .or_else(|| git(&repo, &["rev-parse", "HEAD"]))?;
    Some(Snapshot { untracked: untracked(&repo), repo, commit })
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub changed: Vec<String>,
    pub created: Vec<String>,
}

pub fn preview(s: &Snapshot) -> Preview {
    let changed = git(&s.repo, &["diff", "--name-only", &s.commit])
        .map(|o| o.lines().map(String::from).collect())
        .unwrap_or_default();
    let created = untracked(&s.repo).into_iter().filter(|f| !s.untracked.contains(f)).collect();
    Preview { changed, created }
}

/// Restores tracked files to the snapshot and removes only files the run newly created.
pub fn restore(s: &Snapshot) -> Result<Preview, String> {
    let p = preview(s);
    if !p.changed.is_empty() {
        git(&s.repo, &["restore", "--source", &s.commit, "--worktree", "--", "."]).ok_or("git restore failed")?;
    }
    for f in &p.created {
        let _ = std::fs::remove_file(std::path::Path::new(&s.repo).join(f));
    }
    Ok(p)
}
