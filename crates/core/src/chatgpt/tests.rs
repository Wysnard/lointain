use serde_json::json;

use super::*;

const NOW: i64 = 1_800_000_000;

fn known() -> Registration {
    Registration { client_id: "oaiapp_1".into(), subject: "user-1".into(), email: Some("a@example.com".into()) }
}

fn attempt(known: Option<Registration>) -> Attempt {
    Attempt { state: "st".into(), nonce: "no".into(), verifier: "ver".into(), port: 4321, host: host_id([7; 16]), known }
}

fn answer() -> Value {
    json!({ "access_token": "at", "refresh_token": "rt", "token_type": "Bearer", "expires_in": 3600, "scope": "openid chatgpt.tokens.use.direct", "earliest_refresh_at": NOW + 60 })
}

fn saved() -> Saved {
    Saved { host: host_id([7; 16]), registration: Some(known()), on: true, tokens: Some(tokens(&answer(), NOW).unwrap()) }
}

/// Each parameter OpenAI's page asks for, by its exact name and value.
#[test]
fn the_page_that_is_opened_asks_for_what_openai_says() {
    let url = attempt(None).url(ISSUER, "ch");
    let (page, query) = url.split_once('?').unwrap();
    assert_eq!(page, "https://auth.openai.com/api/accounts/authorize");
    let want = [
        ("client_id", "dynamic_agent_client"),
        ("agent_name_hint", "Lointain"),
        ("ext_agent_host_id", "urn:uuid:07070707-0707-4707-8707-070707070707"),
        ("response_type", "code"),
        ("redirect_uri", "http://127.0.0.1:4321/auth/callback"),
        ("scope", "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"),
        ("resource", "https://api.openai.com/v1"),
        ("state", "st"),
        ("nonce", "no"),
        ("code_challenge_method", "S256"),
        ("code_challenge", "ch"),
    ];
    assert_eq!(query.split('&').count(), want.len());
    for (k, v) in want {
        assert_eq!(param(query, k).as_deref(), Some(v), "{k}");
    }
    // Again: the client made for the person, no name to choose, and nothing of them in the address.
    let again = attempt(Some(known())).url(ISSUER, "ch");
    assert!(again.contains("client_id=oaiapp_1&") && !again.contains("agent_name_hint"));
    for url in [url, again] {
        assert!(!url.contains("ver&") && !url.contains("example.com") && !url.contains("user-1") && !url.contains("hint=ey"), "{url}");
    }
}

#[test]
fn only_the_answer_to_this_sign_in_counts() {
    let a = attempt(None);
    let ok = "/auth/callback?code=c%2B1&scope=a+b&state=st&client_id=oaiapp_9";
    assert_eq!(a.answer(ok, ISSUER), Ok(("c+1".into(), "oaiapp_9".into())));
    for knock in ["/favicon.ico", "/auth/callback", "/auth/callback?code=c&client_id=oaiapp_9", "/auth/callback?code=c&state=other&client_id=oaiapp_9", "/other?code=c&state=st&client_id=oaiapp_9"] {
        assert!(!a.is_ours(knock), "{knock}");
        assert_eq!(a.answer(knock, ISSUER), Err(Trouble::Unverified), "{knock}");
    }
    for (query, why) in [
        ("error=access_denied", Trouble::Declined),
        ("error=server_error", Trouble::Odd),
        ("client_id=oaiapp_9", Trouble::Odd),
        ("code=&client_id=oaiapp_9", Trouble::Odd),
        ("code=c", Trouble::Odd),
        ("code=c&client_id=dynamic_agent_client", Trouble::Odd),
        ("code=c&client_id=oaiapp_9&iss=https%3A%2F%2Felsewhere.example", Trouble::Unverified),
    ] {
        assert_eq!(a.answer(&format!("/auth/callback?state=st&{query}"), ISSUER), Err(why), "{query}");
    }
    // A later sign-in may leave its client out, and may never change it.
    let again = attempt(Some(known()));
    assert_eq!(again.answer("/auth/callback?code=c&state=st", ISSUER), Ok(("c".into(), "oaiapp_1".into())));
    assert_eq!(again.answer("/auth/callback?code=c&state=st&client_id=oaiapp_9", ISSUER), Err(Trouble::OtherAccount));
}

