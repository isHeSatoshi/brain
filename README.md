# Brain

**Talk to your computer. Your coding agent does the work.**

Brain is a lightweight, cross-platform desktop voice bar for your existing agent CLIs. Press a shortcut anywhere, speak or type what you need, and your agent works in the background with your current app context, persistent memory, and undoable edits. You can also dictate straight into any text field.

Zero SDK bloat. Zero API keys. Zero new subscriptions. Brain runs the CLIs you already have and reuses their logins.

| Engine | CLI |
| --- | --- |
| Factory | `droid` |
| Claude Code | `claude` |
| OpenAI Codex | `codex` |
| Gemini (Antigravity) | `antigravity` |

## What it does

- **Voice & text bar anywhere:** Press `Ctrl+Shift+Space` (`⌘J` on macOS), talk or type, hit `Enter`. Keep working while your agent runs in the background.
- **Self-improving Dream loop:** While idle, Brain periodically reviews recent conversations and dictations in strict read-only mode to deduplicate and refine `memory.md`, distill your recurring habits and working workflows into reusable playbooks (`skills.md`), and log every change in a transparent Dream Diary (`dreams.md`) with one-click rollback.
- **Optional spoken replies & hands-free follow-up:** Off by default; turn it on anytime in **Settings → Voice** to hear finished replies via built-in OS voices (`say` on macOS, Windows SAPI, `spd-say`/`espeak-ng` on Linux, or Web Speech) with optional hands-free follow-up and instant `Esc`/summon interruption.
- **Live step timelines:** Watch the agent's live step count and tool calls while it works, and expand `Worked 14s · 6 steps` on any completed card to inspect every action it took.
- **Context & screen aware:** Automatically detects your active app, window title, project directory, and git branch. Click **Screen** or say *"look at my screen"* to attach a screenshot of your focused window.
- **Persistent memory, playbooks & custom instructions:** Plain markdown files (`memory.md`, `skills.md`, and `instructions.md`) you own and edit right in **Settings → Memory**. Shared automatically across all 4 engines.
- **Recoverable by default:** Runs in **Full access** so tasks never stall on permission prompts, while taking a git snapshot before write runs (one-click **Undo**) and always instructing agents to move deletions to Trash instead of erasing files permanently.
- **Dictate everywhere:** Hold `Ctrl+Alt+D` (`⌥⌘J` on macOS) in any app, speak, release to paste. Press `Ctrl+Alt+V` (`⌥⇧V` on macOS) anytime to paste your last dictation again.
- **Searchable threads & saved transcripts:** Brain keeps its own thread history in plain JSON so you can search past runs, inspect full turns, continue by voice or text, fork a branch, or jump straight into your terminal.

## Install

### Linux (Omarchy, Arch, Ubuntu, Fedora, …)

```sh
curl -fsSL https://raw.githubusercontent.com/isHeSatoshi/brain/main/install.sh | bash
```

