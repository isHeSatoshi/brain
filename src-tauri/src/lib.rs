mod audio;
mod engines;
mod platform;
mod rewind;
mod stt;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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
    pub summon_key: String,
    pub dictate_key: String,
    pub dictate_mode: String,
    pub default_cwd: String,
    pub autostart: bool,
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
            summon_key: if cfg!(target_os = "macos") { "Cmd+J" } else { "Ctrl+Shift+Space" }.into(),
            dictate_key: if cfg!(target_os = "macos") { "Alt+Cmd+J" } else { "Ctrl+Alt+D" }.into(),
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
}

struct Brain {
    rec: Mutex<AudioRecorder>,
    runs: Runs,
    next: AtomicU64,
    snaps: Mutex<HashMap<u64, rewind::Snapshot>>,
    settings: Mutex<Settings>,
    keys: Mutex<Vec<(u32, &'static str)>>,
    ducked: AtomicBool,
    window: Mutex<ActiveWindow>,
}

static THREADS_LOCK: Mutex<()> = Mutex::new(());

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
    }
    all.insert(0, t);
    all.truncate(60);
    if let Ok(s) = serde_json::to_string(&all) {
        let _ = std::fs::write(file("threads.json"), s);
    }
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
    std::fs::write(file("settings.json"), serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let prev = std::mem::replace(&mut *lock(&st.settings), settings.clone());
    let mut errors = Vec::new();
    if prev.autostart != settings.autostart {
        if let Err(e) = platform::set_autostart(settings.autostart) {
            errors.push(format!("Launch at login: {e}"));
        }
    }
    if prev.summon_key != settings.summon_key || prev.dictate_key != settings.dictate_key || prev.dictate_mode != settings.dictate_mode {
        errors.extend(apply_shortcuts(&app, &settings));
    }
    let _ = app.emit("settings", &settings);
    Ok(errors)
}