/// Every claim that is wrong, or not there, makes the identity one that is not used.
#[test]
fn an_identity_is_believed_only_when_every_claim_fits() {
    let good = json!({ "iss": ISSUER, "aud": "oaiapp_1", "exp": NOW + 60, "nonce": "no", "sub": "user-1", "email": "a@example.com" });
    let a = attempt(None);
    assert_eq!(a.who(&good, "oaiapp_1", ISSUER, NOW), Ok(known()));
    let mut many = good.clone();
    many["aud"] = json!(["x", "oaiapp_1"]);
    assert!(a.who(&many, "oaiapp_1", ISSUER, NOW).is_ok());
    for (claim, wrong) in [("iss", json!("https://elsewhere.example")), ("aud", json!("oaiapp_2")), ("aud", json!(["x"])), ("exp", json!(NOW - 61)), ("exp", json!("soon")), ("nonce", json!("old")), ("sub", json!(""))] {
        let mut bad = good.clone();
        bad[claim] = wrong.clone();
        assert_eq!(a.who(&bad, "oaiapp_1", ISSUER, NOW), Err(Trouble::Unverified), "{claim} {wrong}");
        bad.as_object_mut().unwrap().remove(claim);
        assert_eq!(a.who(&bad, "oaiapp_1", ISSUER, NOW), Err(Trouble::Unverified), "no {claim}");
    }
    let mut other = good;
    other["sub"] = json!("user-2");
    assert_eq!(attempt(Some(known())).who(&other, "oaiapp_1", ISSUER, NOW), Err(Trouble::OtherAccount));
}

#[test]
fn tokens_without_the_plan_are_none() {
    let t = tokens(&answer(), NOW).unwrap();
    assert_eq!((t.access.as_str(), t.refresh.as_str(), t.expires_at, t.renew_from), ("at", "rt", NOW + 3600, Some(NOW + 60)));
    for (key, wrong, why) in [
        ("scope", json!("openid email"), Trouble::NoPlan),
        ("scope", json!("chatgpt.tokens.use.direct.not"), Trouble::NoPlan),
        ("token_type", json!("mac"), Trouble::Odd),
        ("expires_in", json!(0), Trouble::Odd),
        ("access_token", json!(""), Trouble::Odd),
        ("access_token", json!("a\nb"), Trouble::Odd),
        ("refresh_token", json!(null), Trouble::Odd),
    ] {
        let mut bad = answer();
        bad[key] = wrong;
        assert_eq!(tokens(&bad, NOW), Err(why), "{key}");
    }
}

#[test]
fn a_token_is_renewed_shortly_before_it_ends_and_not_before_it_may_be() {
    let mut s = saved();
    let need = |s: &Saved, at: i64| s.need(NOW + at);
    let ours = || Need::Use("at".into());
    assert_eq!(need(&s, 0), ours());
    assert_eq!(need(&s, 3600 - MARGIN - 1), ours());
    assert_eq!(need(&s, 3600 - MARGIN), Need::Renew);
    s.tokens.as_mut().unwrap().renew_from = Some(NOW + 3500);
    assert_eq!(need(&s, 3499), ours());
    assert_eq!(need(&s, 3500), Need::Renew);
    // Past its end it is never used, whatever else is said.
    s.tokens.as_mut().unwrap().renew_from = Some(NOW + 9000);
    assert_eq!(need(&s, 3600), Need::Renew);
}

/// Ended by OpenAI it stays the person's choice; disconnected it does not. The client outlives both.
#[test]
fn an_ended_connection_waits_for_the_person_and_a_disconnected_one_is_gone() {
    let mut s = saved();
    s.ended();
    assert!(s.on && s.registration.is_some());
    assert_eq!(s.need(NOW), Need::Connect);
    let mut s = saved();
    assert_eq!(s.disconnect(), Some(("oaiapp_1".into(), "rt".into())));
    assert!(!s.on && s.tokens.is_none() && s.registration.is_some());
    assert_eq!(s.need(NOW), Need::Connect);
    assert_eq!(s.disconnect(), None);
    // Tokens left in a file by hand are not used while it is off.
    let off = Saved { on: false, ..saved() };
    assert_eq!(off.need(NOW), Need::Connect);
}

