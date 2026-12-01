use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ActiveWindow {
    pub app_name: String,
    pub window_title: String,
    pub pid: Option<u32>,
    pub cwd: Option<String>,
    pub git_repo: Option<String>,
    pub git_branch: Option<String>,
    pub platform: String,
    pub code: bool,
}

pub fn hide_console(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(target_os = "windows") {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&paths) {
        for ext in exts {
            let cand = dir.join(format!("{bin}{ext}"));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"));
    #[cfg(target_os = "macos")]
    let base = home_dir().join("Library").join("Application Support");
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    let dir = base.join("brain");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn git_info(cwd: &str) -> (Option<String>, Option<String>) {
    let repo = run_capture("git", &["-C", cwd, "rev-parse", "--show-toplevel"]);
    let branch = run_capture("git", &["-C", cwd, "rev-parse", "--abbrev-ref", "HEAD"]);
    (repo, branch)
}

pub fn is_code_app(app_name: &str) -> bool {
    let s = app_name.to_lowercase();
    [
        "code", "cursor", "zed", "windsurf", "nvim", "vim", "emacs", "idea", "pycharm",
        "webstorm", "goland", "clion", "rustrover", "alacritty", "kitty", "wezterm", "ghostty",
        "iterm", "terminal", "warp", "hyper", "konsole", "gnome-terminal", "foot", "tilix",
        "powershell", "pwsh", "windowsterminal", "cmd", "wt",
    ]
    .iter()
    .any(|k| s.contains(k))
}

fn run_capture(bin: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    hide_console(&mut cmd);
    let out = cmd.args(args).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

pub fn get_active_window() -> ActiveWindow {
    #[cfg(target_os = "linux")]
    let mut win = linux_active_window();
    #[cfg(target_os = "macos")]
    let mut win = macos_active_window();
    #[cfg(target_os = "windows")]
    let mut win = windows_active_window();

    win.code = is_code_app(&win.app_name) || is_code_app(&win.window_title);
    if let Some(ref cwd) = win.cwd {
        let (repo, branch) = git_info(cwd);
        win.git_repo = repo;
        win.git_branch = branch;
    }
    win
}

#[cfg(target_os = "linux")]
fn linux_active_window() -> ActiveWindow {
    let mut w = ActiveWindow {
        platform: "linux".into(),
        ..Default::default()
    };
    if let Some(json_str) = run_capture("hyprctl", &["activewindow", "-j"]) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json_str) {
            w.app_name = v["class"].as_str().unwrap_or("").to_string();
            w.window_title = v["title"].as_str().unwrap_or("").to_string();
            w.pid = v["pid"].as_u64().map(|p| p as u32);
        }
    } else if let Some(wid) = run_capture("xdotool", &["getactivewindow"]) {
        w.window_title = run_capture("xdotool", &["getwindowname", &wid]).unwrap_or_default();
        w.pid = run_capture("xdotool", &["getwindowpid", &wid]).and_then(|s| s.parse().ok());
        if let Some(pid) = w.pid {
            w.app_name = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
        }
    }
    if let Some(pid) = w.pid {
        w.cwd = linux_resolve_cwd(pid);
    }
    w
}

#[cfg(target_os = "linux")]
fn linux_resolve_cwd(pid: u32) -> Option<String> {
    // Walk child shell processes first (terminals spawn bash/zsh/fish whose cwd is the project dir)
    if let Ok(children) = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")) {
        for tok in children.split_whitespace().rev() {
            if let Ok(cpid) = tok.parse::<u32>() {
                if let Some(c) = linux_resolve_cwd(cpid) {
                    return Some(c);
                }
            }
        }
    }
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()
        .and_then(|p| p.to_str().map(String::from))
}

#[cfg(target_os = "macos")]
fn macos_active_window() -> ActiveWindow {
    let mut w = ActiveWindow {
        platform: "macos".into(),
        ..Default::default()
    };
    let script = r#"tell application "System Events"
set p to first application process whose frontmost is true
set appName to name of p
set pidVal to unix id of p
set winTitle to ""
try
  set winTitle to name of front window of p
end try
return appName & "|||" & winTitle & "|||" & pidVal
end tell"#;
    if let Some(out) = run_capture("osascript", &["-e", script]) {
        let mut parts = out.splitn(3, "|||");
        w.app_name = parts.next().unwrap_or("").to_string();
        w.window_title = parts.next().unwrap_or("").to_string();
        w.pid = parts.next().and_then(|s| s.trim().parse().ok());
    }
    if let Some(pid) = w.pid {
        if let Some(lsof) = run_capture("lsof", &["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"]) {
            for line in lsof.lines() {
                if let Some(path) = line.strip_prefix('n') {
                    if Path::new(path).is_dir() {
                        w.cwd = Some(path.to_string());
                        break;
                    }
                }
            }
        }
    }
    w
}

#[cfg(target_os = "windows")]
fn windows_active_window() -> ActiveWindow {
    let mut w = ActiveWindow {
        platform: "windows".into(),
        ..Default::default()
    };
    let ps = r#"
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class BrainWin {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int c);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
}
"@
$h = [BrainWin]::GetForegroundWindow()
$sb = New-Object System.Text.StringBuilder 512
[void][BrainWin]::GetWindowText($h, $sb, 512)
$pidOut = 0
[void][BrainWin]::GetWindowThreadProcessId($h, [ref]$pidOut)
$proc = Get-Process -Id $pidOut -ErrorAction SilentlyContinue
Write-Output ("$($proc.ProcessName)|||$($sb.ToString())|||$pidOut")
"#;
    if let Some(out) = run_capture("powershell", &["-NoProfile", "-NonInteractive", "-Command", ps]) {
        let mut parts = out.splitn(3, "|||");
        w.app_name = parts.next().unwrap_or("").to_string();
        w.window_title = parts.next().unwrap_or("").to_string();
        w.pid = parts.next().and_then(|s| s.trim().parse().ok());
    }
    w
}

