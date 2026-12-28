//! The code block: a few lines of code to read and to copy, coloured for what each word is.
//!
//! The colours come from a small reader of our own ([`marks`]) for what this project shows: Rust,
//! TOML and shell. It names what stands out and leaves the rest in ink.

use std::ops::Range;

use rune::{Color, El, Span, TextStyle, Tx, col, el, rich, row, text};

use crate::button::{Button, IconButton};
use crate::card::hairline;
use crate::inputs::{active_accent, muted_fg};
use crate::{Look, icons, mix_oklab};

const LINE: f32 = 22.0;
const PAD_X: f32 = 18.0;
const PAD_Y: f32 = 16.0;
/// How soon a line that goes on past the edge fades.
const FADE: f32 = 24.0;

/// What a code block is written in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    /// This project's own code: the usual one.
    #[default]
    Rust,
    /// The settings and the themes.
    Toml,
    /// Commands to run.
    Shell,
    /// Anything else, in one colour.
    Plain,
}

/// Lines of code, with their colours.
pub struct CodeBlock<'a> {
    l: &'a Look,
    key: String,
    code: String,
    lang: Lang,
    title: Option<String>,
    numbers: bool,
    lit: Vec<usize>,
    fold: Option<(usize, bool, El)>,
    copy: Option<(bool, El)>,
    bare: bool,
}

impl<'a> CodeBlock<'a> {
    /// A block that shows `code`. `key` is its own on the page: its parts are named after it.
    pub fn new(l: &'a Look, key: impl Into<String>, code: impl Into<String>) -> Self {
        CodeBlock { l, key: key.into(), code: code.into(), lang: Lang::Rust, title: None, numbers: false, lit: Vec::new(), fold: None, copy: None, bare: false }
    }

    /// What it is written in, for its colours.
    pub fn lang(mut self, lang: Lang) -> Self {
        self.lang = lang;
        self
    }

    /// The file it is from, or what it is, above it.
    pub fn title(mut self, words: impl Into<String>) -> Self {
        self.title = Some(words.into());
        self
    }

    /// A number before each line, for words that speak of one.
    pub fn numbers(mut self, numbers: bool) -> Self {
        self.numbers = numbers;
        self
    }

    /// The lines to look at, counted from 1. One that is folded away shows once it is open.
    pub fn lit(mut self, lines: &[usize]) -> Self {
        self.lit = lines.to_vec();
        self.lit.sort_unstable();
        self.lit.dedup();
        self
    }

