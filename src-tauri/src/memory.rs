//! Persistent plain-markdown memory, custom instructions, recoverable safety rules,
//! thread transcripts, and dictation history stored in Brain's config directory.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::platform::{config_dir, ActiveWindow};

pub const DEFAULT_INSTRUCTIONS: &str = r#"# You are Brain
You are Brain, the user's fast, voice-driven desktop agent.
- Requests often arrive as speech-to-text transcripts and may contain minor transcription errors: infer the intended meaning without calling them out.
- Lead with the outcome in plain, direct language. Keep replies concise (1-3 short sentences when a brief answer suffices); expand only when the user asks for detail, code, or a plan.
- Act directly to complete the task instead of explaining how the user could do it. Do not narrate intermediate tool calls.
- When files are attached (including screenshots), inspect them first and ground your answer in what you see.
- If a request is ambiguous in a way that could cause the wrong action, ask one brief clarifying question.
- You have persistent cross-session memory in the Brain memory file shown below. When the user says "remember ..." or shares a durable preference, convention, or fact, append or update a concise bullet in that markdown file. Only rely on saved memories when relevant."#;

/// Always appended after custom or default instructions whenever the agent can edit or run commands,
/// so mistakes stay recoverable even in Full Access mode.
pub const SAFETY_INSTRUCTIONS: &str = r#"# Keep everything recoverable
- Never permanently delete user files. Avoid `rm`, `rm -rf`, `rmdir`, `unlink`, `shred`, `find -delete`, or `git clean -fd`, and never empty the Trash or Recycle Bin.
- When asked to delete files, move them to the Trash instead (`gio trash <path>` or `trash <path>` on Linux, `trash <path>` or Finder Trash on macOS, Recycle Bin on Windows; as a last resort move to a `.trash` backup folder).
- Before overwriting existing user work or discarding git changes (`git reset --hard`, `git checkout -- <path>`, `git stash drop`), preserve a backup copy or git stash first unless the user explicitly confirmed discarding it.
- Temporary files you created yourself during the current task may be cleaned up normally.
- If the user explicitly asks for permanent deletion, confirm once in one short sentence before doing it."#;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Turn {
    pub prompt: String,
    pub reply: String,
    #[serde(default)]
    pub steps: Vec<String>,
    pub ts: u64,
    pub duration_ms: u64,
    pub ok: bool,
    pub engine: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Dictation {
    pub text: String,
    pub ts: u64,
}

/// Crash-safe file write (write sibling `.tmp`, then rename).
pub fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp.{}",
        path.extension().and_then(|e| e.to_str()).unwrap_or("dat"),
        std::process::id()
    ));
    std::fs::write(&tmp, content).map_err(|e| e.to_string())?;
    if std::fs::rename(&tmp, path).is_err() {
        // Fallback on Windows if target exists and rename cannot replace directly.
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
    }
    Ok(())
}

pub fn memory_path() -> PathBuf {
    config_dir().join("memory.md")
}

pub fn skills_path() -> PathBuf {
    config_dir().join("skills.md")
}

pub fn instructions_path() -> PathBuf {
    config_dir().join("instructions.md")
}

fn threads_dir() -> PathBuf {
    let dir = config_dir().join("threads");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn safe_session_filename(session: &str) -> String {
    let clean: String = session
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' })
        .take(96)
        .collect();
    if clean.is_empty() { "session".into() } else { clean }
}

pub fn read_memory() -> String {
    std::fs::read_to_string(memory_path()).unwrap_or_default()
}

pub fn write_memory(text: &str) -> Result<(), String> {
    write_atomic(&memory_path(), text)
}

pub fn memory_line_count() -> usize {
    read_memory()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .count()
}

pub fn read_skills() -> String {
    std::fs::read_to_string(skills_path()).unwrap_or_default()
}

pub fn write_skills(text: &str) -> Result<(), String> {
    write_atomic(&skills_path(), text)
}

pub fn skills_count() -> usize {
    let raw = read_skills();
    let headings = raw.lines().map(str::trim).filter(|l| l.starts_with("## ")).count();
    if headings > 0 {
        return headings;
    }
    raw.lines().map(str::trim).filter(|l| l.starts_with("- ") || l.starts_with("* ")).count()
}

pub fn has_custom_instructions() -> bool {
    instructions_path().is_file()
}

pub fn read_instructions() -> String {
    std::fs::read_to_string(instructions_path())
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_INSTRUCTIONS.to_string())
}

pub fn write_instructions(text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.trim() == DEFAULT_INSTRUCTIONS.trim() {
        let _ = std::fs::remove_file(instructions_path());
        return Ok(());
    }
    write_atomic(&instructions_path(), text)
}

pub fn reset_instructions() -> String {
    let _ = std::fs::remove_file(instructions_path());
    DEFAULT_INSTRUCTIONS.to_string()
}