pub fn capture_screen() -> Result<String, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("brain-screen-{ts}.png"));
    let path_str = path.to_string_lossy().to_string();

    #[cfg(target_os = "linux")]
    {
        if which("grim").is_some() {
            let mut geom: Option<String> = None;
            if let Some(j) = run_capture("hyprctl", &["activewindow", "-j"]) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&j) {
                    if let (Some(x), Some(y), Some(w), Some(h)) = (
                        v["at"][0].as_i64(),
                        v["at"][1].as_i64(),
                        v["size"][0].as_i64(),
                        v["size"][1].as_i64(),
                    ) {
                        if w > 40 && h > 40 {
                            geom = Some(format!("{x},{y} {w}x{h}"));
                        }
                    }
                }
            }
            let status = if let Some(g) = geom {
                Command::new("grim").args(["-g", &g, &path_str]).status()
            } else {
                Command::new("grim").arg(&path_str).status()
            };
            if status.map(|s| s.success()).unwrap_or(false) && path.exists() {
                return Ok(path_str);
            }
        }
        if which("scrot").is_some()
            && Command::new("scrot").args(["-u", &path_str]).status().map(|s| s.success()).unwrap_or(false)
        {
            return Ok(path_str);
        }
        Err("No screenshot tool found (install grim on Wayland or scrot on X11)".into())
    }

    #[cfg(target_os = "macos")]
    {
        let ok = Command::new("screencapture")
            .args(["-x", &path_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && path.exists() {
            Ok(path_str)
        } else {
            Err("screencapture failed (check macOS Screen Recording permission)".into())
        }
    }

    #[cfg(target_os = "windows")]
    {
        let escaped = path_str.replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $b=[System.Windows.Forms.SystemInformation]::VirtualScreen; \
             $bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height; \
             $g=[System.Drawing.Graphics]::FromImage($bmp); \
             $g.CopyFromScreen($b.Left,$b.Top,0,0,$bmp.Size); \
             $bmp.Save('{escaped}',[System.Drawing.Imaging.ImageFormat]::Png); \
             $g.Dispose(); $bmp.Dispose()"
        );
        let mut cmd = Command::new("powershell");
        hide_console(&mut cmd);
        let ok = cmd
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && path.exists() {
            Ok(path_str)
        } else {
            Err("Windows screen capture failed".into())
        }
    }
}

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let (bin, args): (&str, &[&str]) = if is_wayland && which("wl-copy").is_some() {
            ("wl-copy", &[])
        } else if which("xclip").is_some() {
            ("xclip", &["-selection", "clipboard"])
        } else if which("xsel").is_some() {
            ("xsel", &["--clipboard", "--input"])
        } else {
            return Err("No clipboard tool found (install wl-copy or xclip)".into());
        };
        pipe_stdin(bin, args, text)
    }

    #[cfg(target_os = "macos")]
    {
        pipe_stdin("pbcopy", &[], text)
    }

    #[cfg(target_os = "windows")]
    {
        pipe_stdin(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", "Set-Clipboard -Value ([Console]::In.ReadToEnd())"],
            text,
        )
    }
}

