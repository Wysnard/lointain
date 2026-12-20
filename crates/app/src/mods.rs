//! Luau mods: scripts in `mods/*.luau` that add commands to the command bar.
//!
//! Each file runs in its own sandboxed Luau VM (no file, OS or network access; a memory cap and
//! a time limit per call). The `lointain` table is the whole API:
//!
//! ```lua
//! lointain.command({ id = "x", title = "Shown in the bar", keywords = "words to match" }, function()
//!   lointain.open("https://example.com")   -- new tab
//!   lointain.search("words")               -- search in a new tab
//!   lointain.run("appearance.open")        -- any built-in command id
//!   lointain.notify("Done")                -- a short notice
//!   local tabs = lointain.tabs()           -- { {title=, url=, active=}, ... } in this space
//!   local space = lointain.space()         -- the current space's name
//! end)
//! ```

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use lointain_core::commands::ModCommand;
use mlua::{Function, Lua, LuaOptions, StdLib, Table, Value, VmState};

/// Bundled examples, written to `mods/` on first run.
pub const EXAMPLES: [(&str, &str); 1] = [("examples.luau", include_str!("../../../defaults/mods/examples.luau"))];

const MEMORY: usize = 16 * 1024 * 1024;
const TIME: Duration = Duration::from_millis(250);
/// Maximum browser effects a single mod invocation may queue, preventing tab-bomb DoS.
pub const MAX_EFFECTS: usize = 32;

/// What a mod asked the browser to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Open(String),
    Search(String),
    Run(String),
    Notify(String),
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub tabs: Vec<(String, String, bool)>,
    pub space: String,
}

struct Mod {
    file: String,
    lua: Lua,
    commands: Vec<(ModCommand, Function)>,
    effects: Rc<RefCell<Vec<Effect>>>,
    snapshot: Rc<RefCell<Snapshot>>,
}

#[derive(Default)]
pub struct Mods {
    mods: Vec<Mod>,
    pub problems: Vec<String>,
}

impl Mods {
    /// Loads every `*.luau` in `dir`. A mod that fails to load is skipped and reported.
    pub fn load(dir: &Path) -> Mods {
        let mut out = Mods::default();
        let Ok(rd) = std::fs::read_dir(dir) else { return out };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "luau")).collect();
        files.sort();
        for path in files {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let src = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(e) => {
                    out.problems.push(format!("mods/{name}: {e}"));
                    continue;
                }
            };
            match load_one(&name, &src) {
                Ok(m) => out.mods.push(m),
                Err(e) => out.problems.push(format!("mods/{name}: {e}")),
            }
        }
        out
    }

    pub fn commands(&self) -> Vec<ModCommand> {
        self.mods.iter().flat_map(|m| m.commands.iter().map(|(c, _)| c.clone())).collect()
    }

    /// Runs the command `id`; returns what it asked for, or an error to show.
    pub fn run(&self, id: &str, snapshot: Snapshot) -> Result<Vec<Effect>, String> {
        for m in &self.mods {
            if let Some((_, f)) = m.commands.iter().find(|(c, _)| c.id == id) {
                *m.snapshot.borrow_mut() = snapshot;
                m.effects.borrow_mut().clear();
                let deadline = Instant::now() + TIME;
                m.lua.set_interrupt(move |_| if Instant::now() > deadline { Err(mlua::Error::runtime("took longer than 250 ms")) } else { Ok(VmState::Continue) });
                let r = f.call::<()>(());
                m.lua.remove_interrupt();
                return match r {
                    Ok(()) => Ok(std::mem::take(&mut *m.effects.borrow_mut())),
                    Err(e) => Err(format!("mods/{}: {}", m.file, first_line(&e.to_string()))),
                };
            }
        }
        Err(format!("no mod command \"{id}\""))
    }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").to_string()
}

