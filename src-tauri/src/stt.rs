//! Speech-to-text through the cloud service of a coding agent the user already signed in to.
//! Brain reuses the login each CLI saved on this computer, so there are no API keys.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde_json::Value;

use crate::audio::{compute_rms, encode_wav_pcm16, TARGET_SAMPLE_RATE};
use crate::platform::{hide_console, home_dir, which};

/// Voice services, keyed like the engines: Factory, Claude, ChatGPT (Codex).
pub const PROVIDERS: [&str; 3] = ["droid", "claude", "codex"];
const SILENCE_RMS: f32 = 0.004;

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn read_json(p: PathBuf) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

#[allow(dead_code)]
fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(cmd);
    hide_console(&mut c);
    let out = c.args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Seconds until a JWT expires (negative once expired). Unknown formats count as valid.
fn jwt_ttl(token: &str) -> i64 {
    let exp = token
        .split('.')
        .nth(1)
        .and_then(|p| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["exp"].as_i64());
    exp.map(|e| e - now_secs() as i64).unwrap_or(i64::MAX)
}

/// Runs a CLI so it refreshes its own login, the way the user would.
fn nudge(cmd: &str, args: &[&str]) {
    if let Some(bin) = which(cmd) {
        let mut c = Command::new(bin);
        hide_console(&mut c);
        let _ = c.args(args).stdin(std::process::Stdio::null()).output();
    }
}

// ---------- Factory ----------

fn factory_dir() -> PathBuf {
    std::env::var_os("FACTORY_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".factory"))
}

#[cfg(windows)]
fn windows_credential(target: &str) -> Option<String> {
    use windows_sys::Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC};
    let wide: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated and `cred` is freed with CredFree after the blob is copied.
    unsafe {
        if CredReadW(wide.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 || cred.is_null() {
            return None;
        }
        let c = &*cred;
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
        CredFree(cred as _);
        String::from_utf8(blob).ok()
    }
}

/// The OS keyring entry written by the CLI's keytar module.
fn keyring(service: &str, account: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    return output("/usr/bin/security", &["find-generic-password", "-s", service, "-a", account, "-w"]);
    #[cfg(windows)]
    return windows_credential(&format!("{service}/{account}"));
    #[cfg(all(unix, not(target_os = "macos")))]
    return output("secret-tool", &["lookup", "service", service, "account", account]);
}

fn factory_store() -> Option<(PathBuf, &'static str)> {
    let d = factory_dir();
    [("auth.v2.keyring", "keyring"), ("auth.v2.loginkeychain", "security"), ("auth.v2.file", "file")]
        .into_iter()
        .map(|(f, k)| (d.join(f), k))
        .find(|(p, _)| p.is_file())
}

/// droid keeps its login AES-256-GCM encrypted as `iv:tag:data` (16-byte IV), with the key in the OS keyring or a key file.
fn factory_token() -> Result<String, String> {
    use aes_gcm::aead::{consts::U16, generic_array::GenericArray, Aead, KeyInit};
    type Cipher = aes_gcm::AesGcm<aes_gcm::aes::Aes256, U16>;
    let (path, kind) = factory_store().ok_or("Sign in to Factory first: run droid once.")?;
    let key = match kind {
        "keyring" => keyring("Factory CLI", "auth-encryption-key"),
        "security" => keyring("Factory CLI", "auth-encryption-key-security-cli"),
        _ => std::fs::read_to_string(factory_dir().join("auth.v2.key")).ok(),
    }
    .ok_or("Brain could not read the Factory login from the system keyring.")?;
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|e| e.to_string());
    let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let parts: Vec<&str> = raw.trim().split(':').collect();
    let [iv, tag, data] = parts[..] else { return Err("Unknown Factory login format.".into()) };
    let (iv, mut sealed) = (b64(iv)?, b64(data)?);
    if iv.len() != 16 {
        return Err("Unknown Factory login format.".into());
    }
    sealed.extend(b64(tag)?);
    let plain = Cipher::new_from_slice(&b64(&key)?)
        .map_err(|e| e.to_string())?
        .decrypt(GenericArray::from_slice(&iv), sealed.as_slice())
        .map_err(|_| "Brain could not unlock the Factory login.")?;
    let v: Value = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;
    v["access_token"].as_str().map(str::to_string).ok_or_else(|| "Sign in to Factory first: run droid once.".into())
}

fn factory(wav: Vec<u8>) -> Result<String, String> {
    let mut token = factory_token()?;
    if jwt_ttl(&token) < 60 {
        nudge("droid", &["doctor"]);
        token = factory_token()?;
    }
    let v = upload("https://api.factory.ai/api/audio/transcriptions", &token, &[], wav)?;
    Ok(v["text"].as_str().unwrap_or("").to_string())
}

// ---------- ChatGPT (Codex) ----------

fn codex_auth() -> Option<Value> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".codex"));
    read_json(home.join("auth.json")).filter(|v| v["tokens"]["access_token"].is_string())
}

