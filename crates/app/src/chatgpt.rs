//! A ChatGPT account connected to Lointain, on the app's side: the sign-in's page and the address
//! on this Mac it comes back to, the requests, the check of who signed in, and the private file
//! the tokens are in (`chatgpt.json` in the profile, readable by this user only). The rules and
//! the words are `lointain_core::chatgpt`; Codex is started on it by `agent_proc.rs`; Settings →
//! Agent draws it (`settings/agent.rs`).
//!
//! Everything that waits is on a thread of its own, and one thread at a time changes the file: a
//! token renewed twice at once would end the connection.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lointain_core::agent_row::Provider;
pub use lointain_core::chatgpt::Trouble;
use lointain_core::chatgpt::{self as rules, Attempt, Need, Registration, Saved};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::state::State;

const FILE: &str = "chatgpt.json";
/// The page the sign-in's tab ends on: its address holds nothing of the answer.
const LAST_PAGE: &str = "/done";
/// How long a sign-in may take.
const SIGN_IN_WAIT: Duration = Duration::from_secs(10 * 60);
const ANSWER_WAIT: Duration = Duration::from_secs(20);

/// Who is asked. OpenAI, but for tests and a debug build told otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub issuer: String,
    pub api: String,
}

impl Default for Server {
    fn default() -> Server {
        // A stand-in for a live check (`LOINTAIN_CHATGPT=http://127.0.0.1:…`). A release has none:
        // whoever sets its environment would be given the tokens.
        #[cfg(debug_assertions)]
        if let Some(base) = std::env::var("LOINTAIN_CHATGPT").ok().filter(|b| b.starts_with("http://127.0.0.1:")) {
            return Server::at(&base);
        }
        Server { issuer: rules::ISSUER.into(), api: rules::API.into() }
    }
}

