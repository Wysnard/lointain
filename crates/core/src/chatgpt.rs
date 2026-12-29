//! A ChatGPT account connected to Lointain itself, so that Codex runs a task on its plan without a
//! sign-in of its own: OpenAI's "ChatGPT plan usage" for open-source apps
//! (<https://developers.openai.com/siwc/token-sharing-open-source>). Pure: the addresses, the forms,
//! what each answer means, and the record that is kept. The app makes the requests, checks the
//! signature and keeps the file (`app/src/chatgpt.rs`).
//!
//! **What is kept** ([`Saved`]): the tokens, which client OpenAI registered for this person, and
//! this Mac's made-up id. No identity token: it would only be a hint in an address that history
//! keeps. A connection that ended stays *on* with no tokens, so a task says so instead of going on
//! with another way to pay.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent_task::Outcome;

/// Where the person sees and limits what Lointain uses of their plan.
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
pub const ISSUER: &str = "https://auth.openai.com";
pub const API: &str = "https://api.openai.com/v1";
/// The client every app's first sign-in starts as; the answer names the one made for the person.
const NEW_CLIENT: &str = "dynamic_agent_client";
/// The path of the page the sign-in comes back to: only its port may ever change.
pub const CALLBACK_PATH: &str = "/auth/callback";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// The one that lets a task use the plan. Without it there is a sign-in and nothing more.
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
/// Renewed when it has less than this left, in seconds.
const MARGIN: i64 = 5 * 60;
/// How far this Mac's clock may be from OpenAI's, in seconds.
const CLOCK_SLACK: i64 = 60;

// ---- What is kept -------------------------------------------------------------------------------

/// The client OpenAI made for this person at their first sign-in, used for every later one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub client_id: String,
    /// The account's own id, which an address never changes with.
    pub subject: String,
    pub email: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    /// When it stops working, in Unix seconds.
    pub expires_at: i64,
    /// Before then it cannot be renewed.
    #[serde(default)]
    pub renew_from: Option<i64>,
}

/// A token never reaches a log by way of `{:?}`.
impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens").field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// This Mac's id, made up once (`urn:uuid:…`): it names nobody.
    pub host: String,
    pub registration: Option<Registration>,
    /// The person connected it and has not disconnected since: Codex's tasks go through it.
    pub on: bool,
    pub tokens: Option<Tokens>,
}

/// What to do for a token that works now.
#[derive(Debug, PartialEq, Eq)]
pub enum Need {
    /// This one still does.
    Use(String),
    Renew,
    /// There is none: the person has to connect again.
    Connect,
}

impl Saved {
    pub fn need(&self, now: i64) -> Need {
        match &self.tokens {
            Some(t) if self.on => {
                let early = t.renew_from.is_some_and(|from| now < from);
                if t.expires_at.saturating_sub(now) > MARGIN || (early && t.expires_at > now) { Need::Use(t.access.clone()) } else { Need::Renew }
            }
            _ => Need::Connect,
        }
    }

    /// It ended at OpenAI's side: the tokens are of no use, and the client is kept for the next
    /// sign-in.
    pub fn ended(&mut self) {
        self.tokens = None;
    }

    /// The person disconnected. What is returned is to be revoked.
    pub fn disconnect(&mut self) -> Option<(String, String)> {
        self.on = false;
        Some((self.registration.as_ref()?.client_id.clone(), self.tokens.take()?.refresh))
    }
}