/// The ChatGPT dictation endpoint Codex uses when signed in with a ChatGPT plan.
fn codex(wav: Vec<u8>) -> Result<String, String> {
    let auth = codex_auth().ok_or("Sign in to ChatGPT first: run codex login.")?;
    let token = auth["tokens"]["access_token"].as_str().unwrap_or_default();
    if jwt_ttl(token) < 60 {
        return Err("Your ChatGPT login expired. Run codex once to refresh it.".into());
    }
    let account = auth["tokens"]["account_id"].as_str().unwrap_or_default();
    let headers: Vec<(&str, &str)> = if account.is_empty() { vec![] } else { vec![("ChatGPT-Account-Id", account)] };
    let v = upload("https://chatgpt.com/backend-api/transcribe", token, &headers, wav)?;
    Ok(v["text"].as_str().unwrap_or("").to_string())
}

fn upload(url: &str, token: &str, headers: &[(&str, &str)], wav: Vec<u8>) -> Result<Value, String> {
    let boundary = format!("brain{}", now_secs());
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    )
    .into_bytes();
    body.extend(wav);
    body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
    let mut req = ureq::post(url)
        .timeout(Duration::from_secs(60))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .set("User-Agent", concat!("brain/", env!("CARGO_PKG_VERSION")));
    for (k, v) in headers {
        req = req.set(k, v);
    }
    match req.send_bytes(&body) {
        Ok(r) => r.into_json().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(401 | 403, _)) => Err("The voice service turned down your login. Sign in to that agent again.".into()),
        Err(ureq::Error::Status(code, r)) => {
            Err(format!("Voice service error {code}: {}", r.into_string().unwrap_or_default().chars().take(200).collect::<String>()))
        }
        Err(e) => Err(format!("Could not reach the voice service: {e}")),
    }
}

// ---------- Claude ----------

fn claude_creds() -> Option<Value> {
    #[cfg(target_os = "macos")]
    if let Some(v) = output("/usr/bin/security", &["find-generic-password", "-s", "Claude Code-credentials", "-w"])
        .and_then(|s| serde_json::from_str(&s).ok())
    {
        return Some(v);
    }
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".claude"));
    read_json(dir.join(".credentials.json"))
}

fn claude_token() -> Option<String> {
    let v = claude_creds()?;
    let o = &v["claudeAiOauth"];
    let expires = o["expiresAt"].as_u64().unwrap_or(0) / 1000;
    if expires < now_secs() + 120 {
        return None;
    }
    o["accessToken"].as_str().map(str::to_string)
}