Installs Brain to `~/.local/bin/brain`, adds it to your app launcher, and opens Settings. You can also download the `.deb`, `.rpm`, or `.AppImage` from [Releases](https://github.com/isHeSatoshi/brain/releases).

To uninstall:

```sh
curl -fsSL https://raw.githubusercontent.com/isHeSatoshi/brain/main/install.sh | bash -s -- --uninstall
```

### macOS

Download the universal `.dmg` from [Releases](https://github.com/isHeSatoshi/brain/releases) and drag Brain to Applications. The app is not notarized yet, so right-click Brain and choose **Open** the first time.

### Windows

Download and run the `-setup.exe` from [Releases](https://github.com/isHeSatoshi/brain/releases). If SmartScreen warns, choose **More info**, then **Run anyway**.

## Shortcuts & voice commands

| Shortcut (Linux / Windows) | Shortcut (macOS) | Action |
| --- | --- | --- |
| `Ctrl+Shift+Space` | `⌘J` | Talk to agent (or interrupt & listen) |
| `Ctrl+Alt+D` | `⌥⌘J` | Dictate into any app (hold or toggle) |
| `Ctrl+Alt+V` | `⌥⇧V` | Paste last dictation again |
| `Enter` | `↩` | Send recording or typed prompt |
| `Esc` | `Esc` | Cancel, silence speech, or dismiss card |

You can also steer Brain naturally by voice or text:

- *"plan …"* — draft an implementation spec before editing, then click **Build it**
- *"look at my screen …"* — attach a screenshot of the focused window
- *"stay with me"* / *"send to background"* — watch live or tuck into the background pill
- *"remember that …"* — save durable preferences to `memory.md`
- *"dream"* / *"learn from my habits"* — run a read-only Dream consolidation pass immediately
- *"fork and try …"* — fork the current session to try another approach
- *"undo"* — preview and revert the last run's file changes
- *"open in terminal"* — hand off the session to your terminal emulator
- *"use Claude …"* / *"use Codex …"* / *"use Gemini …"* / *"use Factory …"* — switch agents inline
- *"stop"* / *"quiet"* / *"read that"* — stop a run, silence speech, or read the last reply aloud

Drop files onto the bar anytime to attach them.

## Voice services

Brain sends your recording to the speech-to-text service of an agent you are already signed in to, reusing the login its CLI saved on your machine. No API keys and no local model downloads. Pick your service under **Settings → Voice**:

| Voice | Signed in with | Service |
| --- | --- | --- |
| Factory | `droid` | Factory's dictation API |
| Claude | `claude` (Pro/Max) | The streaming service behind Claude Code's `/voice` |
| ChatGPT | `codex login` (ChatGPT plan) | The dictation service the Codex app uses |

By default Brain uses your chosen agent's voice service, falling back to any service you are signed in to. Claude and ChatGPT use the private endpoints of their own apps and may change without notice. On Linux, reading the Factory login requires `secret-tool` (`libsecret`).

## Safety & privacy

- **Permissions:** Brain starts in **Full access** (`droid --auto high`, `claude --permission-mode bypassPermissions`, `codex -s danger-full-access`, `antigravity --dangerously-skip-permissions`). You can lower this anytime in **Settings → Agent** to **Read only**, **Edit files**, or **Build & run**.
- **Undoable edits:** Before any write-capable run inside a git repository, Brain captures a non-destructive snapshot (`git stash create`) so **Undo** can restore modified files and remove newly created ones. Brain also appends recoverable safety rules instructing every agent to use Trash instead of permanent deletion.
- **Your data stays local:** Settings, `memory.md`, `skills.md`, `dreams.md`, `instructions.md`, thread transcripts, and dictation history live in `~/.config/brain` (Linux), `~/Library/Application Support/brain` (macOS), or `%APPDATA%\brain` (Windows).

## Platform notes

- **Linux (Wayland/X11):** On Hyprland, Brain registers its global shortcuts and floating window rules with the compositor automatically without touching your config, keeping the idle pill non-intrusive while staying clickable. On NVIDIA Wayland, Brain sets `__NV_DISABLE_EXPLICIT_SYNC=1` automatically. Pasting uses `wtype` (Wayland) or `xdotool` (X11); screenshots use `grim` or `scrot`; clipboard uses `wl-copy` or `xclip`; audio ducking uses `wpctl`.
- **macOS:** Grant Microphone, Accessibility (for pasting), and Screen Recording (for screenshots) when prompted.
- **Windows:** WebView2 is installed automatically on first run if missing.

## CLI

Talk to the running Brain instance from scripts or desktop keybinds:

```sh
brain summon          # open Brain and start listening
brain settings        # open the settings window
brain dictate         # toggle dictation
brain dictate-start   # start hold-to-dictate
brain dictate-stop    # stop hold-to-dictate
brain paste-last      # paste the last dictation again
brain dream           # run a background Dream memory & habit consolidation pass
brain --background    # launch quietly without opening settings
brain --version       # print version
brain quit            # stop Brain
```

## Build from source

Requirements: Node 18+, Rust stable, and the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
npm install
npm run tauri dev                 # develop with hot reload
npm run check                     # typecheck, frontend build, and Rust tests
npx tauri build                   # build OS installers
npx tauri build --no-bundle       # build release binary only
```

## License

[MIT](LICENSE)