/// An id for this Mac from 16 random bytes: a version 4 UUID.
pub fn host_id(mut b: [u8; 16]) -> String {
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("urn:uuid:{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

// ---- What goes wrong ----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The person said no on OpenAI's page.
    Declined,
    /// They signed in and did not let Lointain use the plan, or took that back.
    NoPlan,
    /// They came back as someone else than the saved client is for.
    OtherAccount,
    /// The connection was ended, by the person at OpenAI or by a month without use.
    Ended,
    Offline,
    /// OpenAI does not let this account or place use it.
    NotAllowed,
    /// The sign-in took too long, or was left.
    TookTooLong,
    /// What came back does not check out.
    Unverified,
    /// OpenAI answered something else than it says it does.
    Odd,
    /// It could not be written on this Mac.
    Unsaved,
}

impl Trouble {
    /// What happened and what to do, for Settings and for the page the sign-in ends on.
    pub fn words(&self) -> &'static str {
        match self {
            Trouble::Declined => "You did not connect it. Nothing changed.",
            Trouble::NoPlan => "Lointain was not allowed to use your ChatGPT plan. Connect again, and leave that permission on.",
            Trouble::OtherAccount => "You signed in with another ChatGPT account than last time. To switch, choose “Use another account”.",
            Trouble::Ended => "The connection to ChatGPT ended. Connect it again.",
            Trouble::Offline => "Lointain could not reach ChatGPT. Check your internet connection, then try again.",
            Trouble::NotAllowed => "OpenAI does not let this ChatGPT account use its plan in other apps.",
            Trouble::TookTooLong => "The sign-in was not finished. Try again when you are ready.",
            Trouble::Unverified => "Lointain could not check that sign-in, so it was not used. Try again.",
            Trouble::Odd => "ChatGPT could not finish the sign-in. Try again in a moment.",
            Trouble::Unsaved => "Lointain could not save the connection on this Mac.",
        }
    }

    /// The same as the ending of a task that needed the connection.
    pub fn outcome(&self) -> (Outcome, Option<String>) {
        let outcome = match self {
            Trouble::Offline => Outcome::Offline,
            Trouble::Ended | Trouble::NoPlan => Outcome::NotSignedIn,
            _ => Outcome::Failed,
        };
        (outcome, Some(self.words().into()))
    }
}

/// What an answer other than 200 of the token address means.
pub fn refused(status: u16, body: &str, renewing: bool) -> Trouble {
    let code = serde_json::from_str::<Value>(body).ok().and_then(|v| Some(v["error"].as_str().or_else(|| v["error"]["code"].as_str())?.to_string()));
    match code.as_deref() {
        Some("invalid_grant" | "invalid_refresh_token" | "token_expired" | "refresh_token_expired" | "refresh_token_invalidated" | "refresh_token_reused") if renewing => Trouble::Ended,
        Some("access_denied") => Trouble::Declined,
        _ if status == 403 => Trouble::NotAllowed,
        _ if status >= 500 || status == 408 || status == 429 => Trouble::Offline,
        _ => Trouble::Odd,
    }
}

// ---- The sign-in --------------------------------------------------------------------------------

/// One sign-in, from the page it opens to the answer that comes back.
#[derive(Clone, PartialEq, Eq)]
pub struct Attempt {
    pub state: String,
    pub nonce: String,
    /// Kept here; only its hash is in the address.
    pub verifier: String,
    pub port: u16,
    pub host: String,
    /// The client made for the person before; `None` for a first sign-in or another account.
    pub known: Option<Registration>,
}

impl Attempt {
    pub fn redirect(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.port)
    }

    /// The page to open. `challenge` is the verifier's SHA-256 in base64url. It holds no address
    /// and no token: history keeps it.
    pub fn url(&self, issuer: &str, challenge: &str) -> String {
        let redirect = self.redirect();
        let mut q = vec![("client_id", self.known.as_ref().map_or(NEW_CLIENT, |r| &r.client_id))];
        if self.known.is_none() {
            q.push(("agent_name_hint", "Lointain"));
        }
        q.extend([
            ("ext_agent_host_id", self.host.as_str()),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("scope", SCOPES),
            ("resource", API),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", challenge),
        ]);
        format!("{issuer}/api/accounts/authorize?{}", form(&q))
    }

    /// Whether `target` (`/auth/callback?…`) is the answer to this sign-in. Anything else that
    /// knocks on the port is not, and ends nothing.
    pub fn is_ours(&self, target: &str) -> bool {
        target.split_once('?').is_some_and(|(path, query)| path == CALLBACK_PATH && param(query, "state").as_deref() == Some(&self.state))
    }

    /// The code and the client it is for.
    pub fn answer(&self, target: &str, issuer: &str) -> Result<(String, String), Trouble> {
        if !self.is_ours(target) {
            return Err(Trouble::Unverified);
        }
        let query = target.split_once('?').map_or("", |(_, q)| q);
        if param(query, "iss").is_some_and(|iss| iss != issuer) {
            return Err(Trouble::Unverified);
        }
        if let Some(error) = param(query, "error") {
            return Err(if error == "access_denied" { Trouble::Declined } else { Trouble::Odd });
        }
        let named = param(query, "client_id");
        let client = match (&self.known, named) {
            (Some(known), Some(named)) if known.client_id != named => return Err(Trouble::OtherAccount),
            (Some(known), _) => known.client_id.clone(),
            (None, Some(named)) if named.starts_with("oaiapp_") => named,
            (None, _) => return Err(Trouble::Odd),
        };
        Ok((param(query, "code").filter(|c| !c.is_empty()).ok_or(Trouble::Odd)?, client))
    }

    /// The form that turns the code into tokens.
    pub fn exchange(&self, code: &str, client: &str) -> String {
        form(&[("grant_type", "authorization_code"), ("client_id", client), ("code", code), ("code_verifier", &self.verifier), ("redirect_uri", &self.redirect()), ("resource", API)])
    }

    /// Who signed in, from the claims of an identity token whose signature was checked.
    pub fn who(&self, claims: &Value, client: &str, issuer: &str, now: i64) -> Result<Registration, Trouble> {
        let audience = &claims["aud"];
        let for_us = audience == client || audience.as_array().is_some_and(|a| a.iter().any(|x| x == client));
        let fresh = claims["exp"].as_i64().is_some_and(|exp| exp.saturating_add(CLOCK_SLACK) > now);
        let subject = claims["sub"].as_str().filter(|s| !s.is_empty());
        let Some(subject) = subject.filter(|_| for_us && fresh && claims["iss"] == issuer && claims["nonce"] == self.nonce.as_str()) else { return Err(Trouble::Unverified) };
        if self.known.as_ref().is_some_and(|k| k.subject != subject) {
            return Err(Trouble::OtherAccount);
        }
        Ok(Registration { client_id: client.into(), subject: subject.into(), email: claims["email"].as_str().map(str::to_string) })
    }
}