/// The streaming endpoint behind Claude Code's /voice, fed the whole clip and then flushed.
fn claude(pcm: &[i16]) -> Result<String, String> {
    use tungstenite::client::IntoClientRequest;
    use tungstenite::{stream::MaybeTlsStream, Message};
    if claude_creds().is_none() {
        return Err("Sign in to Claude first: run claude once.".into());
    }
    let token = claude_token()
        .or_else(|| {
            nudge("claude", &["auth", "status"]);
            claude_token()
        })
        .or_else(|| {
            // Any real request makes Claude Code refresh its login.
            nudge("claude", &["-p", "Reply with just: ok", "--model", "haiku"]);
            claude_token()
        })
        .ok_or("Your Claude login expired. Run claude once to refresh it.")?;
    let url = "wss://api.anthropic.com/api/ws/speech_to_text/voice_stream?encoding=linear16&sample_rate=16000&channels=1&endpointing_ms=300&utterance_end_ms=1000&use_conversation_engine=true";
    let mut req = url.into_client_request().map_err(|e| e.to_string())?;
    let h = req.headers_mut();
    for (k, v) in [("Authorization", format!("Bearer {token}")), ("x-app", "cli".into()), ("User-Agent", "claude-cli/brain (external, cli)".into())] {
        h.insert(k, v.parse().map_err(|_| "bad header".to_string())?);
    }
    let (mut ws, _) = tungstenite::connect(req).map_err(|e| match e {
        tungstenite::Error::Http(r) if r.status() == 401 => "Claude turned down your login. Run claude to sign in again.".to_string(),
        e => format!("Could not reach Claude voice: {e}"),
    })?;
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    for chunk in bytes.chunks(6400) {
        ws.send(Message::Binary(chunk.to_vec())).map_err(|e| e.to_string())?;
    }
    ws.send(Message::Text(r#"{"type":"CloseStream"}"#.into())).map_err(|e| e.to_string())?;
    if let MaybeTlsStream::Rustls(s) = ws.get_mut() {
        let _ = s.get_mut().set_read_timeout(Some(Duration::from_secs(3)));
    }
    let (mut done, mut pending) = (Vec::<String>::new(), String::new());
    let deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < deadline {
        let msg = match ws.read() {
            Ok(Message::Text(t)) => t.to_string(),
            Ok(Message::Binary(b)) => String::from_utf8_lossy(&b).to_string(),
            Ok(Message::Close(_)) => break,
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => break,
            Err(e) => return Err(format!("Claude voice: {e}")),
        };
        let Ok(v) = serde_json::from_str::<Value>(&msg) else { continue };
        match v["type"].as_str().unwrap_or("") {
            // Each message carries the whole current segment, so the latest one wins until an endpoint.
            "TranscriptText" | "TranscriptInterim" => {
                if let Some(t) = v["data"].as_str().filter(|t| !t.is_empty()) {
                    pending = t.to_string();
                }
            }
            "TranscriptEndpoint" => done.push(std::mem::take(&mut pending)),
            "TranscriptError" | "error" => {
                let m = ["description", "message", "error_code"].iter().find_map(|k| v[*k].as_str()).unwrap_or("transcription error");
                return Err(format!("Claude voice: {m}"));
            }
            _ => {}
        }
    }
    let _ = ws.close(None);
    done.push(pending);
    Ok(done.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "))
}

// ---------- public ----------

/// Whether the CLI for this voice service has a saved login on this computer.
pub fn signed_in(p: &str) -> bool {
    match p {
        "droid" => factory_store().is_some(),
        "claude" => claude_creds().map(|v| v["claudeAiOauth"]["accessToken"].is_string()).unwrap_or(false),
        "codex" => codex_auth().is_some(),
        _ => false,
    }
}

/// The voice service to use: the one picked in settings, else the agent's own, else any signed-in one.
pub fn resolve(choice: &str, engine: &str) -> Option<&'static str> {
    if let Some(p) = PROVIDERS.iter().find(|p| **p == choice) {
        return Some(p);
    }
    PROVIDERS.iter().find(|p| **p == engine && signed_in(p)).or_else(|| PROVIDERS.iter().find(|p| signed_in(p))).copied()
}

pub fn transcribe(provider: &str, pcm: &[i16]) -> Result<String, String> {
    if pcm.len() < TARGET_SAMPLE_RATE as usize / 4 || compute_rms(pcm) < SILENCE_RMS {
        return Ok(String::new());
    }
    match provider {
        "droid" => factory(encode_wav_pcm16(pcm, TARGET_SAMPLE_RATE)),
        "codex" => codex(encode_wav_pcm16(pcm, TARGET_SAMPLE_RATE)),
        "claude" => claude(pcm),
        _ => Err("Sign in to Factory, Claude or Codex to use voice.".into()),
    }
    .map(|t| t.trim().to_string())
}

/// Smart Clean without any model: drops fillers, honours spoken punctuation, fixes casing.
pub fn smart_clean(raw: &str) -> String {
    let mut s = format!(" {} ", raw.split_whitespace().collect::<Vec<_>>().join(" "));
    for (from, to) in [
        (" new paragraph ", "\n\n"),
        (" new line ", "\n"),
        (" full stop ", ". "),
        (" period ", ". "),
        (" comma ", ", "),
        (" question mark ", "? "),
    ] {
        s = s.replace(from, to).replace(&from.to_uppercase(), to);
    }
    // Strip multi-word conversational fillers first (case-insensitive).
    for phrase in [" kind of like ", " you know ", " i mean ", " sort of "] {
        loop {
            let low = s.to_lowercase();
            let Some(idx) = low.find(phrase) else { break };
            s.replace_range(idx..idx + phrase.len(), " ");
        }
    }
    let fillers = ["um", "umm", "uh", "uhh", "er", "erm", "hmm"];
    let mut out: Vec<String> = Vec::new();
    for word in s.split(' ') {
        let bare: String = word.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        if fillers.contains(&bare.as_str()) && !word.contains('\n') {
            continue;
        }
        if out.last().map(|l| l.to_lowercase() == word.to_lowercase() && !word.is_empty()).unwrap_or(false) {
            continue;
        }
        out.push(word.to_string());
    }
    let mut s = out.join(" ");
    for (a, b) in [(" ,", ","), (" .", "."), (" ?", "?"), ("  ", " "), (",,", ","), ("\n ", "\n"), (" \n", "\n")] {
        while s.contains(a) {
            s = s.replace(a, b);
        }
    }
    let s = s.trim().to_string();
    let mut chars: Vec<char> = Vec::with_capacity(s.len());
    let mut cap = true;
    for c in s.chars() {
        if cap && c.is_alphabetic() {
            chars.extend(c.to_uppercase());
            cap = false;
        } else {
            chars.push(c);
        }
        if matches!(c, '.' | '?' | '!' | '\n') {
            cap = true;
        }
    }
    let mut s: String = chars.into_iter().collect();
    s = s.replace(" i ", " I ").replace(" i'", " I'");
    if !s.is_empty() && !s.ends_with(['.', '?', '!', '\n']) {
        s.push('.');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::smart_clean;

    #[test]
    fn cleans_fillers_and_punctuation() {
        assert_eq!(smart_clean("um so i think the the build is uh broken"), "So I think the build is broken.");
        assert_eq!(smart_clean("hello comma world new line next"), "Hello, world\nNext.");
        assert_eq!(smart_clean("is it done question mark"), "Is it done?");
        assert_eq!(smart_clean("you know i mean fix the tests"), "Fix the tests.");
    }
}