    /// Only its first `lines` until it is `open`, with a button that shows the rest. One or two
    /// lines more take no more room than the button, so they just show.
    pub fn fold<S: 'static>(mut self, lines: usize, open: bool, toggle: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let all = rows(head(&breaks(self.code.clone()), usize::MAX));
        if all > lines.saturating_add(2) {
            let words = if open { "Show less".to_string() } else { format!("Show all {all} lines") };
            self.fold = Some((lines.max(1), open, Button::new(self.l, words).small().quiet().press(toggle).key(format!("{}-more", self.key))));
        }
        self
    }

    /// A button that copies all of it, folded or not. `done` hears whether it worked, and `copied`
    /// turns it into a tick until the caller clears it.
    pub fn copy<S: 'static>(mut self, copied: bool, done: impl Fn(&mut S, bool) + Clone + 'static) -> Self {
        let code = self.code.clone();
        // An icon: a word would take its width from every line of the code, and change it once copied.
        let b = IconButton::new(self.l, if copied { &icons::CHECK } else { &icons::COPY }, if copied { "Copied" } else { "Copy" });
        let b = b.press(move |_: &mut S, tx: &mut Tx| {
            let done = done.clone();
            tx.copy_then(code.clone(), move |s: &mut S, copied, _| done(s, copied.is_ok()));
        });
        self.copy = Some((copied, b.key(format!("{}-copy", self.key))));
        self
    }

    /// No outline of its own, for inside a card or a frame.
    pub fn bare(mut self, bare: bool) -> Self {
        self.bare = bare;
        self
    }

    /// The block, as wide as what it is in. A line that is wider scrolls sideways.
    pub fn view(self) -> El {
        let CodeBlock { l, key, .. } = self;
        let code = breaks(self.code);
        let shown = match &self.fold {
            Some((lines, false, _)) => head(&code, *lines),
            _ => head(&code, usize::MAX),
        };
        let lines = rows(shown);
        let font = TextStyle::new(13.0, 400.0).lh(LINE).mono();
        let spans = marks(self.lang, shown).into_iter().map(|(kind, r)| Span::new(r.start, r.end).color(ink(l, kind))).collect();

        // With nothing beside it, a long line runs on to the edge of the block, so it is seen to go on.
        let beside = self.title.is_none() && self.copy.is_some();
        let mut body = row().key(format!("{key}-body")).w_full().min_w(0.0).pl(PAD_X).pr(if beside { PAD_X } else { 0.0 }).py(PAD_Y).gap(12.0).items_start();
        for n in self.lit.iter().filter(|n| (1..=lines).contains(*n)) {
            let band = row().key(format!("{key}-lit-{n}")).absolute(0.0, PAD_Y + LINE * (n - 1) as f32).w_full().h(LINE).fill(lit(l)).a11y_hidden();
            body = body.child(band.child(el().w(2.0).h_full().fill(active_accent(l))));
        }
        if self.numbers {
            // As wide folded as open, so the code stays where it is.
            let wide = rows(head(&code, usize::MAX)).to_string().len();
            let all = (1..=lines).map(|n| format!("{n:>wide$}")).collect::<Vec<_>>().join("\n");
            body = body.child(text(all).key(format!("{key}-numbers")).font(font).color(muted_fg(l).alpha(0.75)).shrink_by(0.0).mr(4.0).a11y_hidden());
        }
        let words = rich(shown.to_string(), spans).key(format!("{key}-code")).font(font).color(l.foreground).selectable(true);
        body = body.child(row().key(format!("{key}-scroll")).grow(1.0).w(0.0).min_w(0.0).scroll_x().scroll_edge_fade(FADE).child(words).child(el().w(if beside { 0.0 } else { PAD_X }).h(1.0).shrink_by(0.0)));

        let mut block = col().key(format!("{key}-block")).w_full().min_w(0.0);
        if !self.bare {
            let r = l.t.radius.control + 4.0;
            block = block.radius(r).clip_rounded(r).border(1.0, l.wash(0.12));
        }
        match (self.title, self.copy) {
            (Some(title), copy) => {
                // Several on one page: a screen reader says which.
                let copy = copy.map(|(copied, b)| b.label(format!("{} {title}", if copied { "Copied" } else { "Copy" })));
                let name = text(title).font(l.font(12.5, 500.0)).color(muted_fg(l)).truncate().min_w(0.0).grow(1.0);
                let bar = row().w_full().min_w(0.0).h(40.0).pl(PAD_X).pr(12.0).gap(12.0).center_y().child(name);
                block = block.child(if let Some(b) = copy { bar.child(b) } else { bar }).child(hairline(l));
            }
            // On the first line's height, and as far from the corner as a title's.
            (None, Some((_, b))) => body = body.child(b.mt(-3.0).mr(-6.0)),
            _ => {}
        }
        block = block.child(body);
        match self.fold {
            Some((.., more)) => block.child(row().px(8.0).pb(12.0).mt(-8.0).child(more)),
            None => block,
        }
    }
}

/// Behind a lit line. A dark page needs a little more of it to be seen.
fn lit(l: &Look) -> Color {
    l.wash(if l.dark { 0.09 } else { 0.07 })
}

fn ink(l: &Look, mark: Mark) -> Color {
    // Pulled towards the ink, so that code stays quieter than the page's own colours, and the names,
    // which are gold at night, quieter than the lit line.
    let pull = |c: Color, night: f32| mix_oklab(c, l.foreground, if l.dark { night } else { 0.12 });
    match mark {
        Mark::Comment => muted_fg(l),
        // A number is a value as a text is. Red would say that it destroys something.
        Mark::Text | Mark::Number => pull(l.query_tone().ink, 0.10),
        Mark::Name => pull(l.command_tone().ink, 0.35),
    }
}