pub fn paste_into_active_app(text: &str) -> Result<(), String> {
    copy_to_clipboard(text)?;
    std::thread::sleep(std::time::Duration::from_millis(70));

    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            if which("wtype").is_some() {
                let _ = Command::new("wtype").args(["-M", "ctrl", "v", "-m", "ctrl"]).status();
                return Ok(());
            }
            if which("ydotool").is_some() {
                let _ = Command::new("ydotool").args(["key", "29:1", "47:1", "47:0", "29:0"]).status();
                return Ok(());
            }
        } else if which("xdotool").is_some() {
            let _ = Command::new("xdotool").args(["key", "--clearmodifiers", "ctrl+v"]).status();
            return Ok(());
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("osascript")
            .args(["-e", r#"tell application "System Events" to keystroke "v" using command down"#])
            .status();
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell");
        hide_console(&mut cmd);
        let _ = cmd
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('^v')",
            ])
            .status();
        Ok(())
    }
}

fn pipe_stdin(bin: &str, args: &[&str], input: &str) -> Result<(), String> {
    use std::io::Write;
    let mut cmd = Command::new(bin);
    hide_console(&mut cmd);
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to run {bin}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let _ = child.wait();
    Ok(())
}

static SAVED_VOLUME: std::sync::Mutex<Option<f64>> = std::sync::Mutex::new(None);

/// Lowers system output while recording and later restores the exact previous level.
pub fn duck_audio(duck: bool) {
    let mut saved = SAVED_VOLUME.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(target_os = "linux")]
    {
        if which("wpctl").is_none() {
            return;
        }
        if duck {
            let cur = run_capture("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
                .and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()));
            if let Some(v) = cur {
                *saved = Some(v);
                let _ = Command::new("wpctl").args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{:.2}", v * 0.35)]).status();
            }
        } else if let Some(v) = saved.take() {
            let _ = Command::new("wpctl").args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{v:.2}")]).status();
        }
    }
    #[cfg(target_os = "macos")]
    {
        if duck {
            if let Some(v) = run_capture("osascript", &["-e", "output volume of (get volume settings)"]).and_then(|s| s.parse::<f64>().ok()) {
                *saved = Some(v);
                let _ = Command::new("osascript").args(["-e", &format!("set volume output volume {}", (v * 0.35) as i64)]).status();
            }
        } else if let Some(v) = saved.take() {
            let _ = Command::new("osascript").args(["-e", &format!("set volume output volume {}", v as i64)]).status();
        }
    }
    #[cfg(target_os = "windows")]
    {
        // Per-app volume needs WASAPI COM bindings; skipped to keep the binary dependency-free.
        let _ = (duck, &mut saved);
    }
}

pub fn hyprland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

