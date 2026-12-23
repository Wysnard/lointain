//! The running Lointain, over its socket: what the person's side of a run does (start it, read its
//! row, end it) and nothing the agent's tools do.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lointain_core::cli::{FolderCmd, FolderInfo, IpcRequest, IpcResponse, StatusInfo, TabInfo};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Lointain {
    pub socket: PathBuf,
}

impl Lointain {
    /// The Lointain whose profile is `home`, found the way every CLI command finds it.
    pub fn find(bin: &Path, home: &Path) -> Result<Lointain, String> {
        let out = crate::procs::output(std::process::Command::new(bin).args(["--json", "status"]).env("LOINTAIN_HOME", home)).map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
        let status: StatusInfo = serde_json::from_slice(&out.stdout).map_err(|_| format!("no status from {}", bin.display()))?;
        if !status.running {
            return Err(format!("Lointain is not running (profile {})", home.display()));
        }
        Ok(Lointain { socket: status.socket.into() })
    }

    #[cfg(test)]
    pub fn at(socket: std::path::PathBuf) -> Lointain {
        Lointain { socket }
    }

    pub fn send(&self, req: &IpcRequest) -> Result<IpcResponse, String> {
        let gone = |e: std::io::Error| format!("Lointain is gone: {e}");
        let mut stream = UnixStream::connect(&self.socket).map_err(gone)?;
        stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(gone)?;
        stream.set_write_timeout(Some(Duration::from_secs(5))).map_err(gone)?;
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        stream.write_all(line.as_bytes()).map_err(gone)?;
        let mut answer = String::new();
        BufReader::new(&stream).read_line(&mut answer).map_err(gone)?;
        serde_json::from_str(answer.trim()).map_err(|_| "Lointain closed the connection without an answer".into())
    }

    fn data(&self, req: IpcRequest) -> Result<Value, String> {
        let resp = self.send(&req)?;
        if resp.ok { Ok(resp.data.unwrap_or(Value::Null)) } else { Err(resp.error.unwrap_or_default()) }
    }

    /// Starts a run: its folder's id and the token that reaches it.
    pub fn new_run(&self, name: &str, agent: &str) -> Result<(u64, String), String> {
        let data = self.data(IpcRequest::Folder { cmd: FolderCmd::New { name: name.into(), agent: Some(agent.into()), space: None, kept: false } })?;
        match (data["id"].as_u64(), data["token"].as_str()) {
            (Some(id), Some(token)) => Ok((id, token.to_string())),
            _ => Err("Lointain started no run".into()),
        }
    }

    /// The folder with id `id`, or none when the person let it go.
    pub fn folder(&self, id: u64) -> Result<Option<FolderInfo>, String> {
        let data = self.data(IpcRequest::Folder { cmd: FolderCmd::List { space: None } })?;
        let list: Vec<FolderInfo> = serde_json::from_value(data).map_err(|e| e.to_string())?;
        Ok(list.into_iter().find(|f| f.id == id))
    }

    /// Ends the run `token` holds with one sentence on its row. An error when it is over already.
    pub fn end_run(&self, token: &str, sentence: &str, stopped: bool) -> Result<(), String> {
        let result = sentence.to_string();
        let cmd = if stopped { FolderCmd::StopWith { result } } else { FolderCmd::DoneWith { result } };
        self.data(IpcRequest::AsAgent { token: token.into(), req: Box::new(IpcRequest::Folder { cmd }) }).map(|_| ())
    }

    /// Quits the app, as its menu does.
    pub fn quit(&self) {
        let _ = self.send(&IpcRequest::Action { id: "app.quit".into() });
    }

    /// Every tab the person has, in every space.
    pub fn tabs(&self) -> Result<Vec<TabInfo>, String> {
        serde_json::from_value(self.data(IpcRequest::Tabs { space: None, all: true })?).map_err(|e| e.to_string())
    }

    /// Opens `url` as the person would, and returns the tab's id.
    pub fn open(&self, url: &str) -> Result<u64, String> {
        self.data(IpcRequest::Open { url: url.into(), space: None, private: false, background: true })?["id"].as_u64().ok_or_else(|| "no tab opened".into())
    }
}
