//! Background self-improvement ("Dream") engine inspired by OpenClaw Dreaming and Hermes Agent.
//!
//! Periodically (when idle after enough turns) or on demand, Brain reviews recent conversations,
//! tool steps, and dictation habits in strict read-only mode to:
//! 1. Consolidate & deduplicate `memory.md` (facts, preferences, absolute dates).
//! 2. Distill recurring habits & successful workflows into reusable playbooks in `skills.md`.
//! 3. Append a transparent audit entry to `dreams.md` (Dream Diary) with one-click rollback.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::memory::{self, Dictation, Turn};
use crate::platform::config_dir;

const TWELVE_HOURS_SECS: u64 = 12 * 3600;
const MAX_DIARY_ENTRIES: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DreamState {
    pub last_dream_ts: u64,
    pub turns_since_dream: u32,
    pub total_dreams: u32,
    pub last_summary: String,
    pub running: bool,
    pub can_revert: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct DreamOutput {
    pub memory: String,
    pub skills: String,
    pub diary: String,
}

fn state_path() -> PathBuf {
    config_dir().join("dream_state.json")
}

pub fn diary_path() -> PathBuf {
    config_dir().join("dreams.md")
}

fn prev_memory_path() -> PathBuf {
    config_dir().join("memory.prev.md")
}

fn prev_skills_path() -> PathBuf {
    config_dir().join("skills.prev.md")
}

pub fn load_state() -> DreamState {
    let mut s: DreamState = std::fs::read_to_string(state_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    // Never stick in `running = true` across restarts.
    s.running = false;
    s.can_revert = prev_memory_path().is_file() || prev_skills_path().is_file();
    s
}

pub fn save_state(state: &DreamState) {
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = memory::write_atomic(&state_path(), &json);
    }
}

pub fn read_diary() -> String {
    std::fs::read_to_string(diary_path()).unwrap_or_default()
}

/// Decides whether an automatic background dream cycle should kick off while Brain is idle.
pub fn should_auto_dream(state: &DreamState, now_secs: u64, enabled: bool, threshold: u32) -> bool {
    if !enabled || state.running {
        return false;
    }
    let min_turns = threshold.max(2);
    if state.turns_since_dream >= min_turns {
        return true;
    }
    state.turns_since_dream >= 2 && now_secs.saturating_sub(state.last_dream_ts) >= TWELVE_HOURS_SECS
}

/// Collects recent conversation turns across saved threads, newest last, for dream consolidation.
pub fn collect_recent_turns(session_ids: &[String], since_ts: u64, max_turns: usize) -> Vec<Turn> {
    let mut all = Vec::new();
    for sid in session_ids.iter().take(25) {
        for t in memory::load_turns(sid) {
            if t.ts > since_ts {
                all.push(t);
            }
        }
    }
    all.sort_by_key(|t| t.ts);
    if all.len() > max_turns {
        let skip = all.len() - max_turns;
        all.drain(0..skip);
    }
    all
}

/// Formats UTC YYYY-MM-DD from Unix epoch seconds (Howard Hinnant civil-from-days algorithm).
pub fn format_utc_date(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Builds the read-only self-improvement consolidation prompt fed to the user's configured agent CLI.
pub fn build_dream_prompt(
    current_memory: &str,
    current_skills: &str,
    turns: &[Turn],
    dictations: &[Dictation],
    today: &str,
) -> String {
    let mut history = String::new();
    for (i, t) in turns.iter().enumerate() {
        let prompt: String = t.prompt.chars().take(280).collect();
        let reply: String = t.reply.chars().take(320).collect();
        let steps_preview = if t.steps.is_empty() {
            String::new()
        } else {
            let joined = t.steps.iter().take(6).cloned().collect::<Vec<_>>().join(" -> ");
            format!("\n  Steps ({}): {joined}", t.steps.len())
        };
        history.push_str(&format!(
            "{}. [{} | {} | {}] User: {prompt}{steps_preview}\n   Outcome: {reply}\n",
            i + 1,
            format_utc_date(t.ts),
            t.engine,
            if t.ok { "ok" } else { "error" },
        ));
    }

    let mut dict_block = String::new();
    for d in dictations.iter().take(8) {
        let snippet: String = d.text.chars().take(140).collect();
        dict_block.push_str(&format!("- {snippet}\n"));
    }

    format!(
        r###"You are running Brain's background Dream consolidation pass on {today}.
Do NOT execute any shell commands, do NOT call tools, and do NOT modify files directly.
Return ONLY a single valid JSON object with exactly three string fields: "memory", "skills", and "diary".

Your job has three phases:
1. "memory" (Semantic Memory — clean markdown bullets for memory.md):
   - Preserve accurate existing memories from CURRENT_MEMORY.
   - Extract durable facts, user preferences, coding style, tools, accounts, or recurring people/projects from RECENT_TURNS and RECENT_DICTATIONS.
   - Merge duplicates, resolve contradictions (newer evidence wins), convert relative dates ("today", "yesterday") into absolute dates using {today}, and drop trivial one-off noise.
   - Keep it lean and crisp (short `- ` bullets, grouped with brief `##` headings only if helpful, max ~60 bullets).

2. "skills" (Procedural Playbooks & Habits — clean markdown for skills.md):
   - Preserve useful existing playbooks from CURRENT_SKILLS.
   - Like a self-improving agent, distill recurring workflows, habits, and multi-step procedures that worked well into short, actionable playbooks (e.g. "## <Habit or Workflow>\n- Trigger: ...\n- Steps: ...").
   - Only add genuinely reusable habits or project workflows; if none emerged yet, keep CURRENT_SKILLS unchanged (or empty string if none exist).
   - Keep total skills concise (max ~10 short playbooks).

3. "diary" (Dream Diary entry):
   - 1-2 short plain sentences summarizing what you learned, merged, or pruned in this pass (or "No new durable habits found." if unchanged).

CURRENT_MEMORY:
```markdown
{mem}
```

CURRENT_SKILLS:
```markdown
{skills}
```

RECENT_TURNS:
{turns_text}

RECENT_DICTATIONS:
{dict_text}

Respond with ONLY the JSON object:
{{"memory": "...", "skills": "...", "diary": "..."}}"###,
        mem = current_memory.trim(),
        skills = current_skills.trim(),
        turns_text = if history.is_empty() { "(none)\n" } else { &history },
        dict_text = if dict_block.is_empty() { "(none)\n" } else { &dict_block },
    )
}

/// Extracts the `DreamOutput` JSON even if the model wraps it in markdown fences or brief prose.
pub fn parse_dream_output(raw: &str) -> Result<DreamOutput, String> {
    let trimmed = raw.trim();
    if let Ok(parsed) = serde_json::from_str::<DreamOutput>(trimmed) {
        return Ok(parsed);
    }
    // Strip markdown code fence if present.
    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            if end > start {
                if let Ok(parsed) = serde_json::from_str::<DreamOutput>(&trimmed[start..=end]) {
                    return Ok(parsed);
                }
            }
        }
    }
    Err("Dream agent did not return valid JSON consolidation output.".into())
}