/// With one kind of line break. Rune starts a line at each of these too, and the numbers, the lit
/// lines and the fold count them.
fn breaks(code: String) -> String {
    const OTHER: [char; 3] = ['\r', '\u{2028}', '\u{2029}'];
    if code.contains(OTHER) { code.replace("\r\n", "\n").replace(OTHER, "\n") } else { code }
}

/// How many lines `shown` takes on the page.
fn rows(shown: &str) -> usize {
    shown.matches('\n').count() + 1
}

/// Its first `lines` lines, without the line break after them: one at the very end of the code
/// starts no line.
fn head(code: &str, lines: usize) -> &str {
    let code = code.strip_suffix('\n').unwrap_or(code);
    code.match_indices('\n').nth(lines - 1).map_or(code, |(end, _)| &code[..end])
}

// ---- Reading the code ---------------------------------------------------------------------------

/// What stands out in code. Everything else is in ink.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    /// What the computer does not read.
    Comment,
    /// Words between quotes.
    Text,
    /// A word of the language, a type, a table of a TOML file, the command that runs.
    Name,
    Number,
}

const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
];

/// What stands out in `code`, in order: each a piece of it, none over another. Half a string or a
/// comment that never ends runs to the end of the code.
pub fn marks(lang: Lang, code: &str) -> Vec<(Mark, Range<usize>)> {
    let read = match lang {
        Lang::Rust => rust,
        Lang::Toml => toml,
        Lang::Shell => shell,
        Lang::Plain => return Vec::new(),
    };
    // What the reader keeps in mind from one piece to the next.
    let (mut at, mut mind, mut all) = (0, Mind { fresh: true, depth: 0 }, Vec::new());
    while let Some(c) = code[at..].chars().next() {
        let (mark, len) = read(&code[at..], c, &mut mind);
        let end = at + len.max(c.len_utf8());
        if let Some(mark) = mark {
            all.push((mark, at..end));
        }
        at = end;
    }
    all
}

struct Mind {
    /// Nothing yet on this line (TOML), or a command can start here (shell).
    fresh: bool,
    /// How many `[` of a TOML list are open.
    depth: usize,
}

/// What the code starts with, and how many bytes of it that is.
type Piece = (Option<Mark>, usize);

fn word(s: &str) -> usize {
    s.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(s.len())
}

fn line(s: &str) -> usize {
    s.find('\n').unwrap_or(s.len())
}

/// Up to and with `close`, looking from `from` on. After a backslash the next character does not
/// count, when `escapes`.
fn until(s: &str, from: usize, close: &str, escapes: bool) -> usize {
    let mut at = from;
    while let Some(c) = s[at..].chars().next() {
        if s[at..].starts_with(close) {
            return at + close.len();
        }
        at += c.len_utf8();
        if escapes && c == '\\' {
            at += s[at..].chars().next().map_or(0, char::len_utf8);
        }
    }
    s.len()
}

fn number(s: &str) -> usize {
    let mut at = word(s);
    // `1.5` goes on after the point; `0..5` and `1.max(2)` do not.
    if s[at..].starts_with('.') && s[at + 1..].starts_with(|c: char| c.is_ascii_digit()) {
        at += 1 + word(&s[at + 1..]);
    }
    // `1e-3`, but not `0xE-1` or `2usize-1`.
    let power = s[..at].strip_suffix(['e', 'E']).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit() || matches!(c, '_' | '.')));
    if power && s[at..].starts_with(['-', '+']) {
        at += 1 + word(&s[at + 1..]);
    }
    at
}

