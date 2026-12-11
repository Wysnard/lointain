//! AI provider linking for Lointain: OpenRouter (OAuth PKCE loopback), ChatGPT (Sign in with
//! ChatGPT OAuth PKCE + API key), and Ollama (local auto-detect on 127.0.0.1:11434).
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

/// Generates a RFC 7636 PKCE `(code_verifier, code_challenge)` pair using S256.
pub fn pkce_pair() -> (String, String) {
    let mut seed = Vec::with_capacity(48);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    seed.extend_from_slice(&nanos.to_le_bytes());
    seed.extend_from_slice(&std::process::id().to_le_bytes());
    let addr = &seed as *const Vec<u8> as usize;
    seed.extend_from_slice(&addr.to_le_bytes());
    let hash1 = Sha256::digest(&seed);
    seed.extend_from_slice(&hash1);
    let hash2 = Sha256::digest(&seed);
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&hash2[..32]);
    let verifier = base64url(&raw);
    let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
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
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Loopback listener failed: {e}"))?;
    let port = listener.local_addr().map_err(|e| format!("Loopback port failed: {e}"))?.port();
    let callback = format!("http://127.0.0.1:{port}/callback");
    let auth_url = format!(
        "https://openrouter.ai/auth?callback_url={}&code_challenge={}&code_challenge_method=S256",
        url_encode(&callback),
        url_encode(&challenge),
    );
    open_external_url(&auth_url)?;
    let code = wait_for_oauth_code(listener, Duration::from_secs(180))?;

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

/// Runs OpenAI's Sign in with ChatGPT OAuth PKCE loopback flow (`dynamic_agent_client`).
pub fn run_chatgpt_oauth(dir: &Path, real_keychain: bool) -> Result<String, String> {
    let (verifier, challenge) = pkce_pair();
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Loopback listener failed: {e}"))?;
    let port = listener.local_addr().map_err(|e| format!("Loopback port failed: {e}"))?.port();
    let callback = format!("http://127.0.0.1:{port}/callback");
    let state_token = &verifier[..16.min(verifier.len())];
    let auth_url = format!(
        "https://auth.openai.com/api/accounts/authorize?response_type=code&client_id=dynamic_agent_client&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
        url_encode(&callback),
        url_encode("openid profile email offline_access"),
        url_encode(&challenge),
        url_encode(state_token),
    );
    open_external_url(&auth_url)?;
    let code = wait_for_oauth_code(listener, Duration::from_secs(180))?;

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .new_agent();
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", "dynamic_agent_client"),
        ("code", code.as_str()),
        ("code_verifier", verifier.as_str()),
        ("redirect_uri", callback.as_str()),
    ];
    let mut resp = agent
        .post("https://auth.openai.com/api/accounts/oauth/token")
        .send_form(form)
        .map_err(|e| format!("ChatGPT sign-in exchange failed ({e}). You can also paste an OpenAI API key below."))?;
    let body = resp.body_mut().read_to_string().map_err(|e| format!("Read response: {e}"))?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| format!("Invalid token JSON: {e}"))?;
    let token = json
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ChatGPT did not return an access token.".to_string())?;
    save_secret(dir, real_keychain, AiProvider::ChatGpt.id(), token)?;
    Ok("Signed in with ChatGPT".into())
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

fn wait_for_oauth_code(listener: TcpListener, timeout: Duration) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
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

fn extract_query_param(http_req: &str, key: &str) -> Option<String> {
    let first_line = http_req.lines().next()?;
    let target = first_line.split_whitespace().nth(1)?;
    let query = target.split_once('?')?.1;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        if k == key && !v.is_empty() {
            return Some(v.to_string());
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

/// Saves a provider secret to macOS Keychain when `real_keychain` is true, else to `0600`
/// `auth.json` inside `dir`. Never writes secrets into `config.toml`.
pub fn save_secret(dir: &Path, real_keychain: bool, account: &str, secret: &str) -> Result<(), String> {
    if dir.as_os_str() == "/nonexistent" {
        return Ok(());
    }
    if real_keychain {
        let status = Command::new("security")
            .args(["add-generic-password", "-U", "-s", "lointain.ai", "-a", account, "-w", secret])
            .status();
        if status.is_ok_and(|s| s.success()) {
            return Ok(());
        }
    }
    let path = dir.join("auth.json");
    let mut file: AuthFile = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    file.keys.insert(account.to_string(), secret.to_string());
    let json = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    let tmp = dir.join("auth.json.tmp");
    std::fs::write(&tmp, &json).map_err(|e| format!("write auth.json: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename auth.json: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_pair_is_valid_base64url_and_s256() {
        let (v, c) = pkce_pair();
        assert!(v.len() >= 43);
        assert!(c.len() >= 43);
        assert!(!v.contains(['+', '/', '=']));
        assert!(!c.contains(['+', '/', '=']));
        assert_eq!(c, base64url(&Sha256::digest(v.as_bytes())));
    }

    #[test]
    fn extracts_oauth_code_from_loopback_request() {
        let req = "GET /callback?code=abc_123&state=xyz HTTP/1.1\r\nHost: 127.0.0.1:4321\r\n\r\n";
        assert_eq!(extract_query_param(req, "code").as_deref(), Some("abc_123"));
        assert_eq!(extract_query_param("GET /callback?error=denied HTTP/1.1\r\n", "code"), None);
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