/// Registers runtime window rules so the HUD maps floating and borderless, and follows the active workspace.
/// The settings window tiles like any other app so the user can move and resize it with their usual keys.
/// Don't take focus when the HUD opens or on hover. `no_focus` also removes the HUD from
/// Hyprland's pointer hit-testing, which would make reply cards and the pill unclickable.
/// The HUD is not pinned: Hyprland hit-tests pinned windows by their whole box and ignores the input region,
/// so a pinned HUD would swallow clicks meant for windows behind its transparent area.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn hypr_rule(class: &str, width: f64, height: f64, margin: f64) {
    if !hyprland() {
        return;
    }
    let (w, h, m) = (width as i64, height as i64, margin as i64);
    let lua = format!(
        "hl.window_rule({{ name = 'brain-hud', match = {{ class = '^({class})$', title = '^(Brain)$' }}, float = true, \
         size = {{ {w}, {h} }}, move = {{ '(monitor_w - window_w) * 0.5', 'monitor_h - window_h - {m}' }}, \
         no_focus = false, no_initial_focus = true, no_follow_mouse = true, suppress_event = 'activate activatefocus', \
         border_size = 0, no_shadow = true, no_blur = true, decorate = false, no_anim = true }}); \
         hl.window_rule({{ name = 'brain-settings', match = {{ class = '^({class})$', title = '^(Brain settings)$' }}, float = false }}); \
         if not BRAIN_FOLLOW then function BRAIN_FOLLOW() hl.dispatch(hl.dsp.window.move({{ window = 'title:^(Brain)$', \
         workspace = hl.get_active_workspace(), follow = false }})) end; hl.on('workspace.active', function() BRAIN_FOLLOW() end) end"
    );
    if run_capture("hyprctl", &["eval", &lua]).map(|o| o.trim() == "ok").unwrap_or(false) {
        return;
    }
    let hud = format!("class:^({class})$,title:^(Brain)$");
    for rule in ["float", "pin", "noinitialfocus", "noborder", "noshadow", "noblur", "noanim"] {
        let _ = run_capture("hyprctl", &["keyword", "windowrulev2", &format!("{rule}, {hud}")]);
    }
}

/// Floats the HUD on Hyprland. Before the Lua config (0.55) there is no workspace hook, so it is pinned instead.
pub fn hypr_float(title: &str) {
    if !hyprland() {
        return;
    }
    let sel = format!("title:^({title})$");
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let clients = run_capture("hyprctl", &["clients", "-j"]).unwrap_or_default();
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&clients) else { continue };
            let Some(c) = v.as_array().and_then(|a| a.iter().find(|c| c["title"] == "Brain")) else { continue };
            let mut lua = Vec::new();
            let mut legacy = String::new();
            if c["floating"] != true {
                lua.push(format!("hl.dsp.window.float({{ window = '{sel}', action = 'enable' }})"));
                legacy.push_str(&format!("dispatch setfloating {sel};"));
            }
            if c["pinned"] != true {
                legacy.push_str(&format!("dispatch pin {sel};"));
            }
            if !lua.is_empty() || !legacy.is_empty() {
                hypr_dispatch(&lua, &legacy);
            }
            return;
        }
    });
}

/// Fits and positions the HUD on Hyprland. Only the compositor can reliably resize it on Wayland.
pub fn hypr_place(title: &str, width: f64, height: f64, margin: f64, resize: bool) -> bool {
    if !hyprland() {
        return false;
    }
    let mons = run_capture("hyprctl", &["monitors", "-j"]).unwrap_or_default();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&mons) else { return false };
    let Some(m) = v.as_array().and_then(|a| a.iter().find(|m| m["focused"] == true).or(a.first())) else { return false };
    let scale = m["scale"].as_f64().unwrap_or(1.0).max(0.1);
    let (mw, mh) = (m["width"].as_f64().unwrap_or(1920.0) / scale, m["height"].as_f64().unwrap_or(1080.0) / scale);
    let (mx, my) = (m["x"].as_f64().unwrap_or(0.0), m["y"].as_f64().unwrap_or(0.0));
    let x = mx + (mw - width) / 2.0;
    let y = my + mh - height - margin;
    let sel = format!("title:^({title})$");
    let (x, y) = (x as i64, y as i64);
    let mut lua = Vec::new();
    let mut legacy = String::new();
    if resize {
        let (w, h) = (width as i64, height as i64);
        lua.push(format!("hl.dsp.window.resize({{ window = '{sel}', x = {w}, y = {h} }})"));
        legacy.push_str(&format!("dispatch resizewindowpixel exact {w} {h},{sel}; "));
    } else {
        lua.push(format!("hl.dsp.window.move({{ window = '{sel}', workspace = hl.get_active_workspace(), follow = false }})"));
    }
    lua.push(format!("hl.dsp.window.move({{ window = '{sel}', x = {x}, y = {y} }})"));
    legacy.push_str(&format!("dispatch movewindowpixel exact {x} {y},{sel}"));
    hypr_dispatch(&lua, &legacy)
}

