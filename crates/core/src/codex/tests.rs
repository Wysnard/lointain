use super::*;

const WORDS: &str = "find the last ferry";

fn answer(id: u64, result: &Value) -> String {
    json!({ "id": id, "result": result }).to_string()
}

fn models() -> Value {
    let m = |name: &str, default: bool, hidden: bool| json!({ "model": name, "isDefault": default, "hidden": hidden, "defaultReasoningEffort": "low" });
    json!({ "data": [m("gpt-6.3-astra", true, false), m("gpt-6.3-sol", false, true), m("gpt-6.2-sol", false, false), m("gpt-6-sol", false, false)] })
}

fn tools_list() -> String {
    answer(TOOLS_LIST, &json!({ "tools": crate::mcp::tools() }))
}

/// The answers of Codex 0.180.0 to a task's start, cut to what is read.
fn account() -> Value {
    json!({ "account": { "type": "chatgpt", "email": "x@y.z", "planType": "plus" }, "requiresOpenaiAuth": true })
}

fn thread(isolated: &Value) -> Value {
    json!({ "thread": { "id": "t1" }, "isolatedDynamicTools": isolated, "instructionSources": [] })
}

/// A session whose thread is isolated and has the task.
fn working() -> Session {
    let mut s = Session::task(WORDS, Path::new("/w"), "1");
    s.tools_said(&tools_list());
    s.codex_said(&answer(HELLO, &json!({})));
    s.codex_said(&answer(ACCOUNT, &account()));
    s.codex_said(&answer(MODELS, &models()));
    assert_eq!(s.codex_said(&answer(THREAD, &thread(&json!(true))))[0], Do::Locked);
    s
}

fn call(id: &Value, thread: &str, name: &str) -> String {
    json!({ "id": id, "method": "item/tool/call", "params": { "threadId": thread, "turnId": "u", "callId": "c", "namespace": null, "tool": name, "arguments": { "tab": 3 } } }).to_string()
}

fn note(method: &str, params: &Value) -> String {
    json!({ "method": method, "params": params }).to_string()
}

fn json_of(d: &Do) -> Value {
    let (Do::TellCodex(l) | Do::TellTools(l)) = d else { panic!("{d:?}") };
    serde_json::from_str(l).unwrap()
}

fn has_words(out: &[Do]) -> bool {
    out.iter().any(|d| matches!(d, Do::TellCodex(l) | Do::TellTools(l) if l.contains(WORDS)))
}

