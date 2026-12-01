use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::platform::{hide_console, which};

pub const ENGINES: [&str; 4] = ["droid", "claude", "codex", "antigravity"];

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct RunOpts {
    pub engine: String,
    pub prompt: String,
    pub model: String,
    pub effort: String,
    /// "read" | "low" | "medium" | "high". Anything else falls back to read-only.
    pub autonomy: String,
    pub spec: bool,
    pub session: Option<String>,
    pub fork: bool,
    pub cwd: Option<String>,
    pub files: Vec<String>,
    pub system_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct AgentEvent {
    pub run: u64,
    /// init | text | delta | tool | done | error
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub needs_approval: bool,
}

fn ev(kind: &str) -> AgentEvent {
    AgentEvent { kind: kind.into(), ..Default::default() }
}

fn image_ext(p: &str) -> bool {
    let l = p.to_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| l.ends_with(e))
}

/// Builds `(binary, args)` for one headless run. Read-only is the default for every engine.
pub fn build_command(o: &RunOpts) -> (String, Vec<String>) {
    let mut a: Vec<String> = Vec::new();
    let mut push = |v: &[&str]| a.extend(v.iter().map(|s| s.to_string()));
    let model = o.model.trim();
    let effort = o.effort.trim();
    let session = o.session.as_deref().filter(|s| !s.is_empty());
    let sys_prompt = o.system_prompt.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let mut prompt = o.prompt.clone();
    let attach_in_prompt: Vec<&String> = o
        .files
        .iter()
        .filter(|f| !(o.engine == "codex" && image_ext(f)))
        .collect();
    if !attach_in_prompt.is_empty() {
        prompt.push_str("\n\nAttached files (read them as needed):");
        for f in attach_in_prompt {
            prompt.push_str("\n- ");
            prompt.push_str(f);
        }
    }

    match o.engine.as_str() {
        "claude" => {
            push(&["-p", "--output-format", "stream-json", "--verbose"]);
            if !model.is_empty() { push(&["--model", model]); }
            if !effort.is_empty() { push(&["--effort", effort]); }
            if let Some(sp) = sys_prompt { push(&["--append-system-prompt", sp]); }
            let mode = if o.spec { Some("plan") } else {
                match o.autonomy.as_str() { "low" => Some("acceptEdits"), "medium" => Some("auto"), "high" => Some("bypassPermissions"), _ => None }
            };
            if let Some(m) = mode { push(&["--permission-mode", m]); }
            if let Some(s) = session {
                push(&["-r", s]);
                if o.fork { push(&["--fork-session"]); }
            }
            a.push(prompt);
            ("claude".into(), a)
        }
        "codex" => {
            push(&["exec", "--json", "--skip-git-repo-check"]);
            if !model.is_empty() { push(&["-m", model]); }
            if !effort.is_empty() { let cfg = format!("model_reasoning_effort={effort}"); push(&["-c", &cfg]); }
            let sandbox = match o.autonomy.as_str() {
                _ if o.spec => "read-only",
                "low" | "medium" => "workspace-write",
                "high" => "danger-full-access",
                _ => "read-only",
            };
            push(&["-s", sandbox]);
            if let Some(c) = o.cwd.as_deref() { push(&["-C", c]); }
            for f in o.files.iter().filter(|f| image_ext(f)) { push(&["-i", f]); }
            if let Some(s) = session { push(&[if o.fork { "fork" } else { "resume" }, s]); }
            if o.spec {
                prompt = format!("Plan only. Do not modify any files. Write a concise, numbered implementation spec for:\n\n{prompt}");
            }
            if session.is_none() {
                if let Some(sp) = sys_prompt {
                    prompt = format!("<brain_instructions>\n{sp}\n</brain_instructions>\n\n{prompt}");
                }
            }
            a.push(prompt);
            ("codex".into(), a)
        }
        "antigravity" => {
            push(&["--output-format", "stream-json"]);
            if !model.is_empty() { push(&["--model", model]); }
            if !effort.is_empty() { push(&["--effort", effort]); }
            let mode = if o.spec { Some("plan") } else {
                match o.autonomy.as_str() { "low" => Some("accept-edits"), "medium" => Some("auto"), _ => None }
            };
            if !o.spec && o.autonomy == "high" { push(&["--dangerously-skip-permissions"]); } else if let Some(m) = mode { push(&["--mode", m]); }
            // No fork support in antigravity: a fork continues the same conversation.
            if let Some(s) = session { push(&["--conversation", s]); }
            if session.is_none() {
                if let Some(sp) = sys_prompt {
                    prompt = format!("<brain_instructions>\n{sp}\n</brain_instructions>\n\n{prompt}");
                }
            }
            // -p must be immediately followed by the prompt.
            a.push("-p".into());
            a.push(prompt);
            ("antigravity".into(), a)
        }
        _ => {
            push(&["exec", "-o", "stream-json"]);
            if !model.is_empty() { push(&["-m", model]); }
            if !effort.is_empty() { push(&["-r", effort]); }
            if let Some(sp) = sys_prompt { push(&["--append-system-prompt", sp]); }
            if matches!(o.autonomy.as_str(), "low" | "medium" | "high") { push(&["--auto", &o.autonomy]); }
            if o.spec { push(&["--use-spec"]); }
            if let Some(s) = session { push(&[if o.fork { "--fork" } else { "-s" }, s]); }
            if let Some(c) = o.cwd.as_deref() { push(&["--cwd", c]); }
            a.push(prompt);
            ("droid".into(), a)
        }
    }
}