impl Server {
    /// A stand-in at `base`.
    pub fn at(base: &str) -> Server {
        Server { issuer: base.into(), api: format!("{base}/v1") }
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ---- The file -----------------------------------------------------------------------------------

/// Held by whoever changes the file, from reading it to writing it, requests in between included.
/// Never taken on the UI thread.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is kept in the profile `dir`; nothing when there is no file or it cannot be read.
pub fn read(dir: &Path) -> Saved {
    std::fs::read_to_string(dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Writes `text` to `path` in one step, for this user only.
pub(crate) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}

fn write(dir: &Path, saved: &Saved) -> Result<(), Trouble> {
    let text = serde_json::to_string_pretty(saved).map_err(|_| Trouble::Unsaved)?;
    write_private(&dir.join(FILE), &text).map_err(|_| Trouble::Unsaved)
}

// ---- Requests -----------------------------------------------------------------------------------

/// One request's status and body. `Err` when nobody answered.
fn ask(url: &str, form: Option<&str>, token: Option<&str>) -> Result<(u16, String), Trouble> {
    // Never sent on to another address: a form or a token would go with it.
    let agent = ureq::Agent::config_builder().timeout_global(Some(ANSWER_WAIT)).http_status_as_error(false).max_redirects(0).build().new_agent();
    let answer = match (form, token) {
        (Some(form), _) => agent.post(url).header("content-type", "application/x-www-form-urlencoded").send(form),
        (None, Some(token)) => agent.get(url).header("authorization", format!("Bearer {token}")).call(),
        (None, None) => agent.get(url).call(),
    };
    let mut answer = answer.map_err(|_| Trouble::Offline)?;
    let status = answer.status().as_u16();
    Ok((status, answer.body_mut().read_to_string().map_err(|_| Trouble::Offline)?))
}

fn json(body: &str) -> Result<Value, Trouble> {
    serde_json::from_str(body).map_err(|_| Trouble::Odd)
}

fn token_answer(server: &Server, form: &str, renewing: bool) -> Result<Value, Trouble> {
    match ask(&format!("{}/api/accounts/oauth/token", server.issuer), Some(form), None)? {
        (200, body) => json(&body),
        (status, body) => Err(rules::refused(status, &body, renewing)),
    }
}

/// The claims of identity token `jwt`, once its signature was checked against the issuer's keys.
fn claims(server: &Server, jwt: &str) -> Result<Value, Trouble> {
    let bad = Trouble::Unverified;
    let (signed, signature) = jwt.rsplit_once('.').ok_or(bad.clone())?;
    let (header, body) = signed.split_once('.').ok_or(bad.clone())?;
    let part = |text: &str| rules::from_base64url(text).ok_or(Trouble::Unverified);
    let header: Value = serde_json::from_slice(&part(header)?).map_err(|_| Trouble::Unverified)?;
    if header["alg"] != "RS256" {
        return Err(bad);
    }
    let (status, keys) = ask(&format!("{}/.well-known/jwks.json", server.issuer), None, None)?;
    if status != 200 {
        return Err(Trouble::Offline);
    }
    let keys = json(&keys)?;
    let signature = part(signature)?;
    let fits = |key: &Value| {
        let (Some(n), Some(e)) = (key["n"].as_str().and_then(rules::from_base64url), key["e"].as_str().and_then(rules::from_base64url)) else { return false };
        ring::signature::RsaPublicKeyComponents { n, e }.verify(&ring::signature::RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &signature).is_ok()
    };
    if !keys["keys"].as_array().into_iter().flatten().filter(|k| k["kty"] == "RSA" && k["kid"] == header["kid"]).any(fits) {
        return Err(bad);
    }
    serde_json::from_slice(&part(body)?).map_err(|_| Trouble::Unverified)
}

/// A token that works now, renewed first when it is about to end. It waits for OpenAI's answer.
pub fn access(dir: &Path, server: &Server) -> Result<String, Trouble> {
    let _alone = alone();
    let mut saved = read(dir);
    match saved.need(now()) {
        Need::Use(token) => return Ok(token),
        Need::Connect => return Err(Trouble::Ended),
        Need::Renew => {}
    }
    let (Some(client), Some(old)) = (saved.registration.as_ref().map(|r| r.client_id.clone()), saved.tokens.clone()) else { return Err(Trouble::Ended) };
    let asked = now();
    match token_answer(server, &rules::renewal(&client, &old.refresh), true).and_then(|a| rules::tokens(&a, asked)) {
        Ok(new) => {
            let token = new.access.clone();
            saved.tokens = Some(new);
            // The old one is spent: once more, before the connection is lost with it.
            write(dir, &saved).or_else(|_| write(dir, &saved))?;
            Ok(token)
        }
        Err(why @ (Trouble::Ended | Trouble::NoPlan)) => {
            saved.ended();
            let _ = write(dir, &saved);
            Err(why)
        }
        // For a moment OpenAI does not answer: the old one goes on while it lasts.
        Err(_) if old.expires_at > now() => Ok(old.access),
        Err(why) => Err(why),
    }
}

/// OpenAI does not take `token` any more, though it is not due yet: the connection ended, unless a
/// newer token took its place meanwhile.
pub fn turned_away(dir: &Path, token: &str) {
    let _alone = alone();
    let mut saved = read(dir);
    if saved.tokens.as_ref().is_some_and(|t| t.access == token) {
        saved.ended();
        let _ = write(dir, &saved);
    }
}

/// The model a task uses, from the account's own list. It is also the first use of the token, so an
/// account that may not use its plan is told so before Codex starts.
pub fn model(server: &Server, token: &str) -> Result<Option<(String, Option<String>)>, Trouble> {
    match ask(&format!("{}/models", server.api), None, Some(token))? {
        (200, body) => Ok(rules::model(&json(&body)?)),
        (401, _) => Err(Trouble::Ended),
        (403, _) => Err(Trouble::NotAllowed),
        // Codex has a list of its own, and will say what is wrong if it is more than this.
        _ => Ok(None),
    }
}

// ---- The sign-in --------------------------------------------------------------------------------

/// Signs the person in: `open` is given the page to show, and what comes back to this Mac is
/// checked and saved. `another` starts afresh, for another account. Ends early once `left` is set.
pub fn sign_in(dir: &Path, server: &Server, another: bool, left: &AtomicBool, open: impl FnOnce(String)) -> Result<(), Trouble> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| Trouble::Odd)?;
    let port = listener.local_addr().map_err(|_| Trouble::Odd)?.port();
    listener.set_nonblocking(true).map_err(|_| Trouble::Odd)?;
    let secret = || crate::ipc::run_secret().ok_or(Trouble::Odd);
    let known = {
        let _alone = alone();
        let mut saved = read(dir);
        if saved.host.is_empty() {
            let mut id = [0; 16];
            id.copy_from_slice(&secret()?[..16]);
            saved.host = rules::host_id(id);
            write(dir, &saved)?;
        }
        saved
    };
    let attempt = Attempt {
        state: rules::base64url(&secret()?),
        nonce: rules::base64url(&secret()?),
        verifier: rules::base64url(&secret()?),
        port,
        host: known.host,
        known: known.registration.filter(|_| !another),
    };
    open(attempt.url(&server.issuer, &rules::base64url(&Sha256::digest(attempt.verifier.as_bytes()))));
    let until = Instant::now() + SIGN_IN_WAIT;
    let (tab, target) = knock(&listener, until, left, |t| attempt.is_ours(t))?;
    let done = finish(dir, server, &attempt, &target, left);
    // Its tab is sent on, so that history has no address with the answer in it.
    answer(tab, &format!("HTTP/1.1 302 Found\r\nlocation: {LAST_PAGE}\r\ncache-control: no-store\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"));
    if let Ok((tab, _)) = knock(&listener, Instant::now() + Duration::from_secs(5), left, |t| t == LAST_PAGE) {
        let page = last_page(done.as_ref().err());
        answer(tab, &format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\nx-content-type-options: nosniff\r\ncontent-security-policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
            page.len()
        ));
    }
    done
}