#[test]
fn a_refusal_ends_the_connection_only_when_the_token_is_no_good() {
    for code in ["invalid_grant", "invalid_refresh_token", "token_expired", "refresh_token_expired", "refresh_token_invalidated", "refresh_token_reused"] {
        let body = json!({ "error": code }).to_string();
        assert_eq!(refused(400, &body, true), Trouble::Ended, "{code}");
        assert_eq!(refused(400, &body, false), Trouble::Odd, "{code} of a code");
        assert_eq!(refused(400, &json!({ "error": { "code": code } }).to_string(), true), Trouble::Ended);
    }
    for (status, body) in [(503, ""), (500, "<html>"), (429, "{}"), (408, "")] {
        assert_eq!(refused(status, body, true), Trouble::Offline, "{status}");
    }
    assert_eq!(refused(401, r#"{"error":"invalid_client"}"#, true), Trouble::Odd);
    assert_eq!(refused(403, "", false), Trouble::NotAllowed);
}

#[test]
fn the_account_s_newest_everyday_model_is_used() {
    let m = |slug: &str, seen: &str| json!({ "slug": slug, "visibility": seen, "default_reasoning_level": "low" });
    let list = json!({ "models": [m("gpt-9-astra", "list"), m("gpt-9.1-sol", "hide"), m("gpt-9-sol", "list"), m("gpt-8-sol", "list")] });
    assert_eq!(model(&list), Some(("gpt-9-sol".into(), Some("low".into()))));
    assert_eq!(model(&json!({ "models": [m("a", "hide"), m("b", "list")] })).unwrap().0, "b");
    // One that takes a locked Codex's tools goes before one that does not, everyday or not.
    let lite = |slug: &str| json!({ "slug": slug, "visibility": "list", "use_responses_lite": true });
    let first = |models: &[Value]| model(&json!({ "models": models })).unwrap().0;
    assert_eq!(first(&[m("new-sol", "list"), lite("big-astra"), lite("old-sol")]), "old-sol");
    assert_eq!(first(&[m("new-sol", "list"), lite("big-astra")]), "big-astra");
    assert_eq!(first(&[m("big-astra", "list"), m("new-sol", "list")]), "new-sol");
    assert_eq!(model(&json!({ "models": [] })), None);
    assert_eq!(model(&json!({ "data": [] })), None);
}

#[test]
fn base64url_goes_both_ways() {
    // RFC 4648, 10, and the two letters that differ from base64.
    for (bytes, text) in [(&b""[..], ""), (b"f", "Zg"), (b"fo", "Zm8"), (b"foo", "Zm9v"), (b"foobar", "Zm9vYmFy"), (&[0xfb, 0xff], "-_8")] {
        assert_eq!(base64url(bytes), text);
        assert_eq!(from_base64url(text).as_deref(), Some(bytes));
    }
    for bad in ["Z", "Zg==", "Zm9+", "Zh"] {
        assert_eq!(from_base64url(bad), None, "{bad}");
    }
}

/// The parts of a run that reach a log or a report.
#[test]
fn a_token_is_never_in_the_debug_words() {
    let words = format!("{:?}", Saved { tokens: Some(Tokens { access: "SECRET-A".into(), refresh: "SECRET-R".into(), expires_at: 1, renew_from: None }), ..saved() });
    assert!(!words.contains("SECRET"), "{words}");
}

#[test]
fn extreme_timestamps_saturate_instead_of_overflowing() {
    let s = Saved {
        on: true,
        tokens: Some(Tokens { access: "a".into(), refresh: "r".into(), expires_at: i64::MIN, renew_from: None }),
        ..saved()
    };
    assert_eq!(s.need(100), Need::Renew);
    let ans = json!({
        "token_type": "Bearer",
        "scope": "chatgpt.tokens.use.direct",
        "expires_in": i64::MAX,
        "access_token": "tok",
        "refresh_token": "ref",
    });
    assert_eq!(tokens(&ans, 1000).unwrap().expires_at, i64::MAX);
    let a = Attempt { state: "s".into(), nonce: "n".into(), verifier: "v".into(), port: 8080, host: "h".into(), known: None };
    let claims = json!({ "aud": "oaiapp_1", "iss": ISSUER, "nonce": "n", "sub": "u1", "exp": i64::MAX });
    assert!(a.who(&claims, "oaiapp_1", ISSUER, 1000).is_ok());
}
