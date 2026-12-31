//! The component stories (`scripts/components.sh`, `lointain --playground`): one component at a
//! time on a plain stage, its variants beside it, and controls that change it live. Components
//! only, never a whole screen: the paths through the screens are the board's
//! (`design/journeys.toml`). A story calls the function the browser itself draws with, so it
//! cannot drift from it. Stories are grouped by what a component is, never by where it shows:
//! the same button is in a dialog, in Settings and in the bar. A development tool: only in `tooling` builds.

use crate::look::Text;
use lointain_core::theme::{self, Theme};
use lointain_ui::button::{Button, IconButton, Size, Variant};
use lointain_ui::color_picker::{ColorPicker, Picked, Swatch};
use lointain_ui::behaviour::MENUS;
use lointain_ui::dropdown::{Choice, Dropdown, OpenMenu};
use lointain_ui::field::{Field, TextArea};
use lointain_ui::horizontal_list::{Fit, HorizontalList, ListScroll};
use lointain_ui::folder_row::{self, FolderRow};
use lointain_ui::pin_tile::PinTile;
use lointain_ui::result_row::ResultRow;
use lointain_ui::space_dot::{SPACE_SIDE, SpaceDot};
use lointain_ui::tab_row::{self, TabRow};
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::{Look, bar, icons, sidebar};
use rune::{App, AppSpec, Cx, El, Icon, Playground, Story, TextEdit, Tx, col, el, icon, row, text};
use rune_knobs::{Group, Knob, Knobs, Style};


// ---- The playground -----------------------------------------------------------------------------

/// An app of nothing but the stories: no browser state behind them, so no scenes in the list.
pub fn app() -> App<()> {
    App::new(AppSpec::new("Lointain components", (1180.0, 760.0), || (), |_, _| el())).playground(playground())
}

fn playground() -> Playground<()> {
    Playground::<()>::new()
        .story(glyphs())
        .story(button())
        .story(icon_button())
        .story(switch())
        .story(segmented())
        .story(dropdown())
        .story(field())
        .story(text_area())
        .story(color_picker())
        .story(swatch())
        .story(tab_row())
        .story(folder())
        .story(result_row())
        .story(tile())
        .story(horizontal_list())
        .story(key_caps())
}

// ---- What every story shares --------------------------------------------------------------------

const LOOK: Knob = Knob::choice("Look", &["Air", "Private Night", "Air in the dark"], 0).about("The browser's look, light or dark, or private browsing's.");
const SPACE: Knob = Knob::choice("Space", &theme::SPACE_NAMES, theme::DEFAULT_SPACE_HUE).about("The Space's colour, which tints the frame on Air.");
const AROUND: Group = Group::new("Around it", "around", &[LOOK, SPACE]);

/// A story's state: its controls, and what pressing the component changed.
#[derive(Default)]
struct Shown {
    knobs: Knobs,
    title: &'static str,
    picked: &'static str,
    menu: OpenMenu,
    typed: TextEdit,
    colour: Picked,
    list: ListScroll,
}

impl Shown {
    fn new(title: &'static str) -> Shown {
        Shown { title, ..Shown::default() }
    }

    fn pick(&self, k: &Knob) -> usize {
        self.knobs.get(k).round() as usize
    }

    fn on(&self, k: &Knob) -> bool {
        self.knobs.get(k) > 0.5
    }

    fn theme(&self) -> Theme {
        let air = Theme::default_theme();
        match self.pick(&LOOK) {
            1 => crate::private::night(&air),
            2 => Theme::dark_theme(),
            _ => air,
        }
    }

    fn look(&self) -> Look {
        let t = self.theme();
        let hue = if t.is_private_night() { 0 } else { self.pick(&SPACE) };
        let space = t.space_color(hue).to_string();
        Look::new(&t, &space)
    }
}