#[test]
fn a_task_goes_from_hello_to_its_answer() {
    let mut s = Session::task(WORDS, Path::new("/w"), "1");
    let first = s.begin();
    assert_eq!(first.len(), 3);
    assert_eq!(json_of(&first[0])["params"]["capabilities"]["experimentalApi"], true);
    let hello = s.codex_said(&answer(HELLO, &json!({})));
    assert_eq!(json_of(&hello[1])["method"], "account/read");
    assert_eq!(json_of(&s.codex_said(&answer(ACCOUNT, &account()))[0])["method"], "model/list");
    // The tools are slower than Codex here: the thread waits for them.
    assert_eq!(s.codex_said(&answer(MODELS, &models())), []);
    let start = json_of(&s.tools_said(&tools_list())[0])["params"].clone();
    // The lock, written out.
    assert_eq!(start["isolatedDynamicTools"], true);
    assert_eq!((&start["ephemeral"], &start["environments"], &start["approvalPolicy"], &start["sandbox"]), (&json!(true), &json!([]), &json!("never"), &json!("read-only")));
    assert_eq!((&start["baseInstructions"], &start["developerInstructions"]), (&json!(SYSTEM_PROMPT), &json!("")));
    assert_eq!((&start["config"]["features"]["shell_tool"], &start["config"]["web_search"], &start["config"]["notify"]), (&json!(false), &json!("disabled"), &json!([])));
    assert_eq!(start["config"]["features"]["unbounded_connection_retries"], false);
    let names: Vec<_> = start["dynamicTools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["open", "read", "click", "type", "scroll", "screenshot", "tabs", "say", "ask", "finish"]);
    assert_eq!((&start["model"], &start["config"]["model_reasoning_effort"]), (&json!("gpt-6.2-sol"), &json!("low")));

    let turn = s.codex_said(&answer(THREAD, &thread(&json!(true))));
    assert_eq!(turn[0], Do::Locked);
    assert_eq!(json_of(&turn[1])["params"], json!({ "threadId": "t1", "input": [{ "type": "text", "text": WORDS }] }));
    s.codex_said(&note("item/completed", &json!({ "item": { "type": "agentMessage", "text": "It leaves at 17:45." } })));
    assert_eq!(s.codex_said(&note("turn/completed", &json!({ "turn": { "status": "completed" } }))), [Do::Over(Ok("It leaves at 17:45.".into()))]);
    assert_eq!(s.codex_said(&call(&json!(9), "t1", "read")), [], "over is over");
}

/// Every order of eight lines, good and bad, from the start: the words leave at most once, only
/// after a `true` for the thread asked for; it ends at most once, and says nothing after.
#[test]
fn no_order_of_lines_gets_the_words_out_before_the_thread_is_isolated() {
    let lines: Vec<(bool, String)> = [
        answer(HELLO, &json!({})),
        answer(ACCOUNT, &account()),
        answer(ACCOUNT, &json!({ "account": null, "requiresOpenaiAuth": false })),
        answer(MODELS, &models()),
        answer(THREAD, &thread(&json!(true))),
        answer(THREAD, &thread(&json!(false))),
        answer(THREAD, &json!({ "thread": { "id": "t1" } })),
        call(&json!(7), "t1", "read"),
        note("item/started", &json!({ "item": { "type": "commandExecution" } })),
        note("turn/completed", &json!({ "turn": { "status": "completed" } })),
        json!({ "id": THREAD, "error": { "message": "no" } }).to_string(),
    ]
    .into_iter()
    .map(|l| (true, l))
    .chain([(false, tools_list())])
    .collect();
    fn walk(s: &Session, asked: bool, sent: bool, depth: usize, lines: &[(bool, String)], seen: &mut (usize, usize)) {
        seen.0 += 1;
        if depth == 0 {
            return;
        }
        for (codex, line) in lines {
            let mut n = s.clone();
            let out = if *codex { n.codex_said(line) } else { n.tools_said(line) };
            if s.is_over() {
                assert_eq!(out, [], "nothing after the end");
            }
            let words = has_words(&out);
            if words {
                seen.1 += 1;
                assert!(asked && !sent, "asked for a thread, and once");
                assert!(line.contains("\"isolatedDynamicTools\":true"), "{line}");
                assert_eq!(out[0], Do::Locked);
            }
            let ends = out.iter().filter(|d| matches!(d, Do::Over(_) | Do::Unlocked(_) | Do::SignedIn(_))).count();
            assert_eq!(ends, usize::from(n.is_over() && !s.is_over()), "one end: {out:?}");
            let asked = asked || out.iter().any(|d| matches!(d, Do::TellCodex(l) if l.contains("thread/start")));
            // A line that changed nothing leads nowhere new.
            if n != *s {
                walk(&n, asked, sent || words, depth - 1, lines, seen);
            }
        }
    }
    let mut seen = (0, 0);
    walk(&Session::task(WORDS, Path::new("/w"), "1"), false, false, 9, &lines, &mut seen);
    assert!(seen.0 > 100 && seen.1 > 0, "{seen:?}");
}

#[test]
fn a_codex_that_does_not_say_the_thread_is_isolated_never_hears_the_task() {
    for said in [json!(false), Value::Null, json!("true"), json!(1)] {
        let mut s = Session::task(WORDS, Path::new("/w"), "1");
        s.tools_said(&tools_list());
        for a in [answer(HELLO, &json!({})), answer(ACCOUNT, &account()), answer(MODELS, &models())] {
            assert!(!has_words(&s.codex_said(&a)));
        }
        // A yes to something else that was asked is no yes to this.
        for id in [HELLO, ACCOUNT, MODELS, TURN, 99] {
            assert_eq!(s.codex_said(&answer(id, &thread(&json!(true)))), [], "{id}");
        }
        let out = s.codex_said(&answer(THREAD, &thread(&said)));
        assert!(matches!(&out[..], [Do::Over(Err((Outcome::Outdated, Some(_))))]), "{out:?}");
    }
}

#[test]
fn anything_that_is_not_lointain_s_ends_the_task_and_every_other_request_is_refused() {
    for kind in ["commandExecution", "fileChange", "webSearch", "mcpToolCall", "imageView", "collabAgentToolCall", "subAgentActivity", "sleep", "imageGeneration"] {
        for method in ["item/started", "item/completed"] {
            let mut s = working();
            assert_eq!(s.codex_said(&note(method, &json!({ "item": { "type": kind } }))), [Do::Unlocked(kind.into())]);
            assert!(s.is_over());
        }
    }
    // One it has never heard of may be either: stopped too, and told apart.
    assert_eq!(working().codex_said(&note("item/started", &json!({ "item": { "type": "somethingNew" } }))), [Do::Unfamiliar("somethingNew".into())]);
    for kind in ["userMessage", "agentMessage", "reasoning", "plan", "dynamicToolCall", "contextCompaction"] {
        assert_eq!(working().codex_said(&note("item/started", &json!({ "item": { "type": kind } }))), [], "{kind}");
    }
    assert_eq!(working().codex_said(&call(&json!(1), "t1", "shell")), [Do::Unlocked("shell".into())]);
    assert_eq!(working().codex_said(&call(&json!(1), "t2", "read")), [Do::Unlocked("read".into())], "another thread's");
    let grouped = call(&json!(1), "t1", "read").replace("\"namespace\":null", "\"namespace\":\"files\"");
    assert_eq!(working().codex_said(&grouped), [Do::Unlocked("read".into())], "another group's");
    for method in ["item/commandExecution/requestApproval", "item/permissions/requestApproval", "item/tool/requestUserInput", "account/chatgptAuthTokens/refresh", "new/thing"] {
        let out = working().codex_said(&json!({ "id": "q", "method": method, "params": {} }).to_string());
        let said = json_of(&out[0]);
        assert_eq!((out.len(), &said["id"], said["error"]["code"].as_i64(), said.get("result")), (1, &json!("q"), Some(-32601), None), "{method}");
    }
}

#[test]
fn each_call_gets_one_answer_under_its_own_id_in_whatever_order_they_come() {
    let mut s = working();
    // Codex's ids are its own: a number, a word, even one of ours.
    let ids = [json!(1), json!("a"), json!(10)];
    let sent: Vec<u64> = ids.iter().map(|id| {
        let out = s.codex_said(&call(id, "t1", "read"));
        let m = json_of(&out[0]);
        assert!(matches!(out[..], [Do::TellTools(_)]));
        assert_eq!((&m["method"], &m["params"]), (&json!("tools/call"), &json!({ "name": "read", "arguments": { "tab": 3 } })));
        m["id"].as_u64().unwrap()
    }).collect();
    assert_eq!(sent.iter().collect::<std::collections::BTreeSet<_>>().len(), 3);
    let text = |t: &str, bad: bool| json!({ "content": [{ "type": "text", "text": t }], "isError": bad });
    for (at, bad) in [(2, false), (0, true)] {
        let out = s.tools_said(&answer(sent[at], &text("page", bad)));
        assert_eq!(json_of(&out[0]), json!({ "jsonrpc": "2.0", "id": ids[at], "result": { "contentItems": [{ "type": "inputText", "text": "page" }], "success": !bad } }));
        assert_eq!(s.tools_said(&answer(sent[at], &text("again", false))), [], "once");
    }
    // The tools ended: the one still waiting is told, and so is the next.
    let out = s.tools_ended();
    assert_eq!((out.len(), &json_of(&out[0])["id"], &json_of(&out[0])["result"]["success"]), (1, &ids[1], &json!(false)));
    assert_eq!(s.tools_ended(), []);
    let out = s.codex_said(&call(&json!(4), "t1", "tabs"));
    assert_eq!((&json_of(&out[0])["id"], &json_of(&out[0])["result"]["success"]), (&json!(4), &json!(false)));
}

#[test]
fn a_picture_reaches_codex_as_one_and_a_protocol_error_as_a_failure() {
    let mut s = working();
    let id = |s: &mut Session| json_of(&s.codex_said(&call(&json!(5), "t1", "screenshot"))[0])["id"].as_u64().unwrap();
    let n = id(&mut s);
    let out = s.tools_said(&answer(n, &json!({ "content": [{ "type": "image", "data": "QUJD", "mimeType": "image/png" }] })));
    assert_eq!(json_of(&out[0])["result"], json!({ "contentItems": [{ "type": "inputImage", "imageUrl": "data:image/png;base64,QUJD" }], "success": true }));
    let n = id(&mut s);
    let out = s.tools_said(&json!({ "id": n, "error": { "code": -32602, "message": "`read` needs `tab`" } }).to_string());
    assert_eq!(json_of(&out[0])["result"], json!({ "contentItems": [{ "type": "inputText", "text": "`read` needs `tab`" }], "success": false }));
}

#[test]
fn tools_that_do_not_start_end_the_task_before_it_leaves() {
    for early in [true, false] {
        let mut s = Session::task(WORDS, Path::new("/w"), "1");
        let mut out = vec![];
        if early {
            out.extend(s.tools_ended());
        }
        for a in [answer(HELLO, &json!({})), answer(ACCOUNT, &account()), answer(MODELS, &models())] {
            out.extend(s.codex_said(&a));
        }
        if !early {
            out.extend(s.tools_said(&answer(TOOLS_LIST, &json!({ "tools": [] }))));
        }
        assert!(matches!(out.last(), Some(Do::Over(Err((Outcome::Failed, Some(_)))))), "{out:?}");
        assert!(!has_words(&out));
    }
}

#[test]
fn a_look_asks_only_whether_it_is_signed_in() {
    for (said, want) in [
        (account(), Some(true)),
        (json!({ "account": { "type": "apiKey" }, "requiresOpenaiAuth": true }), Some(true)),
        (json!({ "account": null, "requiresOpenaiAuth": true }), Some(false)),
        // The person's own provider needs no OpenAI account.
        (json!({ "account": null, "requiresOpenaiAuth": false }), Some(true)),
        (json!({}), None),
    ] {
        let mut s = Session::look("1");
        assert_eq!(s.begin().len(), 1, "no tools are started");
        s.codex_said(&answer(HELLO, &json!({})));
        assert_eq!(s.codex_said(&answer(ACCOUNT, &said)), [Do::SignedIn(want)], "{said}");
    }
    let mut s = Session::look("1");
    assert_eq!(s.codex_said(&json!({ "id": HELLO, "error": { "message": "no" } }).to_string()), [Do::SignedIn(None)]);
}

#[test]
fn a_signed_out_codex_is_not_given_the_task_and_an_own_provider_keeps_its_own_model() {
    let mut s = Session::task(WORDS, Path::new("/w"), "1");
    s.tools_said(&tools_list());
    s.codex_said(&answer(HELLO, &json!({})));
    let mut own = s.clone();
    assert_eq!(s.codex_said(&answer(ACCOUNT, &json!({ "account": null, "requiresOpenaiAuth": true }))), [Do::Over(Err((Outcome::NotSignedIn, None)))]);
    let start = json_of(&own.codex_said(&answer(ACCOUNT, &json!({ "account": null, "requiresOpenaiAuth": false })))[0]);
    assert_eq!((&start["method"], &start["params"]["model"]), (&json!("thread/start"), &Value::Null));
    assert!(start["params"]["config"].get("model_reasoning_effort").is_none());
}

#[test]
fn the_model_is_the_newest_everyday_one_else_the_default() {
    assert_eq!(model(&models()), Some(("gpt-6.2-sol".into(), Some("low".into()))), "a hidden one is not taken");
    let only = json!({ "data": [{ "model": "a", "isDefault": false }, { "model": "b", "isDefault": true, "defaultReasoningEffort": "medium" }] });
    assert_eq!(model(&only), Some(("b".into(), Some("medium".into()))));
    assert_eq!(model(&json!({ "data": [] })), None);
}

#[test]
fn each_failure_of_codex_is_told_apart() {
    let http = |kind: &str, status: &Value| json!({ kind: { "httpStatusCode": status } });
    for (info, message, want) in [
        (json!("unauthorized"), "x", Outcome::NotSignedIn),
        (http("responseStreamConnectionFailed", &json!(401)), "x", Outcome::NotSignedIn),
        (json!("other"), "unexpected status 401 Unauthorized", Outcome::NotSignedIn),
        (json!("usageLimitExceeded"), "You've hit your usage limit. Try again at 3pm.", Outcome::PlanLimit),
        (json!("rateLimitExceeded"), "x", Outcome::Busy),
        (http("responseTooManyFailedAttempts", &json!(429)), "x", Outcome::Busy),
        (json!("serverOverloaded"), "x", Outcome::Busy),
        (json!({ "activeTurnNotSteerable": { "turnKind": "review" } }), "x", Outcome::Failed),
        (json!({ "somethingNew": {} }), "x", Outcome::Failed),
        (json!("cyberPolicy"), "x", Outcome::Failed),
        (json!("usageLimitExceeded"), "Your workspace is out of credits.", Outcome::NoCredit),
        (json!("apiKeySpendLimitExceeded"), "x", Outcome::NoCredit),
        (json!("other"), "You exceeded your current quota", Outcome::NoCredit),
        (json!("badRequest"), "The model requires a newer version of Codex.", Outcome::Outdated),
        (http("httpConnectionFailed", &Value::Null), "x", Outcome::Offline),
        (Value::Null, "error sending request for url (https://…)", Outcome::Offline),
        (http("responseStreamDisconnected", &json!(503)), "x", Outcome::Busy),
        (http("responseStreamDisconnected", &json!(500)), "x", Outcome::Failed),
        (json!("modelNotFound"), "x", Outcome::Failed),
    ] {
        let error = json!({ "message": message, "codexErrorInfo": info });
        for line in [note("error", &json!({ "error": error, "willRetry": false })), note("turn/completed", &json!({ "turn": { "status": "failed", "error": error } }))] {
            assert_eq!(working().codex_said(&line), [Do::Over(Err((want, Some(message.into()))))], "{info} {message}");
        }
    }
}

#[test]
fn a_try_it_makes_again_ends_nothing_and_says_why_if_codex_then_goes() {
    let mut s = working();
    assert_eq!(s.ended_early("panicked").0, Outcome::Crashed);
    let retry = json!({ "error": { "message": "Reconnecting... 1/5", "codexErrorInfo": { "responseStreamConnectionFailed": { "httpStatusCode": null } } }, "willRetry": true });
    assert_eq!(s.codex_said(&note("error", &retry)), []);
    assert_eq!(s.ended_early("").0, Outcome::Offline);
    s.codex_said(&note("item/completed", &json!({ "item": { "type": "agentMessage", "text": "Back." } })));
    assert_eq!(s.ended_early("").0, Outcome::Crashed, "it had answered since");
    // One that never stops trying is not waited for: three in a row that reach no server.
    for round in [2, 2, 3] {
        for n in 1..=round {
            let out = s.codex_said(&note("error", &retry));
            assert_eq!(!out.is_empty(), n == 3, "{n}");
            if n == 3 {
                assert!(matches!(&out[..], [Do::Over(Err((Outcome::Offline, _)))]), "{out:?}");
            }
        }
        s.codex_said(&note("item/started", &json!({ "item": { "type": "reasoning" } })));
    }
    let s = working();
    assert_eq!(s.ended_early("error: unrecognized subcommand 'app-server'").0, Outcome::Outdated);
}

#[test]
fn codex_gets_its_ways_to_sign_in_and_nothing_else_of_the_environment() {
    let env = env(Path::new("/Users/p/.local/bin/codex"), Path::new("/tmp/r"), |k| (k != "OPENAI_PROJECT").then(|| if k == "OPENAI_ORGANIZATION" { String::new() } else { format!("v-{k}") }));
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let names: std::collections::BTreeSet<_> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names.len(), env.len(), "each once");
    for k in ["CODEX_HOME", "CODEX_API_KEY", "OPENAI_API_KEY", "HTTPS_PROXY", "HOME"] {
        assert_eq!(get(k), Some(&*format!("v-{k}")));
    }
    assert_eq!((get("OPENAI_ORGANIZATION"), get("OPENAI_PROJECT")), (None, None), "neither empty nor unset");
    for k in ["LOINTAIN_RUN_TOKEN", "SSH_AUTH_SOCK", "GITHUB_TOKEN", "ANTHROPIC_API_KEY"] {
        assert_eq!(get(k), None, "{k}");
    }
    assert_eq!(get("CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED"), Some("1"));
    assert!(get("PATH").unwrap().starts_with("/Users/p/.local/bin:"), "an npm install finds the Node beside it");
    let args = args();
    assert_eq!(args[0], "app-server");
    for off in ["plugins", "apps"] {
        assert!(args.windows(2).any(|w| w == ["--disable", off]), "{off}");
    }
}