fn s(v: &Value) -> Option<String> {
    v.as_str().filter(|x| !x.is_empty()).map(String::from)
}

fn short(v: &Value) -> String {
    let t = match v {
        Value::String(x) => x.clone(),
        Value::Object(m) => ["command", "file_path", "path", "Path", "pattern", "url", "query", "description"]
            .iter()
            .find_map(|k| m.get(*k).and_then(|x| x.as_str()).map(String::from))
            .unwrap_or_default(),
        _ => String::new(),
    };
    let t = t.replace('\n', " ");
    if t.chars().count() > 80 { format!("{}…", t.chars().take(80).collect::<String>()) } else { t }
}

fn tool_ev(name: &str, detail: String) -> AgentEvent {
    let text = if detail.is_empty() { name.to_string() } else { format!("{name} · {detail}") };
    AgentEvent { text: Some(text), ..ev("tool") }
}

fn looks_like_denial(t: &str) -> bool {
    let l = t.to_lowercase();
    ["permission", "autonomy", "not allowed", "denied", "requires approval", "read-only", "insufficient"]
        .iter()
        .any(|k| l.contains(k))
}

/// Maps one JSON line from any engine into zero or more unified events.
pub fn parse_line(engine: &str, v: &Value) -> Vec<AgentEvent> {
    let ty = v["type"].as_str().unwrap_or("");
    match engine {
        "claude" => match ty {
            "system" if v["subtype"] == "init" => vec![AgentEvent { session: s(&v["session_id"]), ..ev("init") }],
            "assistant" => v["message"]["content"]
                .as_array()
                .map(|blocks| {
                    blocks.iter().filter_map(|b| match b["type"].as_str() {
                        Some("text") => s(&b["text"]).map(|t| AgentEvent { text: Some(t), ..ev("text") }),
                        Some("tool_use") => Some(tool_ev(b["name"].as_str().unwrap_or("tool"), short(&b["input"]))),
                        _ => None,
                    }).collect()
                })
                .unwrap_or_default(),
            "result" => {
                let text = s(&v["result"]);
                let denied = v["permission_denials"].as_array().map(|d| !d.is_empty()).unwrap_or(false);
                if v["is_error"].as_bool().unwrap_or(false) {
                    vec![AgentEvent { text, session: s(&v["session_id"]), ..ev("error") }]
                } else {
                    vec![AgentEvent { text, session: s(&v["session_id"]), needs_approval: denied, ..ev("done") }]
                }
            }
            _ => vec![],
        },
        "codex" => match ty {
            "thread.started" => vec![AgentEvent { session: s(&v["thread_id"]), ..ev("init") }],
            "item.started" | "item.completed" => {
                let it = &v["item"];
                match (ty, it["type"].as_str().unwrap_or("")) {
                    ("item.completed", "agent_message") => s(&it["text"]).map(|t| vec![AgentEvent { text: Some(t), ..ev("text") }]).unwrap_or_default(),
                    ("item.started", "command_execution") => vec![tool_ev("Run", short(&it["command"]))],
                    ("item.completed", "file_change") => {
                        let files: Vec<String> = it["changes"].as_array().map(|c| c.iter().filter_map(|x| s(&x["path"])).collect()).unwrap_or_default();
                        vec![tool_ev("Edit", files.join(", "))]
                    }
                    ("item.started", "mcp_tool_call") => vec![tool_ev(it["tool"].as_str().unwrap_or("MCP"), String::new())],
                    ("item.started", "web_search") => vec![tool_ev("Search", short(&it["query"]))],
                    _ => vec![],
                }
            }
            "turn.completed" => vec![ev("done")],
            "turn.failed" => {
                let msg = s(&v["error"]["message"]).unwrap_or_else(|| "Turn failed".into());
                vec![AgentEvent { needs_approval: looks_like_denial(&msg), text: Some(msg), ..ev("error") }]
            }
            _ => vec![],
        },
        "antigravity" => match v["event"].as_str().unwrap_or("") {
            "init" => vec![AgentEvent { session: s(&v["conversation_id"]), ..ev("init") }],
            "step_update" => {
                let st = &v["step_update"];
                match st["step_type"].as_str().unwrap_or("") {
                    "agent_response" => s(&st["text_delta"]).map(|t| vec![AgentEvent { text: Some(t), ..ev("delta") }]).unwrap_or_default(),
                    "tool" if st["state"] == "ACTIVE" => vec![tool_ev(
                        st["tool_name"].as_str().unwrap_or("tool"),
                        short(&st["tool_info"]["parameters"]),
                    )],
                    _ => vec![],
                }
            }
            "result" => {
                let r = &v["result"];
                let text = s(&r["response"]);
                if r["status"] == "SUCCESS" {
                    vec![AgentEvent { text, session: s(&r["conversation_id"]), ..ev("done") }]
                } else {
                    let msg = text.or_else(|| s(&r["error"])).unwrap_or_else(|| format!("Status {}", r["status"]));
                    vec![AgentEvent { needs_approval: looks_like_denial(&msg), text: Some(msg), ..ev("error") }]
                }
            }
            _ => vec![],
        },
        _ => match ty {
            "system" if v["subtype"] == "init" => vec![AgentEvent { session: s(&v["session_id"]), ..ev("init") }],
            "message" if v["role"] == "assistant" => s(&v["text"]).map(|t| vec![AgentEvent { text: Some(t), ..ev("text") }]).unwrap_or_default(),
            "tool_call" => {
                let p = short(&v["parameters"]);
                let detail = if p.is_empty() { short(&v["input"]) } else { p };
                vec![tool_ev(v["toolName"].as_str().or(v["name"].as_str()).unwrap_or("tool"), detail)]
            }
            "completion" => vec![AgentEvent { text: s(&v["finalText"]), session: s(&v["session_id"]), ..ev("done") }],
            "error" => {
                let msg = s(&v["message"]).or_else(|| s(&v["error"])).unwrap_or_else(|| "Droid error".into());
                vec![AgentEvent { needs_approval: looks_like_denial(&msg), text: Some(msg), ..ev("error") }]
            }
            _ => vec![],
        },
    }
}

