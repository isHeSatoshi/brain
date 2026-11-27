# Brain

A small voice-to-agent bar for your desktop. Press a shortcut, talk or type, and Brain sends the request to an agent CLI in the background. The answer comes back as a card. You can also dictate into any app.

Brain uses the CLIs you already have and their logins. It needs no SDKs and no API keys.

| Engine | CLI |
| --- | --- |
| Factory | `droid` |
| Claude Code | `claude` |
| OpenAI Codex | `codex` |
| Gemini (Antigravity) | `antigravity` |

## Install

**Linux** (Omarchy, Arch, Ubuntu, Fedora, …):

```sh
curl -fsSL https://raw.githubusercontent.com/isHeSatoshi/brain/main/install.sh | bash
```

This installs Brain for your user (`~/.local/bin/brain`), adds it to your app launcher and opens its settings. You can also download the `.deb`, `.rpm` or `.AppImage` from [Releases](https://github.com/isHeSatoshi/brain/releases). To remove it: `curl -fsSL https://raw.githubusercontent.com/isHeSatoshi/brain/main/install.sh | bash -s -- --uninstall`.

**macOS:** download the `.dmg` from [Releases](https://github.com/isHeSatoshi/brain/releases) and drag Brain to Applications. The app is not signed yet, so right-click it and choose Open the first time.

**Windows:** download and run the `-setup.exe` from [Releases](https://github.com/isHeSatoshi/brain/releases). If SmartScreen warns, choose More info, then Run anyway.

## First run

Open Brain from your app launcher. Its settings window walks you through three steps: pick your agent, turn on voice, and learn the two shortcuts. Opening Brain from the launcher again brings the settings back. Brain also lives in the system tray.

## Use

- **Talk to agent** (default `Ctrl+Shift+Space`, `Cmd+J` on macOS): starts listening. `Enter` sends, `Esc` cancels.
- **Dictate anywhere** (default `Ctrl+Alt+D`, `Alt+Cmd+J` on macOS): hold to talk, release to paste into the focused app. You can switch to toggle mode.
- Hover the small bar at the bottom of the screen for mic, type, threads and settings.
- Say things like "stay with me", "send to background", "stop", "plan …", "look at my screen", "undo", "fork and try …", or "use Claude …".
- Drop files on the bar to attach them.

Everything is set in Brain's settings window: engine, model, permissions, voice, shortcuts, launch at login and work folder. On Hyprland, Brain registers its shortcuts with the compositor itself, so you don't need to edit any config.

## Voice

Speech-to-text runs on your machine with whisper.cpp. Open Settings and click **Set up voice**. Brain downloads a Whisper model and, on Linux and Windows, a prebuilt whisper.cpp into its config folder (see below). On macOS it opens a terminal running `brew install whisper-cpp`.

Advanced settings let you use your own speech command (it receives `{file}` and prints text) or your own model file.

## Permissions

Brain never runs agents in full-auto mode. You pick one of three levels: **Read only**, **Edit files** or **Build & run**. When an agent needs more, the card asks first. Before an editing run in a git repo, Brain takes a snapshot so **Undo** can restore it.

## Build

Requirements: Node 18+, Rust stable, and the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
npm install
npm run tauri dev                 # develop
npx tauri build                   # installers for this OS
npx tauri build --no-bundle       # just the binary
```

Command line (talks to the running instance): `brain summon | settings | dictate | dictate-start | dictate-stop | quit`. `brain --background` starts Brain without opening settings.

## Platform notes

- **Linux (Wayland/X11):** The window keeps a fixed size and only its visible parts take clicks; clicks anywhere else go to the app behind it. On NVIDIA, Brain sets `__NV_DISABLE_EXPLICIT_SYNC=1` so WebKitGTK renders correctly. Pasting uses `wtype` (Wayland) or `xdotool` (X11). Screenshots use `grim` (Wayland) or `scrot` (X11).
- **macOS:** Grant Microphone and Accessibility permission (for pasting) when asked.
- **Windows:** WebView2 is installed on first run if it is missing.

Settings, threads and voice files live in `~/.config/brain` on Linux, `~/Library/Application Support/brain` on macOS and `%APPDATA%\brain` on Windows.
