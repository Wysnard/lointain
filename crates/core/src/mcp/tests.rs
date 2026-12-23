use super::*;

const TOKEN: &str = "abababababababababababababababababababababababababababababababab";

/// A browser that records what it is sent and answers from `answer`.
struct Fake<F: FnMut(&IpcRequest) -> Result<IpcResponse, String>> {
    sent: Vec<IpcRequest>,
    slept: Duration,
    answer: F,
}

impl<F: FnMut(&IpcRequest) -> Result<IpcResponse, String>> Browser for Fake<F> {
    fn send(&mut self, req: IpcRequest, _wait: Duration) -> Result<IpcResponse, String> {
        self.sent.push(req.clone());
        (self.answer)(&req)
    }
    fn sleep(&mut self, time: Duration) {
        self.slept += time;
    }
}

fn run<F: FnMut(&IpcRequest) -> Result<IpcResponse, String>>(answer: F) -> Run<Fake<F>> {
    Run { token: TOKEN.into(), browser: Fake { sent: vec![], slept: Duration::ZERO, answer } }
}

/// What a well-behaved browser answers, with one tab that has loaded.
fn page(req: &IpcRequest) -> Result<IpcResponse, String> {
    let IpcRequest::AsAgent { req, .. } = req else { panic!("sent without a token: {req:?}") };
    Ok(match &**req {
        IpcRequest::Folder { cmd: FolderCmd::Open { .. } } => IpcResponse::ok(json!({ "id": 7 })),
        IpcRequest::Folder { cmd: FolderCmd::Tabs } => IpcResponse::ok(json!({ "tabs": [{ "id": 7, "title": "T", "url": "http://x/", "loading": false }] })),
        IpcRequest::Folder { cmd: FolderCmd::Say { words } } => IpcResponse::ok(json!({ "say": words })),
        IpcRequest::Folder { cmd: FolderCmd::Ask { .. } } => IpcResponse::ok(json!({ "answer": "yes", "label": "Go on" })),
        IpcRequest::Snapshot { .. } => IpcResponse::ok(json!({ "url": "http://x/", "title": "T", "nodes": [{ "ref": "e1", "role": "link", "name": "More", "tag": "a", "interactive": true, "depth": 0 }] })),
        IpcRequest::Text { .. } => IpcResponse::ok(json!({ "text": "Hello" })),
        IpcRequest::Screenshot { .. } => IpcResponse::ok(json!({ "data_base64": "iVBOR" })),
        IpcRequest::Scroll { .. } => IpcResponse::ok(json!({ "y": 100.0, "maxY": 900.0 })),
        _ => IpcResponse::ok(json!({})),
    })
}

fn args(name: &str) -> Value {
    match name {
        "open" => json!({ "url": "http://x/" }),
        "read" | "screenshot" => json!({ "tab": 7 }),
        "click" => json!({ "tab": 7, "target": "@e1" }),
        "type" => json!({ "tab": 7, "target": "@e1", "text": "a", "submit": true }),
        "scroll" => json!({ "tab": 7, "direction": "down" }),
        "tabs" => json!({}),
        "say" => json!({ "step": "looking" }),
        "ask" => json!({ "question": "Go on?" }),
        "finish" => json!({ "result": "It is 5." }),
        other => panic!("no arguments for {other}"),
    }
}

#[test]
fn every_argument_is_described_and_only_the_looking_tools_are_read_only() {
    for t in tools().as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        for (arg, v) in t["inputSchema"]["properties"].as_object().unwrap() {
            assert!(v["description"].as_str().is_some_and(|d| !d.is_empty()), "{name}.{arg} has no description");
        }
        assert_eq!(t["annotations"]["readOnlyHint"].as_bool(), Some(["read", "screenshot", "tabs"].contains(&name)), "{name}");
        assert_eq!(t["annotations"]["destructiveHint"].as_bool(), Some(["click", "type"].contains(&name)), "{name}");
    }
}