/// Atomically applies a dream consolidation, backing up prior memory & skills for one-click rollback.
pub fn apply_dream(out: &DreamOutput, now_secs: u64, turns_reviewed: usize) -> Result<DreamState, String> {
    let cur_mem = memory::read_memory();
    let cur_skills = memory::read_skills();
    let _ = memory::write_atomic(&prev_memory_path(), &cur_mem);
    let _ = memory::write_atomic(&prev_skills_path(), &cur_skills);

    memory::write_memory(out.memory.trim())?;
    memory::write_skills(out.skills.trim())?;

    let date = format_utc_date(now_secs);
    let summary = out.diary.trim();
    let summary = if summary.is_empty() { "Consolidated recent memory and habits." } else { summary };
    let entry = format!("- **{date}** ({turns_reviewed} turns): {summary}");
    let existing = read_diary();
    let mut lines: Vec<&str> = existing.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.insert(0, &entry);
    lines.truncate(MAX_DIARY_ENTRIES);
    let _ = memory::write_atomic(&diary_path(), &format!("{}\n", lines.join("\n")));

    let mut state = load_state();
    state.last_dream_ts = now_secs;
    state.turns_since_dream = 0;
    state.total_dreams = state.total_dreams.saturating_add(1);
    state.last_summary = summary.to_string();
    state.running = false;
    state.can_revert = true;
    save_state(&state);
    Ok(state)
}

