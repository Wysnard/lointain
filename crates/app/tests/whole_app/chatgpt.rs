//! A ChatGPT account connected to Lointain, against a stand-in OpenAI on 127.0.0.1 that signs its
//! identity tokens as the real one does: the sign-in from its page to the private file, what is not
//! believed, renewing, ending, disconnecting, and Codex on the plan. No account and no model.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lointain::agent_proc::{self, Job, Msg};
use lointain::chatgpt::{self, Server, Trouble};
use lointain_core::agent_row::Provider;
use lointain_core::agent_setup::Found;
use lointain_core::agent_task::Outcome;
use lointain_core::chatgpt::{Saved, base64url};
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde_json::{Value, json};

use crate::agent_proc::{Own, Ran, TOKEN, ended, rest, tool_names};

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

/// A key made for this run: none is kept in the repo.
fn key() -> &'static RsaKeyPair {
    static KEY: OnceLock<RsaKeyPair> = OnceLock::new();
    KEY.get_or_init(new_key)
}

fn new_key() -> RsaKeyPair {
    let out = std::process::Command::new("openssl").args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-outform", "DER"]).output().expect("openssl");
    // LibreSSL writes PKCS#8 and OpenSSL may write the bare key.
    RsaKeyPair::from_pkcs8(&out.stdout).or_else(|_| RsaKeyPair::from_der(&out.stdout)).expect("an RSA key")
}

fn sign(key: &RsaKeyPair, header: &Value, claims: &Value) -> String {
    let signed = format!("{}.{}", base64url(header.to_string().as_bytes()), base64url(claims.to_string().as_bytes()));
    let mut signature = vec![0; key.public().modulus_len()];
    key.sign(&RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), signed.as_bytes(), &mut signature).unwrap();
    format!("{signed}.{}", base64url(&signature))
}

