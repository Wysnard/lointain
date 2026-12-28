//! `keys.toml`: the browser's shortcuts as data. One table serves both sides: the Rune window
//! (sidebar focused) and the page (Chromium focused, by Windows virtual key code).
//!
//! The file maps a command id to a chord or a list of chords; `""` or `[]` unbinds it:
//!
//! ```toml
//! "sidebar.toggle" = ""                  # ⌘S goes to the page again
//! "bar.open" = ["cmd+t", "cmd+k"]
//! "page.dev_tools" = "cmd+alt+i"
//! ```

use std::collections::BTreeSet;
use std::fmt;

use crate::commands::{Action, GONE_IDS, current_id};

/// The default `keys.toml`, written to the config folder on first run.
pub const DEFAULT_FILE: &str = include_str!("../../../defaults/keys.toml");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A lowercase letter, a digit, or one of `[ ] = - , . / ; ' \` \\`.
    Char(char),
    Up,
    Down,
    Left,
    Right,
    Tab,
    Enter,
    Escape,
    Space,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F20.
    F(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

const PUNCT: &str = "[]=-,./;'`\\";

/// The keys keys.toml names by key rather than by character, by macOS hardware key code (the
/// same on every layout). Keypad Enter is Enter.
pub const MAC_NAMED: [(u16, Key); 35] = [
    (0x7E, Key::Up),
    (0x7D, Key::Down),
    (0x7B, Key::Left),
    (0x7C, Key::Right),
    (0x30, Key::Tab),
    (0x24, Key::Enter),
    (0x4C, Key::Enter),
    (0x35, Key::Escape),
    (0x31, Key::Space),
    (0x33, Key::Backspace),
    (0x75, Key::Delete),
    (0x73, Key::Home),
    (0x77, Key::End),
    (0x74, Key::PageUp),
    (0x79, Key::PageDown),
    (0x7A, Key::F(1)),
    (0x78, Key::F(2)),
    (0x63, Key::F(3)),
    (0x76, Key::F(4)),
    (0x60, Key::F(5)),
    (0x61, Key::F(6)),
    (0x62, Key::F(7)),
    (0x64, Key::F(8)),
    (0x65, Key::F(9)),
    (0x6D, Key::F(10)),
    (0x67, Key::F(11)),
    (0x6F, Key::F(12)),
    (0x69, Key::F(13)),
    (0x6B, Key::F(14)),
    (0x71, Key::F(15)),
    (0x6A, Key::F(16)),
    (0x40, Key::F(17)),
    (0x4F, Key::F(18)),
    (0x50, Key::F(19)),
    (0x5A, Key::F(20)),
];

/// The unshifted key a shifted character comes from on a US layout (`{` is ⇧[).
pub fn unshift(c: char) -> char {
    const PAIRS: [(char, char); 21] = [
        ('{', '['),
        ('}', ']'),
        ('+', '='),
        ('_', '-'),
        ('<', ','),
        ('>', '.'),
        ('?', '/'),
        (':', ';'),
        ('"', '\''),
        ('~', '`'),
        ('|', '\\'),
        ('!', '1'),
        ('@', '2'),
        ('#', '3'),
        ('$', '4'),
        ('%', '5'),
        ('^', '6'),
        ('&', '7'),
        ('*', '8'),
        ('(', '9'),
        (')', '0'),
    ];
    PAIRS.iter().find(|(s, _)| *s == c).map(|(_, u)| *u).unwrap_or(c.to_ascii_lowercase())
}

impl Key {
    fn parse(s: &str) -> Option<Key> {
        let l = s.to_ascii_lowercase();
        Some(match l.as_str() {
            "up" | "↑" => Key::Up,
            "down" | "↓" => Key::Down,
            "left" | "←" => Key::Left,
            "right" | "→" => Key::Right,
            "tab" => Key::Tab,
            "enter" | "return" => Key::Enter,
            "esc" | "escape" => Key::Escape,
            "space" => Key::Space,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            "plus" => Key::Char('='),
            "minus" => Key::Char('-'),
            "comma" => Key::Char(','),
            "period" => Key::Char('.'),
            "slash" => Key::Char('/'),
            "backslash" => Key::Char('\\'),
            "semicolon" => Key::Char(';'),
            "quote" => Key::Char('\''),
            "backquote" | "grave" => Key::Char('`'),
            "bracketleft" => Key::Char('['),
            "bracketright" => Key::Char(']'),
            f if f.len() >= 2 && f.starts_with('f') && f[1..].chars().all(|c| c.is_ascii_digit()) => {
                let n: u8 = f[1..].parse().ok()?;
                if !(1..=20).contains(&n) {
                    return None;
                }
                Key::F(n)
            }
            _ => {
                let mut chars = l.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                let c = unshift(c);
                if c.is_ascii_alphanumeric() || PUNCT.contains(c) { Key::Char(c) } else { return None }
            }
        })
    }

    /// The name keys.toml uses.
    pub fn name(self) -> String {
        match self {
            Key::Char(c) => c.to_string(),
            Key::Up => "up".into(),
            Key::Down => "down".into(),
            Key::Left => "left".into(),
            Key::Right => "right".into(),
            Key::Tab => "tab".into(),
            Key::Enter => "enter".into(),
            Key::Escape => "esc".into(),
            Key::Space => "space".into(),
            Key::Backspace => "backspace".into(),
            Key::Delete => "delete".into(),
            Key::Home => "home".into(),
            Key::End => "end".into(),
            Key::PageUp => "pageup".into(),
            Key::PageDown => "pagedown".into(),
            Key::F(n) => format!("f{n}"),
        }
    }

    /// The symbol a Mac menu shows.
    pub fn glyph(self) -> String {
        match self {
            Key::Char(c) => c.to_ascii_uppercase().to_string(),
            Key::Up => "↑".into(),
            Key::Down => "↓".into(),
            Key::Left => "←".into(),
            Key::Right => "→".into(),
            Key::Tab => "⇥".into(),
            Key::Enter => "↵".into(),
            Key::Escape => "⎋".into(),
            Key::Space => "Space".into(),
            Key::Backspace => "⌫".into(),
            Key::Delete => "⌦".into(),
            Key::Home => "↖".into(),
            Key::End => "↘".into(),
            Key::PageUp => "⇞".into(),
            Key::PageDown => "⇟".into(),
            Key::F(n) => format!("F{n}"),
        }
    }

    /// The Windows virtual key code Chromium reports for this key.
    pub fn vk(self) -> i32 {
        match self {
            Key::Char(c) if c.is_ascii_lowercase() => c.to_ascii_uppercase() as i32,
            Key::Char(c) if c.is_ascii_digit() => c as i32,
            Key::Char(c) => match c {
                ';' => 0xBA,
                '=' => 0xBB,
                ',' => 0xBC,
                '-' => 0xBD,
                '.' => 0xBE,
                '/' => 0xBF,
                '`' => 0xC0,
                '[' => 0xDB,
                '\\' => 0xDC,
                ']' => 0xDD,
                '\'' => 0xDE,
                _ => 0,
            },
            Key::Backspace => 0x08,
            Key::Tab => 0x09,
            Key::Enter => 0x0D,
            Key::Escape => 0x1B,
            Key::Space => 0x20,
            Key::PageUp => 0x21,
            Key::PageDown => 0x22,
            Key::End => 0x23,
            Key::Home => 0x24,
            Key::Left => 0x25,
            Key::Up => 0x26,
            Key::Right => 0x27,
            Key::Down => 0x28,
            Key::Delete => 0x2E,
            Key::F(n) => 0x6F + n as i32,
        }
    }

    /// The key for a Windows virtual key code, if it is one keys.toml can name.
    pub fn from_vk(code: i32) -> Option<Key> {
        let k = match code {
            0x41..=0x5A => Key::Char((code as u8 as char).to_ascii_lowercase()),
            0x30..=0x39 => Key::Char(code as u8 as char),
            0x70..=0x83 => Key::F((code - 0x6F) as u8),
            _ => {
                let all = [
                    Key::Backspace,
                    Key::Tab,
                    Key::Enter,
                    Key::Escape,
                    Key::Space,
                    Key::PageUp,
                    Key::PageDown,
                    Key::End,
                    Key::Home,
                    Key::Left,
                    Key::Up,
                    Key::Right,
                    Key::Down,
                    Key::Delete,
                ];
                return all.into_iter().chain(PUNCT.chars().map(Key::Char)).find(|k| k.vk() == code);
            }
        };
        Some(k)
    }
}

impl Chord {
    pub fn new(key: Key) -> Chord {
        Chord { cmd: false, ctrl: false, alt: false, shift: false, key }
    }

    /// `"cmd+shift+t"`, `"⌥⌘↓"`-free text form: modifiers (`cmd`, `ctrl`, `alt`/`opt`, `shift`)
    /// and one key, joined by `+`, in any case and order.
    pub fn parse(s: &str) -> Result<Chord, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("an empty chord".into());
        }
        // "cmd++" means cmd and the = key's shifted plus: split on '+' but keep a trailing one.
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        if s.ends_with("++") {
            parts.truncate(parts.len() - 2);
            parts.push("+");
        }
        let (key, mods) = parts.split_last().ok_or("an empty chord")?;
        if key.is_empty() {
            return Err(format!("\"{s}\" ends in + with no key"));
        }
        let mut c = Chord::new(Key::parse(key).ok_or_else(|| format!("\"{key}\" is not a key name in \"{s}\""))?);
        // A shifted character ("cmd++", "cmd+{") is typed with shift held: say so in the chord,
        // or it would never fire (⌘= would instead).
        let mut one = key.chars();
        if let (Some(ch), None) = (one.next(), one.next())
            && !ch.is_ascii_alphabetic()
            && unshift(ch) != ch
        {
            c.shift = true;
        }
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "⌘" | "meta" | "super" => c.cmd = true,
                "ctrl" | "control" | "⌃" => c.ctrl = true,
                "alt" | "opt" | "option" | "⌥" => c.alt = true,
                "shift" | "⇧" => c.shift = true,
                "" => return Err(format!("\"{s}\" has an empty part")),
                other => return Err(format!("\"{other}\" is not a modifier in \"{s}\" (cmd, ctrl, alt, shift)")),
            }
        }
        // A bare letter would eat typing in every page and field.
        let bare_ok = matches!(c.key, Key::F(_));
        if !c.cmd && !c.ctrl && !c.alt && !bare_ok {
            return Err(format!("\"{s}\" needs cmd, ctrl or alt (only F1 to F20 can stand alone)"));
        }
        Ok(c)
    }

    /// What keys.toml would say for it: `cmd+shift+t`.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+"), (self.cmd, "cmd+")] {
            if on {
                s.push_str(name);
            }
        }
        s + &self.key.name()
    }

    /// The Mac menu form: `⌥⇧⌘↓`.
    pub fn glyphs(&self) -> String {
        // `keycaps().concat()`, built in one string.
        let mut out = String::with_capacity(16);
        for (on, g) in [(self.ctrl, '⌃'), (self.alt, '⌥'), (self.shift, '⇧'), (self.cmd, '⌘')] {
            if on {
                out.push(g);
            }
        }
        out.push_str(&self.key.glyph());
        out
    }

    /// Individual Mac keycap labels in standard modifier order (`["⇧", "⌘", "C"]`).
    pub fn keycaps(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(5);
        for (on, g) in [(self.ctrl, "⌃"), (self.alt, "⌥"), (self.shift, "⇧"), (self.cmd, "⌘")] {
            if on {
                out.push(g.to_string());
            }
        }
        out.push(self.key.glyph());
        out
    }

    /// Chromium's modifier bits (EVENTFLAG_*): shift 2, ctrl 4, alt 8, cmd 128.
    pub fn flags(&self) -> u32 {
        (self.shift as u32) * 2 + (self.ctrl as u32) * 4 + (self.alt as u32) * 8 + (self.cmd as u32) * 128
    }

    /// The chord for a key press as macOS reports it, before Chromium sees it: its hardware key
    /// code, its `charactersIgnoringModifiers` and Chromium's modifier bits. Named keys (arrows,
    /// Tab, F-keys…) are read from the key code; letters, digits and punctuation from the
    /// character, as the sidebar reads them (`chord_of` in the app), so ⌘& on AZERTY is not ⌘7.
    /// `None` for a character keys.toml cannot name, and for anything that could be typing: like
    /// a binding, it needs cmd, ctrl or alt, or is an F-key.
    pub fn from_mac(key_code: u16, chars: &str, flags: u32) -> Option<Chord> {
        let shift = flags & 2 != 0;
        let key = match MAC_NAMED.iter().find(|(c, _)| *c == key_code) {
            Some((_, k)) => *k,
            None => {
                let mut it = chars.chars();
                let (Some(c), None) = (it.next(), it.next()) else { return None };
                let c = if shift { unshift(c) } else { c.to_ascii_lowercase() };
                if !(c.is_ascii_alphanumeric() || PUNCT.contains(c)) {
                    return None;
                }
                Key::Char(c)
            }
        };
        let c = Chord { cmd: flags & 128 != 0, ctrl: flags & 4 != 0, alt: flags & 8 != 0, shift, key };
        (c.cmd || c.ctrl || c.alt || matches!(key, Key::F(_))).then_some(c)
    }

    /// The chord for a page key event: a Windows key code and Chromium's modifier bits.
    pub fn from_event(code: i32, flags: u32) -> Option<Chord> {
        Some(Chord { cmd: flags & 128 != 0, ctrl: flags & 4 != 0, alt: flags & 8 != 0, shift: flags & 2 != 0, key: Key::from_vk(code)? })
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

/// Every command a key can run, with its title and default chords. Ids that are also command bar
/// actions (`tab.close`) are the same ids mods use with `lointain.run`.
pub const BINDINGS: &[(&str, &str, &[&str])] = &[
    ("bar.open", "Command bar", &["cmd+t"]),
    ("bar.edit", "Edit the address", &["cmd+l"]),
    ("find.open", "Find in page", &["cmd+f"]),
    ("tab.close", "Close tab", &["cmd+w"]),
    ("tab.reopen", "Reopen last tab, folder or Space", &["cmd+shift+t"]),
    // To keep or let go: ⌘ the tab, ⌃ its folder, ⇧⌘ the Space.
    ("tab.keep", "Keep tab", &["cmd+d"]),
    ("folder.keep", "Keep this folder", &["ctrl+d"]),
    ("folder.let_go", "Let go of this folder", &["ctrl+w"]),
    ("space.let_go", "Let go of this Space", &["cmd+shift+w"]),
    ("page.reload", "Reload page", &["cmd+r"]),
    ("page.back", "Go back", &["cmd+["]),
    ("page.forward", "Go forward", &["cmd+]"]),
    ("page.copy_url", "Copy page URL", &["cmd+shift+c"]),
    ("page.zoom_in", "Zoom in", &["cmd+=", "cmd++"]),
    ("page.zoom_out", "Zoom out", &["cmd+-"]),
    ("page.zoom_reset", "Actual size", &["cmd+0"]),
    ("agent.open", "Go to your agent or back to the page", &["alt+enter"]),
    ("sidebar.toggle", "Show or hide the sidebar", &["cmd+s"]),
    ("sidebar.focus", "Move the keys to the sidebar", &["cmd+alt+s"]),
    // To go somewhere: ⌃⌘ with up and down for tabs, left and right or a number for Spaces.
    ("tab.next", "Next tab", &["ctrl+cmd+down", "ctrl+tab"]),
    ("tab.prev", "Previous tab", &["ctrl+cmd+up", "ctrl+shift+tab"]),
    ("tab.move_down", "Move tab down", &["cmd+alt+shift+down"]),
    ("tab.move_up", "Move tab up", &["cmd+alt+shift+up"]),
    ("space.next", "Next Space", &["ctrl+cmd+right"]),
    ("space.prev", "Previous Space", &["ctrl+cmd+left"]),
    ("space.1", "Go to space 1", &["ctrl+cmd+1"]),
    ("space.2", "Go to space 2", &["ctrl+cmd+2"]),
    ("space.3", "Go to space 3", &["ctrl+cmd+3"]),
    ("space.4", "Go to space 4", &["ctrl+cmd+4"]),
    ("space.5", "Go to space 5", &["ctrl+cmd+5"]),
    ("space.6", "Go to space 6", &["ctrl+cmd+6"]),
    ("space.7", "Go to space 7", &["ctrl+cmd+7"]),
    ("space.8", "Go to space 8", &["ctrl+cmd+8"]),
    ("space.9", "Go to space 9", &["ctrl+cmd+9"]),
    ("space.new", "New Space", &["cmd+n"]),
    ("private.open", "Private browsing", &["cmd+shift+n"]),
    ("split.new_tab", "New tab in split", &["cmd+alt+t"]),
    ("split.flip", "Flip split: side by side or stacked", &["cmd+alt+backslash"]),
    ("settings.open", "Settings", &["cmd+,"]),
    ("history.open", "History", &["cmd+y"]),
    ("tab.1", "Go to tab 1", &["cmd+1"]),
    ("tab.2", "Go to tab 2", &["cmd+2"]),
    ("tab.3", "Go to tab 3", &["cmd+3"]),
    ("tab.4", "Go to tab 4", &["cmd+4"]),
    ("tab.5", "Go to tab 5", &["cmd+5"]),
    ("tab.6", "Go to tab 6", &["cmd+6"]),
    ("tab.7", "Go to tab 7", &["cmd+7"]),
    ("tab.8", "Go to tab 8", &["cmd+8"]),
    ("tab.9", "Go to the last tab", &["cmd+9"]),
    ("toast.dismiss", "Dismiss notification", &["ctrl+cmd+."]),
    ("extension.popup", "Open the first extension's popup", &[]),
    ("keys.open", "Keyboard shortcuts", &[]),
];

/// The commands whose key the page gets first, whatever chord they have: Lointain runs them only
/// when the page or its text field left the key unused. Their default chords already mean something
/// inside pages (⌃D deletes forward and ends a shell, ⌃W deletes a word there, ⌘D is some web
/// apps' own), and a folder must never go because someone was typing.
///
/// `agent.look` is `agent.open` while the agent only works: the page keeps ⌥↵, a new line in many
/// of them, until a question or an answer waits ([`Keymap::page_table_for`]).
pub const PAGE_FIRST: [&str; 4] = ["tab.keep", "folder.keep", "folder.let_go", AGENT_LOOK];

const AGENT_OPEN: &str = "agent.open";
const AGENT_LOOK: &str = "agent.look";

/// Who a page's key for the agent belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentKey {
    /// No agent in this Space: the page's alone.
    #[default]
    Page,
    /// It works: the page's first.
    PageFirst,
    /// It waits for the person: Lointain's.
    Ours,
}

