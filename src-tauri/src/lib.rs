mod audio;
mod dream;
mod engines;
mod memory;
mod platform;
mod rewind;
mod stt;
mod tts;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use audio::AudioRecorder;
use engines::{RunOpts, Runs, ENGINES};
use platform::{config_dir, ActiveWindow};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub engine: String,
    pub models: HashMap<String, String>,
    pub efforts: HashMap<String, String>,
    pub autonomy: String,
    pub voice: String,
    pub smart_clean: bool,
    pub duck: bool,
    pub sounds: bool,
    pub speak_replies: bool,
    pub follow_up: bool,
    pub share_context: bool,
    pub auto_dream: bool,
    pub dream_every: u32,
    pub tts_voice: String,
    pub summon_key: String,
    #[serde(default = "default_hold")]
    pub summon_mode: String,
    pub dictate_key: String,
    pub paste_last_key: String,
    #[serde(default = "default_hold")]
    pub dictate_mode: String,
    pub default_cwd: String,
    pub autostart: bool,
}

fn default_hold() -> String {
    "hold".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: "droid".into(),
            models: HashMap::new(),
            efforts: HashMap::new(),
            autonomy: "high".into(),
            voice: String::new(),
            smart_clean: true,
            duck: true,
            sounds: true,
            speak_replies: false,
            follow_up: false,
            share_context: true,
            auto_dream: true,
            dream_every: 5,
            tts_voice: String::new(),
            summon_key: if cfg!(target_os = "macos") { "Cmd+J" } else { "Ctrl+Shift+Space" }.into(),
            summon_mode: "hold".into(),
            dictate_key: if cfg!(target_os = "macos") { "Alt+Cmd+J" } else { "Ctrl+Alt+D" }.into(),
            paste_last_key: if cfg!(target_os = "macos") { "Alt+Shift+V" } else { "Ctrl+Alt+V" }.into(),
            dictate_mode: "hold".into(),
            default_cwd: String::new(),
            autostart: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Thread {
    pub session: String,
    pub engine: String,
    pub title: String,
    pub cwd: Option<String>,
    pub last: String,
    pub ts: u64,
    pub ok: bool,
    #[serde(default)]
    pub turns: u32,
}

struct Brain {
    rec: Mutex<AudioRecorder>,
    level: Arc<AtomicU32>,
    speaker: tts::Speaker,
    runs: Runs,
    next: AtomicU64,
    snaps: Mutex<HashMap<u64, rewind::Snapshot>>,
    settings: Mutex<Settings>,
    keys: Mutex<Vec<(u32, &'static str)>>,
    ducked: AtomicBool,
    dreaming: AtomicBool,
    window: Mutex<ActiveWindow>,
}

static THREADS_LOCK: Mutex<()> = Mutex::new(());
#[cfg(target_os = "linux")]
static HYPR_RESIZE_SEQ: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static HYPR_RESIZE_LOCK: Mutex<()> = Mutex::new(());

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn file(name: &str) -> PathBuf {
    config_dir().join(name)
}

fn load_settings() -> Settings {
    std::fs::read_to_string(file("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn load_threads() -> Vec<Thread> {
    std::fs::read_to_string(file("threads.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn upsert_thread(mut t: Thread) {
    let _g = THREADS_LOCK.lock();
    let mut all = load_threads();
    if let Some(i) = all.iter().position(|x| x.session == t.session) {
        let old = all.remove(i);
        if !old.title.is_empty() {
            t.title = old.title;
        }
        t.turns = old.turns.saturating_add(1);
    } else {
        t.turns = 1;
    }
    all.insert(0, t);
    all.truncate(60);
    if let Ok(s) = serde_json::to_string(&all) {
        let _ = memory::write_atomic(&file("threads.json"), &s);
    }
}

fn remove_thread(session: &str) {
    let _g = THREADS_LOCK.lock();
    let mut all = load_threads();
    all.retain(|x| x.session != session);
    if let Ok(s) = serde_json::to_string(&all) {
        let _ = memory::write_atomic(&file("threads.json"), &s);
    }
    memory::delete_turns(session);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
fn get_settings(st: State<Brain>) -> Settings {
    lock(&st.settings).clone()
}

#[tauri::command]
fn save_settings(app: AppHandle, st: State<Brain>, settings: Settings) -> Result<Vec<String>, String> {
    let json = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    memory::write_atomic(&file("settings.json"), &json)?;
    let prev = std::mem::replace(&mut *lock(&st.settings), settings.clone());
    let mut errors = Vec::new();
    if prev.autostart != settings.autostart {
        if let Err(e) = platform::set_autostart(settings.autostart) {
            errors.push(format!("Launch at login: {e}"));
        }
    }
    if prev.summon_key != settings.summon_key
        || prev.summon_mode != settings.summon_mode
        || prev.dictate_key != settings.dictate_key
        || prev.paste_last_key != settings.paste_last_key
        || prev.dictate_mode != settings.dictate_mode
    {
        errors.extend(apply_shortcuts(&app, &settings));
    }
    if !settings.speak_replies {
        st.speaker.stop();
    }
    let _ = app.emit("settings", &settings);
    Ok(errors)
}

#[tauri::command]
fn refocus(st: State<Brain>) {
    let pid = lock(&st.window).pid;
    platform::refocus(pid);
}

/// Typing into the HUD needs keyboard focus, which the idle HUD never takes on its own.
#[tauri::command]
fn focus_hud(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_focus();
    }
    platform::hypr_focus("Brain");
}

/// Surfaces the HUD on the active workspace without taking keyboard focus (e.g. when a background run finishes).
#[tauri::command]
fn show_hud_passive(app: AppHandle) {
    show_hud(&app, false);
}

#[derive(Serialize)]
struct Status {
    engines: HashMap<String, bool>,
    voices: HashMap<String, bool>,
    stt: String,
    tts: Option<String>,
    helpers: HashMap<String, bool>,
    memory_count: usize,
    skills_count: usize,
    has_custom_instructions: bool,
    dream: dream::DreamState,
    platform: String,
    hyprland: bool,
    config: String,
    version: String,
}

#[tauri::command]
fn status(app: AppHandle, st: State<Brain>) -> Status {
    let s = lock(&st.settings).clone();
    let mut dream_state = dream::load_state();
    dream_state.running = st.dreaming.load(Ordering::SeqCst);
    Status {
        engines: ENGINES.iter().map(|e| (e.to_string(), platform::which(e).is_some())).collect(),
        voices: stt::PROVIDERS.iter().map(|p| (p.to_string(), stt::signed_in(p))).collect(),
        stt: stt::resolve(&s.voice, &s.engine).unwrap_or("none").into(),
        tts: tts::available_backend().map(String::from),
        helpers: platform::platform_helpers(),
        memory_count: memory::memory_line_count(),
        skills_count: memory::skills_count(),
        has_custom_instructions: memory::has_custom_instructions(),
        dream: dream_state,
        platform: std::env::consts::OS.into(),
        hyprland: platform::hyprland(),
        config: config_dir().to_string_lossy().into(),
        version: app.package_info().version.to_string(),
    }
}

#[tauri::command]
async fn list_models(engine: String) -> Vec<engines::ModelOption> {
    tauri::async_runtime::spawn_blocking(move || engines::discover_models(&engine))
        .await
        .unwrap_or_default()
}

#[tauri::command]
fn start_recording(st: State<Brain>) -> Result<(), String> {
    st.speaker.stop();
    lock(&st.rec).start()?;
    if lock(&st.settings).duck && !st.ducked.swap(true, Ordering::SeqCst) {
        std::thread::spawn(|| platform::duck_audio(true));
    }
    Ok(())
}

fn unduck(st: &Brain) {
    if st.ducked.swap(false, Ordering::SeqCst) {
        std::thread::spawn(|| platform::duck_audio(false));
    }
}

#[tauri::command]
fn level(st: State<Brain>) -> f32 {
    f32::from_bits(st.level.load(Ordering::Relaxed))
}

#[tauri::command]
fn cancel_recording(st: State<Brain>) {
    lock(&st.rec).stop();
    unduck(&st);
}

#[tauri::command]
async fn stop_recording(st: State<'_, Brain>, clean: bool) -> Result<String, String> {
    let pcm = lock(&st.rec).stop();
    unduck(&st);
    let s = lock(&st.settings).clone();
    let provider = stt::resolve(&s.voice, &s.engine).unwrap_or_default();
    let text = tauri::async_runtime::spawn_blocking(move || stt::transcribe(provider, &pcm))
        .await
        .map_err(|e| e.to_string())??;
    Ok(if clean && lock(&st.settings).smart_clean { stt::smart_clean(&text) } else { text })
}

#[tauri::command]
fn run_agent(app: AppHandle, st: State<Brain>, mut opts: RunOpts) -> Result<u64, String> {
    st.speaker.stop();
    let run = st.next.fetch_add(1, Ordering::SeqCst) + 1;
    let s = lock(&st.settings).clone();
    if opts.engine.is_empty() {
        opts.engine = s.engine.clone();
    }
    if opts.model.is_empty() {
        opts.model = s.models.get(&opts.engine).cloned().unwrap_or_default();
    }
    if opts.effort.is_empty() {
        opts.effort = s.efforts.get(&opts.engine).cloned().unwrap_or_default();
    }
    if opts.autonomy.is_empty() {
        opts.autonomy = s.autonomy.clone();
    }
    if opts.cwd.as_deref().map(str::is_empty).unwrap_or(true) {
        opts.cwd = Some(if s.default_cwd.is_empty() { platform::home_dir().to_string_lossy().into() } else { s.default_cwd.clone() });
    }
    let can_modify = !opts.spec && matches!(opts.autonomy.as_str(), "low" | "medium" | "high");
    if can_modify {
        if let Some(snap) = opts.cwd.as_deref().and_then(rewind::take) {
            let mut snaps = lock(&st.snaps);
            snaps.insert(run, snap);
            let oldest: Vec<u64> = snaps.keys().copied().filter(|k| *k + 20 < run).collect();
            oldest.iter().for_each(|k| { snaps.remove(k); });
        }
    }
    let active_win = lock(&st.window).clone();
    if opts.system_prompt.is_none() {
        opts.system_prompt = Some(memory::compose_system_prompt(
            Some(&active_win),
            opts.cwd.as_deref(),
            s.share_context,
            can_modify,
            s.speak_replies,
        ));
    }

    let prompt_copy = opts.prompt.clone();
    let title: String = opts.prompt.lines().next().unwrap_or("").chars().take(80).collect();
    let (engine, cwd) = (opts.engine.clone(), opts.cwd.clone());
    let app2 = app.clone();
    let started = Instant::now();
    let steps = Arc::new(Mutex::new(Vec::<String>::new()));

    engines::spawn(&st.runs, run, opts, move |e| {
        if e.kind == "tool" {
            if let Some(ref step) = e.text {
                if let Ok(mut list) = steps.lock() {
                    if list.len() < 120 {
                        list.push(step.clone());
                    }
                }
            }
        }
        if matches!(e.kind.as_str(), "done" | "error") {
            if let Some(session) = e.session.clone() {
                let reply = e.text.clone().unwrap_or_default();
                let recorded_steps = steps.lock().map(|l| l.clone()).unwrap_or_default();
                memory::append_turn(
                    &session,
                    memory::Turn {
                        prompt: prompt_copy.clone(),
                        reply: reply.clone(),
                        steps: recorded_steps,
                        ts: now(),
                        duration_ms: started.elapsed().as_millis() as u64,
                        ok: e.kind == "done",
                        engine: engine.clone(),
                    },
                );
                upsert_thread(Thread {
                    session,
                    engine: engine.clone(),
                    title: title.clone(),
                    cwd: cwd.clone(),
                    last: reply.chars().take(160).collect(),
                    ts: now(),
                    ok: e.kind == "done",
                    turns: 1,
                });
                let _ = app2.emit("threads", ());
            }
            if e.kind == "done" {
                let mut ds = dream::load_state();
                ds.turns_since_dream = ds.turns_since_dream.saturating_add(1);
                dream::save_state(&ds);
                let app_dream = app2.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1500));
                    let st = app_dream.state::<Brain>();
                    let s = lock(&st.settings).clone();
                    let mut cur = dream::load_state();
                    cur.running = st.dreaming.load(Ordering::SeqCst);
                    if st.runs.active().is_empty() && dream::should_auto_dream(&cur, now(), s.auto_dream, s.dream_every) {
                        let _ = spawn_dream(app_dream, false);
                    }
                });
            }
        }
        let _ = app2.emit("agent", &e);
    })?;
    Ok(run)
}

/// Runs a strict read-only background Dream consolidation pass over recent turns & dictations.
fn spawn_dream(app: AppHandle, force: bool) -> Result<bool, String> {
    let st = app.state::<Brain>();
    if st.dreaming.swap(true, Ordering::SeqCst) {
        return if force { Err("Brain is already dreaming.".into()) } else { Ok(false) };
    }
    let s = lock(&st.settings).clone();
    let engine = if platform::which(&s.engine).is_some() {
        s.engine.clone()
    } else if let Some(found) = ENGINES.iter().find(|e| platform::which(e).is_some()) {
        (*found).to_string()
    } else {
        st.dreaming.store(false, Ordering::SeqCst);
        return Err("No installed agent CLI found for Dream consolidation.".into());
    };
    let state = dream::load_state();
    let session_ids: Vec<String> = load_threads().into_iter().map(|t| t.session).collect();
    let since = if force { 0 } else { state.last_dream_ts };
    let turns = dream::collect_recent_turns(&session_ids, since, 20);
    let dictations = memory::load_dictations();
    if turns.is_empty() && dictations.is_empty() {
        st.dreaming.store(false, Ordering::SeqCst);
        return if force {
            Err("Have a few conversations with Brain first so it has habits to learn from.".into())
        } else {
            Ok(false)
        };
    }
    let prompt = dream::build_dream_prompt(
        &memory::read_memory(),
        &memory::read_skills(),
        &turns,
        &dictations,
        &dream::format_utc_date(now()),
    );
    let mut running_state = state;
    running_state.running = true;
    let _ = app.emit("dream", &running_state);

    let run = st.next.fetch_add(1, Ordering::SeqCst) + 1;
    let opts = RunOpts {
        engine: engine.clone(),
        prompt,
        model: s.models.get(&engine).cloned().unwrap_or_default(),
        effort: String::new(),
        autonomy: "read".into(),
        spec: false,
        session: None,
        fork: false,
        cwd: Some(config_dir().to_string_lossy().into()),
        files: Vec::new(),
        system_prompt: Some(
            "You are running Brain's Dream consolidation pass. Do NOT call any tools, do NOT run shell commands, and do NOT modify files. Reply with ONLY a single valid JSON object containing string fields \"memory\", \"skills\", and \"diary\".".into(),
        ),
    };
    let turns_reviewed = turns.len();
    let app2 = app.clone();
    let res = engines::spawn(&st.runs, run, opts, move |e| {
        if !matches!(e.kind.as_str(), "done" | "error") {
            return;
        }
        let st2 = app2.state::<Brain>();
        if e.kind == "done" {
            let raw = e.text.unwrap_or_default();
            match dream::parse_dream_output(&raw).and_then(|out| dream::apply_dream(&out, now(), turns_reviewed)) {
                Ok(updated) => {
                    st2.dreaming.store(false, Ordering::SeqCst);
                    let _ = app2.emit("dream", &updated);
                    return;
                }
                Err(err) => {
                    eprintln!("[brain] dream parse/apply failed: {err}");
                }
            }
        } else if let Some(err) = e.text {
            eprintln!("[brain] dream failed: {err}");
        }
        st2.dreaming.store(false, Ordering::SeqCst);
        let mut cur = dream::load_state();
        cur.running = false;
        let _ = app2.emit("dream", &cur);
    });
    if let Err(err) = res {
        st.dreaming.store(false, Ordering::SeqCst);
        let mut cur = dream::load_state();
        cur.running = false;
        let _ = app.emit("dream", &cur);
        return Err(err);
    }
    Ok(true)
}

#[tauri::command]
fn stop_run(st: State<Brain>, run: u64) -> bool {
    st.runs.stop(run)
}

#[tauri::command]
fn active_runs(st: State<Brain>) -> Vec<u64> {
    st.runs.active()
}

#[tauri::command]
fn rewind_preview(st: State<Brain>, run: u64) -> Result<rewind::Preview, String> {
    lock(&st.snaps).get(&run).map(rewind::preview).ok_or_else(|| "Nothing to undo for this run (no git snapshot).".into())
}

#[tauri::command]
fn rewind(st: State<Brain>, run: u64) -> Result<rewind::Preview, String> {
    let snap = lock(&st.snaps).remove(&run).ok_or("Nothing to undo for this run.")?;
    rewind::restore(&snap)
}

#[tauri::command]
fn list_threads() -> Vec<Thread> {
    load_threads()
}

#[tauri::command]
fn get_thread_history(session: String) -> Vec<memory::Turn> {
    memory::load_turns(&session)
}

#[tauri::command]
fn delete_thread(app: AppHandle, session: String) {
    remove_thread(&session);
    let _ = app.emit("threads", ());
}

#[tauri::command]
fn get_memory() -> String {
    memory::read_memory()
}

#[tauri::command]
fn save_memory(text: String) -> Result<(), String> {
    memory::write_memory(&text)
}

#[tauri::command]
fn get_instructions() -> String {
    memory::read_instructions()
}

#[tauri::command]
fn save_instructions(text: String) -> Result<(), String> {
    memory::write_instructions(&text)
}

#[tauri::command]
fn reset_instructions() -> String {
    memory::reset_instructions()
}

#[tauri::command]
fn get_skills() -> String {
    memory::read_skills()
}

#[tauri::command]
fn save_skills(text: String) -> Result<(), String> {
    memory::write_skills(&text)
}

#[tauri::command]
fn get_dream_state(st: State<Brain>) -> dream::DreamState {
    let mut s = dream::load_state();
    s.running = st.dreaming.load(Ordering::SeqCst);
    s
}

#[tauri::command]
fn get_dream_diary() -> String {
    dream::read_diary()
}

#[tauri::command]
fn run_dream(app: AppHandle) -> Result<bool, String> {
    spawn_dream(app, true)
}

#[tauri::command]
fn revert_dream(app: AppHandle) -> Result<dream::DreamState, String> {
    let st = dream::revert_last_dream(now())?;
    let _ = app.emit("dream", &st);
    Ok(st)
}

#[tauri::command]
fn speak_text(st: State<Brain>, text: String) -> Result<bool, String> {
    let voice = lock(&st.settings).tts_voice.clone();
    st.speaker.speak(&text, &voice)
}

#[tauri::command]
fn stop_speaking(st: State<Brain>) {
    st.speaker.stop();
}

#[tauri::command]
fn list_dictations() -> Vec<memory::Dictation> {
    memory::load_dictations()
}

#[tauri::command]
fn save_dictation(text: String) {
    memory::push_dictation(text, now());
}

#[tauri::command]
async fn paste_last_dictation(st: State<'_, Brain>) -> Result<String, String> {
    let last = memory::load_dictations()
        .into_iter()
        .next()
        .ok_or_else(|| "No previous dictation yet.".to_string())?;
    let pid = lock(&st.window).pid;
    let text = last.text.clone();
    tauri::async_runtime::spawn_blocking(move || {
        platform::refocus(pid);
        std::thread::sleep(Duration::from_millis(120));
        platform::paste_into_active_app(&text)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(last.text)
}

#[derive(Serialize)]
struct UpdateInfo {
    current: String,
    latest: String,
    available: bool,
    url: String,
}

fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.trim().trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
    };
    let (a, b) = (parse(current), parse(latest));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if y > x {
            return true;
        }
        if y < x {
            return false;
        }
    }
    false
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<UpdateInfo, String> {
    let current = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let resp = ureq::get("https://api.github.com/repos/isHeSatoshi/brain/releases/latest")
            .timeout(Duration::from_secs(10))
            .set("User-Agent", concat!("brain/", env!("CARGO_PKG_VERSION")))
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| format!("Could not check for updates: {e}"))?;
        let v: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
        let tag = v["tag_name"].as_str().unwrap_or(&current).trim_start_matches('v').to_string();
        let url = v["html_url"].as_str().unwrap_or("https://github.com/isHeSatoshi/brain/releases").to_string();
        Ok(UpdateInfo {
            available: is_newer_version(&current, &tag),
            current,
            latest: tag,
            url,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn context(st: State<Brain>) -> ActiveWindow {
    lock(&st.window).clone()
}

/// Captures the app the user was looking at: focus goes back to it first, so the HUD stays out of the shot.
#[tauri::command]
async fn screenshot(st: State<'_, Brain>) -> Result<String, String> {
    let pid = lock(&st.window).pid;
    tauri::async_runtime::spawn_blocking(move || {
        platform::refocus(pid);
        std::thread::sleep(Duration::from_millis(160));
        platform::capture_screen()
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn paste_text(st: State<'_, Brain>, text: String) -> Result<(), String> {
    let pid = lock(&st.window).pid;
    tauri::async_runtime::spawn_blocking(move || {
        platform::refocus(pid);
        std::thread::sleep(Duration::from_millis(140));
        platform::paste_into_active_app(&text)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    platform::copy_to_clipboard(&text)
}

#[tauri::command]
fn open_terminal(engine: String, session: String, cwd: Option<String>) -> Result<(), String> {
    platform::open_in_terminal(&engine, &session, cwd.as_deref())
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    platform::open_url(&path)
}

/// Keep a fixed canvas on Linux compositors that honor the GTK input region. This avoids
/// WebKitGTK repaint problems seen after window resizes on some Wayland drivers.
#[cfg(target_os = "linux")]
const CANVAS: (f64, f64) = (600.0, 660.0);
#[cfg(target_os = "linux")]
const IDLE_HUD: (f64, f64) = (58.0, 24.0);
const MARGIN: f64 = 26.0;

fn place_bottom_center(w: &tauri::WebviewWindow, width: f64, height: f64) {
    if platform::hypr_place("Brain", width, height, MARGIN, false) {
        return;
    }
    if let Ok(Some(m)) = w.current_monitor().or_else(|_| w.primary_monitor()) {
        let sf = m.scale_factor();
        let (mw, mh) = (m.size().width as f64, m.size().height as f64);
        let x = m.position().x as f64 + (mw - width * sf) / 2.0;
        let y = m.position().y as f64 + mh - (height + MARGIN) * sf;
        let _ = w.set_position(PhysicalPosition::new(x as i32, y as i32));
    }
}

/// Fits the HUD to its content (width/height in CSS px), anchored bottom-center.
/// `rects` are the visible pieces in viewport px; on Linux only they take pointer input.
#[tauri::command]
fn resize_hud(app: AppHandle, width: f64, height: f64, rects: Vec<[f64; 4]>) -> Result<(), String> {
    let w = app.get_webview_window("main").ok_or("no window")?;
    #[cfg(target_os = "linux")]
    {
        let width = width.max(IDLE_HUD.0);
        let height = height.max(IDLE_HUD.1);
        if platform::hyprland() {
            // Run compositor placement off the GTK main thread; serialize & skip superseded sizes.
            let seq = HYPR_RESIZE_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
            std::thread::spawn(move || {
                let _guard = lock(&HYPR_RESIZE_LOCK);
                if HYPR_RESIZE_SEQ.load(Ordering::SeqCst) == seq {
                    platform::hypr_place("Brain", width, height, MARGIN, true);
                }
            });
        }
        let w2 = w.clone();
        w.run_on_main_thread(move || set_input_region(&w2, &rects)).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = rects;
        let width = width.max(58.0);
        let height = height.max(24.0);
        w.set_size(LogicalSize::new(width, height)).map_err(|e| e.to_string())?;
        place_bottom_center(&w, width, height);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn set_input_region(w: &tauri::WebviewWindow, rects: &[[f64; 4]]) {
    use gtk::prelude::WidgetExt;
    if let Ok(gw) = w.gtk_window() {
        let rects: Vec<_> = rects
            .iter()
            .map(|[x, y, wd, ht]| gtk::cairo::RectangleInt::new(x.floor() as i32, y.floor() as i32, wd.ceil() as i32 + 1, ht.ceil() as i32 + 1))
            .collect();
        gw.input_shape_combine_region(Some(&gtk::cairo::Region::create_rectangles(&rects)));
    }
}

#[tauri::command]
fn quit(app: AppHandle, st: State<Brain>) {
    st.speaker.stop();
    app.exit(0);
}

#[tauri::command]
fn open_settings(app: AppHandle) {
    trigger(&app, "settings", true);
}

#[tauri::command]
fn summon(app: AppHandle) {
    trigger(&app, "summon-toggle", true);
}

#[tauri::command]
fn run_example(app: AppHandle, prompt: String) {
    show_hud(&app, false);
    let _ = app.emit("trigger", serde_json::json!({ "name": "example", "pressed": true, "prompt": prompt }));
}

/// A normal desktop window, separate from the HUD, so settings are easy to find and use.
fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        platform::hypr_focus("Brain settings");
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(app, "settings", tauri::WebviewUrl::App("index.html".into()))
        .title("Brain settings")
        .inner_size(860.0, 620.0)
        .min_inner_size(640.0, 440.0)
        .center()
        .initialization_script("window.__BRAIN_VIEW = 'settings';")
        .build();
    if let Err(e) = built {
        eprintln!("[brain] settings window: {e}");
    }
}

fn show_hud(app: &AppHandle, focus: bool) {
    if let Some(w) = app.get_webview_window("main") {
        #[cfg(target_os = "linux")]
        if platform::hyprland() {
            let (width, height) = w.inner_size().ok().zip(w.scale_factor().ok())
                .map(|(size, scale)| (size.width as f64 / scale, size.height as f64 / scale))
                .unwrap_or(IDLE_HUD);
            place_bottom_center(&w, width, height);
        } else {
            place_bottom_center(&w, CANVAS.0, CANVAS.1);
        }
        let _ = w.show();
        if focus {
            let _ = w.set_focus();
            platform::hypr_focus("Brain");
        }
    }
}

/// Entry point for every trigger: global shortcut, tray, or `brain <cmd>` over the local socket.
fn trigger(app: &AppHandle, name: &str, pressed: bool) {
    let app = app.clone();
    let name = name.to_string();
    std::thread::spawn(move || {
        if pressed && matches!(name.as_str(), "summon" | "summon-toggle" | "paste-last" | "dictate" | "dictate-toggle") {
            let w = platform::get_active_window();
            if w.window_title != "Brain" && w.window_title != "Brain settings" {
                *lock(&app.state::<Brain>().window) = w;
            }
        }
        if name == "settings" {
            return show_settings(&app);
        }
        if matches!(name.as_str(), "summon" | "summon-toggle") {
            if pressed {
                app.state::<Brain>().speaker.stop();
                show_hud(&app, true);
            }
        } else if pressed {
            show_hud(&app, false);
        }
        let _ = app.emit("trigger", serde_json::json!({ "name": name, "pressed": pressed }));
    });
}

fn apply_shortcuts(app: &AppHandle, s: &Settings) -> Vec<String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    // Wayland has no global-hotkey API for apps; on Hyprland Brain binds through the compositor instead.
    let (s_press, s_release) = if s.summon_mode == "toggle" { ("summon", None) } else { ("summon-start", Some("summon-stop")) };
    let (d_press, d_release) = if s.dictate_mode == "toggle" { ("dictate", None) } else { ("dictate-start", Some("dictate-stop")) };
    if let Some(errors) = platform::hypr_bind(&[
        (s.summon_key.as_str(), s_press, s_release),
        (s.dictate_key.as_str(), d_press, d_release),
        (s.paste_last_key.as_str(), "paste-last", None),
    ]) {
        return errors;
    }
    let mut keys = Vec::new();
    let mut errors = Vec::new();
    for (name, key) in [("summon", &s.summon_key), ("dictate", &s.dictate_key), ("paste-last", &s.paste_last_key)] {
        if key.trim().is_empty() {
            continue;
        }
        match key.parse::<Shortcut>() {
            Ok(sc) => match gs.register(sc) {
                Ok(()) => keys.push((sc.id(), name)),
                Err(e) => errors.push(format!("{name} ({key}): {e}")),
            },
            Err(e) => errors.push(format!("{name} ({key}): {e}")),
        }
    }
    *lock(&app.state::<Brain>().keys) = keys;
    errors
}

#[cfg(unix)]
fn socket_path() -> PathBuf {
    file("brain.sock")
}

/// Forwards a command to an already running Brain. Returns false when none is running.
pub fn send_ipc(msg: &str) -> bool {
    #[cfg(unix)]
    {
        use std::io::Write;
        if let Ok(mut s) = std::os::unix::net::UnixStream::connect(socket_path()) {
            return s.write_all(msg.as_bytes()).is_ok();
        }
    }
    let _ = msg;
    false
}

#[cfg(unix)]
fn listen_ipc(app: AppHandle) {
    use std::io::Read;
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else { return };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut msg = String::new();
            let _ = stream.read_to_string(&mut msg);
            match msg.trim() {
                "summon-start" => trigger(&app, "summon", true),
                "summon-stop" => trigger(&app, "summon", false),
                "summon" | "" => trigger(&app, "summon-toggle", true),
                "settings" => trigger(&app, "settings", true),
                "dictate-start" => trigger(&app, "dictate", true),
                "dictate-stop" => trigger(&app, "dictate", false),
                "dictate" => trigger(&app, "dictate-toggle", true),
                "paste-last" => trigger(&app, "paste-last", true),
                "dream" => {
                    let _ = spawn_dream(app.clone(), true);
                }
                "quit" => {
                    app.state::<Brain>().speaker.stop();
                    app.exit(0);
                }
                _ => {}
            }
        }
    });
}

fn augment_path() {
    let h = platform::home_dir();
    let mut extra: Vec<PathBuf> = vec![
        h.join(".local/bin"),
        h.join(".local/share/mise/shims"),
        h.join(".local/share/mise/command-wrappers/bin"),
        h.join(".factory/bin"),
        h.join(".bun/bin"),
        h.join(".npm-global/bin"),
        h.join(".volta/bin"),
        h.join(".cargo/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ];
    if let Some(a) = std::env::var_os("APPDATA") {
        extra.push(PathBuf::from(a).join("npm"));
    }
    let mut paths: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for p in extra {
        if p.is_dir() && !paths.contains(&p) {
            paths.push(p);
        }
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        std::env::set_var("PATH", joined);
    }
}

pub fn run() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let cmd = arg.trim_start_matches('-');
    if matches!(cmd, "version" | "V") {
        println!("brain {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // Opening Brain again from the app launcher brings up its settings.
    if send_ipc(if cmd.is_empty() { "settings" } else { cmd }) {
        return;
    }
    if matches!(cmd, "quit" | "summon-start" | "summon-stop" | "dictate-start" | "dictate-stop" | "paste-last" | "dream") {
        return;
    }
    let first_run = !file("settings.json").exists();
    let open_settings_now = first_run || cmd.is_empty() || cmd == "settings";
    augment_path();
    // NVIDIA's explicit sync makes WebKitGTK's DMABUF renderer die with Wayland protocol error 71.
    // Disabling DMABUF instead falls back to a CPU path that drops undamaged pixels of transparent windows.
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/proc/driver/nvidia").exists() && std::env::var_os("__NV_DISABLE_EXPLICIT_SYNC").is_none() {
        std::env::set_var("__NV_DISABLE_EXPLICIT_SYNC", "1");
    }
    let settings = load_settings();
    let recorder = AudioRecorder::new();
    let level_handle = recorder.level_handle();

    let builder = tauri::Builder::default();
    // Windows has no Unix socket, so a second launch hands its command to the running instance here.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _| {
        match argv.get(1).map(|a| a.trim_start_matches('-')).unwrap_or("settings") {
            "summon" => trigger(app, "summon-toggle", true),
            "dictate" => trigger(app, "dictate-toggle", true),
            "paste-last" => trigger(app, "paste-last", true),
            "dream" => {
                let _ = spawn_dream(app.clone(), true);
            }
            "quit" => {
                app.state::<Brain>().speaker.stop();
                app.exit(0);
            }
            "background" => {}
            _ => trigger(app, "settings", true),
        }
    }));
    builder
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, sc, event| {
                    let name = lock(&app.state::<Brain>().keys).iter().find(|(id, _)| *id == sc.id()).map(|(_, n)| *n);
                    if let Some(n) = name {
                        let pressed = event.state() == ShortcutState::Pressed;
                        if pressed || n == "dictate" || n == "summon" {
                            trigger(app, n, pressed);
                        }
                    }
                })
                .build(),
        )
        .manage(Brain {
            rec: Mutex::new(recorder),
            level: level_handle,
            speaker: tts::Speaker::default(),
            runs: Runs::default(),
            next: AtomicU64::new(0),
            snaps: Mutex::new(HashMap::new()),
            settings: Mutex::new(settings.clone()),
            keys: Mutex::new(Vec::new()),
            ducked: AtomicBool::new(false),
            dreaming: AtomicBool::new(false),
            window: Mutex::new(ActiveWindow::default()),
        })
        .setup(move |app| {
            let h = app.handle().clone();
            let errs = apply_shortcuts(&h, &settings);
            if !errs.is_empty() {
                eprintln!("[brain] shortcuts: {}", errs.join("; "));
            }
            #[cfg(unix)]
            listen_ipc(h.clone());

            let menu = Menu::with_items(
                app,
                &[
                    &MenuItem::with_id(app, "summon", "Talk to Brain", true, None::<&str>)?,
                    &MenuItem::with_id(app, "paste-last", "Paste last dictation", true, None::<&str>)?,
                    &MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?,
                    &MenuItem::with_id(app, "quit", "Quit Brain", true, None::<&str>)?,
                ],
            )?;
            let mut tray = TrayIconBuilder::with_id("brain").tooltip("Brain").menu(&menu).on_menu_event(|app, e| match e.id().as_ref() {
                "quit" => {
                    app.state::<Brain>().speaker.stop();
                    app.exit(0);
                }
                "summon" => trigger(app, "summon-toggle", true),
                id => trigger(app, id, true),
            });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            #[cfg(target_os = "linux")]
            {
                let (width, height) = if platform::hyprland() { IDLE_HUD } else { CANVAS };
                platform::hypr_rule("brain", width, height, MARGIN);
                if let Some(w) = app.get_webview_window("main") {
                    if platform::hyprland() {
                        let _ = w.set_min_size(None::<LogicalSize<f64>>);
                    }
                    let _ = w.set_size(LogicalSize::new(width, height));
                    set_input_region(&w, &[]);
                }
            }
            show_hud(&h, false);
            platform::hypr_float("Brain");
            if first_run {
                let _ = std::fs::create_dir_all(config_dir());
                let _ = memory::write_atomic(&file("settings.json"), &serde_json::to_string_pretty(&settings).unwrap_or_default());
            }
            if open_settings_now {
                show_settings(&h);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            status,
            list_models,
            start_recording,
            level,
            cancel_recording,
            stop_recording,
            run_agent,
            stop_run,
            active_runs,
            rewind_preview,
            rewind,
            list_threads,
            get_thread_history,
            delete_thread,
            get_memory,
            save_memory,
            get_instructions,
            save_instructions,
            reset_instructions,
            get_skills,
            save_skills,
            get_dream_state,
            get_dream_diary,
            run_dream,
            revert_dream,
            speak_text,
            stop_speaking,
            list_dictations,
            save_dictation,
            paste_last_dictation,
            check_update,
            context,
            screenshot,
            paste_text,
            copy_text,
            open_terminal,
            open_path,
            resize_hud,
            refocus,
            open_settings,
            summon,
            run_example,
            focus_hud,
            show_hud_passive,
            quit
        ])
        .run(tauri::generate_context!())
        .expect("error while running Brain");
}

#[cfg(test)]
mod tests {
    use super::is_newer_version;

    #[test]
    fn settings_defaults_summon_and_dictate_to_hold() {
        let s: super::Settings = serde_json::from_str(r#"{"engine":"droid"}"#).expect("deserializes partial settings");
        assert_eq!(s.summon_mode, "hold");
        assert_eq!(s.dictate_mode, "hold");
    }

    #[test]
    fn compares_semver_versions() {
        assert!(is_newer_version("0.2.3", "0.3.0"));
        assert!(is_newer_version("0.3.0", "v0.3.1"));
        assert!(is_newer_version("0.3.0", "1.0.0"));
        assert!(!is_newer_version("0.3.0", "0.3.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
    }
}