#[tauri::command]
fn refocus(st: State<Brain>) {
    let pid = lock(&st.window).pid;
    platform::hypr_focusable("Brain", false);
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

#[derive(Serialize)]
struct Status {
    engines: HashMap<String, bool>,
    voices: HashMap<String, bool>,
    stt: String,
    platform: String,
    hyprland: bool,
    config: String,
    version: String,
}

#[tauri::command]
fn status(app: AppHandle, st: State<Brain>) -> Status {
    let s = lock(&st.settings).clone();
    Status {
        engines: ENGINES.iter().map(|e| (e.to_string(), platform::which(e).is_some())).collect(),
        voices: stt::PROVIDERS.iter().map(|p| (p.to_string(), stt::signed_in(p))).collect(),
        stt: stt::resolve(&s.voice, &s.engine).unwrap_or("none").into(),
        platform: std::env::consts::OS.into(),
        hyprland: std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
        config: config_dir().to_string_lossy().into(),
        version: app.package_info().version.to_string(),
    }
}

#[tauri::command]
fn start_recording(st: State<Brain>) -> Result<(), String> {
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
    lock(&st.rec).current_level()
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
    if !opts.spec && matches!(opts.autonomy.as_str(), "low" | "medium" | "high") {
        if let Some(snap) = opts.cwd.as_deref().and_then(rewind::take) {
            let mut snaps = lock(&st.snaps);
            snaps.insert(run, snap);
            let oldest: Vec<u64> = snaps.keys().copied().filter(|k| *k + 20 < run).collect();
            oldest.iter().for_each(|k| { snaps.remove(k); });
        }
    }
    let title: String = opts.prompt.lines().next().unwrap_or("").chars().take(80).collect();
    let (engine, cwd) = (opts.engine.clone(), opts.cwd.clone());
    let app2 = app.clone();
    engines::spawn(&st.runs, run, opts, move |e| {
        if matches!(e.kind.as_str(), "done" | "error") {
            if let Some(session) = e.session.clone() {
                upsert_thread(Thread {
                    session,
                    engine: engine.clone(),
                    title: title.clone(),
                    cwd: cwd.clone(),
                    last: e.text.clone().unwrap_or_default().chars().take(160).collect(),
                    ts: now(),
                    ok: e.kind == "done",
                });
                let _ = app2.emit("threads", ());
            }
        }
        let _ = app2.emit("agent", &e);
    })?;
    Ok(run)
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

/// Fixed window size on Linux. WebKitGTK stops repainting reliably after resizes on several
/// Wayland compositors and drivers, so the window never resizes and only the content takes input.
#[cfg(target_os = "linux")]
const CANVAS: (f64, f64) = (600.0, 660.0);
const MARGIN: f64 = 26.0;

fn place_bottom_center(w: &tauri::WebviewWindow, width: f64, height: f64) {
    if platform::hypr_move("Brain", width, height, MARGIN) {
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
        let _ = (width, height);
        let w2 = w.clone();
        w.run_on_main_thread(move || set_input_region(&w2, &rects)).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = rects;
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
fn quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn open_settings(app: AppHandle) {
    trigger(&app, "settings", true);
}

#[tauri::command]
fn summon(app: AppHandle) {
    trigger(&app, "summon", true);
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
        .inner_size(820.0, 580.0)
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
        place_bottom_center(&w, CANVAS.0, CANVAS.1);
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
        if pressed && (name == "summon" || name.starts_with("dictate")) {
            let w = platform::get_active_window();
            if w.window_title != "Brain" {
                *lock(&app.state::<Brain>().window) = w;
            }
        }
        if name == "settings" {
            return show_settings(&app);
        }
        if name == "summon" {
            show_hud(&app, true);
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
    let (press, release) = if s.dictate_mode == "hold" { ("dictate-start", Some("dictate-stop")) } else { ("dictate", None) };
    if let Some(errors) = platform::hypr_bind(&[(s.summon_key.as_str(), "summon", None), (s.dictate_key.as_str(), press, release)]) {
        return errors;
    }
    let mut keys = Vec::new();
    let mut errors = Vec::new();
    for (name, key) in [("summon", &s.summon_key), ("dictate", &s.dictate_key)] {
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
                "summon" | "" => trigger(&app, "summon", true),
                "settings" => trigger(&app, "settings", true),
                "dictate-start" => trigger(&app, "dictate", true),
                "dictate-stop" => trigger(&app, "dictate", false),
                "dictate" => trigger(&app, "dictate-toggle", true),
                "quit" => app.exit(0),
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
    // Opening Brain again from the app launcher brings up its settings.
    if send_ipc(if cmd.is_empty() { "settings" } else { cmd }) {
        return;
    }
    if matches!(cmd, "quit" | "dictate-start" | "dictate-stop") {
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

    let builder = tauri::Builder::default();
    // Windows has no Unix socket, so a second launch hands its command to the running instance here.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _| {
        match argv.get(1).map(|a| a.trim_start_matches('-')).unwrap_or("settings") {
            "summon" => trigger(app, "summon", true),
            "dictate" => trigger(app, "dictate-toggle", true),
            "quit" => app.exit(0),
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
                        if pressed || n == "dictate" {
                            trigger(app, n, pressed);
                        }
                    }
                })
                .build(),
        )
        .manage(Brain {
            rec: Mutex::new(AudioRecorder::new()),
            runs: Runs::default(),
            next: AtomicU64::new(0),
            snaps: Mutex::new(HashMap::new()),
            settings: Mutex::new(settings.clone()),
            keys: Mutex::new(Vec::new()),
            ducked: AtomicBool::new(false),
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
                    &MenuItem::with_id(app, "summon", "Summon Brain", true, None::<&str>)?,
                    &MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?,
                    &MenuItem::with_id(app, "quit", "Quit Brain", true, None::<&str>)?,
                ],
            )?;
            let mut tray = TrayIconBuilder::with_id("brain").tooltip("Brain").menu(&menu).on_menu_event(|app, e| match e.id().as_ref() {
                "quit" => app.exit(0),
                id => trigger(app, id, true),
            });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            #[cfg(target_os = "linux")]
            {
                platform::hypr_rule("brain", CANVAS.0, CANVAS.1, MARGIN);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_size(LogicalSize::new(CANVAS.0, CANVAS.1));
                    set_input_region(&w, &[]);
                }
            }
            show_hud(&h, false);
            platform::hypr_float("Brain");
            if first_run {
                let _ = std::fs::create_dir_all(config_dir());
                let _ = std::fs::write(file("settings.json"), serde_json::to_string_pretty(&settings).unwrap_or_default());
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
            focus_hud,
            quit
        ])
        .on_window_event(|w, e| {
            if w.label() == "main" && matches!(e, tauri::WindowEvent::Focused(false)) {
                std::thread::spawn(|| platform::hypr_focusable("Brain", false));
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Brain");
}