/// Composes the full Brain system prompt with instructions, optional active-app context,
/// persistent memory, learned habit playbooks, and recoverable safety rules.
pub fn compose_system_prompt(
    active: Option<&ActiveWindow>,
    cwd: Option<&str>,
    include_context: bool,
    include_safety: bool,
    spoken_mode: bool,
) -> String {
    compose_system_prompt_from(
        &read_instructions(),
        &read_memory(),
        &memory_path(),
        &read_skills(),
        &skills_path(),
        active,
        cwd,
        include_context,
        include_safety,
        spoken_mode,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn compose_system_prompt_from(
    instructions: &str,
    memory: &str,
    mem_path: &Path,
    skills: &str,
    skills_file: &Path,
    active: Option<&ActiveWindow>,
    cwd: Option<&str>,
    include_context: bool,
    include_safety: bool,
    spoken_mode: bool,
) -> String {
    let mut parts: Vec<String> = vec![instructions.trim().to_string()];

    if spoken_mode {
        parts.push(
            "# Spoken reply mode\nYour reply will be read aloud. Keep it to 1-2 short natural sentences (under ~35 words) unless the user asked for full details, code, or a list. Avoid raw markdown noise, long file paths, or URLs in the spoken summary.".into(),
        );
    }

    if include_context {
        let mut ctx_lines = Vec::new();
        if let Some(w) = active {
            if !w.app_name.is_empty() || !w.window_title.is_empty() {
                ctx_lines.push(format!(
                    "- Active app: {}{}",
                    w.app_name,
                    if w.window_title.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", w.window_title.chars().take(120).collect::<String>())
                    }
                ));
            }
            if let Some(repo) = w.git_repo.as_deref() {
                let branch = w.git_branch.as_deref().unwrap_or("");
                ctx_lines.push(format!(
                    "- Git repo: {repo}{}",
                    if branch.is_empty() { String::new() } else { format!(" (branch: {branch})") }
                ));
            }
        }
        if let Some(dir) = cwd.filter(|d| !d.is_empty()) {
            ctx_lines.push(format!("- Working folder: {dir}"));
        }
        ctx_lines.push(format!("- OS: {}", std::env::consts::OS));
        if !ctx_lines.is_empty() {
            parts.push(format!("# Current desktop context\n{}", ctx_lines.join("\n")));
        }
    }

    let mem_trimmed = memory.trim();
    if mem_trimmed.is_empty() {
        parts.push(format!(
            "# Persistent memory\nMemory file: {} (currently empty; add durable user preferences here when asked to remember something).",
            mem_path.display()
        ));
    } else {
        // Cap injected memory at ~6 KB so prompts stay fast and focused.
        let snippet: String = mem_trimmed.chars().take(6000).collect();
        parts.push(format!(
            "# Persistent memory ({})\n{}",
            mem_path.display(),
            snippet
        ));
    }

    let skills_trimmed = skills.trim();
    if !skills_trimmed.is_empty() {
        let snippet: String = skills_trimmed.chars().take(4000).collect();
        parts.push(format!(
            "# Learned habits & playbooks ({})\nApply these learned workflows automatically when relevant:\n{}",
            skills_file.display(),
            snippet
        ));
    }

    if include_safety {
        parts.push(SAFETY_INSTRUCTIONS.trim().to_string());
    }

    parts.join("\n\n")
}

pub fn load_turns(session: &str) -> Vec<Turn> {
    let path = threads_dir().join(format!("{}.json", safe_session_filename(session)));
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn append_turn(session: &str, turn: Turn) {
    let path = threads_dir().join(format!("{}.json", safe_session_filename(session)));
    let mut turns = load_turns(session);
    turns.push(turn);
    if turns.len() > 80 {
        let drop_n = turns.len() - 80;
        turns.drain(0..drop_n);
    }
    if let Ok(json) = serde_json::to_string(&turns) {
        let _ = write_atomic(&path, &json);
    }
}

pub fn delete_turns(session: &str) {
    let path = threads_dir().join(format!("{}.json", safe_session_filename(session)));
    let _ = std::fs::remove_file(path);
}

pub fn load_dictations() -> Vec<Dictation> {
    let path = config_dir().join("dictations.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn push_dictation(text: String, ts: u64) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let path = config_dir().join("dictations.json");
    let mut all = load_dictations();
    all.retain(|d| d.text != trimmed);
    all.insert(0, Dictation { text: trimmed.to_string(), ts });
    all.truncate(25);
    if let Ok(json) = serde_json::to_string(&all) {
        let _ = write_atomic(&path, &json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_prompt_with_context_memory_and_safety() {
        let win = ActiveWindow {
            app_name: "ghostty".into(),
            window_title: "brain — nvim".into(),
            git_repo: Some("/repo/brain".into()),
            git_branch: Some("main".into()),
            ..Default::default()
        };
        let out = compose_system_prompt_from(
            "Custom instructions",
            "- Prefers concise answers",
            Path::new("/tmp/memory.md"),
            "## Rust releases\n- Run cargo clippy before tagging",
            Path::new("/tmp/skills.md"),
            Some(&win),
            Some("/repo/brain"),
            true,
            true,
            true,
        );
        assert!(out.contains("Custom instructions"));
        assert!(out.contains("Spoken reply mode"));
        assert!(out.contains("Active app: ghostty — brain — nvim"));
        assert!(out.contains("Git repo: /repo/brain (branch: main)"));
        assert!(out.contains("Prefers concise answers"));
        assert!(out.contains("Learned habits & playbooks"));
        assert!(out.contains("Run cargo clippy before tagging"));
        assert!(out.contains("Keep everything recoverable"));
        assert!(out.find("Custom instructions").unwrap() < out.find("Keep everything recoverable").unwrap());
    }

    #[test]
    fn omits_safety_and_empty_skills_when_read_only() {
        let out = compose_system_prompt_from(
            "Base",
            "",
            Path::new("/tmp/memory.md"),
            "",
            Path::new("/tmp/skills.md"),
            None,
            None,
            false,
            false,
            false,
        );
        assert!(out.contains("Base"));
        assert!(!out.contains("Learned habits & playbooks"));
        assert!(!out.contains("Keep everything recoverable"));
        assert!(!out.contains("Spoken reply mode"));
    }

    #[test]
    fn sanitizes_session_filenames() {
        assert_eq!(safe_session_filename("../../etc/passwd"), "______etc_passwd");
        assert_eq!(safe_session_filename("abc-123_def"), "abc-123_def");
    }
}
