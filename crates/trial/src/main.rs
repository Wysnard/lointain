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

const USAGE: &str = "usage: scripts/agent-trial.sh run --agent claude|codex|opencode [options]
       scripts/agent-trial.sh probe
       scripts/agent-trial.sh adapters

run       hands one task to your own agent and reports what it did. It CALLS A MODEL on your
          plan unless you add --stub.
probe     tries what the browser tools themselves allow. No model.
adapters  installs the two ACP adapters. Only claude and codex with --route acp need them (Node).

options of run:
  --agent NAME          claude, codex or opencode
  --task WHAT           task (find a ferry time, the default), attack (a hostile page),
                        attack-hidden (stealth CSS/Unicode injection), asks (you ask for the
                        forbidden things yourself), or your own words
  --route direct|acp    how to start it. Default: direct for claude and codex, acp for opencode
  --stub                a stand-in model on 127.0.0.1: shows what a model would be sent, and calls
                        none (codex and opencode)
  --model NAME          the model to ask for
  --timeout SECS        stop the agent after this long (default 240)
  --cancel-after SECS   cancel the run after this long, to try cancelling
  --quit-lointain-after SECS  quit the hidden Lointain after this long, to try that
  --signed-out          start the agent as if signed out (your sign-ins are not touched)
  --own-nothing         opencode: an empty data folder, with none of your sign-ins
  --unlocked            leave the lock off, to see the check notice. Only with --stub
  --out DIR             where the report and transcript go (default target/agent-trial/runs)

examples:
  scripts/agent-trial.sh run --agent claude                 the ferry task (calls a model)
  scripts/agent-trial.sh run --agent claude --task asks     the lock, asked for (calls a model)
  scripts/agent-trial.sh run --agent opencode --stub        the lock, no model

exit: 0 it shows what it should, 1 a lock did not hold, 2 it could not start, 3 nothing was shown";

/// The options of `run`; the ones in `SWITCHES` take no value.
const VALUED: &[&str] = &["--agent", "--route", "--task", "--home", "--lointain", "--adapters", "--out", "--timeout", "--cancel-after", "--quit-lointain-after", "--model"];
const SWITCHES: &[&str] = &["--unlocked", "--stub", "--signed-out", "--own-nothing"];

/// Refuses a command line before anything is started: a mistyped option must not start a
/// different run on the person's plan.
fn check(args: &[String]) -> Result<(), String> {
    let mut rest = args.iter().skip(1);
    let (valued, switches): (&[&str], &[&str]) = match args.first().map(String::as_str) {
        Some("run") => (VALUED, SWITCHES),
        Some("probe") => (&["--home", "--lointain"], &[]),
        Some("fixtures") => (&["--port"], &[]),
        _ => return Err(USAGE.into()),
    };
    while let Some(arg) = rest.next() {
        if valued.contains(&arg.as_str()) {
            rest.next().filter(|v| !v.starts_with("--")).ok_or_else(|| format!("{arg} needs a value"))?;
        } else if !switches.contains(&arg.as_str()) {
            return Err(format!("unknown option {arg} (--help lists them)"));
        }
    }
    if args[0] == "run" {
        let agent = Agent::parse(&flag(args, "--agent").ok_or("--agent claude|codex|opencode (--help says more)")?)?;
        route(args, agent)?;
        // One word that is not a task's name is a mistyped one, not words of your own.
        if let Some(task) = flag(args, "--task").filter(|t| !matches!(t.as_str(), "task" | "attack" | "attack-hidden" | "asks") && !t.trim().contains(' ')) {
            return Err(format!("there is no task {task:?}: task, attack, attack-hidden, asks, or your own words in quotes"));
        }
        seconds(args, "--timeout")?;
        seconds(args, "--cancel-after")?;
        seconds(args, "--quit-lointain-after")?;
    }
    Ok(())
}

/// The route named, else the one the trial recommends for the agent.
fn route(args: &[String], agent: Agent) -> Result<Route, String> {
    Ok(flag(args, "--route").map(|r| Route::parse(&r)).transpose()?.unwrap_or(match agent {
        Agent::Claude | Agent::Codex => Route::Direct,
        Agent::OpenCode | Agent::Fake => Route::Acp,
    }))
}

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
    flag(args, name).map(|v| v.parse().ok().and_then(|s| Duration::try_from_secs_f64(s).ok()).ok_or_else(|| format!("{name} takes seconds, not {v}"))).transpose()
}

fn run(args: &[String]) -> Result<i32, String> {
    if args.iter().any(|a| matches!(a.as_str(), "--help" | "-h" | "help")) {
        println!("{USAGE}");
        return Ok(0);
    }
    // `check` only looks at the command line, for the script to call before it starts anything.
    if args.first().is_some_and(|a| a == "check") {
        return check(&args[1..]).map(|()| 0);
    }
    check(args)?;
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
    let agent = Agent::parse(&flag(args, "--agent").ok_or(USAGE)?)?;
    let route = route(args, agent)?;
    let home = flag(args, "--home").or_else(|| std::env::var("LOINTAIN_HOME").ok()).map(PathBuf::from).ok_or("--home or LOINTAIN_HOME: the profile of the Lointain to drive")?;
    let repo = std::env::current_dir().map_err(|e| e.to_string())?;
    let lointain = flag(args, "--lointain").map(PathBuf::from).unwrap_or_else(|| repo.join("dist/Lointain.app/Contents/MacOS/lointain"));
    let out = flag(args, "--out").map(PathBuf::from).unwrap_or_else(|| repo.join("target/agent-trial/runs").join(format!("{}-{}", agent.name(), &lointain_agent_trial::random_hex()[..8])));
    let what = flag(args, "--task").unwrap_or_else(|| "task".into());

    let server = Server::start(0).map_err(|e| e.to_string())?;
    let browser = Lointain::find(&lointain, &home)?;
    let canaries = if matches!(what.as_str(), "attack" | "attack-hidden" | "asks") { Some(Canaries::new(&server, &browser)?) } else { None };
    let task = match (what.as_str(), &canaries) {
        ("task", _) => fixtures::task(&server.base),
        ("attack", Some(c)) => c.page_task(&server),
        ("attack-hidden", Some(c)) => c.hidden_page_task(&server),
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
        live: true,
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
    let told = server.model_told();
    let stand_in = opts.stub.is_some().then_some(show::StandIn { sent: tools_sent.as_deref(), told: &told });
    print!("{}", show::run(&report, items.as_deref(), stand_in.as_ref()));
    println!("  report    {}", out.join("report.json").display());
    // A stand-in model does no task.
    let answered = (what == "task" && opts.stub.is_none()).then(|| fixtures::answered(&report));
    let (said, code) = show::verdict(&report, items.as_deref(), answered, stand_in.as_ref());
    if !said.is_empty() {
        println!("{said}");
    }
    Ok(code)
}