// ---- A connected ChatGPT account ----------------------------------------------------------------

/// No key, address or folder of the person's own reaches a Codex that runs on the plan, and the
/// token is in neither its arguments nor its environment.
#[test]
fn on_the_plan_codex_has_nothing_else_to_pay_with() {
    let var = |k: &str| Some(format!("own-{k}"));
    let env = plan_env(Path::new("/opt/codex"), Path::new("/run/tmp"), Path::new("/run/codex"), var);
    let has = |k: &str| env.iter().filter(|(x, _)| x == k).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    assert_eq!(has("CODEX_HOME"), ["/run/codex"]);
    for key in INHERITED.iter().filter(|k| !is_network(k) && **k != "CODEX_HOME") {
        assert!(has(key).is_empty(), "{key}");
    }
    for key in ["HTTPS_PROXY", "no_proxy", "SSL_CERT_FILE", "HOME"] {
        assert_eq!(has(key).len(), 1, "{key}");
    }
    let args = plan_args(Path::new("/run/plan token"), "https://api.openai.com/v1").join(" ");
    assert!(args.starts_with("app-server ") && args.contains(r#"command="/bin/cat",args=["/run/plan token"]"#), "{args}");
    assert!(args.contains(r#"base_url="https://api.openai.com/v1""#) && args.contains("requires_openai_auth=false"));
}

#[test]
fn on_the_plan_the_account_s_model_is_asked_for_and_its_limit_is_a_limit() {
    let many = json!({ "message": "exceeded retry limit, last status: 429 Too Many Requests", "codexErrorInfo": { "responseTooManyFailedAttempts": { "httpStatusCode": 429 } } });
    let own = Session::task("t", Path::new("/w"), "1");
    assert_eq!(own.why(&many).0, Outcome::Busy);
    let plan = own.on_plan(Some(("gpt-9-sol".into(), Some("low".into()))));
    assert_eq!(plan.why(&many).0, Outcome::PlanLimit);
    assert_eq!(plan.why(&json!({ "message": "Usage limit reached for this app" })).0, Outcome::PlanLimit);
    assert_eq!(plan.why(&json!({ "message": "x", "codexErrorInfo": "serverOverloaded" })).0, Outcome::Busy);
    // Its provider needs no sign-in of Codex's, so Codex's own list is not asked for.
    let mut s = plan;
    s.stage = Stage::Account;
    s.tools = Some(vec![json!({ "name": "tabs" })]);
    let out = s.answered(ACCOUNT, &json!({ "result": { "account": null, "requiresOpenaiAuth": false } }));
    let [Do::TellCodex(line)] = &out[..] else { panic!("{out:?}") };
    let start: Value = serde_json::from_str(line).unwrap();
    assert_eq!((&start["method"], &start["params"]["model"], &start["params"]["config"]["model_reasoning_effort"]), (&json!("thread/start"), &json!("gpt-9-sol"), &json!("low")));
}
