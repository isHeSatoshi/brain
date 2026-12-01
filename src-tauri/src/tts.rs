//! Lightweight cross-platform spoken replies (TTS) with instant interruption.
//! Uses built-in OS speech engines (macOS `say`, Windows SAPI, Linux `spd-say`/`espeak-ng`/`espeak`)
//! with zero external crates and zero API keys required.

use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::platform::hide_console;
#[cfg(not(target_os = "windows"))]
use crate::platform::which;

#[derive(Default, Clone)]
pub struct Speaker(Arc<Mutex<Option<Child>>>);

/// Returns the best available local speech synthesizer on this machine.
pub fn available_backend() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        if which("say").is_some() {
            return Some("say");
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        Some("sapi")
    }
    #[cfg(target_os = "linux")]
    {
        for bin in ["spd-say", "espeak-ng", "espeak"] {
            if which(bin).is_some() {
                return Some(bin);
            }
        }
        None
    }
}

/// Turns a markdown agent reply into crisp, natural spoken text.
pub fn clean_for_speech(raw: &str) -> String {
    // Drop fenced code blocks so we never read code punctuation aloud.
    let mut no_code = String::new();
    for (i, part) in raw.split("```").enumerate() {
        if i % 2 == 0 {
            no_code.push_str(part);
        } else {
            no_code.push(' ');
        }
    }

    let mut out = Vec::new();
    for line in no_code.lines() {
        let mut l = line.trim().to_string();
        if l.is_empty() || l.chars().all(|c| matches!(c, '-' | '_' | '*' | '=' | '|')) {
            continue;
        }
        // Strip heading hashes and list bullets.
        l = l.trim_start_matches('#').trim().to_string();
        for prefix in ["- ", "* ", "• "] {
            if let Some(rest) = l.strip_prefix(prefix) {
                l = rest.trim().to_string();
            }
        }
        // Replace markdown links `[label](url)` with `label`.
        while let Some(open) = l.find('[') {
            if let Some(mid) = l[open..].find("](").map(|p| open + p) {
                if let Some(close) = l[mid + 2..].find(')').map(|p| mid + 2 + p) {
                    let label = l[open + 1..mid].to_string();
                    l.replace_range(open..=close, &label);
                    continue;
                }
            }
            break;
        }
        // Remove inline formatting markers.
        l = l.replace("**", "").replace("__", "").replace('`', "");
        // Drop bare URLs.
        let words: Vec<&str> = l
            .split_whitespace()
            .filter(|w| !w.starts_with("http://") && !w.starts_with("https://"))
            .collect();
        if !words.is_empty() {
            out.push(words.join(" "));
        }
    }

    let joined = out.join(". ").replace("..", ".").replace("?. ", "? ").replace("!. ", "! ");
    // Cap spoken length to ~70 words (~20 seconds) so replies stay crisp.
    let words: Vec<&str> = joined.split_whitespace().collect();
    if words.len() > 75 {
        format!("{}…", words[..75].join(" "))
    } else {
        joined
    }
}

impl Speaker {
    pub fn stop(&self) {
        if let Ok(mut guard) = self.0.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        #[cfg(target_os = "linux")]
        if which("spd-say").is_some() {
            let _ = Command::new("spd-say").arg("-C").stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }

    /// Speaks `text` asynchronously using the best local TTS backend.
    /// Returns `Ok(true)` if native TTS started, `Ok(false)` if no local backend exists (frontend can fall back to Web Speech).
    pub fn speak(&self, raw_text: &str, voice: &str) -> Result<bool, String> {
        self.stop();
        let spoken = clean_for_speech(raw_text);
        if spoken.trim().is_empty() {
            return Ok(false);
        }
        let Some(backend) = available_backend() else {
            return Ok(false);
        };

        let mut cmd = match backend {
            "say" => {
                let mut c = Command::new("say");
                if !voice.trim().is_empty() {
                    c.args(["-v", voice.trim()]);
                }
                c.arg(&spoken);
                c
            }
            "spd-say" => {
                let mut c = Command::new("spd-say");
                c.arg("--wait");
                if !voice.trim().is_empty() {
                    c.args(["-y", voice.trim()]);
                }
                c.arg("--").arg(&spoken);
                c
            }
            "espeak-ng" | "espeak" => {
                let mut c = Command::new(backend);
                c.args(["-s", "175"]);
                if !voice.trim().is_empty() {
                    c.args(["-v", voice.trim()]);
                }
                c.arg("--").arg(&spoken);
                c
            }
            "sapi" => {
                let mut c = Command::new("powershell");
                hide_console(&mut c);
                let escaped = spoken.replace('\'', "''");
                let voice_line = if voice.trim().is_empty() {
                    String::new()
                } else {
                    format!("$s.SelectVoice('{}'); ", voice.trim().replace('\'', "''"))
                };
                let script = format!(
                    "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; {voice_line}$s.Speak('{escaped}')"
                );
                c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
                c
            }
            _ => return Ok(false),
        };

        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let child = cmd.spawn().map_err(|e| format!("Speech failed ({backend}): {e}"))?;
        if let Ok(mut guard) = self.0.lock() {
            *guard = Some(child);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::clean_for_speech;

    #[test]
    fn strips_markdown_code_and_urls_for_speech() {
        let input = "## Done\n- Fixed `src/app.ts` in [the PR](https://example.com/pr)\n```rs\nfn main() {}\n```\nSee https://example.com for more.";
        let cleaned = clean_for_speech(input);
        assert!(!cleaned.contains("```"));
        assert!(!cleaned.contains("fn main"));
        assert!(!cleaned.contains("https://"));
        assert!(cleaned.contains("Done"));
        assert!(cleaned.contains("Fixed src/app.ts in the PR"));
    }

    #[test]
    fn caps_overlong_replies() {
        let long = vec!["word"; 120].join(" ");
        let cleaned = clean_for_speech(&long);
        assert!(cleaned.ends_with('…'));
        assert!(cleaned.split_whitespace().count() <= 76);
    }
}