/// Hyprland ignores client focus requests by default, so summon focuses through the compositor.
pub fn hypr_focus(title: &str) {
    if hyprland() {
        let sel = format!("title:^({title})$");
        hypr_dispatch(&[format!("hl.dsp.focus({{ window = '{sel}' }})")], &format!("dispatch focuswindow {sel}"));
    }
}

/// Hyprland 0.55+ takes Lua dispatchers via `hyprctl eval`; older versions take `--batch` commands.
fn hypr_dispatch(lua: &[String], legacy: &str) -> bool {
    let script = lua.iter().map(|d| format!("hl.dispatch({d})")).collect::<Vec<_>>().join("; ");
    if let Some(out) = run_capture("hyprctl", &["eval", &script]) {
        if out.trim() == "ok" {
            return true;
        }
    }
    run_capture("hyprctl", &["--batch", legacy]).is_some()
}

pub fn open_in_terminal(engine: &str, session_id: &str, cwd: Option<&str>) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    let sid = shell_quote(session_id);
    #[cfg(target_os = "windows")]
    let sid = format!("\"{}\"", session_id.replace('"', ""));
    let resume_cmd = match engine {
        "claude" => format!("claude -r {sid}"),
        "codex" => format!("codex resume {sid}"),
        "antigravity" => format!("antigravity -r {sid}"),
        _ => format!("droid -r {sid}"),
    };
    run_in_terminal(&resume_cmd, cwd)
}

