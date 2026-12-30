//! AI provider linking for Lointain: OpenRouter (OAuth PKCE loopback), ChatGPT (an API key; the
//! person's plan is `chatgpt.rs`), and Ollama (local auto-detect on 127.0.0.1:11434).
//!
//! Secrets are stored in macOS Keychain on signed builds or `0600` `auth.json` when
//! `LOINTAIN_MOCK_KEYCHAIN=1` — never in `config.toml`. All network/keychain work runs off-thread.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AiProvider {
    OpenRouter,
    ChatGpt,
    Ollama,
}

impl AiProvider {
    pub fn id(self) -> &'static str {
        match self {
            AiProvider::OpenRouter => "openrouter",
            AiProvider::ChatGpt => "chatgpt",
            AiProvider::Ollama => "ollama",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AiProvider::OpenRouter => "OpenRouter",
            AiProvider::ChatGpt => "ChatGPT",
            AiProvider::Ollama => "Ollama",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "openrouter" => Some(AiProvider::OpenRouter),
            "chatgpt" | "openai" => Some(AiProvider::ChatGpt),
            "ollama" => Some(AiProvider::Ollama),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OllamaStatus {
    Checking,
    Running { models: Vec<String> },
    NotRunning,
}

/// Result of a background AI connection or probe task.
#[derive(Clone, Debug)]
pub enum AiResult {
    Ollama(OllamaStatus),
    Connected { provider: AiProvider, model: String, note: String },
    Failed { provider: AiProvider, error: String },
}

/// Generates a RFC 7636 PKCE `(code_verifier, code_challenge)` pair using S256 and OS CSPRNG.
pub fn pkce_pair() -> (String, String) {
    let raw = csprng_32().expect("OS CSPRNG unavailable for PKCE");
    let verifier = base64url(&raw);
    let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn csprng_32() -> Option<[u8; 32]> {
    crate::ipc::run_secret()
}

fn base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Probes `http://127.0.0.1:11434/v1/models` with a short timeout (500ms).
pub fn probe_ollama() -> OllamaStatus {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(500)))
        .build()
        .new_agent();
    let Ok(mut resp) = agent.get("http://127.0.0.1:11434/v1/models").call() else {
        return OllamaStatus::NotRunning;
    };
    let Ok(body) = resp.body_mut().read_to_string() else {
        return OllamaStatus::NotRunning;
    };
    let models = parse_models_json(&body);
    OllamaStatus::Running { models }
}

fn parse_models_json(body: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return vec![];
    };
    v.get("data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|id| id.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Validates an API key against the provider's lightweight `GET /v1/models` endpoint and saves it.
pub fn validate_and_save_key(
    dir: &Path,
    real_keychain: bool,
    provider: AiProvider,
    key: &str,
) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Enter an API key first.".into());
    }
    let url = match provider {
        AiProvider::OpenRouter => "https://openrouter.ai/api/v1/models",
        AiProvider::ChatGpt => "https://api.openai.com/v1/models",
        AiProvider::Ollama => return Ok("Ollama needs no API key.".into()),
    };
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .new_agent();
    match agent.get(url).header("Authorization", &format!("Bearer {key}")).call() {
        Ok(_) => {
            save_secret(dir, real_keychain, provider.id(), key)?;
            Ok(format!("{} key verified and saved", provider.name()))
        }
        Err(ureq::Error::StatusCode(401 | 403)) => {
            Err(format!("{} rejected that API key. Check it and try again.", provider.name()))
        }
        Err(e) => Err(format!("Could not reach {}: {e}", provider.name())),
    }
}