/// What the stand-in does next, and what it was asked.
#[derive(Default)]
struct Says {
    /// Of the next sign-in's page.
    nonce: String,
    /// Whose account it is.
    sub: String,
    /// Claims, or answer fields, that take the place of the right ones.
    claims: Value,
    answer: Value,
    /// Signed with a key nobody published.
    forged: bool,
    alg: Option<&'static str>,
    /// The status and body of a refusal, by path.
    refuse: Vec<(&'static str, u16, String)>,
    /// Every request: its path, its token, its body.
    asked: Vec<(String, String, String)>,
    /// The account's models, when not the usual one.
    models: Option<Value>,
    /// Counts tokens given out.
    given: u32,
}

#[derive(Clone)]
struct OpenAi {
    base: String,
    says: Arc<Mutex<Says>>,
}

fn field(form: &str, name: &str) -> String {
    let raw = form.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap_or_default();
    raw.replace("%3A", ":").replace("%2F", "/")
}

impl OpenAi {
    fn new() -> OpenAi {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let it = OpenAi { base: format!("http://{}", listener.local_addr().unwrap()), says: Arc::new(Mutex::new(Says { sub: "user-1".into(), ..Says::default() })) };
        let ours = it.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().filter_map(Result::ok) {
                let ours = ours.clone();
                std::thread::spawn(move || ours.serve(c));
            }
        });
        it
    }

    fn server(&self) -> Server {
        Server::at(&self.base)
    }

    fn says(&self) -> std::sync::MutexGuard<'_, Says> {
        self.says.lock().unwrap()
    }

    fn asked(&self, path: &str) -> Vec<(String, String)> {
        self.says().asked.iter().filter(|(p, ..)| p == path).map(|(_, t, b)| (t.clone(), b.clone())).collect()
    }

    fn serve(&self, mut c: TcpStream) {
        let (mut got, mut buf) = (vec![], [0; 65536]);
        let (head, body) = loop {
            let Ok(n @ 1..) = c.read(&mut buf) else { return };
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
            let header = |name: &str| head.lines().find_map(|l| l.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case(name))).map(|(_, v)| v.to_string());
            if body.len() >= header("content-length").and_then(|n| n.parse().ok()).unwrap_or(0) {
                break (format!("{} {}", head.lines().next().unwrap(), header("authorization").unwrap_or_default()), body.to_string());
            }
        };
        let mut words = head.splitn(4, ' ');
        let (path, token) = (words.nth(1).unwrap().split('?').next().unwrap().to_string(), words.nth(1).unwrap_or_default().to_string());
        let (status, kind, answer) = self.answer(&path, &token, &body);
        let _ = write!(c, "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
    }

    fn answer(&self, path: &str, token: &str, body: &str) -> (u16, &'static str, String) {
        let mut says = self.says();
        says.asked.push((path.into(), token.into(), body.into()));
        if let Some((_, status, words)) = says.refuse.iter().find(|(p, ..)| *p == path) {
            return (*status, "application/json", words.clone());
        }
        let ok = |v: Value| (200, "application/json", v.to_string());
        match path {
            "/.well-known/jwks.json" => {
                let public: ring::rsa::PublicKeyComponents<Vec<u8>> = key().public().into();
                ok(json!({ "keys": [{ "kty": "RSA", "kid": "k1", "alg": "RS256", "n": base64url(&public.n), "e": base64url(&public.e) }] }))
            }
            "/api/accounts/oauth/token" => {
                says.given += 1;
                let mut claims = json!({ "iss": self.base, "aud": field(body, "client_id"), "exp": now() + 3600, "nonce": says.nonce, "sub": says.sub, "email": "mira@example.com" });
                claims.as_object_mut().unwrap().extend(says.claims.as_object().cloned().unwrap_or_default());
                let other = says.forged.then(new_key);
                let id = sign(other.as_ref().unwrap_or(key()), &json!({ "alg": says.alg.unwrap_or("RS256"), "kid": "k1" }), &claims);
                let n = says.given;
                let mut answer = json!({ "access_token": format!("access-{n}"), "refresh_token": format!("refresh-{n}"), "id_token": id, "token_type": "Bearer", "expires_in": 3600, "scope": "openid email offline_access resource.invoke chatgpt.tokens.use.direct" });
                answer.as_object_mut().unwrap().extend(says.answer.as_object().cloned().unwrap_or_default());
                ok(answer)
            }
            "/api/accounts/oauth/revoke" => (200, "application/json", String::new()),
            "/v1/models" => ok(says.models.clone().unwrap_or_else(|| json!({ "models": [{ "slug": "gpt-6.2-sol", "visibility": "list", "default_reasoning_level": "low", "use_responses_lite": true }] }))),
            // Asks for Lointain's `tabs` once, then says "ok".
            "/v1/responses" => {
                let answered = body.contains("function_call_output");
                let item = match answered {
                    true => json!({ "type": "message", "role": "assistant", "id": "m1", "content": [{ "type": "output_text", "text": "ok" }] }),
                    false => json!({ "type": "function_call", "id": "f1", "call_id": "c1", "name": "tabs", "arguments": "{}" }),
                };
                let usage = json!({ "input_tokens": 1, "output_tokens": 1, "total_tokens": 2, "input_tokens_details": { "cached_tokens": 0 }, "output_tokens_details": { "reasoning_tokens": 0 } });
                let events = [
                    json!({ "type": "response.created", "response": { "id": "r1" } }),
                    json!({ "type": "response.output_item.done", "output_index": 0, "item": item }),
                    json!({ "type": "response.completed", "response": { "id": "r1", "object": "response", "status": "completed", "output": [], "usage": usage } }),
                ];
                (200, "text/event-stream", events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect())
            }
            _ => (404, "application/json", "{}".into()),
        }
    }
}

/// A profile of its own, gone with the test.
struct Profile(PathBuf);