/// Opens the user's terminal running `resume_cmd` in `cwd`, leaving a shell open afterwards.
pub fn run_in_terminal(resume_cmd: &str, cwd: Option<&str>) -> Result<(), String> {
    let workdir = cwd.filter(|c| Path::new(c).is_dir()).unwrap_or(".");

    #[cfg(target_os = "linux")]
    {
        let full = format!("cd {} && {}; exec $SHELL", shell_quote(workdir), resume_cmd);
        for (term, flag) in [
            ("ghostty", "-e"),
            ("alacritty", "-e"),
            ("kitty", "-e"),
            ("wezterm", "start"),
            ("foot", "-e"),
            ("gnome-terminal", "--"),
            ("konsole", "-e"),
            ("xterm", "-e"),
        ] {
            if which(term).is_some() {
                let mut cmd = Command::new(term);
                if term == "wezterm" {
                    cmd.args(["start", "--cwd", workdir, "sh", "-lc", &full]);
                } else {
                    cmd.args([flag, "sh", "-lc", &full]);
                }
                cmd.spawn().map_err(|e| e.to_string())?;
                return Ok(());
            }
        }
        Err("No supported terminal emulator found in PATH".into())
    }

    #[cfg(target_os = "macos")]
    {
        let escaped = format!("cd {} && {}", shell_quote(workdir), resume_cmd).replace('"', "\\\"");
        Command::new("osascript")
            .args([
                "-e",
                &format!(r#"tell application "Terminal" to do script "{escaped}""#),
                "-e",
                r#"tell application "Terminal" to activate"#,
            ])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let full = format!("cd /d \"{}\" && {}", workdir, resume_cmd);
        if which("wt").is_some() {
            Command::new("wt")
                .args(["-d", workdir, "cmd", "/k", resume_cmd])
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", &full])
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let res = Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let res = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let res = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    res.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Gives keyboard focus back to the app that was active before Brain was summoned.
pub fn refocus(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(target_os = "linux")]
    {
        if hyprland() {
            hypr_dispatch(&[format!("hl.dsp.focus({{ window = 'pid:{pid}' }})")], &format!("dispatch focuswindow pid:{pid}"));
        } else if which("xdotool").is_some() {
            let _ = Command::new("xdotool").args(["search", "--pid", &pid.to_string(), "windowactivate"]).status();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!("tell application \"System Events\" to set frontmost of (first process whose unix id is {pid}) to true");
        let _ = Command::new("osascript").args(["-e", &script]).status();
    }
    #[cfg(target_os = "windows")]
    {
        let mut c = Command::new("powershell");
        hide_console(&mut c);
        let _ = c
            .args(["-NoProfile", "-NonInteractive", "-Command", &format!("(New-Object -ComObject WScript.Shell).AppActivate({pid})")])
            .status();
    }
}

pub fn current_exe() -> String {
    // Inside an AppImage the running binary lives in a temporary mount; $APPIMAGE is the file the user has.
    if let Some(a) = std::env::var_os("APPIMAGE") {
        return a.to_string_lossy().into();
    }
    std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "brain".into())
}

/// Turns "launch at login" on or off using each OS's per-user mechanism.
/// Login starts Brain with `--background` so only the small bar appears, not the settings window.
pub fn set_autostart(on: bool) -> Result<(), String> {
    let exe = current_exe();
    #[cfg(target_os = "linux")]
    {
        let dir = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".config")).join("autostart");
        let file = dir.join("brain.desktop");
        if !on {
            let _ = std::fs::remove_file(file);
            return Ok(());
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let body = format!("[Desktop Entry]\nType=Application\nName=Brain\nExec=\"{}\" --background\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n", exe.replace('"', "\\\""));
        std::fs::write(file, body).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let file = home_dir().join("Library/LaunchAgents/ai.brain.hud.plist");
        if !on {
            let _ = std::fs::remove_file(file);
            return Ok(());
        }
        let esc = exe.replace('&', "&amp;").replace('<', "&lt;");
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Label</key><string>ai.brain.hud</string>\
             <key>ProgramArguments</key><array><string>{esc}</string><string>--background</string></array><key>RunAtLoad</key><true/></dict></plist>\n"
        );
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")));
        std::fs::write(file, body).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut c = Command::new("reg");
        hide_console(&mut c);
        if on {
            c.args(["add", key, "/v", "Brain", "/t", "REG_SZ", "/d", &format!("\"{exe}\" --background"), "/f"]);
        } else {
            c.args(["delete", key, "/v", "Brain", "/f"]);
        }
        c.stdout(Stdio::null()).stderr(Stdio::null()).status().map(|_| ()).map_err(|e| e.to_string())
    }
}

const SHIFT: u64 = 1;
const CTRL: u64 = 4;
const ALT: u64 = 8;
const SUPER: u64 = 64;

/// Converts "Ctrl+Shift+Space" into Hyprland's ("CTRL + SHIFT + SPACE", modmask, KEY).
pub fn hypr_combo(combo: &str) -> Option<(String, u64, String)> {
    let mut mask = 0;
    let mut key = None;
    for t in combo.split('+').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
        match t.as_str() {
            "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => mask |= CTRL,
            "shift" => mask |= SHIFT,
            "alt" | "option" => mask |= ALT,
            "super" | "meta" | "cmd" | "command" | "win" => mask |= SUPER,
            "enter" => key = Some("RETURN".to_string()),
            "esc" => key = Some("ESCAPE".to_string()),
            other => key = Some(other.to_uppercase()),
        }
    }
    let key = key?;
    let mods: Vec<&str> = [(SUPER, "SUPER"), (CTRL, "CTRL"), (ALT, "ALT"), (SHIFT, "SHIFT")]
        .iter()
        .filter(|(m, _)| mask & m != 0)
        .map(|(_, n)| *n)
        .collect();
    let mut s = mods.join(" + ");
    if !s.is_empty() {
        s.push_str(" + ");
    }
    s.push_str(&key);
    Some((s, mask, key))
}

fn combo_from_mask(mask: u64, key: &str) -> String {
    let mods: Vec<&str> = [(SUPER, "SUPER"), (CTRL, "CTRL"), (ALT, "ALT"), (SHIFT, "SHIFT")]
        .iter()
        .filter(|(m, _)| mask & m != 0)
        .map(|(_, n)| *n)
        .collect();
    if mods.is_empty() { key.to_string() } else { format!("{} + {key}", mods.join(" + ")) }
}

