//! Settings → General → Move in: what will come from the other browser, said before it is asked for,
//! and the Spaces that came. Reading it is `migrate.rs`; the page around this is `bookmark_import.rs`.

use lointain_core::SpaceId;
use lointain_core::import::{Arrived, BrowserKind, ImportSummary, Part, thousands};
use lointain_ui::button::Button;
use lointain_ui::card::{self, Card};
use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::labels::{Dot, Message};
use rune::{El, col, row, text};

use crate::bookmark_import::{self, Moved, tile_icon};
use crate::icons;
use crate::look::Look;
use crate::migrate::{self, Rest};
use crate::state::State;

// ---- What it does ------------------------------------------------------------------------------

/// Where what had no Space there goes: the person's pick, else [`migrate::rest_of`]. Kept with the plan,
/// as it takes a merge to say.
fn rest(s: &State) -> Option<Rest> {
    let st = &s.bookmark_import;
    let bookmark_import::ImportSource::Browser(kind) = st.source else { return None };
    let Some(Ok(found)) = &st.found else { return None };
    if st.dest_new {
        return Some(Rest::Apart(kind.short().to_string()));
    }
    let space = bookmark_import::resolved_dest_space(s)?;
    Some(if st.dest_space.is_some() { Rest::In(space) } else { migrate::rest_of(s, kind, found, &st.origins, space) })
}

/// Works out again what moving in will do: something was read, or goes elsewhere.
pub fn replan(s: &mut State) {
    let rest = rest(s);
    let plan = match (&s.bookmark_import.found, &rest) {
        (Some(Ok(found)), Some(rest)) => Some(migrate::plan(s, rest, found, &s.bookmark_import.origins)),
        _ => None,
    };
    s.bookmark_import.rest = rest;
    s.bookmark_import.plan = plan;
}

/// Puts everything that was read in its place.
pub fn move_in(s: &mut State) {
    s.open_menu.close();
    let bookmark_import::ImportSource::Browser(kind) = s.bookmark_import.source else { return };
    let Some(rest) = s.bookmark_import.rest.take() else { return };
    let Some(Ok(found)) = s.bookmark_import.found.take() else { return };
    s.bookmark_import.plan = None;
    let summary = migrate::bring(s, &rest, &found);
    s.bookmark_import.moved = Some(Moved { kind, summary, unread: found.unread, locked: found.locked });
}

/// Opens where macOS lists the apps that may read Safari's files.
pub fn open_full_disk_access() -> Result<(), String> {
    let opened = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").status();
    opened.ok().filter(std::process::ExitStatus::success).map(|_| ()).ok_or_else(|| "Could not open System Settings.".into())
}

// ---- Words -------------------------------------------------------------------------------------

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

/// `7 pins · 2 links · 1 folder`.
fn got(a: &Arrived) -> String {
    let parts = [(a.pins, "pin", "pins"), (a.links, "kept link", "kept links"), (a.folders, "folder", "folders"), (a.tabs, "tab", "tabs")];
    let words: Vec<String> = parts.into_iter().filter(|p| p.0 > 0).map(|(n, one, many)| count(n, one, many)).collect();
    if words.is_empty() { "Empty there too".into() } else { words.join(" · ") }
}

fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Takes the move back: the Spaces, links and tabs go, and the page is as it was before.
pub fn take_back(s: &mut State) {
    if migrate::can_take_back(s) {
        s.undo_move();
        bookmark_import::open(s);
    }
}

/// What stays in the other browser, of what it has.
fn left_behind(summary: &ImportSummary) -> Option<String> {
    (summary.left_out > 0).then(|| format!("{} not come: Lointain keeps web pages only, not bookmarklets or files.", count(summary.left_out, "bookmark does", "bookmarks do")))
}

fn line(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(12.5, 450.0)).color(l.muted_foreground).wrap()
}

// ---- Before ------------------------------------------------------------------------------------