/// The form that renews a token.
pub fn renewal(client: &str, refresh: &str) -> String {
    form(&[("grant_type", "refresh_token"), ("client_id", client), ("refresh_token", refresh), ("resource", API)])
}

/// The form that ends a connection.
pub fn revocation(client: &str, refresh: &str) -> String {
    form(&[("token", refresh), ("token_type_hint", "refresh_token"), ("client_id", client)])
}

/// The tokens of an answer, asked for at `now`, if they let a task use the plan.
pub fn tokens(answer: &Value, now: i64) -> Result<Tokens, Trouble> {
    let word = |k: &str| answer[k].as_str().filter(|w| !w.is_empty()).map(str::to_string);
    if !word("token_type").is_some_and(|t| t.eq_ignore_ascii_case("bearer")) {
        return Err(Trouble::Odd);
    }
    if !word("scope").is_some_and(|s| s.split_whitespace().any(|x| x == PLAN_SCOPE)) {
        return Err(Trouble::NoPlan);
    }
    let lives = answer["expires_in"].as_i64().filter(|&s| s > 0).ok_or(Trouble::Odd)?;
    let (Some(access), Some(refresh)) = (word("access_token"), word("refresh_token")) else { return Err(Trouble::Odd) };
    // It is written into a file and a header: one line.
    if !access.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Trouble::Odd);
    }
    Ok(Tokens { access, refresh, expires_at: now.saturating_add(lives), renew_from: answer["earliest_refresh_at"].as_i64() })
}

/// The model a task uses, from the account's own list, and how hard it thinks: what
/// `codex::Session` picks from Codex's list. A plan does not take plain functions as tools (OpenAI's
/// "Preview limitations"), and a locked Codex sends them the way it does take only to the models
/// marked `use_responses_lite`: any other is a last resort.
pub fn model(list: &Value) -> Option<(String, Option<String>)> {
    let listed = || list["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list");
    let everyday = |m: &&Value| m["slug"].as_str().is_some_and(|s| s.ends_with(crate::codex::MODEL_FAMILY));
    let takes_tools = |m: &&Value| m["use_responses_lite"] == true;
    let m = listed().filter(takes_tools).find(everyday).or_else(|| listed().find(takes_tools)).or_else(|| listed().find(everyday)).or_else(|| listed().next())?;
    Some((m["slug"].as_str()?.to_string(), m["default_reasoning_level"].as_str().map(str::to_string)))
}

// ---- Text ---------------------------------------------------------------------------------------

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().chain([&0, &0]).take(3).fold(0u32, |n, &b| n << 8 | u32::from(b));
        out.extend((0..=chunk.len()).map(|i| BASE64URL[(n >> (18 - 6 * i) & 0x3f) as usize] as char));
    }
    out
}

/// `None` for anything that is not base64url without padding.
pub fn from_base64url(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut held) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0u32);
    for b in text.bytes() {
        bits = bits << 6 | BASE64URL.iter().position(|&x| x == b)? as u32;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    (held < 6 && bits == 0).then_some(out)
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&")
}

/// The value of `key` in a query.
fn param(query: &str, key: &str) -> Option<String> {
    let raw = query.split('&').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key))?.1;
    let bytes = raw.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 2;
            }
            (b'+', _) => out.push(b' '),
            (b, _) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests;
