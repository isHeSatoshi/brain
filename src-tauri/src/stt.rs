use std::path::{Path, PathBuf};
use std::process::Command;

use crate::audio::{split_wav_chunks_skip_silence, TARGET_SAMPLE_RATE};
use crate::platform::{config_dir, hide_console, home_dir, which};

const SILENCE_RMS: f32 = 0.006;

/// Finds a whisper.cpp ggml model in the usual places, smallest file first for speed.
pub fn find_model(explicit: &str) -> Option<PathBuf> {
    if !explicit.is_empty() && Path::new(explicit).is_file() {
        return Some(PathBuf::from(explicit));
    }
    let h = home_dir();
    let dirs = [
        config_dir().join("models"),
        h.join(".cache/whisper"),
        h.join(".cache/whisper.cpp"),
        h.join(".local/share/whisper.cpp/models"),
        h.join("whisper.cpp/models"),
        PathBuf::from("/usr/share/whisper.cpp/models"),
        PathBuf::from("/usr/local/share/whisper.cpp/models"),
        PathBuf::from("/opt/homebrew/share/whisper-cpp"),
    ];
    let mut found: Vec<(u64, PathBuf)> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n.starts_with("ggml-") && n.ends_with(".bin")
        })
        .map(|p| (std::fs::metadata(&p).map(|m| m.len()).unwrap_or(u64::MAX), p))
        .collect();
    found.sort();
    found.into_iter().next().map(|(_, p)| p)
}

/// Describes which local STT backend Brain will use, for the settings screen.
pub fn backend(custom_cmd: &str, model: &str) -> String {
    if !custom_cmd.trim().is_empty() {
        return "custom command".into();
    }
    if whisper_bin().is_some() {
        return match find_model(model) {
            Some(m) => format!("whisper · {}", m.file_name().unwrap_or_default().to_string_lossy().trim_start_matches("ggml-").trim_end_matches(".bin")),
            None => "whisper (no voice model)".into(),
        };
    }
    if which("whisper").is_some() {
        return "openai-whisper".into();
    }
    "none".into()
}