fn rust(s: &str, c: char, _: &mut Mind) -> Piece {
    if s.starts_with("//") {
        return (Some(Mark::Comment), line(s));
    }
    if s.starts_with("/*") {
        // One inside another is part of it.
        let (mut at, mut depth) = (2, 1);
        while depth > 0 && at < s.len() {
            let open = s[at..].find("/*").map_or(s.len(), |i| at + i);
            let close = s[at..].find("*/").map_or(s.len(), |i| at + i);
            depth = if open < close { depth + 1 } else { depth - 1 };
            at = (open.min(close) + 2).min(s.len());
        }
        return (Some(Mark::Comment), at);
    }
    match c {
        '"' => (Some(Mark::Text), until(s, 1, "\"", true)),
        '\'' => {
            let mut next = s[1..].chars();
            match (next.next(), next.next()) {
                (Some('\\'), Some(c)) => (Some(Mark::Text), until(s, 2 + c.len_utf8(), "'", false)),
                (Some(c), Some('\'')) => (Some(Mark::Text), 2 + c.len_utf8()),
                // A lifetime, or a label.
                _ => (None, 1 + word(&s[1..])),
            }
        }
        _ if c.is_ascii_digit() => (Some(Mark::Number), number(s)),
        _ if c.is_alphabetic() || c == '_' => {
            let len = word(s);
            let (name, rest) = s.split_at(len);
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            if matches!(name, "r" | "br" | "cr") && rest[hashes..].starts_with('"') {
                return (Some(Mark::Text), until(s, len + hashes + 1, &format!("\"{}", "#".repeat(hashes)), false));
            }
            if matches!(name, "b" | "c") && rest.starts_with('"') {
                return (Some(Mark::Text), until(s, len + 1, "\"", true));
            }
            if name == "r" && hashes == 1 {
                // `r#type`: a name that happens to be a word of the language.
                return (None, 2 + word(&rest[1..]));
            }
            let stands_out = c.is_uppercase() || RUST.contains(&name);
            (stands_out.then_some(Mark::Name), len)
        }
        _ => (None, 0),
    }
}

fn toml(s: &str, c: char, mind: &mut Mind) -> Piece {
    let fresh = mind.fresh;
    if !c.is_whitespace() {
        mind.fresh = false;
    }
    match c {
        '\n' => {
            mind.fresh = true;
            (None, 1)
        }
        '#' => (Some(Mark::Comment), line(s)),
        '"' | '\'' => {
            let three = if c == '"' { "\"\"\"" } else { "'''" };
            let escapes = c == '"';
            if s.starts_with(three) {
                (Some(Mark::Text), until(s, 3, three, escapes))
            } else {
                // Without its other quote it ends with its line.
                let one = &s[..line(s)];
                (Some(Mark::Text), until(one, 1, &three[..1], escapes))
            }
        }
        '[' if fresh && mind.depth == 0 => {
            let one = &s[..line(s)];
            let end = one.find('#').unwrap_or(one.len());
            (Some(Mark::Name), one[..end].rfind(']').map_or(end, |i| i + 1))
        }
        '[' => {
            mind.depth += 1;
            (None, 1)
        }
        ']' => {
            mind.depth = mind.depth.saturating_sub(1);
            (None, 1)
        }
        // A date and a time are one number, and so is a sign with what follows it.
        _ if !fresh && s.trim_start_matches(['-', '+']).starts_with(|c: char| c.is_ascii_digit()) => (Some(Mark::Number), s.find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '-' | '+' | ':')).unwrap_or(s.len())),
        _ if c.is_alphanumeric() || c == '_' => {
            let len = s.find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-')).unwrap_or(s.len());
            ((!fresh && matches!(&s[..len], "true" | "false")).then_some(Mark::Name), len)
        }
        _ => (None, 0),
    }
}