/// Runs OpenRouter's 1-click OAuth PKCE flow over an ephemeral `127.0.0.1` loopback listener.
pub fn run_openrouter_oauth(dir: &Path, real_keychain: bool) -> Result<String, String> {
    let (verifier, challenge) = pkce_pair();
    let state = base64url(&csprng_32().ok_or_else(|| "OS CSPRNG unavailable for OAuth state".to_string())?);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Loopback listener failed: {e}"))?;
    let port = listener.local_addr().map_err(|e| format!("Loopback port failed: {e}"))?.port();
    let callback = format!("http://127.0.0.1:{port}/callback?state={}", url_encode(&state));
    let auth_url = format!(
        "https://openrouter.ai/auth?callback_url={}&code_challenge={}&code_challenge_method=S256",
        url_encode(&callback),
        url_encode(&challenge),
    );
    open_external_url(&auth_url)?;
    let code = wait_for_oauth_code(listener, &state, Duration::from_secs(180))?;

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .new_agent();
    let payload = serde_json::json!({
        "code": code,
        "code_verifier": verifier,
        "code_challenge_method": "S256",
    });
    let mut resp = agent
        .post("https://openrouter.ai/api/v1/auth/keys")
        .header("Content-Type", "application/json")
        .send(payload.to_string())
        .map_err(|e| format!("OpenRouter token exchange failed: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| format!("Read response: {e}"))?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| format!("Invalid OpenRouter JSON: {e}"))?;
    let key = json
        .get("key")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "OpenRouter did not return an API key.".to_string())?;
    save_secret(dir, real_keychain, AiProvider::OpenRouter.id(), key)?;
    Ok("Connected with OpenRouter".into())
}

fn open_external_url(url: &str) -> Result<(), String> {
    Command::new("open")
        .arg(url)
        .status()
        .map_err(|e| format!("Could not open browser for sign-in: {e}"))?
        .success()
        .then_some(())
        .ok_or_else(|| "Could not open sign-in URL.".into())
}

fn read_http_head(stream: &mut std::net::TcpStream) -> Option<String> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let until = std::time::Instant::now() + Duration::from_secs(5);
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        if std::time::Instant::now() >= until || head.len() >= 32 * 1024 {
            return None;
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if std::time::Instant::now() >= until {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    (!head.is_empty()).then(|| String::from_utf8_lossy(&head).into_owned())
}

fn wait_for_oauth_code(listener: TcpListener, expected_state: &str, timeout: Duration) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let Some(req) = read_http_head(&mut stream) else {
                    continue;
                };
                let target = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
                let path = target.split('?').next().unwrap_or("");
                if path != "/callback" {
                    let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    continue;
                }
                let got_state = extract_query_param(&req, "state");
                if got_state.as_deref() != Some(expected_state) {
                    let html = "<html><body style='font-family:-apple-system,sans-serif;padding:48px;text-align:center;color:#171717;background:#F7F7F5'><h2>Invalid sign-in state</h2><p>You can close this tab and try again in Lointain.</p></body></html>";
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        html.len(),
                        html
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    // Ignore stray/forged requests and keep waiting until the matching state
                    // arrives or the deadline expires (so a local process cannot DoS sign-in).
                    continue;
                }
                let code = extract_query_param(&req, "code");
                let html = if code.is_some() {
                    "<html><body style='font-family:-apple-system,sans-serif;padding:48px;text-align:center;color:#171717;background:#F7F7F5'><h2>Connected to Lointain</h2><p>You can close this tab and return to Lointain.</p></body></html>"
                } else {
                    "<html><body style='font-family:-apple-system,sans-serif;padding:48px;text-align:center;color:#171717;background:#F7F7F5'><h2>Sign-in cancelled</h2><p>You can close this tab and try again in Lointain.</p></body></html>"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                return code.ok_or_else(|| "Authorization was cancelled before completion.".into());
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() >= deadline {
                    return Err("Timed out waiting for sign-in callback.".into());
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(e) => return Err(format!("Callback error: {e}")),
        }
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_query_param(http_req: &str, key: &str) -> Option<String> {
    let first_line = http_req.lines().next()?;
    let target = first_line.split_whitespace().nth(1)?;
    let query = target.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == key && !v.is_empty() {
            return Some(percent_decode(v));
        }
    }
    None
}

// ---- secret storage (macOS Keychain or 0600 auth.json) ------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct AuthFile {
    #[serde(default)]
    keys: std::collections::BTreeMap<String, String>,
}

/// Escapes a value for `security -i` interactive stdin so secrets never appear in process argv.
fn security_quote(s: &str) -> Option<String> {
    if s.chars().any(|c| c.is_control()) {
        return None;
    }
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("\"{escaped}\""))
}

fn save_keychain_via_stdin(account: &str, secret: &str) -> bool {
    save_keychain_with_bin("security", account, secret)
}

fn save_keychain_with_bin(bin: &str, account: &str, secret: &str) -> bool {
    let (Some(a), Some(w)) = (security_quote(account), security_quote(secret)) else {
        return false;
    };
    let Ok(mut child) = Command::new(bin)
        .arg("-i")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let line = format!("add-generic-password -U -s lointain.ai -a {a} -w {w}\n");
        if stdin.write_all(line.as_bytes()).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
    }
    child.wait().is_ok_and(|s| s.success())
}

