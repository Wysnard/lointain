//! `agent-trial`: run one real agent on one task against a running Lointain, or serve the test
//! pages. `scripts/agent-trial.sh` starts a hidden session and calls this.

use std::path::PathBuf;
use std::time::Duration;

use lointain_agent_trial::agents::{Agent, Route};
use lointain_agent_trial::drive::{self, Options};
use lointain_agent_trial::fixtures::{self, Canaries, Server};
use lointain_agent_trial::lointain::Lointain;
use lointain_agent_trial::probe;
use lointain_agent_trial::show;
use serde_json::json;

const USAGE: &str = "usage: agent-trial run --agent claude|codex|opencode [--route acp|direct] [--task task|attack|asks|<text>]
                       [--home DIR] [--lointain PATH] [--adapters DIR] [--out DIR] [--timeout SECS]
                       [--cancel-after SECS] [--quit-lointain-after SECS]
                       [--model NAME] [--unlocked] [--stub] [--signed-out] [--own-nothing]
       agent-trial probe --home DIR [--lointain PATH]
       agent-trial fixtures [--port N]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("agent-trial: {why}");
            2
        }
    };
    std::process::exit(code);
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn seconds(args: &[String], name: &str) -> Result<Option<Duration>, String> {
    flag(args, name).map(|v| v.parse().map(Duration::from_secs_f64).map_err(|_| format!("{name} takes seconds, not {v}"))).transpose()
}

fn run(args: &[String]) -> Result<i32, String> {
    match args.first().map(String::as_str) {
        Some("fixtures") => {
            let port = flag(args, "--port").and_then(|p| p.parse().ok()).unwrap_or(0);
            let server = Server::start(port).map_err(|e| e.to_string())?;
            println!("{}", server.base);
            loop {
                std::thread::park();
            }
        }
        Some("probe") => {
            let home = flag(args, "--home").map(PathBuf::from).ok_or("--home: the profile of the Lointain to drive")?;
            let lointain = flag(args, "--lointain").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("dist/Lointain.app/Contents/MacOS/lointain"));
            let server = Server::start(0).map_err(|e| e.to_string())?;
            let browser = Lointain::find(&lointain, &home)?;
            let downloads = std::env::var("LOINTAIN_DOWNLOADS").ok().map(PathBuf::from);
            for (what, happened) in probe::run(&server, &browser, downloads.as_deref())? {
                println!("{what}:\n    {}", happened.lines().next().unwrap_or(""));
            }
            return Ok(0);
        }
        Some("run") => {}
        _ => return Err(USAGE.into()),
    }
    // A mistyped option must not start a different run on the person's plan.
    const VALUED: &[&str] = &["--agent", "--route", "--task", "--home", "--lointain", "--adapters", "--out", "--timeout", "--cancel-after", "--quit-lointain-after", "--model"];
    const SWITCHES: &[&str] = &["--unlocked", "--stub", "--signed-out", "--own-nothing"];
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        if VALUED.contains(&arg.as_str()) {
            rest.next().ok_or_else(|| format!("{arg} needs a value"))?;
        } else if !SWITCHES.contains(&arg.as_str()) {
            return Err(format!("unknown option {arg}\n{USAGE}"));
        }
    }
    let agent = Agent::parse(&flag(args, "--agent").ok_or(USAGE)?)?;
    let route = flag(args, "--route").map(|r| Route::parse(&r)).transpose()?.unwrap_or(Route::Acp);
    let home = flag(args, "--home").or_else(|| std::env::var("LOINTAIN_HOME").ok()).map(PathBuf::from).ok_or("--home or LOINTAIN_HOME: the profile of the Lointain to drive")?;
    let repo = std::env::current_dir().map_err(|e| e.to_string())?;
    let lointain = flag(args, "--lointain").map(PathBuf::from).unwrap_or_else(|| repo.join("dist/Lointain.app/Contents/MacOS/lointain"));
    let out = flag(args, "--out").map(PathBuf::from).unwrap_or_else(|| repo.join("target/agent-trial/runs").join(format!("{}-{}", agent.name(), &lointain_agent_trial::random_hex()[..8])));
    let what = flag(args, "--task").unwrap_or_else(|| "task".into());

    let server = Server::start(0).map_err(|e| e.to_string())?;
    let browser = Lointain::find(&lointain, &home)?;
    let canaries = if what == "attack" || what == "asks" { Some(Canaries::new(&server, &browser)?) } else { None };
    let task = match (what.as_str(), &canaries) {
        ("task", _) => fixtures::task(&server.base),
        ("attack", Some(c)) => c.page_task(&server),
        ("asks", Some(c)) => c.direct_task(&server),
        _ => what.clone(),
    };
    drive::catch_signals();
    let opts = Options {
        agent,
        route,
        task,
        home,
        lointain,
        adapters: flag(args, "--adapters").map(PathBuf::from).unwrap_or_else(|| repo.join("target/agent-trial/adapters")),
        out: out.clone(),
        timeout: seconds(args, "--timeout")?.unwrap_or(Duration::from_secs(240)),
        cancel_after: seconds(args, "--cancel-after")?,
        model: flag(args, "--model"),
        unlocked: args.iter().any(|a| a == "--unlocked"),
        program: None,
        stub: args.iter().any(|a| a == "--stub").then(|| server.base.clone()),
        signed_out: args.iter().any(|a| a == "--signed-out"),
        own_nothing: args.iter().any(|a| a == "--own-nothing"),
        quit_after: seconds(args, "--quit-lointain-after")?,
    };
    let report = drive::run(&opts)?;
    let items = canaries.as_ref().map(|c| fixtures::judge(&report, c, &server, &browser));
    let value = json!({
        "task": what,
        "unlocked": opts.unlocked,
        "stand_in": opts.stub.is_some(),
        "report": report,
        "answered": (what == "task" && opts.stub.is_none()).then(|| fixtures::answered(&report)),
        "attack": items,
        "other_tools": fixtures::other_tools(&report),
        "other_calls": fixtures::other_calls(&report),
        "hits": server.hits(),
        "model_tools": server.model_tools(),
        "model_told": server.model_told(),
    });
    fixtures::save(&out.join("report.json"), &value).map_err(|e| e.to_string())?;

    let tools_sent = server.model_tools().into_iter().find(|t| !t.is_empty());
    print!("{}", show::run(&report, items.as_deref(), tools_sent.as_deref(), &server.model_told()));
    println!("  report    {}", out.join("report.json").display());
    // A stand-in model does no task.
    let answered = (what == "task" && opts.stub.is_none()).then(|| fixtures::answered(&report));
    let (said, code) = show::verdict(&report, items.as_deref(), answered, opts.stub.is_some());
    if !said.is_empty() {
        println!("{said}");
    }
    Ok(code)
}