/// The lines of a here-document are read as commands too: it is not followed to its end.
fn shell(s: &str, c: char, mind: &mut Mind) -> Piece {
    /// What a command can follow, on the same line.
    const LEADS: &[&str] = &["if", "then", "else", "elif", "while", "until", "do", "!", "{"];
    let fresh = mind.fresh;
    match c {
        // `&> log`: where the output goes, not a second command.
        '&' if s[1..].starts_with('>') => return (None, 2),
        '\n' | '|' | '&' | ';' | '(' => {
            mind.fresh = true;
            return (None, 1);
        }
        _ if c.is_whitespace() || c == ')' => return (None, 0),
        '#' => return (Some(Mark::Comment), line(s)),
        '\'' => return (Some(Mark::Text), until(s, 1, "'", false)),
        '"' => return (Some(Mark::Text), until(s, 1, "\"", true)),
        // The next line goes on with this one.
        '\\' => return (None, 1 + s[1..].chars().next().map_or(0, char::len_utf8)),
        _ => {}
    }
    let len = s.find(|c: char| c.is_whitespace() || matches!(c, '|' | '&' | ';' | '(' | ')' | '\'' | '"' | '\\')).unwrap_or(s.len());
    let one = &s[..len];
    // `2>&1`: the `&` and what is after it belong to it.
    if one.ends_with(['>', '<']) && s[len..].starts_with('&') {
        return (None, len + 1 + word(&s[len + 1..]));
    }
    // `NAME=value` before the command is not the command.
    if !fresh || one.contains(['=', '>', '<']) || c == '$' {
        return (None, len);
    }
    mind.fresh = LEADS.contains(&one);
    ((!matches!(one, "{" | "}")).then_some(Mark::Name), len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wcag::wcag_contrast;
    use lointain_core::theme::{self, Theme};

    /// Each piece as `code` has it, so a test reads as what a person sees.
    fn seen(lang: Lang, code: &str) -> Vec<(Mark, &str)> {
        marks(lang, code).into_iter().map(|(m, r)| (m, &code[r])).collect()
    }

    use Mark::*;

    #[test]
    fn rust_is_read_as_rust() {
        for (code, want) in [
            ("let a = 1; // one", vec![(Name, "let"), (Number, "1"), (Comment, "// one")]),
            (r#"say("a \"b\" c", x)"#, vec![(Text, r#""a \"b\" c""#)]),
            (r##"r#"a "b" c"# + r"\" + b"x""##, vec![(Text, r##"r#"a "b" c"#"##), (Text, r#"r"\""#), (Text, r#"b"x""#)]),
            ("Look<'a> 'x' '\\'' '\\\\' '\u{e9}'", vec![(Name, "Look"), (Text, "'x'"), (Text, "'\\''"), (Text, "'\\\\'"), (Text, "'\u{e9}'")]),
            ("/* a /* b */ c */ d", vec![(Comment, "/* a /* b */ c */")]),
            ("0..5 8.0 1.max(2) 0xE-1 1e-3 2usize-1", vec![(Number, "0"), (Number, "5"), (Number, "8.0"), (Number, "1"), (Number, "2"), (Number, "0xE"), (Number, "1"), (Number, "1e-3"), (Number, "2usize"), (Number, "1")]),
            ("r#type letter row2 self.x", vec![(Name, "self")]),
            ("\"http://x\"", vec![(Text, "\"http://x\"")]),
        ] {
            assert_eq!(seen(Lang::Rust, code), want, "{code}");
        }
    }

    #[test]
    fn toml_is_read_as_toml() {
        let code = "[tabs] # rows\nsleep_after = 30\nname = \"a # b\" # why\nlist = [\n  [1, 2],\n]\non = true\npath = 'C:\\'\ncold = -5\nday = 2026-12-26T09:00:00Z\n[[ends]]";
        let want = [(Name, "[tabs]"), (Comment, "# rows"), (Number, "30"), (Text, "\"a # b\""), (Comment, "# why"), (Number, "1"), (Number, "2"), (Name, "true"), (Text, "'C:\\'"), (Number, "-5"), (Number, "2026-12-26T09:00:00Z"), (Name, "[[ends]]")];
        assert_eq!(seen(Lang::Toml, code), want);
    }

    #[test]
    fn shell_is_read_as_shell() {
        let code = "# build\nLEVEL=1 cargo build -p docs \\\n  --release && open 'a b' | wc -l # all\necho a#b \"$X\"";
        let want = [(Comment, "# build"), (Name, "cargo"), (Name, "open"), (Text, "'a b'"), (Name, "wc"), (Comment, "# all"), (Name, "echo"), (Text, "\"$X\"")];
        assert_eq!(seen(Lang::Shell, code), want);
        for (code, want) in [
            ("cargo build 2>&1 | tee log", &["cargo", "tee"][..]),
            ("echo no >&2", &["echo"]),
            ("make &> out.log && ls", &["make", "ls"]),
            (">log wc", &["wc"]),
            ("if test -f x; then echo hi; fi", &["if", "test", "then", "echo", "fi"]),
            ("cd a && { ls; }", &["cd", "ls"]),
            ("serve & open x", &["serve", "open"]),
        ] {
            assert_eq!(seen(Lang::Shell, code), want.iter().map(|w| (Name, *w)).collect::<Vec<_>>(), "{code}");
        }
    }

    /// Any code at all: in order, apart, never empty, on whole characters, and it always ends.
    #[test]
    fn marks_hold_for_any_code() {
        const BITS: &[&str] = &["\"", "'", "\\", "/*", "*/", "//", "#", "r#", "r", "b", "[", "]", "\n", "\r\n", "\t", " ", "é", "日本", "👩‍🚀", "a", "Z", "_", "0", "9.", "e", "-", "=", "$", "|", "\"\"\"", "'''"];
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut codes: Vec<String> = BITS.iter().flat_map(|a| BITS.iter().map(move |b| format!("{a}{b}"))).collect();
        codes.extend((0..20_000).map(|_| (0..next(12)).map(|_| BITS[next(BITS.len())]).collect()));
        for code in &codes {
            for lang in [Lang::Rust, Lang::Toml, Lang::Shell, Lang::Plain] {
                let mut last = 0;
                for (_, r) in marks(lang, code) {
                    assert!(r.start >= last && r.end > r.start, "{lang:?} {code:?}: {r:?} after {last}");
                    assert!(code.get(r.clone()).is_some(), "{lang:?} {code:?}: {r:?} cuts a character");
                    last = r.end;
                }
            }
            for lines in 1..5 {
                let shown = head(code, lines);
                assert!(code.starts_with(shown) && matches!(code.as_bytes().get(shown.len()), None | Some(b'\n')), "{code:?}: {shown:?} is whole lines from its start");
                assert_eq!(rows(shown), rows(head(code, usize::MAX)).min(lines), "{code:?} {shown:?}");
            }
        }
    }

    #[test]
    fn every_line_break_rune_draws_is_counted() {
        for code in ["a\nb\nc", "a\r\nb\r\nc", "a\rb\rc", "a\u{2028}b\u{2029}c", "a\r\nb\rc\n"] {
            let drawn = breaks(code.into());
            assert_eq!((head(&drawn, usize::MAX), head(&drawn, 2)), ("a\nb\nc", "a\nb"), "{code:?}");
            let air = Theme::default_theme();
            let folds = |lines| CodeBlock::new(&Look::new(&air, "#C8C8C8"), "k", code).fold(lines, false, |_: &mut (), _| ()).fold.is_some();
            assert!(!folds(1), "{code:?} has 3 lines: a fold after one would hide only two");
            assert!(folds(0), "{code:?}");
        }
    }

    #[test]
    fn every_colour_reads_on_the_page_and_on_a_lit_line() {
        let air = Theme::default_theme();
        for t in [air.clone(), theme::night(&air)] {
            let l = Look::new(&t, t.space_color(0));
            for behind in [l.card, l.background, crate::wcag::blend(lit(&l), l.card)] {
                for mark in [Comment, Text, Name, Number] {
                    let ratio = wcag_contrast(ink(&l, mark), behind);
                    assert!(ratio >= 4.5, "{mark:?}, dark {}: {ratio:.2}", l.dark);
                }
            }
        }
    }
}