/// Restores `memory.md` and `skills.md` to their state right before the last Dream cycle.
pub fn revert_last_dream(now_secs: u64) -> Result<DreamState, String> {
    if !prev_memory_path().is_file() && !prev_skills_path().is_file() {
        return Err("No previous dream snapshot to restore.".into());
    }
    if let Ok(prev_mem) = std::fs::read_to_string(prev_memory_path()) {
        memory::write_memory(&prev_mem)?;
    }
    if let Ok(prev_skills) = std::fs::read_to_string(prev_skills_path()) {
        memory::write_skills(&prev_skills)?;
    }
    let _ = std::fs::remove_file(prev_memory_path());
    let _ = std::fs::remove_file(prev_skills_path());

    let date = format_utc_date(now_secs);
    let entry = format!("- **{date}**: Reverted last dream consolidation.");
    let existing = read_diary();
    let mut lines: Vec<&str> = existing.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.insert(0, &entry);
    lines.truncate(MAX_DIARY_ENTRIES);
    let _ = memory::write_atomic(&diary_path(), &format!("{}\n", lines.join("\n")));

    let mut state = load_state();
    state.can_revert = false;
    state.last_summary = "Reverted last dream consolidation.".into();
    save_state(&state);
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_dates() {
        assert_eq!(format_utc_date(0), "1970-01-01");
        assert_eq!(format_utc_date(1_764_547_200), "2025-12-01");
    }

    #[test]
    fn auto_dream_gate_respects_turns_and_elapsed_time() {
        let base = DreamState { last_dream_ts: 1_000, turns_since_dream: 4, ..Default::default() };
        assert!(!should_auto_dream(&base, 2_000, false, 5));
        assert!(!should_auto_dream(&base, 2_000, true, 5));
        // Triggers once turn threshold is met.
        let ready_turns = DreamState { turns_since_dream: 5, ..base.clone() };
        assert!(should_auto_dream(&ready_turns, 2_000, true, 5));
        // Triggers after 12h with at least 2 new turns.
        let ready_time = DreamState { turns_since_dream: 2, ..base.clone() };
        assert!(should_auto_dream(&ready_time, 1_000 + TWELVE_HOURS_SECS + 1, true, 5));
        // Never triggers while already running.
        let running = DreamState { running: true, ..ready_turns };
        assert!(!should_auto_dream(&running, 2_000, true, 5));
    }

    #[test]
    fn parses_plain_and_fenced_dream_json() {
        let plain = r###"{"memory":"- Uses pnpm","skills":"## Release\n- Run tests","diary":"Learned pnpm preference."}"###;
        let p1 = parse_dream_output(plain).unwrap();
        assert_eq!(p1.memory, "- Uses pnpm");
        assert_eq!(p1.diary, "Learned pnpm preference.");

        let fenced = "Here is the consolidated output:\n```json\n{\"memory\":\"m\",\"skills\":\"s\",\"diary\":\"d\"}\n```\n";
        let p2 = parse_dream_output(fenced).unwrap();
        assert_eq!(p2, DreamOutput { memory: "m".into(), skills: "s".into(), diary: "d".into() });

        assert!(parse_dream_output("not json at all").is_err());
    }

    #[test]
    fn builds_dream_prompt_with_turns_and_memory() {
        let turns = vec![Turn {
            prompt: "Run cargo test and clippy".into(),
            reply: "All 16 tests passed.".into(),
            steps: vec!["Bash · cargo test".into(), "Bash · cargo clippy".into()],
            ts: 1_764_547_200,
            duration_ms: 4200,
            ok: true,
            engine: "droid".into(),
        }];
        let prompt = build_dream_prompt("- Prefers Rust", "", &turns, &[], "2026-12-01");
        assert!(prompt.contains("Prefers Rust"));
        assert!(prompt.contains("Run cargo test and clippy"));
        assert!(prompt.contains("Bash · cargo clippy"));
        assert!(prompt.contains("2026-12-01"));
    }
}