/// What will come from `kind`, and the button that brings it.
pub fn plan_card(s: &State, l: &Look, kind: BrowserKind, pad: f32, narrow: bool) -> El {
    let st = &s.bookmark_import;
    let from = kind.short();
    let card = Card::new(l).padding(pad).gap(12.0).view().key("settings-import-everything-card");
    let head = |title: String, words: El| {
        row().w_full().min_w(0.0).gap(11.0).child(icons::brand_el(icons::browser_pixels(kind), 34.0, 9.0)).child(
            col().grow(1.0).min_w(0.0).gap(4.0).child(text(title).font(l.font(14.0, 600.0)).color(l.foreground).wrap()).child(words),
        )
    };
    if st.browsers.iter().any(|b| b.kind == kind && b.needs_permission) {
        return card
            .child(head(
                format!("Lointain needs Full Disk Access to read {from}"),
                line(l, "macOS keeps Safari's files to itself. Turn Lointain on in the list that opens, or add it there with +. macOS then starts Lointain again: come back to this page, and your Favorites, bookmarks, Reading List and history can move in. Its other profiles, open tabs and tab groups stay in Safari."),
            ))
            .child(
                row().w_full().gap(8.0).flex_wrap().justify_end()
                    .child(Button::new(l, "Bookmarks from a file…").press(|s: &mut State, tx| {
                        bookmark_import::pick_file(s);
                        tx.animated();
                    }).key("settings-import-safari-file"))
                    .child(Button::new(l, "Open System Settings").primary().press(|s: &mut State, tx| {
                        s.bookmark_import.error = open_full_disk_access().err();
                        tx.animated();
                    }).key("settings-import-allow")),
            );
    }
    if st.loading {
        return card.child(head(format!("Looking at what {from} has…"), line(l, kind.brings())));
    }
    let (Some(plan), Some(Ok(found))) = (&st.plan, &st.found) else {
        let why = match &st.found {
            Some(Err(why)) => why.clone(),
            _ => format!("{from} was not found on this Mac. Choose another browser, or a file you exported from it."),
        };
        return card.child(head(format!("Nothing to bring from {from}"), line(l, why)));
    };

    let button = |on: bool| {
        Button::new(l, "Move in")
            .primary()
            .disabled(!on)
            .press(|s: &mut State, tx| {
                move_in(s);
                tx.animated();
            })
            .key("settings-import-everything")
    };
    let new = plan.parts().iter().any(|(part, _)| *part != Part::History) || plan.history_added > 0;
    let mut words = col().w_full().min_w(0.0).gap(4.0);
    let names: Vec<&str> = plan.spaces.iter().filter(|a| a.fresh).map(|a| a.name.as_str()).collect();
    if !names.is_empty() {
        let logins = if names.len() == 1 { "It has its own logins, so you sign in again there." } else { "Each has its own logins, so you sign in again there." };
        words = words.child(line(l, format!("{}: {}. {logins}", count(names.len(), "Space", "Spaces"), list(&names))).key("settings-import-plan-spaces"));
    }
    let rest_words: Vec<String> = plan.parts().into_iter().filter(|(part, _)| *part != Part::Spaces).map(|(_, words)| words).collect();
    if !rest_words.is_empty() {
        words = words.child(line(l, format!("{}.", rest_words.join(" · "))).key("settings-import-plan-parts"));
    }
    if !new && plan.removed + plan.elsewhere == 0 {
        words = words.child(line(l, "Everything is already here."));
    }
    let stays = match kind {
        BrowserKind::Safari => "Passwords, logins, extensions, open tabs, tab groups and other profiles",
        _ => "Passwords, logins and extensions",
    };
    words = words.children(left_behind(plan).map(|w| line(l, w))).child(line(l, format!("{stays} stay in {from}.")));
    let title = if new { format!("Everything from {from}") } else { format!("Nothing new from {from}") };
    // The button stands beside the title, in sight in the smallest window too.
    let head = row().w_full().min_w(0.0).gap(11.0).center_y()
        .child(icons::brand_el(icons::browser_pixels(kind), 34.0, 9.0))
        .child(text(title).font(l.font(14.0, 600.0)).color(l.foreground).wrap().grow(1.0).min_w(0.0))
        .child(button(new));
    let mut card = card.child(head).child(words);

    if !found.unread.is_empty() {
        card = card.child(unread(l, kind, &found.unread).key("settings-import-plan-unread"));
    }
    card = card.children(locked(l, kind, &found.locked));
    // One line of what stands in question, and the button that answers it the other way.
    let question = |words: String, label: &'static str, key: &'static str, answer: fn(&mut lointain_core::import::ImportBundle)| {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(line(l, words).grow(1.0).min_w(0.0)).child(
            Button::new(l, label)
                .small()
                .press(move |s: &mut State, tx| {
                    if let Some(Ok(found)) = &mut s.bookmark_import.found {
                        answer(found);
                    }
                    replan(s);
                    tx.animated();
                })
                .key(key),
        )
    };
    if plan.elsewhere > 0 {
        let names: Vec<&str> = plan.elsewhere_in.iter().map(String::as_str).collect();
        let one = plan.elsewhere == 1;
        let kept = format!("{} kept in {} already", count(plan.elsewhere, &format!("link from {from} is"), &format!("links from {from} are")), list(&names));
        card = card.child(if plan.elsewhere_stay {
            question(format!("{kept}, and {} not come again.", if one { "does" } else { "do" }), "Bring too", "settings-import-copies", |b| b.copies = Some(true))
        } else {
            question(format!("{kept}, and {} here too.", if one { "comes" } else { "come" }), "Leave out", "settings-import-copies", |b| b.copies = Some(false))
        });
    }
    if plan.removed > 0 {
        let words = count(plan.removed, "thing that came before was removed here, and stays away.", "things that came before were removed here, and stay away.");
        card = card.child(question(words, "Bring back", "settings-import-again-removed", |b| b.again = true));
    }
    // Only when something has no Space there: Arc's all have.
    if !found.home.is_empty() {
        let picked = match &st.rest {
            Some(Rest::In(id)) => id.0.to_string(),
            _ => NEW.to_string(),
        };
        let spaces = s.b.spaces.iter().filter(|sp| !sp.private).map(|sp| Choice::new(sp.id.0.to_string(), sp.name.clone()).dot(l.space_of(sp)));
        let known = st.origins.space(&s.b, &found.home.source);
        let new_space = known.is_none().then(|| Choice::new(NEW, format!("A new Space, {from}")));
        let control = Dropdown::new(l, "settings-import-rest", "Where it goes")
            .options(spaces.chain(new_space))
            .current(&picked)
            .menu_min_w(220.0)
            .open(&s.open_menu)
            .within("settings-root")
            .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
                if id == NEW {
                    s.bookmark_import.dest_new = true;
                    s.bookmark_import.dest_space = None;
                    replan(s);
                } else if let Some(id) = s.b.spaces.iter().map(|sp| sp.id).find(|sp| sp.0.to_string() == id) {
                    bookmark_import::select_dest_space(s, id);
                }
            });
        let crowd = match &st.rest {
            Some(Rest::In(id)) => plan.spaces.iter().find(|a| a.space == *id),
            _ => plan.spaces.first(),
        };
        let crowd = crowd.is_some_and(|a| a.folders > lointain_core::import::FOLDERS_IN_SIGHT);
        let before = known.and_then(|id| s.b.space(id)).filter(|sp| sp.id.0.to_string() != picked);
        let why = match before {
            Some(sp) => format!("It went into {} before. Only what is new goes here.", sp.name),
            None if known.is_some() => "Where it went before".to_string(),
            None if picked == NEW && crowd => "So many folders would push New tab out of sight in a Space you use.".to_string(),
            None if crowd => "So many folders push New tab out of sight there. A new Space keeps them apart.".to_string(),
            None if kind == BrowserKind::Safari => "Favorites, bookmarks and Reading List".to_string(),
            None => "Bookmarks, pins and tabs of its main profile".to_string(),
        };
        let words = col().grow(1.0).min_w(0.0).gap(2.0).child(text("Goes into").font(l.font(13.0, 600.0)).color(l.foreground)).child(line(l, why));
        let line = if narrow { col().w_full().gap(10.0).child(words).child(row().child(control)) } else { row().w_full().gap(12.0).center_y().child(words).child(control) };
        card = card.child(card::hairline(l)).child(line);
    }
    card
}

