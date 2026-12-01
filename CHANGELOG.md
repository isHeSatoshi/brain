# Changelog

All notable changes to Brain are documented here.

## [0.3.0] - 2026-12-01

### Added
- **Self-improving Dream engine:** Automatic idle-time memory consolidation and habit learning (strictly read-only, zero extra API keys). Reviews recent conversations and dictations to deduplicate `memory.md`, distill recurring workflows into reusable playbooks in `skills.md`, record an auditable changelog in `dreams.md`, and support one-click **Revert last** rollback. Triggerable automatically every N turns, from **Settings → Memory**, by saying *"dream"*, or via `brain dream`.
- **Persistent markdown memory, playbooks & custom instructions:** Plain-markdown `memory.md`, `skills.md`, and `instructions.md` editable in **Settings → Memory**, injected into every agent CLI (`--append-system-prompt` for Factory Droid and Claude Code, first-turn context preamble for Codex and Gemini).
- **Recoverable safety guardrails:** Always-appended safety rules for write-capable runs instructing agents to use Trash instead of permanent deletion and preserve user work before overwriting.
- **Optional spoken replies & hands-free follow-up:** Off by default and toggleable in **Settings → Voice**. Cross-platform zero-dependency TTS (`say` on macOS, Windows SAPI, `spd-say`/`espeak-ng` on Linux, Web Speech fallback) with instant interruption via `Esc` or summon, plus optional conversational follow-up listening.
- **Live step timelines:** Running and completed cards track every tool step and show collapsible `Worked 14s · 6 steps` summaries.
- **Ambient context bar:** Displays detected git repo/branch or active app when summoned, with one-click **Plan** mode and **Screen** capture buttons.
- **Upgraded Threads panel:** Instant search, active running tasks section, saved turn transcripts in `~/.config/brain/threads/`, continue by voice or text, fork, and delete.
- **Paste last dictation:** Global shortcut (`Ctrl+Alt+V` / `⌥⇧V`), CLI command (`brain paste-last`), tray action, and persistent dictation history.
- **Update checker & readiness diagnostics:** Check GitHub Releases from **Settings → General**, plus desktop helper readiness checks and clickable starter examples in **Get started**.
- **CLI version flag:** `brain --version` prints the installed version.
- **CI workflow:** Automated frontend typecheck/build, Rust tests, and Clippy lint checks across Linux, macOS, and Windows.

### Fixed
- **Hyprland focus & hit-testing:** Idle HUD no longer steals keyboard focus while remaining clickable, and resizes smoothly off the GTK main thread without race conditions.
- **Terminal handoff quoting:** Properly shell-quotes session IDs when resuming sessions in external terminals.
- **Lock-free audio level polling:** Audio level updates use atomics so waveform polling never contends with mic open/close, and zero-channel input devices fail cleanly with a clear message.
- **Multi-word filler cleanup:** Speech cleanup now strips multi-word fillers like *"you know"* and *"I mean"* properly.
- **Droid tool step formatting:** Fixed duplicate concatenation when both `parameters` and `input` appear in `tool_call` events.
- **Crash-safe persistence:** Settings, memory, instructions, threads, and dictations use atomic writes.
- **Markdown link sanitization:** Blocks `javascript:` and `data:` link schemes in rendered cards.

## [0.2.3] - 2026-11-27
- Model and reasoning effort dropdowns per agent.

## [0.2.2] - 2026-11-27
- Keep the idle HUD from taking keyboard focus on Hyprland.

## [0.2.1] - 2026-11-27
- Full access by default; settings window tiles like other apps.

## [0.2.0] - 2026-11-27
- Cloud speech-to-text through existing agent CLI logins (Factory, Claude, ChatGPT).

## [0.1.0] - 2026-11-27
- Initial release of Brain.