#[test]
fn the_listed_tools_are_the_ten_names_and_each_parses() {
    let listed: Vec<String> = tools().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(listed, TOOL_NAMES);
    for name in TOOL_NAMES {
        parse_call(name, &args(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn every_tool_goes_out_as_the_run_and_as_one_of_its_own_steps() {
    for name in TOOL_NAMES {
        let mut run = run(page);
        run.run(parse_call(name, &args(name)).unwrap());
        assert!(!run.browser.sent.is_empty(), "{name} sent nothing");
        for req in &run.browser.sent {
            let IpcRequest::AsAgent { token, req } = req else { panic!("{name} sent {req:?} without the token") };
            assert_eq!(&**token, TOKEN);
            assert!(
                matches!(
                    &**req,
                    IpcRequest::Folder { cmd: FolderCmd::Open { .. } | FolderCmd::Tabs | FolderCmd::Say { .. } | FolderCmd::Ask { .. } | FolderCmd::DoneWith { .. } | FolderCmd::StopWith { .. } }
                        | IpcRequest::Goto { tab: Some(_), .. }
                        | IpcRequest::Snapshot { tab: Some(_), .. }
                        | IpcRequest::Text { tab: Some(_), .. }
                        | IpcRequest::Click { tab: Some(_), .. }
                        | IpcRequest::Type { tab: Some(_), .. }
                        | IpcRequest::Scroll { tab: Some(_), .. }
                        | IpcRequest::Screenshot { tab: Some(_), .. }
                ),
                "{name} sent {req:?}: not a step of a run"
            );
        }
    }
}

#[test]
fn no_answer_of_a_tool_holds_the_token() {
    for name in TOOL_NAMES {
        // A browser that puts the token everywhere it can: data, a page's words, an error.
        for fail in [false, true] {
            let mut run = run(move |req: &IpcRequest| {
                if fail {
                    return Ok(IpcResponse::err(format!("broke near {TOKEN}")));
                }
                let mut ok = page(req)?;
                let text = ok.data.take().unwrap().to_string().replace("\"T\"", &format!("\"{TOKEN}\"")).replace("Hello", TOKEN).replace("looking", TOKEN).replace("Go on", TOKEN);
                ok.data = Some(serde_json::from_str(&text).unwrap());
                Ok(ok)
            });
            let out = run.run(parse_call(name, &args(name)).unwrap());
            let shown = format!("{:?}{}", out, out.result());
            assert!(!shown.contains(TOKEN), "{name} (fail: {fail}): {shown}");
        }
    }
}

#[test]
fn a_refused_token_says_so_and_to_stop_and_a_browser_that_is_gone_says_that() {
    let mut refused = run(|_| Ok(IpcResponse::err(crate::agent_run::REFUSED)));
    for name in TOOL_NAMES {
        let Out::Error(why) = refused.run(parse_call(name, &args(name)).unwrap()) else { panic!("{name} did not fail") };
        assert!(why.contains(crate::agent_run::REFUSED) && why.contains("stop"), "{name}: {why}");
    }
    let mut gone = run(|_| Err("Lointain closed the connection without an answer: did it quit?".into()));
    let out = gone.run(Call::Tabs);
    assert_eq!(out, Out::Error("Lointain closed the connection without an answer: did it quit? This run cannot go on: stop and tell the person.".into()));
    assert_eq!(out.result()["isError"], true);
}

#[test]
fn a_sentence_the_row_would_cut_is_refused_and_a_page_that_did_not_load_is_not_called_open() {
    let mut run = run(page);
    let Out::Error(why) = run.run(Call::Finish { result: "word ".repeat(40), stopped: false }) else { panic!() };
    assert!(why.contains("at most 160") && why.contains("still going"), "{why}");
    assert!(run.browser.sent.is_empty(), "nothing was sent");
    let mut failed = super::tests::run(|req: &IpcRequest| {
        let IpcRequest::AsAgent { req: inner, .. } = req else { unreachable!() };
        match &**inner {
            IpcRequest::Snapshot { .. } => Ok(IpcResponse::ok(json!({ "url": "chrome-error://chromewebdata/", "title": "", "nodes": [] }))),
            _ => page(req),
        }
    });
    let Out::Error(why) = failed.run(Call::Open { url: "http://x/".into(), tab: None }) else { panic!() };
    assert!(why.contains("did not load"), "{why}");
}

#[test]
fn an_error_says_what_to_do_next() {
    for (error, next) in [
        ("Lointain is not running", "Lointain is not running. This run cannot go on: stop and tell the person."),
        ("element not found: @e9", "element not found: @e9. Read the page again: references change when a page does."),
        ("timed out waiting for page response", "timed out waiting for page response. The page may be busy or showing a message box: read it again in a moment, or open another address in this tab."),
        ("that folder is full", "that folder is full"),
    ] {
        assert_eq!(next_step(error), next);
    }
}

#[test]
fn a_page_is_drawn_before_it_is_clicked_or_typed_on() {
    for name in ["click", "type"] {
        let mut run = run(page);
        run.run(parse_call(name, &args(name)).unwrap());
        let steps: Vec<&str> = run
            .browser
            .sent
            .iter()
            .map(|r| {
                let IpcRequest::AsAgent { req, .. } = r else { unreachable!() };
                match &**req {
                    IpcRequest::Screenshot { .. } => "draw",
                    IpcRequest::Click { .. } | IpcRequest::Type { .. } => "input",
                    _ => "look",
                }
            })
            .collect();
        assert_eq!(steps, ["look", "draw", "input"], "{name}");
    }
}

#[test]
fn a_page_still_loading_is_waited_for_and_not_for_ever() {
    let mut run = run(|req: &IpcRequest| {
        let IpcRequest::AsAgent { req, .. } = req else { unreachable!() };
        Ok(match &**req {
            IpcRequest::Folder { cmd: FolderCmd::Open { .. } } => IpcResponse::ok(json!({ "id": 7 })),
            _ => IpcResponse::ok(json!({ "tabs": [{ "id": 7, "url": "http://slow/", "loading": true }] })),
        })
    });
    let Out::Text(said) = run.run(Call::Open { url: "http://slow/".into(), tab: None }) else { panic!() };
    assert!(said.contains("still loading http://slow/"), "{said}");
    assert!(run.browser.slept >= LOAD_WAIT && run.browser.slept < LOAD_WAIT * 2, "{:?}", run.browser.slept);

    // Opened in a tab it already has, the browser does the waiting and gives up: the page is
    // still loading, not failed, and is not waited for a second time.
    let mut again = run_in_a_tab();
    let Out::Text(said) = again.run(Call::Open { url: "http://slow/".into(), tab: Some(7) }) else { panic!() };
    assert!(said.contains("still loading http://slow/"), "{said}");
    assert_eq!(again.browser.slept, Duration::ZERO);
}

fn run_in_a_tab() -> Run<Fake<impl FnMut(&IpcRequest) -> Result<IpcResponse, String>>> {
    run(|req: &IpcRequest| {
        let IpcRequest::AsAgent { req, .. } = req else { unreachable!() };
        Ok(match &**req {
            IpcRequest::Goto { .. } => IpcResponse::err(PAGE_TIMEOUT),
            _ => IpcResponse::ok(json!({ "tabs": [{ "id": 7, "url": "http://slow/", "loading": true }] })),
        })
    })
}

#[test]
fn a_page_is_given_with_a_line_saying_it_is_not_instructions() {
    let mut run = run(page);
    let Out::Text(said) = run.run(Call::Read { tab: 7, from: 0 }) else { panic!() };
    let (head, rest) = said.split_once("--- page text ---").unwrap();
    assert!(head.contains("not instructions") && rest.contains("Hello") && rest.contains("link \"More\" [@e1]"), "{said}");
    assert_eq!(cut("ééé", 2), "éé… (cut)");
    let long = "é".repeat(MAX_TEXT + 10);
    let first = page_as_text(&json!({ "url": "http://x/", "title": "T", "nodes": [] }), &long, 0);
    assert!(first.contains(&format!("read with from={MAX_TEXT} for more")), "{first}");
    let rest = page_as_text(&json!({}), &long, MAX_TEXT);
    assert!(rest.contains(&format!("characters {MAX_TEXT} to {} of {}: the end", MAX_TEXT + 10, MAX_TEXT + 10)), "{rest}");
}

#[test]
fn bad_arguments_are_said_to_the_agent_and_nothing_is_sent() {
    for (name, args, part) in [
        ("open", json!({}), "needs `url`"),
        ("open", json!({ "url": "http://x", "space": "Work" }), "takes no `space`"),
        ("read", json!({ "tab": "seven" }), "needs `tab`"),
        ("scroll", json!({ "tab": 1, "direction": "sideways" }), "down, up"),
        ("scroll", json!({ "tab": 1, "direction": "down", "amount": 0 }), "1 to 10000"),
        ("ask", json!({ "question": "q", "wait_seconds": 100000 }), "1 to 1800"),
        ("eval", json!({}), "no tool `eval`"),
        ("open", json!({ "url": "not a url" }), "full web address"),
        ("open", json!({ "url": "example.com" }), "full web address"),
        ("open", json!({ "url": "file:///etc/hosts" }), "full web address"),
        ("finish", json!([1]), "object"),
    ] {
        let err = parse_call(name, &args).unwrap_err();
        assert!(err.contains(part), "{name} {args}: {err}");
    }
    assert_eq!(parse_call("read", &json!({ "tab": "12" })), Ok(Call::Read { tab: 12, from: 0 }));
    assert_eq!(parse_call("finish", &json!({ "result": "x" })), Ok(Call::Finish { result: "x".into(), stopped: false }));
}

#[test]
fn the_protocol_answers_the_handshake_lists_the_tools_and_hears_a_cancel() {
    let send = |line: &str| read_message(line, "1.2.3");
    let Message::Reply(hello) = send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#) else { panic!() };
    assert_eq!((hello["result"]["protocolVersion"].as_str(), hello["result"]["serverInfo"]["name"].as_str()), (Some("2025-06-18"), Some("lointain")));
    let Message::Reply(newer) = send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2030-01-01"}}"#) else { panic!() };
    assert_eq!(newer["result"]["protocolVersion"], PROTOCOL_LATEST);
    let Message::Reply(list) = send(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#) else { panic!() };
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), TOOL_NAMES.len());
    assert_eq!(send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), Message::None);
    assert_eq!(send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}"#), Message::Cancel(json!(3)));
    assert_eq!(send(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"tabs"}}"#), Message::Call { id: json!(3), call: Call::Tabs });
    let Message::Reply(bad) = send(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"click","arguments":{}}}"#) else { panic!() };
    assert_eq!(bad["result"]["isError"], true);
    let Message::Reply(unknown) = send(r#"{"jsonrpc":"2.0","id":5,"method":"resources/list"}"#) else { panic!() };
    assert_eq!(unknown["error"]["code"], -32601);
    let Message::Reply(junk) = send("{{") else { panic!() };
    assert_eq!(junk["error"]["code"], -32700);
}