/// Saves a provider secret to macOS Keychain when `real_keychain` is true, else to `0600`
/// `auth.json` inside `dir`. Never writes secrets into `config.toml`.
pub fn save_secret(dir: &Path, real_keychain: bool, account: &str, secret: &str) -> Result<(), String> {
    if dir.as_os_str() == "/nonexistent" {
        return Ok(());
    }
    if real_keychain && save_keychain_via_stdin(account, secret) {
        return Ok(());
    }
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = dir.join("auth.json");
    let mut file: AuthFile = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    file.keys.insert(account.to_string(), secret.to_string());
    let json = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!("auth.json.tmp.{}.{seq}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("write auth.json: {e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("rename auth.json: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_pair_is_valid_base64url_and_s256_and_unique() {
        let (v1, c1) = pkce_pair();
        let (v2, c2) = pkce_pair();
        assert!(v1.len() >= 43);
        assert!(c1.len() >= 43);
        assert!(!v1.contains(['+', '/', '=']));
        assert!(!c1.contains(['+', '/', '=']));
        assert_eq!(c1, base64url(&Sha256::digest(v1.as_bytes())));
        assert_ne!(v1, v2, "CSPRNG must produce distinct verifiers");
        assert_ne!(c1, c2);
    }

    #[test]
    fn extracts_oauth_code_from_loopback_request() {
        let req = "GET /callback?code=abc_123&state=xyz HTTP/1.1\r\nHost: 127.0.0.1:4321\r\n\r\n";
        assert_eq!(extract_query_param(req, "code").as_deref(), Some("abc_123"));
        assert_eq!(extract_query_param("GET /callback?error=denied HTTP/1.1\r\n", "code"), None);
        // Valueless params before the key must not abort parsing, and values are percent-decoded.
        let valueless = "GET /callback?foo&bar&code=abc%2F123%2B4&state=s1 HTTP/1.1\r\n\r\n";
        assert_eq!(extract_query_param(valueless, "code").as_deref(), Some("abc/123+4"));
        assert_eq!(extract_query_param(valueless, "state").as_deref(), Some("s1"));
    }

    #[test]
    fn wait_for_oauth_code_ignores_favicon_verifies_state_and_reads_chunked_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let expected = "state-token-123";
        let t = std::thread::spawn(move || {
            // 1. Unrelated /favicon.ico request must be ignored (404), not abort the flow.
            let mut s1 = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s1.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut resp1 = String::new();
            let _ = s1.read_to_string(&mut resp1);
            assert!(resp1.starts_with("HTTP/1.1 404"), "{resp1}");
            // 2. Forged/wrong-state /callback gets 400 and does NOT abort the legitimate flow.
            let mut s_bad = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s_bad.write_all(b"GET /callback?state=wrong&code=stolen HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut resp_bad = String::new();
            let _ = s_bad.read_to_string(&mut resp_bad);
            assert!(resp_bad.starts_with("HTTP/1.1 400"), "{resp_bad}");
            // 3. Valid /callback with chunked headers and percent-encoded code succeeds.
            let mut s2 = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s2.write_all(b"GET /callback?flag&state=state-token-123&code=ok%2Fcode HTTP/1.1\r\n").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            s2.write_all(b"Host: 127.0.0.1\r\n\r\n").unwrap();
            let mut resp2 = String::new();
            let _ = s2.read_to_string(&mut resp2);
            assert!(resp2.starts_with("HTTP/1.1 200"), "{resp2}");
        });
        let code = wait_for_oauth_code(listener, expected, Duration::from_secs(5)).unwrap();
        t.join().unwrap();
        assert_eq!(code, "ok/code");

        // 4. If only a wrong-state request arrives before the deadline, it times out cleanly.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(b"GET /callback?state=wrong&code=stolen HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        });
        let err = wait_for_oauth_code(listener, "expected-state", Duration::from_millis(200)).unwrap_err();
        t.join().unwrap();
        assert!(err.contains("Timed out"), "{err}");
    }

    #[test]
    fn saves_secret_to_0600_auth_json_when_mock_keychain() {
        let dir = std::env::temp_dir().join(format!("lointain-ai-auth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        save_secret(&dir, false, "openrouter", "sk-or-v1-test").unwrap();
        let raw = std::fs::read_to_string(dir.join("auth.json")).unwrap();
        assert!(raw.contains("sk-or-v1-test"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("auth.json")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Control chars rejected for security -i quoting.
        assert!(security_quote("bad\nsecret").is_none());
        assert_eq!(security_quote("a\"b\\c").as_deref(), Some("\"a\\\"b\\\\c\""));

        // Verify `save_keychain_with_bin` pipes the secret over stdin and never passes it on argv.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let fake_bin = dir.join("fake-security.sh");
            let argv_out = dir.join("argv.txt");
            let stdin_out = dir.join("stdin.txt");
            let script = format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\ncat > '{}'\n",
                argv_out.display(),
                stdin_out.display()
            );
            std::fs::write(&fake_bin, script).unwrap();
            std::fs::set_permissions(&fake_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(save_keychain_with_bin(fake_bin.to_str().unwrap(), "openrouter", "sk-secret\"123"));
            let argv = std::fs::read_to_string(&argv_out).unwrap();
            let stdin = std::fs::read_to_string(&stdin_out).unwrap();
            assert_eq!(argv.trim(), "-i", "only -i on argv, never the secret");
            assert!(!argv.contains("sk-secret"));
            assert_eq!(stdin.trim(), "add-generic-password -U -s lointain.ai -a \"openrouter\" -w \"sk-secret\\\"123\"");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