/// Whether the page gets this command's key first ([`PAGE_FIRST`]).
pub fn page_first(id: &str) -> bool {
    PAGE_FIRST.contains(&current_id(id))
}

/// Commands that run once for a press, however long the key is held: toggles, which a repeat would
/// undo, and what lets go of a folder or a Space, which a repeat would do to the next one.
pub fn once_per_press(id: &str) -> bool {
    page_first(id) || matches!(current_id(id), AGENT_OPEN | "bar.open" | "space.let_go" | "sidebar.focus")
}

/// Ids keys.toml accepts beyond [`BINDINGS`]: every command bar action (`page.zoom_in`).
pub fn known(id: &str, actions: &[&str]) -> bool {
    let id = current_id(id);
    BINDINGS.iter().any(|(b, _, _)| *b == id) || actions.contains(&id) || Action::UNLISTED.iter().any(|a| a.id() == id)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keymap {
    /// Each chord once, with the id it runs.
    pub binds: Vec<(Chord, String)>,
}

impl Default for Keymap {
    fn default() -> Self {
        let binds = BINDINGS
            .iter()
            .flat_map(|(id, _, chords)| chords.iter().map(move |c| (Chord::parse(c).expect("default chords parse"), id.to_string())))
            .collect();
        Keymap { binds }
    }
}

impl Keymap {
    /// Lays keys.toml over the defaults. `actions` are the other ids a key may name (the command
    /// bar's actions). Any mistake fails the whole file, so the caller keeps the last good map.
    pub fn parse(src: &str, actions: &[&str]) -> Result<Keymap, String> {
        let parsed: toml::Table = src.parse().map_err(|e: toml::de::Error| format!("keys.toml: {}", e.message()))?;
        // `tab.close = "cmd+w"` without quotes is a TOML table ({tab = {close = …}}): read it
        // as the dotted id it was meant to be, so quotes are optional.
        let mut table = toml::Table::new();
        fn flatten(prefix: &str, t: &toml::Table, out: &mut toml::Table) {
            for (k, v) in t {
                let id = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                match v {
                    toml::Value::Table(inner) => flatten(&id, inner, out),
                    other => {
                        out.insert(id, other.clone());
                    }
                }
            }
        }
        flatten("", &parsed, &mut table);
        let mut map = Keymap::default();
        // The commands the file names, under today's ids: an old id and the new one are one
        // command, and the file's chords for both run it.
        let mut named: BTreeSet<&str> = BTreeSet::new();
        for (id, v) in &table {
            if GONE_IDS.contains(&id.as_str()) {
                continue;
            }
            if !known(id, actions) {
                return Err(format!("keys.toml: \"{id}\" is not a command (see the list at the top of the file)"));
            }
            let chords: Vec<String> = match v {
                toml::Value::String(s) if s.trim().is_empty() => vec![],
                toml::Value::String(s) => vec![s.clone()],
                toml::Value::Array(a) => a
                    .iter()
                    .map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("keys.toml: {id} lists something that is not text")))
                    .collect::<Result<_, _>>()?,
                _ => return Err(format!("keys.toml: {id} should be \"cmd+x\", a list of those, or \"\"")),
            };
            let now = current_id(id);
            if named.insert(now) {
                map.binds.retain(|(_, b)| b != now);
            }
            for c in chords.iter().filter(|c| !c.trim().is_empty()) {
                let chord = Chord::parse(c).map_err(|e| format!("keys.toml: {id}: {e}"))?;
                map.binds.push((chord, now.to_string()));
            }
        }
        // A chord the file gives to one command leaves the default that had it, unless the
        // file gave it to two commands itself: that is a mistake to name.
        let mut out: Vec<(Chord, String)> = vec![];
        for (c, id) in map.binds.into_iter().rev() {
            match out.iter().find(|(o, _)| *o == c) {
                Some((_, other)) if named.contains(other.as_str()) && named.contains(id.as_str()) && *other != id => {
                    return Err(format!("keys.toml: {} is given to both {id} and {other}", c.text()));
                }
                Some(_) => {}
                None => out.push((c, id)),
            }
        }
        out.reverse();
        Ok(Keymap { binds: out })
    }

    pub fn lookup(&self, c: &Chord) -> Option<&str> {
        self.binds.iter().find(|(b, _)| b == c).map(|(_, id)| id.as_str())
    }

    /// The chords that run `id`, in file order.
    pub fn chords(&self, id: &str) -> Vec<Chord> {
        let id = current_id(id);
        self.binds.iter().filter(|(_, b)| b == id).map(|(c, _)| *c).collect()
    }

    /// The first chord for `id` in menu form (`⌘T`), or "" when it has none.
    pub fn chord_for(&self, id: &str) -> Option<Chord> {
        let id = current_id(id);
        self.binds.iter().find(|(_, b)| b == id).map(|(c, _)| *c)
    }

    pub fn hint(&self, id: &str) -> String {
        self.chord_for(id).map(|c| c.glyphs()).unwrap_or_default()
    }

    /// The page side's table: (Windows key code, Chromium modifier bits, id).
    pub fn page_table(&self) -> Vec<(i32, u32, String)> {
        self.page_table_for(AgentKey::Ours)
    }

    /// The same with the agent's key as `agent` says: left out, or run only when the page left it.
    pub fn page_table_for(&self, agent: AgentKey) -> Vec<(i32, u32, String)> {
        let id = |id: &str| match (id, agent) {
            (AGENT_OPEN, AgentKey::Page) => None,
            (AGENT_OPEN, AgentKey::PageFirst) => Some(AGENT_LOOK.to_string()),
            (id, _) => Some(id.to_string()),
        };
        self.binds.iter().filter_map(|(c, bound)| Some((c.key.vk(), c.flags(), id(bound)?))).collect()
    }
}

#[cfg(test)]
mod tests;