fn load_one(name: &str, src: &str) -> Result<Mod, String> {
    let lua = Lua::new_with(StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8, LuaOptions::default()).map_err(|e| e.to_string())?;
    lua.set_memory_limit(MEMORY).map_err(|e| e.to_string())?;
    let effects: Rc<RefCell<Vec<Effect>>> = Rc::default();
    let snapshot: Rc<RefCell<Snapshot>> = Rc::default();
    let pending: Rc<RefCell<Vec<(ModCommand, Function)>>> = Rc::default();
    let api = lua.create_table().map_err(|e| e.to_string())?;

    let reg = pending.clone();
    let file = name.to_string();
    api.set(
        "command",
        lua.create_function(move |_, (spec, f): (Table, Function)| {
            let id: String = spec.get("id")?;
            let title: String = spec.get("title")?;
            let keywords: String = spec.get::<Option<String>>("keywords")?.unwrap_or_default();
            if id.is_empty() || title.is_empty() {
                return Err(mlua::Error::runtime("a command needs an id and a title"));
            }
            let id = format!("{}:{}", file.trim_end_matches(".luau"), id);
            reg.borrow_mut().push((ModCommand { id, title, keywords }, f));
            Ok(())
        })
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    for (key, make) in [
        ("open", Effect::Open as fn(String) -> Effect),
        ("search", Effect::Search as fn(String) -> Effect),
        ("run", Effect::Run as fn(String) -> Effect),
        ("notify", Effect::Notify as fn(String) -> Effect),
    ] {
        let fx = effects.clone();
        api.set(
            key,
            lua.create_function(move |_, s: String| {
                let mut list = fx.borrow_mut();
                if list.len() >= MAX_EFFECTS {
                    return Err(mlua::Error::runtime(format!("a mod may queue at most {MAX_EFFECTS} actions per run")));
                }
                list.push(make(s));
                Ok(())
            })
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    let snap = snapshot.clone();
    api.set(
        "tabs",
        lua.create_function(move |lua, ()| {
            let t = lua.create_table()?;
            for (i, (title, url, active)) in snap.borrow().tabs.iter().enumerate() {
                let row = lua.create_table()?;
                row.set("title", title.as_str())?;
                row.set("url", url.as_str())?;
                row.set("active", *active)?;
                t.set(i + 1, row)?;
            }
            Ok(t)
        })
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let snap = snapshot.clone();
    api.set("space", lua.create_function(move |_, ()| Ok(snap.borrow().space.clone())).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    api.set("version", "0.1").map_err(|e| e.to_string())?;
    lua.globals().set("lointain", api).map_err(|e| e.to_string())?;
    lua.sandbox(true).map_err(|e| e.to_string())?;

    let deadline = Instant::now() + TIME;
    lua.set_interrupt(move |_| if Instant::now() > deadline { Err(mlua::Error::runtime("loading took longer than 250 ms")) } else { Ok(VmState::Continue) });
    lua.load(src).set_name(name).exec().map_err(|e| first_line(&e.to_string()))?;
    lua.remove_interrupt();
    let commands = std::mem::take(&mut *pending.borrow_mut());
    let _ = Value::Nil;
    Ok(Mod { file: name.into(), lua, commands, effects, snapshot })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_registers_and_runs_a_command() {
        let m = load_one("t.luau", r#"lointain.command({id="hi", title="Say hi"}, function() lointain.notify("hi " .. lointain.space()); lointain.open("https://example.com") end)"#).unwrap();
        let mods = Mods { mods: vec![m], problems: vec![] };
        assert_eq!(mods.commands()[0].id, "t:hi");
        let fx = mods.run("t:hi", Snapshot { tabs: vec![], space: "Work".into() }).unwrap();
        assert_eq!(fx, vec![Effect::Notify("hi Work".into()), Effect::Open("https://example.com".into())]);
    }

    #[test]
    fn the_sandbox_has_no_os_or_io() {
        let m = load_one("t.luau", r#"lointain.command({id="x", title="X"}, function() os.execute("echo") end)"#).unwrap();
        let mods = Mods { mods: vec![m], problems: vec![] };
        assert!(mods.run("t:x", Snapshot::default()).is_err());
        assert!(load_one("t.luau", "io.open('/etc/passwd')").is_err());
    }

    #[test]
    fn runaway_scripts_stop() {
        let m = load_one("t.luau", r#"lointain.command({id="x", title="X"}, function() while true do end end)"#).unwrap();
        let mods = Mods { mods: vec![m], problems: vec![] };
        let e = mods.run("t:x", Snapshot::default()).unwrap_err();
        assert!(e.contains("250 ms"), "{e}");
    }

    #[test]
    fn the_bundled_examples_load() {
        for (name, src) in EXAMPLES {
            let m = load_one(name, src).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!m.commands.is_empty());
        }
    }
}