/// The choice that is no Space yet.
const NEW: &str = "new";

/// What the browser keeps from every other app. Trying again would not help.
fn locked(l: &Look, kind: BrowserKind, what: &[&'static str]) -> Option<El> {
    let from = kind.short();
    let way = if what.contains(&"bookmarks") { format!(" Export your bookmarks in {from}, and choose the file under Only bookmarks.") } else { String::new() };
    (!what.is_empty()).then(|| {
        Message::new(l, format!("{from} keeps its {} encrypted, so no other app can read them.{way}", list(what))).error(true).icon(&icons::LOCK).view().key("settings-import-locked")
    })
}

fn unread(l: &Look, kind: BrowserKind, what: &[&'static str]) -> El {
    let from = kind.short();
    Message::new(l, format!("The {} of {from} could not be read. Quit {from}, then try again.", list(what)))
        .error(true)
        .icon(&icons::ALERT)
        .action(
            Button::new(l, "Try again")
                .press(move |s: &mut State, tx| {
                    bookmark_import::select_browser(s, kind);
                    tx.animated();
                })
                .key("settings-import-again"),
        )
        .view()
}

// ---- After -------------------------------------------------------------------------------------

fn go(s: &mut State, space: SpaceId) {
    bookmark_import::close(s);
    migrate::go_and_offer(s, space);
}

/// The Spaces that came, each a way in, and where the rest is.
pub fn moved_view(s: &State, l: &Look, moved: &Moved, compact: bool) -> El {
    let from = moved.kind.short();
    let summary = &moved.summary;
    let pad = if compact { 14.0 } else { 18.0 };
    // One may have been let go of since.
    let came: Vec<_> = summary.spaces.iter().filter_map(|a| Some((a, s.b.space(a.space)?))).collect();
    let missing: Vec<&'static str> = moved.unread.iter().chain(&moved.locked).copied().collect();
    let title = match missing.as_slice() {
        [] => format!("Moved in from {from}"),
        what => format!("Moved in from {from}, without its {}", list(what)),
    };
    let subtitle = if came.is_empty() && summary.parts().is_empty() {
        format!("Everything from {from} was already here.")
    } else if came.is_empty() && summary.archived_added == 0 {
        "Nothing new for the sidebar.".to_string()
    } else if summary.already > 0 {
        format!("No page was opened. {} kept here before.", count(summary.already, "bookmark was", "bookmarks were"))
    } else {
        "No page was opened. A tab loads when you go to it.".to_string()
    };
    let mut out = col().key("settings-import-moved").w_full().min_w(0.0).gap(16.0);
    if !moved.unread.is_empty() {
        out = out.child(unread(l, moved.kind, &moved.unread).key("settings-import-moved-partial-note"));
    }
    out = out.children(locked(l, moved.kind, &moved.locked));
    out = out.child(
        col().w_full().min_w(0.0).gap(4.0)
            .child(text(title).font(l.font(21.0, 650.0).tracking(-0.5)).color(l.foreground).wrap())
            .child(line(l, subtitle)),
    );

    let entry = |mark: El, title: String, words: String| {
        row().w_full().min_w(0.0).gap(11.0).center_y().child(mark).child(
            col().grow(1.0).min_w(0.0).gap(2.0)
                .child(text(title).font(l.font(13.0, 600.0)).color(l.foreground).truncate())
                .child(text(words).font(l.font(12.0, 450.0)).color(l.muted_foreground).wrap()),
        )
    };
    if !came.is_empty() {
        let rows = came.iter().map(|(a, sp)| {
            let (id, name) = (sp.id, sp.name.clone());
            let dot = row().size(34.0, 34.0).center().radius(9.0).fill(l.muted).child(Dot::new(l, l.space_of(sp)).size(12.0).view());
            entry(dot, name.clone(), got(a)).child(
                Button::new(l, "Go there")
                    .small()
                    .press(move |s: &mut State, tx| {
                        go(s, id);
                        tx.animated();
                    })
                    .label(format!("Go to {name}"))
                    .key(format!("settings-import-go-{}", id.0)),
            )
        });
        out = out.child(Card::new(l).padding(pad).gap(12.0).view().key("settings-import-moved-list").children(card::divided(l, rows)));
        match came.iter().filter(|(a, _)| a.fresh).count() {
            0 => {}
            1 => out = out.child(line(l, "A Space is a dot at the bottom of the sidebar. It has its own logins: sign in once there.")),
            _ => out = out.child(line(l, "Spaces are the dots at the bottom of the sidebar. Each has its own logins: sign in once in each.")),
        }
    }
    let mut rest = Vec::new();
    if let Some(sp) = summary.archive_space.and_then(|id| s.b.space(id)) {
        rest.push(entry(tile_icon(l, &icons::ARCHIVE), count(summary.archived_added, "closed tab", "closed tabs"), format!("In the kept folder \u{201c}{from} Archive\u{201d} in {}", sp.name)));
    }
    if summary.history_added > 0 {
        rest.push(entry(tile_icon(l, &icons::HISTORY), count(summary.history_added, "page of history", "pages of history"), "In the command bar and on the History page".into()));
    }
    if summary.elsewhere_stay {
        let names: Vec<&str> = summary.elsewhere_in.iter().map(String::as_str).collect();
        rest.push(entry(
            tile_icon(l, &icons::COPY),
            format!("{} kept in {} already", count(summary.elsewhere, "link is", "links are"), list(&names)),
            "Not brought again. Move in once more to bring them too".into(),
        ));
    }
    if let Some(words) = left_behind(summary) {
        rest.push(entry(tile_icon(l, &icons::BOOKMARK), "Left behind".into(), words));
    }
    if !rest.is_empty() {
        out = out.child(Card::new(l).padding(pad).gap(12.0).view().key("settings-import-moved-rest").children(card::divided(l, rest)));
    }

    // The first Space that is not on screen already.
    let first = came.iter().find(|(a, _)| a.space != s.b.active_space).map(|(_, sp)| (sp.id, sp.name.clone()));
    let done = Button::new(l, "Done").primary_if(first.is_none()).press(|s: &mut State, tx| {
        bookmark_import::close(s);
        tx.animated();
    }).key("settings-import-moved-done");
    let first = first.map(|(id, name)| {
        Button::new(l, format!("Go to {name}")).primary().press(move |s: &mut State, tx| {
            go(s, id);
            tx.animated();
        }).key("settings-import-moved-go")
    });
    out.child(
        row().w_full().justify_end().flex_wrap().gap(8.0).pt(4.0)
            .child(Button::new(l, "Another browser").quiet().press(|s: &mut State, tx| {
                bookmark_import::open(s);
                tx.animated();
            }).key("settings-import-moved-more"))
            .children(migrate::can_take_back(s).then(|| {
                Button::new(l, "Undo").press(|s: &mut State, tx| {
                    take_back(s);
                    tx.animated();
                }).label("Undo the move. Your history stays").key("settings-import-moved-undo")
            }))
            .child(done)
            .children(first),
    )
}

// ---- Scenes ------------------------------------------------------------------------------------

/// Arc, read and not moved in yet: made up.
pub fn seed_demo_plan(s: &mut State) {
    use lointain_core::import::{ImportBundle, ImportedBookmark, ImportedGroup, ImportedHistory, ImportedSpace, ImportedTab};
    bookmark_import::seed_demo_preview(s);
    s.bookmark_import.only_bookmarks = false;
    s.bookmark_import.dest_space = None;
    s.bookmark_import.source = bookmark_import::ImportSource::Browser(BrowserKind::Arc);
    let link = |title: &str, folder: Option<&str>| ImportedBookmark {
        title: title.into(),
        url: format!("https://{}.example/", title.to_lowercase().replace(' ', "-")),
        folder: folder.map(str::to_string),
    };
    let tab = |title: &str| ImportedTab { title: title.into(), url: link(title, None).url };
    let pins = vec![link("Mail", None), link("Calendar", None), link("Notes", None), link("Music", None)];
    let own = |hex: &str| Some(lointain_core::SpaceColor::Own(hex.into()));
    let bundle = ImportBundle {
        spaces: vec![
            ImportedSpace {
                source: "arc/1".into(),
                name: "Studio".into(),
                colour: own("#E0708A"),
                pins: pins.clone(),
                kept: vec![link("Moodboard", None), link("Client portal", None)],
                bookmarks: vec![link("Type specimens", Some("Reference")), link("Grid systems", Some("Reference")), link("March invoice", Some("Invoices"))],
                tabs: vec![tab("Poster draft"), tab("Paper samples")],
                ..Default::default()
            },
            ImportedSpace {
                source: "arc/2".into(),
                name: "Kitchen".into(),
                colour: own("#5FA777"),
                pins,
                kept: vec![link("Sourdough", None)],
                groups: vec![ImportedGroup { name: "Sunday lunch".into(), colour: None, tabs: vec![tab("Braised leeks"), tab("Lemon tart")] }],
                ..Default::default()
            },
        ],
        history: (0..4210).map(|i| ImportedHistory { url: format!("https://visited.example/{i}"), title: format!("Page {i}"), visits: 1, last: 1_797_000_000 - i }).collect(),
        archive: (0..12).map(|i| tab(&format!("Closed {i}"))).collect(),
        archive_name: "Arc Archive",
        left_out: 2,
        ..Default::default()
    };
    s.bookmark_import.found = Some(Ok(bundle));
    replan(s);
}

/// The same, moved in.
pub fn seed_demo_moved(s: &mut State) {
    seed_demo_plan(s);
    move_in(s);
}

/// Arc once more: since the first move, one link was removed, another folder came up there, and its
/// links are kept in Work already.
pub fn seed_demo_again(s: &mut State) {
    use lointain_core::import::ImportedBookmark;
    seed_demo_plan(s);
    let Some(Ok(mut found)) = s.bookmark_import.found.clone() else { return };
    move_in(s);
    s.bookmark_import.moved = None;
    if let Some(&id) = s.b.tabs.iter().find(|(_, t)| t.title == "Moodboard").map(|(id, _)| id) {
        let _ = s.b.close_tab(id);
    }
    let work = s.b.spaces.iter().find(|sp| sp.name == "Work").map(|sp| sp.id);
    for i in 1..=4 {
        let link = ImportedBookmark { title: format!("Font foundry {i}"), url: format!("https://foundry{i}.example/"), folder: Some("Foundries".into()) };
        if let Some(work) = work {
            let _ = s.b.add_kept_link(work, &link.url, &link.title, None, None);
        }
        found.spaces[0].bookmarks.push(link);
    }
    s.bookmark_import.found = Some(Ok(found));
    replan(s);
}