/// Registers Brain's system shortcuts directly in Hyprland, at runtime, from Brain's own settings.
/// `binds` holds (combo, message on press, message on release). Returns None when not on Hyprland.
pub fn hypr_bind(binds: &[(&str, &str, Option<&str>)]) -> Option<Vec<String>> {
    if !hyprland() {
        return None;
    }
    let existing: Vec<serde_json::Value> = run_capture("hyprctl", &["binds", "-j"])
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let ours = |b: &serde_json::Value| b["description"].as_str().unwrap_or("").starts_with("Brain:");
    let mut lua: Vec<String> = Vec::new();
    let mut stale: Vec<String> = existing
        .iter()
        .filter(|b| ours(b))
        .map(|b| combo_from_mask(b["modmask"].as_u64().unwrap_or(0), b["key"].as_str().unwrap_or("")))
        .collect();
    stale.dedup();
    lua.extend(stale.iter().map(|c| format!("hl.unbind(\"{c}\")")));

    let exe = current_exe().replace('\'', "'\\''");
    let lua_str = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut errors = Vec::new();
    for (combo, press, release) in binds {
        if combo.trim().is_empty() {
            continue;
        }
        let Some((hcombo, mask, key)) = hypr_combo(combo) else {
            errors.push(format!("{combo}: not a valid shortcut"));
            continue;
        };
        let taken = existing.iter().any(|b| {
            !ours(b) && b["modmask"].as_u64() == Some(mask) && b["key"].as_str().map(|k| k.eq_ignore_ascii_case(&key)).unwrap_or(false)
        });
        if taken {
            errors.push(format!("{combo} is already used by Hyprland"));
            continue;
        }
        let cmd = |msg: &str| lua_str(&format!("'{exe}' {msg}"));
        lua.push(format!("hl.bind(\"{hcombo}\", hl.dsp.exec_cmd(\"{}\"), {{ description = \"Brain: {press}\" }})", cmd(press)));
        if let Some(r) = release {
            lua.push(format!("hl.bind(\"{hcombo}\", hl.dsp.exec_cmd(\"{}\"), {{ release = true, description = \"Brain: {r}\" }})", cmd(r)));
        }
    }
    if !lua.is_empty() {
        let out = run_capture("hyprctl", &["eval", &lua.join("\n")]).unwrap_or_default();
        if out.trim() != "ok" {
            errors.push(format!("Hyprland rejected shortcuts: {}", out.trim()));
        }
    }
    Some(errors)
}

/// Reports availability of optional OS helper binaries (paste, clipboard, screenshots, keyring).
pub fn platform_helpers() -> std::collections::HashMap<String, bool> {
    let mut m = std::collections::HashMap::new();
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        m.insert("paste".into(), if wayland { which("wtype").is_some() || which("ydotool").is_some() } else { which("xdotool").is_some() });
        m.insert("clipboard".into(), if wayland { which("wl-copy").is_some() || which("xclip").is_some() } else { which("xclip").is_some() || which("xsel").is_some() });
        m.insert("screenshot".into(), which("grim").is_some() || which("scrot").is_some());
        m.insert("keyring".into(), which("secret-tool").is_some());
        m.insert("duck".into(), which("wpctl").is_some());
    }
    #[cfg(not(target_os = "linux"))]
    {
        for k in ["paste", "clipboard", "screenshot", "keyring", "duck"] {
            m.insert(k.into(), true);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hypr_combos() {
        let (combo, mask, key) = hypr_combo("Ctrl+Shift+Space").unwrap();
        assert_eq!(combo, "CTRL + SHIFT + SPACE");
        assert_eq!(mask, CTRL | SHIFT);
        assert_eq!(key, "SPACE");
        let (combo2, _, key2) = hypr_combo("Alt+Super+Enter").unwrap();
        assert_eq!(combo2, "SUPER + ALT + RETURN");
        assert_eq!(key2, "RETURN");
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn quotes_shell_arguments_safely() {
        assert_eq!(shell_quote("abc"), "'abc'");
        assert_eq!(shell_quote("a'b; rm -rf /"), "'a'\\''b; rm -rf /'");
    }
}