fn run(mut cmd: Command) -> Result<String, String> {
    hide_console(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.lines().last().unwrap_or("STT command failed").to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn transcribe_file(wav: &Path, custom_cmd: &str, model: &str, lang: &str) -> Result<String, String> {
    let file = wav.to_string_lossy().to_string();
    if !custom_cmd.trim().is_empty() {
        let line = if custom_cmd.contains("{file}") {
            custom_cmd.replace("{file}", &format!("\"{file}\""))
        } else {
            format!("{custom_cmd} \"{file}\"")
        };
        let mut c = if cfg!(windows) { Command::new("cmd") } else { Command::new("sh") };
        c.args([if cfg!(windows) { "/C" } else { "-c" }, &line]);
        return run(c);
    }
    let lang = if lang.is_empty() { "auto" } else { lang };
    if let Some(path) = whisper_bin() {
        let m = find_model(model).ok_or("Voice model missing. Open Settings and press Set up voice.")?;
        let mut c = Command::new(path);
        c.args(["-m", &m.to_string_lossy(), "-f", &file, "-nt", "-np", "-l", lang]);
        return run(c);
    }
    if let Some(path) = which("whisper") {
        let dir = std::env::temp_dir();
        let mut c = Command::new(path);
        c.args([&file, "--model", "base", "--output_format", "txt", "--output_dir", &dir.to_string_lossy(), "--fp16", "False"]);
        if lang != "auto" {
            c.args(["--language", lang]);
        }
        run(c)?;
        let txt = dir.join(format!("{}.txt", wav.file_stem().unwrap_or_default().to_string_lossy()));
        let t = std::fs::read_to_string(&txt).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(txt);
        return Ok(t.trim().to_string());
    }
    Err("Voice is not set up yet. Open Settings and press Set up voice, or just type.".into())
}

/// Transcribes 16 kHz mono PCM fully on-device: 30 s chunks, silent chunks never reach the STT tool.
pub fn transcribe(pcm: &[i16], custom_cmd: &str, model: &str, lang: &str) -> Result<String, String> {
    let (chunks, _) = split_wav_chunks_skip_silence(pcm, TARGET_SAMPLE_RATE, 30, SILENCE_RMS);
    let mut parts = Vec::new();
    for (i, wav) in chunks.iter().enumerate() {
        let path = std::env::temp_dir().join(format!("brain-{}-{i}.wav", std::process::id()));
        std::fs::write(&path, wav).map_err(|e| e.to_string())?;
        let res = transcribe_file(&path, custom_cmd, model, lang);
        let _ = std::fs::remove_file(&path);
        let t = res?;
        if !t.is_empty() {
            parts.push(t);
        }
    }
    Ok(parts.join(" ").replace("[BLANK_AUDIO]", "").trim().to_string())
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
    let fillers = ["um", "umm", "uh", "uhh", "er", "erm", "hmm", "you know", "i mean", "sort of", "kind of like"];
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

fn find_named(dir: &Path, names: &[&str], depth: u8) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name().and_then(|n| n.to_str()).map(|n| names.contains(&n)).unwrap_or(false) {
            return Some(p);
        }
        if p.is_dir() && depth > 0 {
            if let Some(found) = find_named(&p, names, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// whisper-cli from PATH, or the copy Brain installed into its own config folder.
pub fn whisper_bin() -> Option<PathBuf> {
    ["whisper-cli", "whisper-cpp", "whisper.cpp"]
        .iter()
        .find_map(|b| which(b))
        .or_else(|| find_named(&config_dir().join("whisper"), &["whisper-cli", "whisper-cli.exe"], 3))
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut c = Command::new("curl");
    hide_console(&mut c);
    let out = c.args(["-fsSL", "--retry", "2"]).args(args).output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

/// Prebuilt whisper.cpp archive for this OS/CPU, as published on GitHub releases.
fn engine_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("whisper-bin-ubuntu-x64.tar.gz"),
        ("linux", "aarch64") => Some("whisper-bin-ubuntu-arm64.tar.gz"),
        ("windows", "x86_64") => Some("whisper-bin-x64.zip"),
        ("windows", "aarch64") => Some("whisper-bin-win-cpu-arm64.zip"),
        _ => None,
    }
}

fn install_engine(progress: &dyn Fn(&str)) -> Result<(), String> {
    let Some(asset) = engine_asset() else {
        if cfg!(target_os = "macos") {
            crate::platform::run_in_terminal("brew install whisper-cpp", None)?;
            return Err("Installing the speech engine with Homebrew in Terminal. Press Set up again when it finishes.".into());
        }
        return Err("No prebuilt speech engine for this system. Install whisper.cpp and Brain will find it.".into());
    };
    progress("Downloading speech engine…");
    let json = curl(&["-H", "Accept: application/vnd.github+json", "https://api.github.com/repos/ggml-org/whisper.cpp/releases?per_page=20"])?;
    let releases: serde_json::Value = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    let url = releases
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|r| r["assets"].as_array().into_iter().flatten())
        .find(|a| a["name"] == asset)
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or("Could not find a speech engine download")?
        .to_string();
    let dir = config_dir().join("whisper");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let archive = dir.join(asset);
    curl(&["-o", &archive.to_string_lossy(), &url])?;
    progress("Unpacking speech engine…");
    let mut tar = Command::new("tar");
    hide_console(&mut tar);
    let ok = tar.arg("-xf").arg(&archive).arg("-C").arg(&dir).status().map(|s| s.success()).unwrap_or(false);
    let _ = std::fs::remove_file(&archive);
    if !ok {
        return Err("Could not unpack the speech engine".into());
    }
    whisper_bin().map(|_| ()).ok_or_else(|| "Speech engine unpacked but whisper-cli is missing".into())
}

/// One-click local voice: fetches whisper.cpp and a ggml model into Brain's config folder.
pub fn setup(lang: &str, progress: &dyn Fn(&str)) -> Result<String, String> {
    if find_model("").is_none() {
        let name = if lang == "en" { "ggml-base.en.bin" } else { "ggml-base.bin" };
        let dir = config_dir().join("models");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let part = dir.join(format!("{name}.part"));
        progress("Downloading voice model (142 MB)…");
        curl(&["-o", &part.to_string_lossy(), &format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{name}")])?;
        std::fs::rename(&part, dir.join(name)).map_err(|e| e.to_string())?;
    }
    if whisper_bin().is_none() {
        install_engine(progress)?;
    }
    Ok(backend("", ""))
}
#[cfg(test)]
mod tests {
    use super::smart_clean;

    #[test]
    fn cleans_fillers_and_punctuation() {
        assert_eq!(smart_clean("um so i think the the build is uh broken"), "So I think the build is broken.");
        assert_eq!(smart_clean("hello comma world new line next"), "Hello, world\nNext.");
        assert_eq!(smart_clean("is it done question mark"), "Is it done?");
    }
}