fn story(name: &'static str, title: &'static str, groups: &'static [Group], view: fn(&Shown, &Look) -> El) -> Story<Shown> {
    Story::new(name, move || Shown::new(title), move |s: &Shown, _: &mut Cx<Shown>| view(s, &s.look()))
        .side_keys(move |s, active, _| rune_knobs::inline(&s.knobs, groups, Style::dark(), |s: &mut Shown| &mut s.knobs, active), rune_knobs::side_key(groups, |s: &mut Shown| &mut s.knobs))
}

/// A variant that sets one control.
fn set(k: &'static Knob, v: usize) -> impl Fn(&mut Shown) + 'static {
    move |s| s.knobs.set(k, v as f32)
}

/// The component in the middle of the stage, `w` wide, straight on the surface it has in the
/// browser: the whole stage takes that colour, so nothing else is seen behind it.
fn on(surface: rune::Color, w: f32, child: El) -> El {
    row().key("stage").w_full().h_full().center().fill(surface).child(col().key("component").w(w).shrink_by(0.0).child(child))
}

// ---- Lists ------------------------------------------------------------------------------------

const YES_NO: &[&str] = &["No", "Yes"];
const WIDTH: Knob = Knob::new("Width", 120.0, 360.0, 232.0).step(4.0);
const FILL: Knob = Knob::choice("State", &["At rest", "Active", "Menu open", "Previewed"], 0);
const KEYS_ON: Knob = Knob::choice("Has the keys", YES_NO, 0);
const NO_PAGE: Knob = Knob::choice("Asleep", YES_NO, 0);

fn horizontal_list() -> Story<Shown> {
    const ITEMS: Knob = Knob::new("Items", 1.0, 30.0, 10.0).step(1.0);
    const ROOM: Knob = Knob::new("Room", 80.0, 360.0, 160.0).step(4.0);
    const GAP: Knob = Knob::new("Gap", 0.0, 12.0, 0.0).step(1.0);
    const GROUPS: &[Group] = &[Group::new("Horizontal list", "horizontal-list", &[ITEMS, ROOM, GAP]), AROUND];
    fn fit(s: &Shown) -> Fit {
        Fit::with_arrows(s.pick(&ITEMS), s.knobs.get(&ROOM), SPACE_SIDE, s.knobs.get(&GAP))
    }
    story("Lists/Horizontal list", "", GROUPS, |s, l| {
        let dots = (0..s.pick(&ITEMS)).map(|i| SpaceDot::new(l, lointain_ui::color(l.t.space_color(i))).view().key(format!("dot-{i}")));
        let live = HorizontalList::new(l, "list", "dots", fit(s), &s.list).items(dots).on_move(|s: &mut Shown, what, tx| {
            let fit = fit(s);
            s.list.go(fit, what, false, tx)
        });
        on(l.sidebar, 360.0, row().center().child(live))
    })
    .variant("Everything fits", set(&ITEMS, 4))
    .variant("Private Night", set(&LOOK, 1))
    .variant("In the dark", set(&LOOK, 2))
}

fn tab_row() -> Story<Shown> {
    const GROUPS: &[Group] = &[Group::new("Tab row", "tab-row", &[FILL, KEYS_ON, NO_PAGE, WIDTH]), AROUND];
    story("Lists/Tab row", "Rust async book", GROUPS, |s, l| {
        let state = s.pick(&FILL);
        let active = state == 1;
        let line = TabRow::new(l).active(active).chosen(state == 2).previewed(state == 3).asleep(s.on(&NO_PAGE) && !active).has_keys(s.on(&KEYS_ON));
        let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
        let r = line.view([line.title(icon, s.title), line.close()]);
        on(l.sidebar, s.knobs.get(&WIDTH), r)
    })
    .variant("At rest", |_| {})
    .variant("Active", set(&FILL, 1))
    .variant("Has the keys", set(&KEYS_ON, 1))
    .variant("Asleep", set(&NO_PAGE, 1))
    .variant("Long title", |s| s.title = "Asynchronous Programming in Rust, the whole book on one page")
    .variant("Private", |s| {
        s.knobs.set(&LOOK, 1.0);
        s.knobs.set(&KEYS_ON, 1.0);
    })
}

fn folder() -> Story<Shown> {
    const HEADER: Knob = Knob::choice("State", &["At rest", "Pointed at", "Menu open"], 0);
    const OPEN: Knob = Knob::choice("Open", YES_NO, 0);
    const TABS: Knob = Knob::new("Tabs", 0.0, 5.0, 3.0).step(1.0);
    const N: [&str; 7] = theme::SPACE_NAMES;
    const OWN: Knob = Knob::choice("Own colour", &["None", N[0], N[1], N[2], N[3], N[4], N[5], N[6]], 0).about("A folder with none takes the sidebar's own ink.");
    const GROUPS: &[Group] = &[Group::new("Folder", "folder", &[OPEN, TABS, HEADER, OWN, KEYS_ON, WIDTH]), AROUND];
    const PAGES: [&str; 5] = ["Mushroom risotto", "Focaccia, slowly", "Seasonal vegetables in June", "Knife skills", "Sourdough starter"];
    story("Lists/Folder", "Recipes", GROUPS, |s, l| {
        let t = s.theme();
        let (open, state) = (s.on(&OPEN), s.pick(&HEADER));
        let pages = &PAGES[..s.pick(&TABS)];
        let own = s.pick(&OWN).checked_sub(1).map(|hue| lointain_ui::color(t.space_color(hue)));
        let line = FolderRow::new(l).colour(own).open(open).pointed(state == 1).chosen(state == 2).has_keys(s.on(&KEYS_ON));
        let shown = folder_row::peek_shown(s.title, pages.len(), s.knobs.get(&WIDTH));
        let icons = pages[..shown].iter().map(|p| folder_row::page_letter(l, p, l.space, folder_row::PEEK_ICON));
        let header = line.view([line.name(s.title), line.more(), line.peek(icons, pages.len() - shown)]);
        let fold = move |s: &mut Shown, _: &mut Tx| s.knobs.set(&OPEN, if open { 0.0 } else { 1.0 });
        let header = header.key("folder").role("button").label(s.title).expanded(open).on_press(fold);

        let page = |title: &&str| {
            let tab = TabRow::new(l);
            let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
            tab_row::cell(tab.view([tab.title(icon, *title)]), false, true)
        };
        let block = col().w_full().child(tab_row::cell(header, false, false));
        let block = match (open, pages.is_empty()) {
            (false, _) => block,
            (true, true) => block.child(line.empty()),
            (true, false) => block.child(line.tabs(pages.iter().map(page).collect())),
        };
        on(l.sidebar, s.knobs.get(&WIDTH), block)
    })
    .variant("Closed", |_| {})
    .variant("Open", set(&OPEN, 1))
    .variant("Empty", |s| {
        s.knobs.set(&OPEN, 1.0);
        s.knobs.set(&TABS, 0.0);
    })
    .variant("Own colour", |s| {
        s.knobs.set(&OPEN, 1.0);
        s.knobs.set(&OWN, 3.0);
    })
    .variant("Pointed at", set(&HEADER, 1))
    .variant("Menu open", set(&HEADER, 2))
    .variant("Has the keys", set(&KEYS_ON, 1))
    .variant("Long name", |s| s.title = "Recipes to try once the kitchen is finished")
    .variant("Private", |s| {
        s.knobs.set(&LOOK, 1.0);
        s.knobs.set(&OPEN, 1.0);
        s.knobs.set(&KEYS_ON, 1.0);
    })
}

fn tile() -> Story<Shown> {
    const TILE: Knob = Knob::choice("State", &["At rest", "Active", "Menu open", "No page"], 0);
    const GROUPS: &[Group] = &[Group::new("Tile", "pinned-tile", &[TILE, KEYS_ON]), AROUND];
    story("Lists/Tile", "", GROUPS, |s, l| {
        let state = s.pick(&TILE);
        let look = PinTile::new(l).active(state == 1).chosen(state == 2).asleep(state == 3).has_keys(s.on(&KEYS_ON)).private(l.dark && !l.deep);
        let tile = look.view([look.icon(icon(&icons::GLOBE, 20.0).color(l.muted_foreground))]);
        on(l.sidebar, 72.0, tile)
    })
    .variant("At rest", |_| {})
    .variant("Active", set(&TILE, 1))
    .variant("Menu open", set(&TILE, 2))
    .variant("No page", set(&TILE, 3))
}

// ---- Rows of results and key caps --------------------------------------------------------------------------------

const SELECTED: Knob = Knob::choice("Selected", YES_NO, 0);

fn result_row() -> Story<Shown> {
    const DANGER: Knob = Knob::choice("Destructive", YES_NO, 0);
    const BAR_W: Knob = Knob::new("Width", 320.0, 720.0, 560.0).step(10.0);
    const GROUPS: &[Group] = &[Group::new("Result row", "result-row", &[SELECTED, DANGER, BAR_W]), AROUND];
    story("Lists/Result row", "Rust async book", GROUPS, |s, l| {
        let (selected, danger) = (s.on(&SELECTED), s.on(&DANGER));
        let tint = if danger { l.danger_tone().ink } else { l.muted_foreground };
        let (glyph, title, detail, verb) = if danger { (&icons::TRASH, "Delete space", "", "Run command") } else { (&icons::GLOBE, s.title, "rust-lang.github.io", "Switch") };
        let r = ResultRow::new(l, title).selected(selected).danger(danger).number(Some(3));
        let r = r.view([r.lead(icon(glyph, 16.0).color(tint)), r.words(detail), r.digit(), r.action(verb, None)]);
        on(l.card, s.knobs.get(&BAR_W), r)
    })
    .variant("Unselected", |_| {})
    .variant("Selected", set(&SELECTED, 1))
    .variant("Destructive", |s| {
        s.knobs.set(&SELECTED, 1.0);
        s.knobs.set(&DANGER, 1.0);
    })
    .variant("Long title", |s| s.title = "Asynchronous Programming in Rust, the whole book on one page, with every chapter")
}

fn key_caps() -> Story<Shown> {
    const GROUPS: &[Group] = &[AROUND];
    story("Labels/Key cap", "", GROUPS, |_, l| {
        let caps = row().gap(8.0).center_y().child(bar::key_cap(l, "esc")).child(bar::key_cap(l, "⌘T")).child(bar::return_cap(l, false, None)).child(bar::return_cap(l, true, None));
        on(l.card, 240.0, col().gap(18.0).child(caps).child(bar::hint(l, "⌥↵", "Ask your agent")).child(sidebar::key_hint(l, "↑↓", "Move")))
    })
}

// ---- Actions and inputs -----------------------------------------------------------------------------------

fn switch() -> Story<Shown> {
    const ON: Knob = Knob::choice("On", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Switch", "switch", &[ON]), AROUND];
    story("Inputs/Switch", "", GROUPS, |s, l| {
        let is_on = s.on(&ON);
        let flip = move |s: &mut Shown, _: &mut Tx| s.knobs.set(&ON, if is_on { 0.0 } else { 1.0 });
        on(l.background, 80.0, row().center().child(Switch::new(l, "A setting").on(is_on).press(flip).key("switch")))
    })
    .variant("Off", |_| {})
    .variant("On", set(&ON, 1))
}

fn button() -> Story<Shown> {
    const SIZE: Knob = Knob::choice("Size", &["Small", "Medium", "Large"], 1);
    const VARIANT: Knob = Knob::choice("Variant", &["Primary", "Secondary", "Quiet"], 1);
    const DANGER: Knob = Knob::choice("Destructive", YES_NO, 0);
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const ICON: Knob = Knob::choice("Icon", YES_NO, 0);
    const KEYS: Knob = Knob::choice("Shortcut", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Button", "button", &[SIZE, VARIANT, DANGER, ICON, KEYS, SELECTED, OFF]), AROUND];
    story("Actions/Button", "Save", GROUPS, |s, l| {
        let mut b = Button::new(l, s.title)
            .size([Size::Small, Size::Medium, Size::Large][s.pick(&SIZE)])
            .variant([Variant::Primary, Variant::Secondary, Variant::Quiet][s.pick(&VARIANT)])
            .selected(s.on(&SELECTED))
            .disabled(s.on(&OFF));
        if s.on(&DANGER) {
            b = b.danger();
        }
        if s.on(&ICON) {
            b = b.icon(if s.on(&DANGER) { &icons::TRASH } else { &icons::COPY });
        }
        if s.on(&KEYS) {
            b = b.keys("⇧⌘C");
        }
        on(l.card, 220.0, row().center().child(b.press(|_: &mut Shown, _| {}).key("button")))
    })
    .variant("Primary", set(&VARIANT, 0))
    .variant("Secondary", |_| {})
    .variant("Quiet", set(&VARIANT, 2))
    .variant("Destructive", |s| {
        s.title = "Delete";
        s.knobs.set(&VARIANT, 0.0);
        s.knobs.set(&DANGER, 1.0);
    })
    .variant("Leads to destructive", |s| {
        s.title = "Reset…";
        s.knobs.set(&DANGER, 1.0);
    })
    .variant("With a shortcut", |s| {
        s.title = "Copy link";
        s.knobs.set(&ICON, 1.0);
        s.knobs.set(&KEYS, 1.0);
        s.knobs.set(&SELECTED, 1.0);
    })
    .variant("Disabled", |s| {
        s.knobs.set(&VARIANT, 0.0);
        s.knobs.set(&OFF, 1.0);
    })
    .variant("Private", |s| {
        s.knobs.set(&LOOK, 1.0);
        s.knobs.set(&VARIANT, 0.0);
    })
}

fn icon_button() -> Story<Shown> {
    const SIZE: Knob = Knob::choice("Size", &["Small", "Normal"], 1);
    const VARIANT: Knob = Knob::choice("Variant", &["Primary", "Secondary", "Quiet"], 2);
    const OPEN: Knob = Knob::choice("Open", YES_NO, 0);
    const DANGER: Knob = Knob::choice("Destructive", YES_NO, 0);
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Icon button", "icon-button", &[SIZE, VARIANT, OPEN, DANGER, OFF]), AROUND];
    story("Actions/Icon button", "", GROUPS, |s, l| {
        let variant = [Variant::Primary, Variant::Secondary, Variant::Quiet][s.pick(&VARIANT)];
        let one = |glyph: &'static Icon, label: &'static str| {
            let mut b = IconButton::new(l, glyph, label).variant(variant).open(s.on(&OPEN)).disabled(s.on(&OFF));
            if s.pick(&SIZE) == 0 {
                b = b.small();
            }
            if s.on(&DANGER) {
                b = b.danger();
            }
            b.press(|_: &mut Shown, _| {})
        };
        let all = if s.on(&DANGER) {
            row().child(one(&icons::TRASH, "Delete"))
        } else {
            row().gap(6.0).child(one(&icons::BACK, "Back")).child(one(&icons::RELOAD, "Reload")).child(one(&icons::SETTINGS, "Settings")).child(one(&icons::CLOSE, "Close"))
        };
        on(l.card, 160.0, all.center())
    })
    .variant("Quiet", |_| {})
    .variant("Secondary", set(&VARIANT, 1))
    .variant("Primary", set(&VARIANT, 0))
    .variant("Small", set(&SIZE, 0))
    .variant("Open", set(&OPEN, 1))
    .variant("Destructive", set(&DANGER, 1))
    .variant("Disabled", set(&OFF, 1))
    .variant("Private", |s| {
        s.knobs.set(&LOOK, 1.0);
        s.knobs.set(&VARIANT, 1.0);
    })
}

fn segmented() -> Story<Shown> {
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Segmented control", "segmented", &[OFF]), AROUND];
    story("Inputs/Segmented control", "", GROUPS, |s, l| {
        let options = [("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")].map(|(v, n)| (v, n.to_string()));
        let current = if s.picked.is_empty() { "medium" } else { s.picked };
        let pick = |s: &mut Shown, v: &'static str, _: &mut Tx| s.picked = v;
        on(l.background, 300.0, row().center().child(Segmented::new(l, "level").options(options.clone()).current(current).disabled(s.on(&OFF)).pick(pick)))
    })
    .variant("In use", |_| {})
    .variant("Disabled", set(&OFF, 1))
}

fn dropdown() -> Story<Shown> {
    const SIZE: Knob = Knob::choice("Size", &["Small", "Medium"], 1);
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Dropdown", "dropdown", &[SIZE, OFF]), AROUND];
    const SPACES: [(&str, &str, &str); 3] = [("personal", "Personal", "#C8C8C8"), ("work", "Work", "#F2B8C6"), ("trips", "Italy trip", "#9BD0A8")];
    story("Inputs/Dropdown", "", GROUPS, |s, l| {
        let size = if s.pick(&SIZE) == 0 { Size::Small } else { Size::Medium };
        let live = Dropdown::new(l, "space", "Space")
            .options(SPACES.map(|(v, w, c)| Choice::new(v, w).dot(lointain_ui::color(c))))
            .current(if s.picked.is_empty() { "personal" } else { s.picked })
            .size(size)
            .disabled(s.on(&OFF))
            .open(&s.menu)
            .pick(|s: &mut Shown| &mut s.menu, |s: &mut Shown, v, _| s.picked = SPACES.iter().find(|x| x.0 == v).map_or("", |x| x.0));
        on(l.background, 300.0, row().center().child(live)).overlay_target(MENUS)
    })
    .variant("Small", set(&SIZE, 0))
    .variant("Disabled", set(&OFF, 1))
}

fn field() -> Story<Shown> {
    const SIZE: Knob = Knob::choice("Size", &["Small", "Medium"], 1);
    const ICON: Knob = Knob::choice("Icon", YES_NO, 0);
    const ERROR: Knob = Knob::choice("Error", YES_NO, 0);
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Text field", "field", &[SIZE, ICON, ERROR, OFF]), AROUND];
    story("Inputs/Text field", "", GROUPS, |s, l| {
        let size = if s.pick(&SIZE) == 0 { Size::Small } else { Size::Medium };
        let mut f = Field::new(l, "field", "Space name", &s.typed).placeholder("Italy trip").size(size).error(s.on(&ERROR)).disabled(s.on(&OFF));
        if s.on(&ICON) {
            f = f.icon(&icons::SEARCH);
        }
        on(l.background, 300.0, row().center().child(f.edit(|s: &mut Shown| &mut s.typed).w(220.0)))
    })
    .variant("With an icon", set(&ICON, 1))
    .variant("Error", set(&ERROR, 1))
    .variant("Disabled", set(&OFF, 1))
}

fn text_area() -> Story<Shown> {
    const LINES: Knob = Knob::choice("Lines", &["3", "5"], 0);
    const ERROR: Knob = Knob::choice("Error", YES_NO, 0);
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Text area", "text-area", &[LINES, ERROR, OFF]), AROUND];
    story("Inputs/Text area", "", GROUPS, |s, l| {
        let lines = if s.pick(&LINES) == 0 { 3 } else { 5 };
        let a = TextArea::new(l, "text-area", "Your words", &s.typed)
            .placeholder("What happened?")
            .lines(lines)
            .error(s.on(&ERROR))
            .disabled(s.on(&OFF));
        on(l.background, 320.0, row().center().child(a.edit(|s: &mut Shown| &mut s.typed).w(280.0)))
    })
    .variant("Five lines", set(&LINES, 1))
    .variant("Error", set(&ERROR, 1))
    .variant("Disabled", set(&OFF, 1))
}

fn color_picker() -> Story<Shown> {
    const APPLY: Knob = Knob::choice("Apply", YES_NO, 1);
    const OFF: Knob = Knob::choice("Disabled", YES_NO, 0);
    const PICKER_W: Knob = Knob::new("Width", 180.0, 320.0, 230.0).step(10.0);
    const GROUPS: &[Group] = &[Group::new("Colour picker", "color-picker", &[APPLY, PICKER_W, OFF]), AROUND];
    story("Inputs/Colour picker", "", GROUPS, |s, l| {
        let mut c = ColorPicker::new(l, "colour", "Colour", &s.colour).width(s.knobs.get(&PICKER_W)).disabled(s.on(&OFF));
        if s.on(&APPLY) {
            c = c.apply("Apply", |_: &mut Shown, _, _| {});
        }
        on(l.card, s.knobs.get(&PICKER_W), c.edit(|s: &mut Shown| &mut s.colour))
    })
    .variant("Grey", |_| {})
    .variant("Blue", |s| _ = s.colour.set("#3B82F6"))
    .variant("Applies at once", set(&APPLY, 0))
    .variant("Not a colour", |s| {
        s.colour.typed = TextEdit::new("#12");
        s.colour.error = true;
    })
    .variant("Disabled", set(&OFF, 1))
    .variant("Private", |s| {
        s.knobs.set(&LOOK, 1.0);
        s.colour.set("#F2A65A");
    })
}

fn swatch() -> Story<Shown> {
    const LARGE: Knob = Knob::choice("Large", YES_NO, 0);
    const NAMED: Knob = Knob::choice("Named", YES_NO, 0);
    const PICKED: Knob = Knob::choice("Picked", YES_NO, 0);
    const ANY: Knob = Knob::choice("Any colour", YES_NO, 0);
    const OPEN: Knob = Knob::choice("Open", YES_NO, 0);
    const GROUPS: &[Group] = &[Group::new("Swatch", "swatch", &[PICKED, LARGE, NAMED, ANY, OPEN]), AROUND];
    story("Inputs/Swatch", "", GROUPS, |s, l| {
        let picked = s.on(&PICKED);
        let flip = move |s: &mut Shown, _: &mut Tx| s.knobs.set(&PICKED, if picked { 0.0 } else { 1.0 });
        on(l.card, 120.0, row().center().child(Swatch::new(l, "Colour", l.space).large(s.on(&LARGE)).named(s.on(&NAMED)).on(picked).any(s.on(&ANY)).open(s.on(&OPEN)).press(flip).key("swatch")))
    })
    .variant("At rest", set(&SPACE, 0))
    .variant("Picked", |s| {
        s.knobs.set(&SPACE, 0.0);
        s.knobs.set(&PICKED, 1.0);
    })
    .variant("Large", |s| {
        s.knobs.set(&LARGE, 1.0);
        s.knobs.set(&PICKED, 1.0);
    })
    .variant("Named", |s| {
        s.knobs.set(&NAMED, 1.0);
        s.knobs.set(&PICKED, 1.0);
    })
    .variant("Grey, picked", set(&PICKED, 1))
    .variant("Any colour", set(&ANY, 1))
    .variant("Picker open", |s| {
        s.knobs.set(&ANY, 1.0);
        s.knobs.set(&OPEN, 1.0);
    })
}

// ---- Foundations --------------------------------------------------------------------------------

fn glyphs() -> Story<Shown> {
    const SIZE: Knob = Knob::new("Size", 12.0, 32.0, 20.0).step(1.0);
    const GROUPS: &[Group] = &[Group::new("Icons", "icons", &[SIZE]), AROUND];
    static SHOWN: &[(&str, &Icon)] = &[
        ("Back", &icons::BACK),
        ("Forward", &icons::FORWARD),
        ("Reload", &icons::RELOAD),
        ("Close", &icons::CLOSE),
        ("Plus", &icons::PLUS),
        ("Search", &icons::SEARCH),
        ("Lock", &icons::LOCK),
        ("Globe", &icons::GLOBE),
        ("Keep", &icons::BOOKMARK),
        ("Kept", &icons::BOOKMARK_FILLED),
        ("Folder", &icons::FOLDER),
        ("Space", &icons::SPACE),
        ("Sidebar", &icons::SIDEBAR),
        ("Split", &icons::SPLIT),
        ("Spark", &icons::SPARK),
        ("Private", &icons::MASK),
        ("Let go", &icons::ARCHIVE),
        ("Delete", &icons::TRASH),
        ("Download", &icons::DOWNLOAD),
        ("Settings", &icons::SETTINGS),
    ];
    story("Foundations/Icons", "", GROUPS, |s, l| {
        let size = s.knobs.get(&SIZE);
        let cell = |&(name, glyph): &(&str, &'static Icon)| {
            col().w(72.0).gap(8.0).center().child(icon(glyph, size).color(l.foreground)).child(text(name.to_string()).font(l.font(Text::Note, 450.0)).color(l.muted_foreground))
        };
        on(l.sidebar, 360.0, SHOWN.chunks(5).fold(col().gap(20.0), |c, five| c.child(five.iter().fold(row(), |r, g| r.child(cell(g))))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Env;
    use rune::playground::Kind;

    /// Every story and its variants, read from the playground, so a new one joins by itself.
    fn stories() -> Vec<(&'static str, Vec<&'static str>)> {
        playground().inner_mut().pages.iter().map(|p| (p.name, match &p.kind {
            Kind::Own(story) => story.variants(),
            Kind::Live(_) => Vec::new(),
        })).collect()
    }

    #[test]
    fn every_variant_of_every_story_draws_its_component() {
        let mut rt = app().headless_runtime((1180.0, 760.0), Env::new(true, 1.0));
        for (name, variants) in stories() {
            let looks = if variants.is_empty() { vec![None] } else { variants.into_iter().map(Some).collect() };
            for variant in looks {
                rt.open_playground(name, variant);
                rt.frame(1.0 / 60.0);
                let name = format!("{name}, {}", variant.unwrap_or("its only look"));
                let drawn = rt.playground_element("component").unwrap_or_else(|| panic!("{name}: draws nothing"));
                let [_, _, w, h] = drawn.rect;
                assert!(w > 0.0 && h > 0.0, "{name}: draws its component: {w}×{h}");
                assert!(w < 640.0 && h < 400.0, "{name}: keeps its own size instead of filling the stage: {w}×{h}");
            }
        }
    }

    #[test]
    fn a_control_changes_the_component() {
        let mut rt = app().headless_runtime((1180.0, 760.0), Env::new(true, 1.0));
        rt.open_playground("Lists/Tab row", None);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.playground_element("component").unwrap().rect[2], 232.0, "the Width control's own value");
        rt.open_playground("Inputs/Switch", None);
        rt.frame(1.0 / 60.0);
        rt.click("switch");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.playground_state::<Shown>().unwrap().knobs.values.get("On"), Some(&1.0), "pressing the switch moves its control");
        rt.open_playground("Lists/Folder", None);
        rt.frame(1.0 / 60.0);
        let closed = rt.playground_element("component").unwrap().rect[3];
        rt.click("folder");
        rt.frame(1.0 / 60.0);
        assert!(rt.playground_element("component").unwrap().rect[3] > closed, "pressing the folder shows its tabs");
    }
}