/// Checks the answer in `target` and keeps what it brings.
fn finish(dir: &Path, server: &Server, attempt: &Attempt, target: &str, left: &AtomicBool) -> Result<(), Trouble> {
    let (code, client) = attempt.answer(target, &server.issuer)?;
    let asked = now();
    let answer = token_answer(server, &attempt.exchange(&code, &client), false)?;
    let who: Registration = attempt.who(&claims(server, answer["id_token"].as_str().ok_or(Trouble::Unverified)?)?, &client, &server.issuer, now())?;
    let tokens = rules::tokens(&answer, asked);
    let _alone = alone();
    if left.load(Ordering::Acquire) {
        return Err(Trouble::TookTooLong);
    }
    let mut saved = read(dir);
    // Known from here on, also when the plan was not allowed: the next sign-in asks for that alone.
    saved.registration = Some(who);
    match tokens {
        Ok(tokens) => {
            saved.tokens = Some(tokens);
            saved.on = true;
            write(dir, &saved)
        }
        Err(why) => {
            saved.ended();
            write(dir, &saved)?;
            Err(why)
        }
    }
}

/// Waits for the request `wanted` says yes to, by its path and query; others are told there is
/// nothing here.
fn knock(listener: &TcpListener, until: Instant, left: &AtomicBool, wanted: impl Fn(&str) -> bool) -> Result<(TcpStream, String), Trouble> {
    loop {
        if left.load(Ordering::Relaxed) || Instant::now() >= until {
            return Err(Trouble::TookTooLong);
        }
        let Ok((mut tab, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if let Some(target) = target(&mut tab) {
            if wanted(&target) {
                return Ok((tab, target));
            }
            answer(tab, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        }
    }
}

/// What a request is for. `None` for one that is no plain GET, or is not whole within two seconds:
/// a browser opens connections it does not use.
fn target(tab: &mut TcpStream) -> Option<String> {
    tab.set_nonblocking(false).ok()?;
    tab.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    let until = Instant::now() + Duration::from_secs(2);
    let (mut head, mut buf) = (Vec::new(), [0; 4096]);
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match tab.read(&mut buf) {
            Ok(n) if n > 0 && head.len() < 32 * 1024 && Instant::now() < until => head.extend_from_slice(&buf[..n]),
            _ => return None,
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut line = head.lines().next()?.split(' ');
    (line.next() == Some("GET")).then_some(())?;
    line.next().map(str::to_string)
}

fn answer(mut tab: TcpStream, text: &str) {
    let _ = tab.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = tab.write_all(text.as_bytes()).and_then(|()| tab.flush());
}

fn last_page(trouble: Option<&Trouble>) -> String {
    let (title, words) = match trouble {
        None => ("You’re using your ChatGPT plan", format!("The tasks you give Codex in Lointain now use it. You can see and limit that in <a href=\"{}\">ChatGPT’s settings</a>. You can close this tab.", rules::USAGE_URL)),
        Some(why) => ("ChatGPT is not connected", why.words().to_string()),
    };
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>{title}</title><style>:root{{color-scheme:light dark}}body{{font:16px/1.5 -apple-system,sans-serif;max-width:26em;margin:18vh auto 0;padding:0 24px}}h1{{font:400 30px/1.2 ui-serif,serif}}</style><h1>{title}</h1><p>{words}</p></html>"
    )
}

// ---- Disconnecting ------------------------------------------------------------------------------

/// Forgets the tokens, then has OpenAI end the connection. Whether OpenAI said it did.
pub fn sign_out(dir: &Path, server: &Server) -> Result<bool, Trouble> {
    let revoked = {
        let _alone = alone();
        let mut saved = read(dir);
        let ends = saved.disconnect();
        write(dir, &saved)?;
        ends
    };
    let Some((client, refresh)) = revoked else { return Ok(true) };
    let form = rules::revocation(&client, &refresh);
    for wait in [0, 1, 3] {
        std::thread::sleep(Duration::from_secs(wait));
        match ask(&format!("{}/api/accounts/oauth/revoke", server.issuer), Some(&form), None) {
            Ok((200, _)) => return Ok(true),
            Ok((status, _)) if status < 500 && status != 429 => return Ok(false),
            _ => {}
        }
    }
    Ok(false)
}

// ---- In the app ---------------------------------------------------------------------------------

enum Event {
    /// Show this page.
    Open(String),
    SignedIn(Result<(), Trouble>),
    /// Disconnected; whether OpenAI ended it too.
    SignedOut(Result<bool, Trouble>),
}

/// What is on screen of the connection. No token is kept here.
#[derive(Default)]
pub struct ChatGpt {
    pub server: Server,
    /// The person connected it: Codex's tasks go through it, or say why they cannot.
    pub on: bool,
    /// It works, as far as is known.
    pub live: bool,
    /// The account of the last sign-in: its address, when OpenAI gave one.
    pub account: Option<Option<String>>,
    pub trouble: Option<Trouble>,
    /// A sign-in under way; set to end it.
    signing: Option<Arc<AtomicBool>>,
    inbox: Option<(mpsc::Sender<(u64, Event)>, mpsc::Receiver<(u64, Event)>)>,
    /// Counts what was started, so that an older sign-in has nothing more to say.
    turn: u64,
}

impl ChatGpt {
    /// Reads again what is kept in `dir`: at the start, and when a task or a look found that the
    /// connection ended.
    pub fn reload(&mut self, dir: &Path) {
        let saved = read(dir);
        self.on = saved.on;
        self.live = saved.on && saved.tokens.is_some();
        self.account = saved.registration.map(|r| r.email);
        if self.live {
            self.trouble = None;
        }
    }

    pub fn signing_in(&self) -> bool {
        self.signing.is_some()
    }

    /// A state to draw, for scenes.
    pub(crate) fn seeded(on: bool, live: bool, account: Option<&str>, signing: bool) -> ChatGpt {
        ChatGpt { on, live, account: account.map(|a| Some(a.into())), signing: signing.then(Default::default), ..ChatGpt::default() }
    }
}

/// Whether a task of `agent` goes through the connected account.
pub fn pays_for(s: &State, agent: Provider) -> bool {
    agent == Provider::Codex && s.chatgpt.on
}

fn in_background(s: &mut State, work: impl FnOnce(&dyn Fn(Event)) + Send + 'static) {
    s.chatgpt.turn += 1;
    let turn = s.chatgpt.turn;
    let tell = s.chatgpt.inbox.get_or_insert_with(mpsc::channel).0.clone();
    std::thread::spawn(move || {
        work(&|event| {
            if tell.send((turn, event)).is_ok() {
                crate::hover_preview::wake_ui();
            }
        });
    });
}

/// The person wants to connect their account, or `another` one: OpenAI's page opens in a tab.
pub fn connect(s: &mut State, another: bool) {
    cancel(s);
    s.chatgpt.trouble = None;
    let left = Arc::new(AtomicBool::new(false));
    s.chatgpt.signing = Some(left.clone());
    // Previews and most tests have nothing to start, as with a task.
    if s.tasks.starter.is_none() {
        return;
    }
    let (dir, server) = (s.dir.clone(), s.chatgpt.server.clone());
    in_background(s, move |tell| {
        let done = sign_in(&dir, &server, another, &left, |url| tell(Event::Open(url)));
        tell(Event::SignedIn(done));
    });
}

/// The person gave the sign-in up.
pub fn cancel(s: &mut State) {
    if let Some(left) = s.chatgpt.signing.take() {
        left.store(true, Ordering::Relaxed);
        s.chatgpt.turn += 1;
    }
}

/// The person disconnected: tasks that run on the plan stop, and Codex is on its own sign-in again.
pub fn disconnect(s: &mut State) {
    cancel(s);
    crate::agent_task::stop_on_plan(s);
    s.chatgpt.on = false;
    s.chatgpt.live = false;
    s.chatgpt.trouble = None;
    if s.tasks.starter.is_none() {
        return;
    }
    let (dir, server) = (s.dir.clone(), s.chatgpt.server.clone());
    in_background(s, move |tell| tell(Event::SignedOut(sign_out(&dir, &server))));
}

/// Where the person sees what Lointain used, and limits it.
pub fn open_usage(s: &mut State) {
    s.open_tab(rules::USAGE_URL);
}

/// Every frame: what a thread had to say. Without one it does nothing.
pub fn poll(s: &mut State) -> bool {
    let mut changed = false;
    while let Some(Ok((turn, event))) = s.chatgpt.inbox.as_ref().map(|(_, rx)| rx.try_recv()) {
        // One that was given up, or that a newer one took the place of.
        if turn != s.chatgpt.turn {
            continue;
        }
        changed = true;
        match event {
            Event::Open(url) => {
                if s.welcome.open {
                    s.finish_welcome();
                }
                s.open_tab(&url);
            }
            Event::SignedIn(done) => {
                s.chatgpt.signing = None;
                let dir = s.dir.clone();
                s.chatgpt.reload(&dir);
                match done {
                    Ok(()) => s.notify("Codex now uses your ChatGPT plan"),
                    Err(why) => {
                        // Seen in Settings too, for as long as it is true.
                        s.warn(why.words());
                        s.chatgpt.trouble = Some(why);
                    }
                }
                crate::welcome::look_at_agent(s);
            }
            Event::SignedOut(done) => {
                match done {
                    Ok(true) => s.notify("ChatGPT is disconnected"),
                    Ok(false) => s.warn("Disconnected on this Mac, but ChatGPT did not confirm it. You can remove Lointain in ChatGPT’s settings."),
                    Err(why) => {
                        let dir = s.dir.clone();
                        s.chatgpt.reload(&dir);
                        s.warn(why.words());
                    }
                }
                crate::welcome::look_at_agent(s);
            }
        }
    }
    changed
}