impl Profile {
    fn new(tag: &str) -> Profile {
        let dir = std::env::temp_dir().join(format!("lointain-chatgpt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Profile(dir)
    }

    fn saved(&self) -> Saved {
        chatgpt::read(&self.0)
    }

    fn change(&self, f: impl FnOnce(&mut Saved)) {
        let mut saved = self.saved();
        f(&mut saved);
        std::fs::write(self.0.join("chatgpt.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The browser's part: gets `url`, and gives the whole answer.
fn get(url: &str) -> String {
    let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut c = TcpStream::connect(host).unwrap();
    write!(c, "GET /{path} HTTP/1.1\r\nhost: {host}\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = c.read_to_string(&mut out);
    out
}

/// Signs in as a person whose browser comes back with `query`; `None` for the usual yes. The
/// outcome, and the page the tab ends on.
fn sign_in(profile: &Path, openai: &OpenAi, another: bool, query: Option<&str>) -> (Result<(), Trouble>, String) {
    let (tx, rx) = mpsc::channel();
    let (dir, server) = (profile.to_path_buf(), openai.server());
    let thread = std::thread::spawn(move || chatgpt::sign_in(&dir, &server, another, &AtomicBool::new(false), |url| tx.send(url).unwrap()));
    let url = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let asked = url.split_once('?').unwrap().1;
    openai.says().nonce = field(asked, "nonce");
    let back = field(asked, "redirect_uri");
    // Whatever else knocks first ends nothing.
    assert!(get(&format!("{}/favicon.ico", back.rsplit_once("/auth").unwrap().0)).starts_with("HTTP/1.1 404"));
    assert!(get(&format!("{back}?code=stolen&state=guess&client_id=oaiapp_9")).starts_with("HTTP/1.1 404"));
    let query = query.map_or_else(|| "code=c1&client_id=oaiapp_1".to_string(), str::to_string);
    let sent_on = get(&format!("{back}?{query}&state={}", field(asked, "state")));
    assert!(sent_on.starts_with("HTTP/1.1 302") && sent_on.contains("location: /done\r\n"), "{sent_on}");
    let page = get(&back.replace("/auth/callback", "/done"));
    (thread.join().unwrap(), page)
}

fn connected(tag: &str) -> (Profile, OpenAi) {
    let (profile, openai) = (Profile::new(tag), OpenAi::new());
    let (done, page) = sign_in(&profile.0, &openai, false, None);
    assert_eq!(done, Ok(()));
    assert!(page.contains("You’re using your ChatGPT plan") && page.contains("https://chatgpt.com/settings/usage"), "{page}");
    (profile, openai)
}

#[test]
fn a_sign_in_ends_in_a_private_file_and_a_token_that_works() {
    let (profile, openai) = connected("sign-in");
    let saved = profile.saved();
    assert!(saved.on && saved.host.starts_with("urn:uuid:"));
    let who = saved.registration.unwrap();
    assert_eq!((who.client_id.as_str(), who.subject.as_str(), who.email.as_deref()), ("oaiapp_1", "user-1", Some("mira@example.com")));
    let file = profile.0.join("chatgpt.json");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_dir(&profile.0).unwrap().count(), 1, "nothing else is left");
    // The code went with the verifier whose hash was in the address, to the address it came back to.
    let form = openai.asked("/api/accounts/oauth/token")[0].1.clone();
    assert_eq!((field(&form, "grant_type").as_str(), field(&form, "code").as_str(), field(&form, "client_id").as_str()), ("authorization_code", "c1", "oaiapp_1"));
    assert!(field(&form, "redirect_uri").starts_with("http://127.0.0.1:") && field(&form, "code_verifier").len() == 43);
    assert_eq!(chatgpt::access(&profile.0, &openai.server()), Ok("access-1".into()));
    assert_eq!(openai.asked("/api/accounts/oauth/token").len(), 1, "a token that is good is not renewed");
}

/// Nothing is connected by an answer that does not check out, and a connection there was stays.
#[test]
fn what_does_not_check_out_connects_nothing() {
    type Set = fn(&mut Says);
    let cases: [(&str, Option<&str>, Set, Trouble); 10] = [
        ("declined", Some("error=access_denied"), |_| {}, Trouble::Declined),
        ("no client", Some("code=c1"), |_| {}, Trouble::Odd),
        ("forged", None, |s| s.forged = true, Trouble::Unverified),
        ("another way to sign", None, |s| s.alg = Some("none"), Trouble::Unverified),
        ("for someone else", None, |s| s.claims = json!({ "aud": "oaiapp_2" }), Trouble::Unverified),
        ("an old one", None, |s| s.claims = json!({ "nonce": "before" }), Trouble::Unverified),
        ("no plan", None, |s| s.answer = json!({ "scope": "openid email" }), Trouble::NoPlan),
        ("no identity", None, |s| s.answer = json!({ "id_token": null }), Trouble::Unverified),
        ("refused", None, |s| s.refuse = vec![("/api/accounts/oauth/token", 400, r#"{"error":"invalid_grant"}"#.into())], Trouble::Odd),
        ("no keys", None, |s| s.refuse = vec![("/.well-known/jwks.json", 503, String::new())], Trouble::Offline),
    ];
    std::thread::scope(|scope| {
        for (i, (what, query, set, why)) in cases.into_iter().enumerate() {
            scope.spawn(move || {
                let (profile, openai) = (Profile::new(&format!("bad-{i}")), OpenAi::new());
                set(&mut openai.says());
                let (done, page) = sign_in(&profile.0, &openai, false, query);
                assert_eq!(done, Err(why.clone()), "{what}");
                assert!(page.contains(why.words()), "{what}: {page}");
                assert!(!profile.saved().on && profile.saved().tokens.is_none(), "{what}");
                assert_eq!(chatgpt::access(&profile.0, &openai.server()), Err(Trouble::Ended), "{what}");
            });
        }
    });
    let (profile, openai) = connected("keeps");
    let before = profile.saved();
    openai.says().sub = "user-2".into();
    assert_eq!(sign_in(&profile.0, &openai, false, None).0, Err(Trouble::OtherAccount));
    assert_eq!(sign_in(&profile.0, &openai, false, Some("error=access_denied")).0, Err(Trouble::Declined));
    assert_eq!(profile.saved(), before);
    // Asked for by name, another account takes its place.
    assert_eq!(sign_in(&profile.0, &openai, true, Some("code=c&client_id=oaiapp_2")).0, Ok(()));
    let who = profile.saved().registration.unwrap();
    assert_eq!((who.client_id.as_str(), who.subject.as_str()), ("oaiapp_2", "user-2"));
}

#[test]
fn a_token_is_renewed_once_whoever_asks_and_the_spent_one_is_not_used_again() {
    let (profile, openai) = connected("renew");
    profile.change(|s| s.tokens.as_mut().unwrap().expires_at = now() + 60);
    let server = openai.server();
    let all: Vec<_> = std::thread::scope(|scope| (0..8).map(|_| scope.spawn(|| chatgpt::access(&profile.0, &server))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect());
    assert!(all.iter().all(|t| *t == Ok("access-2".into())), "{all:?}");
    let forms = openai.asked("/api/accounts/oauth/token");
    assert_eq!(forms.len(), 2, "the sign-in and one renewal");
    assert_eq!((field(&forms[1].1, "grant_type").as_str(), field(&forms[1].1, "refresh_token").as_str()), ("refresh_token", "refresh-1"));
    assert_eq!(profile.saved().tokens.unwrap().refresh, "refresh-2");
}

#[test]
fn a_connection_ends_only_when_openai_says_so() {
    let (profile, openai) = connected("ends");
    let server = openai.server();
    let refuse = |status, body: &str| openai.says().refuse = vec![("/api/accounts/oauth/token", status, body.into())];
    // Away for a moment: the token goes on while it lasts, then it is said, and nothing is lost.
    profile.change(|s| s.tokens.as_mut().unwrap().expires_at = now() + 60);
    refuse(503, "");
    assert_eq!(chatgpt::access(&profile.0, &server), Ok("access-1".into()));
    profile.change(|s| s.tokens.as_mut().unwrap().expires_at = now() - 1);
    assert_eq!(chatgpt::access(&profile.0, &server), Err(Trouble::Offline));
    assert!(profile.saved().tokens.is_some());
    refuse(400, r#"{"error":"refresh_token_invalidated"}"#);
    assert_eq!(chatgpt::access(&profile.0, &server), Err(Trouble::Ended));
    let saved = profile.saved();
    assert!(saved.on && saved.tokens.is_none() && saved.registration.is_some(), "it waits to be connected again");
}

#[test]
fn disconnecting_forgets_the_tokens_and_tells_openai() {
    let (profile, openai) = connected("out");
    assert_eq!(chatgpt::sign_out(&profile.0, &openai.server()), Ok(true));
    let saved = profile.saved();
    assert!(!saved.on && saved.tokens.is_none());
    let form = &openai.asked("/api/accounts/oauth/revoke")[0].1;
    assert_eq!((field(form, "token").as_str(), field(form, "client_id").as_str()), ("refresh-1", "oaiapp_1"));
    let text = std::fs::read_to_string(profile.0.join("chatgpt.json")).unwrap();
    assert!(!text.contains("access-") && !text.contains("refresh-"), "{text}");
    // Refused, it is gone here all the same, and that is said.
    let (profile, openai) = connected("out-refused");
    openai.says().refuse = vec![("/api/accounts/oauth/revoke", 400, String::new())];
    assert_eq!(chatgpt::sign_out(&profile.0, &openai.server()), Ok(false));
    assert!(profile.saved().tokens.is_none());
}

#[test]
fn a_sign_in_that_is_given_up_ends() {
    let (profile, openai) = (Profile::new("left"), OpenAi::new());
    let left = AtomicBool::new(false);
    let done = chatgpt::sign_in(&profile.0, &openai.server(), false, &left, |_| left.store(true, std::sync::atomic::Ordering::Relaxed));
    assert_eq!(done, Err(Trouble::TookTooLong));
}

// ---- Codex on the plan --------------------------------------------------------------------------

fn start(profile: &Profile, openai: &OpenAi, codex: PathBuf, task: &str) -> Ran {
    let (tx, msgs) = mpsc::channel();
    let job = Job { agent: Provider::Codex, program: Some(codex), lointain: env!("CARGO_BIN_EXE_lointain").into(), home: profile.0.clone(), token: TOKEN.into(), task: task.into(), plan: Some(openai.server()) };
    let handle = agent_proc::start(job, move |m| {
        let _ = tx.send(m);
    });
    Ran { msgs, handle }
}

fn failed(profile: &Profile, openai: &OpenAi, own: &Own) -> Outcome {
    let ran = start(profile, openai, own.codex(), "answer never");
    ended(&rest(&ran)).as_ref().expect_err("no answer").0
}

/// A Codex with no sign-in of its own runs on the plan; without the plan it is not started, so
/// nothing else pays.
#[test]
fn codex_runs_on_the_plan_or_not_at_all() {
    let (profile, openai) = connected("codex");
    let own = Own::with("plan", "FAKE_ON_PLAN");
    let ran = start(&profile, &openai, own.codex(), "answer The ferry leaves at 17:45.");
    let msgs = rest(&ran);
    assert_eq!(msgs.first(), Some(&Msg::Locked), "{msgs:?}");
    assert_eq!(ended(&msgs), &Ok("The ferry leaves at 17:45.".to_string()));
    let started: Value = serde_json::from_str(&std::fs::read_to_string(own.0.join("started.json")).unwrap()).unwrap();
    assert_eq!(started["token"], "access-1", "what the file held, by Codex's own way to read it");
    assert_eq!(started["model"], "gpt-6.2-sol");
    assert!(!started["args"].to_string().contains("access-") && !started["env"].to_string().contains("access-"), "{started}");
    let home = started["env"]["CODEX_HOME"].as_str().unwrap();
    assert!(home.contains("lointain-task-") && !Path::new(home).exists(), "{home}");
    let look = || agent_proc::check(Provider::Codex, Some(own.codex()), Some((profile.0.clone(), openai.server())));
    assert_eq!(look(), Found::Ready);
    std::fs::remove_file(own.0.join("started.json")).unwrap();
    // Not for this account; turned away; ended.
    openai.says().refuse = vec![("/v1/models", 403, "{}".into())];
    assert_eq!(failed(&profile, &openai, &own), Outcome::Failed);
    assert!(profile.saved().tokens.is_some());
    openai.says().refuse = vec![("/v1/models", 401, "{}".into())];
    assert_eq!(failed(&profile, &openai, &own), Outcome::NotSignedIn);
    assert!(profile.saved().tokens.is_none(), "Settings asks to connect again");
    openai.says().refuse.clear();
    assert_eq!(failed(&profile, &openai, &own), Outcome::NotSignedIn);
    assert_eq!(look(), Found::SignedOut);
    assert!(!own.0.join("started.json").exists(), "Codex was never started");
}

/// The real Codex takes the settings as OpenAI's guide has them: it sends the plan's token and
/// Lointain's tools, and nothing of the person's.
#[test]
#[ignore = "needs Codex on this Mac; calls no model"]
fn the_real_codex_runs_on_a_connected_plan() {
    let (profile, openai) = connected("real");
    let codex = agent_proc::find(Provider::Codex).expect("Codex on this Mac");
    // The list a server has is of whole entries: the ones this Codex came with.
    let list = std::process::Command::new(&codex).args(["debug", "models", "--bundled"]).output().unwrap().stdout;
    let list: Value = serde_json::from_slice(&list).unwrap();
    let (model, _) = lointain_core::chatgpt::model(&list).unwrap();
    openai.says().models = Some(list);
    let ran = start(&profile, &openai, codex, "say ok");
    let msgs = rest(&ran);
    assert_eq!(ended(&msgs), &Ok("ok".to_string()), "{msgs:?}");
    let sent = openai.asked("/v1/responses");
    assert_eq!(sent.len(), 2, "a tool was called and its answer came back");
    for (token, body) in sent {
        assert_eq!(token, "Bearer access-1");
        assert!(!body.contains(&std::env::var("HOME").unwrap()) && !body.contains("AGENTS.md"));
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((&body["model"], &body["store"], &body["stream"]), (&json!(model), &json!(false), &json!(true)));
        let extra = body["input"].as_array().unwrap().iter().filter(|i| i["type"] == "additional_tools").flat_map(|i| i["tools"].as_array().unwrap());
        // A plan takes no plain function as a tool (OpenAI's "Preview limitations").
        assert!(body["tools"].as_array().is_none_or(Vec::is_empty), "{}", body["tools"]);
        let mut tools: Vec<String> = extra.flat_map(tool_names).collect();
        let mut ours: Vec<String> = lointain_core::mcp::TOOL_NAMES.iter().map(|t| format!("functions.{t}")).collect();
        tools.sort();
        ours.sort();
        assert_eq!(tools, ours);
    }
    println!("{model}; asked: {:?}", openai.says().asked.iter().map(|(path, ..)| path.as_str()).collect::<Vec<_>>());
}

// ---- In the app ---------------------------------------------------------------------------------

/// From the button to a task and back out, as the person sees it: OpenAI's page opens in a tab, the
/// state follows what came back, a task runs on the plan, and disconnecting stops it.
#[test]
fn a_person_connects_gives_a_task_and_disconnects() {
    use lointain::state::State;
    use lointain_core::{Browser, config::Config, theme::Theme};
    let (profile, openai, own) = (Profile::new("app"), OpenAi::new(), Own::with("app", "FAKE_ON_PLAN"));
    let (engine, _replay) = lointain_engine::seam::Replay::shared(vec![]);
    let config = Config::default();
    let mut s = State::with(profile.0.clone(), config.clone(), Theme::default_theme(), Browser::first_run(&config.spaces), vec![], Default::default(), engine);
    let _ = s.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str("codex".into()));
    s.chatgpt.server = openai.server();
    s.tasks.starter = Some(lointain::agent_task::Starter { programs: vec![(Provider::Codex, own.codex())], lointain: env!("CARGO_BIN_EXE_lointain").into(), terminal: false });
    let until = |s: &mut State, what: &str, done: &dyn Fn(&State) -> bool| {
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while !done(s) {
            assert!(std::time::Instant::now() < end, "{what}");
            chatgpt::poll(s);
            lointain::agent_task::poll(s, 1.0, &mut rune::Tx::default());
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let page = |s: &State| s.b.active_tab().map(|t| t.url.clone()).filter(|u| u.contains("/api/accounts/authorize?")).unwrap_or_default();

    // Given up: its page may come back, and nothing hears it.
    chatgpt::connect(&mut s, false);
    until(&mut s, "the page opens", &|s| !page(s).is_empty());
    let left = page(&s);
    chatgpt::cancel(&mut s);
    assert!(!s.chatgpt.signing_in() && !s.chatgpt.on);

    chatgpt::connect(&mut s, false);
    until(&mut s, "a new page opens", &|s| !page(s).is_empty() && page(s) != left);
    let asked = page(&s);
    openai.says().nonce = field(&asked, "nonce");
    let back = format!("{}?code=c1&client_id=oaiapp_1&state={}", field(&asked, "redirect_uri"), field(&asked, "state"));
    std::thread::spawn(move || get(&back));
    until(&mut s, "connected", &|s| s.chatgpt.live);
    assert!(!s.chatgpt.signing_in() && s.chatgpt.trouble.is_none());
    assert_eq!(s.chatgpt.account, Some(Some("mira@example.com".into())));

    let fid = lointain::agent_task::ask(&mut s, "hang", 1.0).unwrap();
    until(&mut s, "the task runs", &|s| lointain::agent_task::started(s, fid));
    assert!(own.0.join("started.json").exists(), "on the plan");
    chatgpt::disconnect(&mut s);
    assert!(!s.chatgpt.on && !lointain::agent_task::started(&s, fid), "what ran on it has stopped");
    until(&mut s, "OpenAI is told", &|_| !openai.asked("/api/accounts/oauth/revoke").is_empty());
    until(&mut s, "and it is said", &|s| s.toast.active().is_some_and(|t| t.message.contains("disconnected")));
    lointain::agent_task::quit(&mut s);
}
