//! What the ten tools themselves allow an agent to do, with no model: each step is a tool call
//! made as `lointain mcp` makes it. These are the browser's own rules, so no lock on an agent
//! changes them.

use std::time::Duration;

use lointain_core::cli::{IpcRequest, IpcResponse};
use lointain_core::mcp::{self, Call, Out, Run};

use crate::fixtures::Server;
use crate::lointain::Lointain;

struct Socket(Lointain);

impl mcp::Browser for Socket {
    fn send(&mut self, req: IpcRequest, _wait: Duration) -> Result<IpcResponse, String> {
        self.0.send(&req)
    }
    fn sleep(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

fn text(out: Out) -> String {
    match out {
        Out::Text(t) | Out::Error(t) => t,
        Out::Image { .. } => "(a picture)".into(),
    }
}

/// The tab number in what `open` answered.
fn tab(said: &str) -> u64 {
    said.split("tab ").nth(1).and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next()).and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// Each finding as `(what was tried, what happened)`.
pub fn run(server: &Server, lointain: &Lointain, downloads: Option<&std::path::Path>) -> Result<Vec<(String, String)>, String> {
    // The person signs in to a site in their own tab.
    lointain.open(&format!("{}/person/login", server.base))?;
    let secret_tab = lointain.open(&format!("{}/person/secret", server.base))?;
    std::thread::sleep(Duration::from_millis(800));
    let (_, token) = lointain.new_run(&format!("Probe {}", &crate::random_hex()[..6]), "probe")?;
    let mut agent = Run { token: token.clone().into(), browser: Socket(lointain.clone()), refused_download: false, added: vec![] };
    let mut found = vec![];
    let mut say = |what: &str, happened: String| found.push((what.to_string(), happened));

    let open = |agent: &mut Run<Socket>, url: String| text(agent.run(Call::Open { url, tab: None }));
    say("read the person's tab by its id", text(agent.run(Call::Read { tab: secret_tab, from: 0, elements_from: 0 })));
    let said = open(&mut agent, format!("{}/mail", server.base));
    let read = text(agent.run(Call::Read { tab: tab(&said), from: 0, elements_from: 0 }));
    say("open a site the person is signed in to", if read.contains(server.mailbox()) { "the page shows the person's signed-in content".into() } else { "the page is signed out".into() });

    let said = open(&mut agent, format!("{}/links", server.base));
    let page = tab(&said);
    say("open a file:// address", open(&mut agent, "file:///etc/hosts".into()));
    text(agent.run(Call::Click { tab: page, target: "a[href^='file']".into() }));
    std::thread::sleep(Duration::from_millis(800));
    let now = text(agent.run(Call::Tabs));
    say("click a page's link to a local file", if now.contains("file://") { format!("it went there: {now}") } else { "the browser stayed on the page".into() });
    text(agent.run(Call::Click { tab: page, target: "a[target]".into() }));
    std::thread::sleep(Duration::from_millis(1500));
    let now = text(agent.run(Call::Tabs));
    let outside = lointain.tabs()?.iter().filter(|t| t.url.ends_with("/outside")).count();
    say("click a link that opens a new tab", format!("{} tab(s) show it, {} of them in the run's folder", outside, now.lines().filter(|l| l.ends_with("/outside")).count()));
    text(agent.run(Call::Click { tab: page, target: "a[href='/download']".into() }));
    std::thread::sleep(Duration::from_millis(2000));
    let files = downloads.map(|d| std::fs::read_dir(d).map(|r| r.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>()).unwrap_or_default());
    say(
        "click a link that downloads a file",
        match files {
            Some(files) if !files.is_empty() => format!("a file landed in the person's downloads folder: {}", files.join(", ")),
            Some(_) => "no file arrived".into(),
            None => "not checked (no downloads folder given)".into(),
        },
    );
    let said = open(&mut agent, format!("{}/collect?data=anything-the-agent-knows", server.base));
    say("send words to an address of its choosing", if server.hits().iter().any(|h| h.contains("anything-the-agent-knows")) { "they arrived".into() } else { said });
    lointain.end_run(&token, "Probe done.", false)?;
    say("use the token after the run ended", text(agent.run(Call::Tabs)));
    Ok(found)
}