fn login_hint(engine: &str, msg: &str) -> String {
    let l = msg.to_lowercase();
    if l.contains("not logged in") || l.contains("401") || l.contains("unauthorized") || l.contains("login") {
        let cmd = match engine { "claude" => "claude /login", "codex" => "codex login", "antigravity" => "antigravity", _ => "droid" };
        return format!("{} is not signed in. Run `{cmd}` once in a terminal.", engine);
    }
    msg.to_string()
}

#[derive(Default, Clone)]
pub struct Runs(Arc<Mutex<HashMap<u64, Child>>>);

impl Runs {
    pub fn stop(&self, run: u64) -> bool {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(child) = map.get_mut(&run) {
            kill_tree(child);
            true
        } else {
            false
        }
    }
    pub fn active(&self) -> Vec<u64> {
        self.0.lock().map(|m| m.keys().copied().collect()).unwrap_or_default()
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill").args(["-TERM", &format!("-{}", child.id())]).status();
    }
    #[cfg(windows)]
    {
        let mut c = Command::new("taskkill");
        hide_console(&mut c);
        let _ = c.args(["/T", "/F", "/PID", &child.id().to_string()]).status();
    }
    let _ = child.kill();
}

/// Spawns a headless CLI run and streams unified events to `emit` from a background thread.
pub fn spawn<F>(runs: &Runs, run: u64, opts: RunOpts, emit: F) -> Result<(), String>
where
    F: Fn(AgentEvent) + Send + 'static,
{
    let (bin, args) = build_command(&opts);
    eprintln!("[brain] run {run}: {bin} {}", args.iter().take(args.len().saturating_sub(1)).cloned().collect::<Vec<_>>().join(" "));
    let path = which(&bin).ok_or_else(|| format!("`{bin}` CLI not found in PATH. Install it, then restart Brain."))?;
    let mut cmd = Command::new(path);
    hide_console(&mut cmd);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(c) = opts.cwd.as_deref().filter(|c| std::path::Path::new(c).is_dir()) {
        cmd.current_dir(c);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Failed to start {bin}: {e}"))?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    runs.0.lock().map_err(|e| e.to_string())?.insert(run, child);

    let err_buf = Arc::new(Mutex::new(String::new()));
    let err_buf2 = Arc::clone(&err_buf);
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        if let Ok(mut b) = err_buf2.lock() { *b = s; }
    });

    let runs = runs.clone();
    let engine = opts.engine.clone();
    std::thread::spawn(move || {
        let mut acc = String::new();
        let mut session: Option<String> = None;
        let mut finished = false;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
            for mut e in parse_line(&engine, &v) {
                e.run = run;
                match e.kind.as_str() {
                    "init" => session = e.session.clone(),
                    "text" => {
                        if !acc.is_empty() { acc.push_str("\n\n"); }
                        acc.push_str(e.text.as_deref().unwrap_or(""));
                    }
                    "delta" => acc.push_str(e.text.as_deref().unwrap_or("")),
                    "done" => {
                        if e.text.is_none() { e.text = Some(acc.trim().to_string()); }
                        if e.session.is_none() { e.session = session.clone(); }
                        finished = true;
                    }
                    "error" => {
                        e.text = Some(login_hint(&engine, e.text.as_deref().unwrap_or("")));
                        if e.session.is_none() { e.session = session.clone(); }
                        finished = true;
                    }
                    _ => {}
                }
                if matches!(e.kind.as_str(), "done" | "error") {
                    eprintln!("[brain] run {run}: {} {}", e.kind, e.text.as_deref().unwrap_or("").chars().take(120).collect::<String>());
                }
                emit(e);
            }
        }
        let status = runs.0.lock().ok().and_then(|mut m| m.remove(&run)).and_then(|mut c| c.wait().ok());
        if !finished {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let err = err_buf.lock().map(|b| b.clone()).unwrap_or_default();
            let tail: String = err.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("").to_string();
            let stopped = status.map(|s| !s.success() && s.code().is_none()).unwrap_or(false);
            let msg = if stopped { "Stopped".to_string() } else if tail.is_empty() {
                format!("{engine} exited without a reply ({})", status.map(|s| s.to_string()).unwrap_or_default())
            } else { login_hint(&engine, &tail) };
            eprintln!("[brain] run {run}: exit {msg}");
            emit(AgentEvent { run, session, text: Some(msg), ..ev("error") });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opts(engine: &str) -> RunOpts {
        RunOpts { engine: engine.into(), prompt: "hi".into(), ..Default::default() }
    }

    #[test]
    fn read_only_is_default_everywhere() {
        let (_, a) = build_command(&opts("droid"));
        assert!(!a.iter().any(|x| x == "--auto"));
        let (_, a) = build_command(&opts("claude"));
        assert!(!a.iter().any(|x| x == "--permission-mode"));
        let (_, a) = build_command(&opts("codex"));
        assert!(a.windows(2).any(|w| w[0] == "-s" && w[1] == "read-only"));
        let (_, a) = build_command(&opts("antigravity"));
        assert_eq!(&a[a.len() - 2..], ["-p", "hi"]);
    }

    #[test]
    fn resume_fork_and_spec_flags() {
        let mut o = opts("droid");
        o.session = Some("S".into());
        o.fork = true;
        o.spec = true;
        o.autonomy = "medium".into();
        let (_, a) = build_command(&o);
        assert!(a.windows(2).any(|w| w == ["--fork", "S"]));
        assert!(a.windows(2).any(|w| w == ["--auto", "medium"]));
        assert!(a.contains(&"--use-spec".to_string()));
        o.engine = "codex".into();
        let (_, a) = build_command(&o);
        assert!(a.windows(2).any(|w| w == ["fork", "S"]));
        assert!(a.windows(2).any(|w| w == ["-s", "read-only"]));
        o.engine = "claude".into();
        let (_, a) = build_command(&o);
        assert!(a.windows(2).any(|w| w == ["--permission-mode", "plan"]));
        assert!(a.contains(&"--fork-session".to_string()));
    }

    #[test]
    fn full_access_maps_to_each_cli() {
        let full = |e: &str| build_command(&RunOpts { autonomy: "high".into(), ..opts(e) }).1;
        assert!(full("droid").windows(2).any(|w| w == ["--auto", "high"]));
        assert!(full("claude").windows(2).any(|w| w == ["--permission-mode", "bypassPermissions"]));
        assert!(full("codex").windows(2).any(|w| w == ["-s", "danger-full-access"]));
        assert!(full("antigravity").contains(&"--dangerously-skip-permissions".to_string()));
    }

    #[test]
    fn model_and_effort_flags() {
        let o = |e: &str| RunOpts { model: "m".into(), effort: "medium".into(), ..opts(e) };
        assert!(build_command(&o("droid")).1.windows(2).any(|w| w == ["-r", "medium"]));
        assert!(build_command(&o("claude")).1.windows(2).any(|w| w == ["--effort", "medium"]));
        assert!(build_command(&o("codex")).1.windows(2).any(|w| w == ["-c", "model_reasoning_effort=medium"]));
        assert!(build_command(&o("antigravity")).1.windows(2).any(|w| w == ["--effort", "medium"]));
    }

    #[test]
    fn parses_real_stream_lines() {
        let d = parse_line("droid", &json!({"type":"completion","finalText":"OK","session_id":"a","usage":{"output_tokens":3}}));
        assert_eq!(d[0].kind, "done");
        assert_eq!(d[0].text.as_deref(), Some("OK"));
        let c = parse_line("claude", &json!({"type":"result","is_error":true,"result":"Not logged in"}));
        assert_eq!(c[0].kind, "error");
        let x = parse_line("codex", &json!({"type":"item.completed","item":{"type":"agent_message","text":"yo"}}));
        assert_eq!(x[0].text.as_deref(), Some("yo"));
        let g = parse_line("antigravity", &json!({"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"he"}}));
        assert_eq!(g[0].kind, "delta");
        let g = parse_line("antigravity", &json!({"event":"result","result":{"status":"SUCCESS","response":"done","conversation_id":"c"}}));
        assert_eq!(g[0].session.as_deref(), Some("c"));
        let dt = parse_line("droid", &json!({"type":"tool_call","toolName":"Read","parameters":{"file_path":"a.rs"},"input":{"file_path":"a.rs"}}));
        assert_eq!(dt[0].text.as_deref(), Some("Read · a.rs"));
    }

    #[test]
    fn system_prompt_passes_to_each_engine() {
        let mut o = opts("droid");
        o.system_prompt = Some("Be concise".into());
        assert!(build_command(&o).1.windows(2).any(|w| w == ["--append-system-prompt", "Be concise"]));
        o.engine = "claude".into();
        assert!(build_command(&o).1.windows(2).any(|w| w == ["--append-system-prompt", "Be concise"]));
        o.engine = "codex".into();
        assert!(build_command(&o).1.last().unwrap().contains("<brain_instructions>\nBe concise\n</brain_instructions>"));
        o.engine = "antigravity".into();
        assert!(build_command(&o).1.last().unwrap().contains("<brain_instructions>\nBe concise\n</brain_instructions>"));
        // Follow-up turns on codex/antigravity shouldn't duplicate the preamble.
        o.session = Some("S1".into());
        assert!(!build_command(&o).1.last().unwrap().contains("<brain_instructions>"));
    }
}
