# Shared components (`crates/ui`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder.

- **A component is a UI piece reused across the project.** Some are made from several smaller ones, with states and keys of their own, such as the command bar and the sidebar: the docs group them under "Full examples". A piece used in one place only is not a component: it stays in its view and needs no docs page.
- **It is made in three layers,** each of which knows nothing of the next. Read "How a component is made" below before adding one or an option to one.
- **A new shared component** needs a page in `crates/docs/src/pages.rs` with its examples, in the same change; a new public function that draws a piece of one goes in a page's `pieces` or in an example. `every_component_in_the_code_has_its_docs` (`crates/docs/src/lib.rs`, in the `test` check a pull request needs) reads `crates/ui` and fails on one without: `cargo test -p lointain-docs`. A changed option needs nothing: its page reads the code. Components are named for what they are, never for where they show.
- **It also needs a preview and a behaviour test,** in the same change: `crates/docs/AGENTS.md`.
- **Two looks are dark, and they are not alike.** `Look::dark` is true for both. `Look::deep` is Air in the dark, which takes the Space's colour: use `l.surface`, `l.card`, `l.wash`, `l.lift` and `l.quiet`. Private Night is the same rules in its own violet, under the same names, so a view seldom asks which look it is. A pale wash lightens a dark colour fast, so check quiet words on it: `cargo test -p lointain --test ui_flows -- dark::` reads every scene.
- **A colour is worked out, never written.** `derive` (`crates/core/src/derive.rs`) makes every colour, edge and shadow from the inputs in `defaults/themes/air.toml` (the private colour, the hues that mean something, and a few numbers each for the light, the dark and private browsing's night) and the Space's picked colour. A view reads one from `Look` by what it is for (`l.danger_ink`, `l.border_float`, `.shade(l.shadow_dialog)`), at another strength with `.alpha(..)`, and never writes a hex, `Color::WHITE` or `Color::BLACK`: `views_name_no_colour_of_their_own` (`src/lib.rs`) fails on one, and its `ALLOW` holds the few that are not ours to choose.
  - **To change the look,** change an input, or a rule when it is the rule that is wrong. Never set one look's colour by hand: a rule that needs `if light` twice is two rules.
  - **To add a role** (first look for one that fits: two greys a hair apart are one grey): its name and what it is for in `tokens!`, its rule in `derive`, its field in `Look`, its `build` and its fingerprint. `every_colour_is_drawn` fails on one nothing draws. Words and signs take a contrast (`words`, `sign`), grounds a step from the page (`ground`), lit rows a `wash`, so the dark follows by itself.
  - **Then** write the web pages' copy: `LOINTAIN_WRITE_CSS=1 cargo test -p lointain-core theme_css`. There a role is a property, `var(--danger-ink)`, `var(--shadow-float)`. The docs' Colour and Shape pages show it by themselves.
- **One component on its own** (`crates/app/src/stories.rs`): `scripts/components.sh --snap [DIR]` draws every story and variant as a PNG, no focus (`target/debug/lointain --playground "Actions/Button" --variant Primary --snap out.png --crop component` for one); without `--snap` it opens a window with live controls, for a person. Components only, never a whole screen, and a story calls the function the browser draws with, never a copy of it. Its tests need `cargo test -p lointain --features tooling --lib stories`.

## How a component is made

1. **Behaviour** (`src/behaviour/`): what a key or a press means, with no colour, font or size. It is built on `rune-headless`, Rune's own behaviours with no look, so look there first for a new one (`opensrc path anomalyco/rune`, `crates/rune-headless`).
   - `ListKeys` for the keys of a list that floats. Never write `Key::Down` for one again: build a `List` (`menu`, `pull_down` or `options`) and act on the `Hit` it answers. Give the same `List` to the `Menu` that draws it: what a row says, and whether it can be picked, is said there once. Return `false` for `Hit::Nothing`, so a shortcut goes on to the browser. **A new menu takes Escape with ⌘, ⌥ or ⌃ held, and no other key** (`is_chord(ev) && ev.key != Key::Escape` returns `false` first): the ones that take more keep what they always took, each with its line before `press`.
   - `Popup` for a card placed by an element, as a dropdown's menu is. The tab and page menus, the Back and Forward list and the site's permissions place themselves, by a rectangle or a point that comes from outside the window they are drawn in.
2. **Look** (the component's file): the parts. A component told its state once hands out parts that read it, as `TabRow` does: `row.view([row.title(..), row.mark(), row.close()])`. Its state is made of facts about the thing (it is on screen, it is kept, a tab is held over it), never of colours: no public function of one takes an ink, a fill or an edge, but for the colour a person chose (a Space's, a folder's). So no two parts can disagree, and a new state is worked out in one place.
3. **Screen** (`crates/app`, `site`, `crates/docs`): which parts, in which order, their keys and labels, and what a press does to its own state.

**Which form a component takes:**

| It is | Its form | Such as |
|---|---|---|
| one small control | options on a builder, ended by `press`, `pick` or `view` | `Button`, `Switch`, `Badge`, `MenuItem` |
| a place for other things | named slots that take an `El` | `Card`, `Dialog`, `Popover`, `Sidebar`, `CommandBar`, `Wizard` |
| several pieces that follow one state | parts from one value | `TabRow`, `FolderRow`, `PinTile`, `SpaceDot`, `ResultRow`, `BarParts`, `AgentCard` |
| a piece that depends on nothing but the look | a function | `bar::hint`, `sidebar::rule`, `menu::line` |

**An option or a part?** A fact about the thing that more than one part follows is an option. Something put in it is a part, and one that only a single caller has, such as the bin on a row of the shelf, is that caller's own `El` in the list. Every part that goes in `view` returns `Option<El>` and decides by itself whether it shows, so a caller gives it every time and never tests the state again. One with a place of its own, such as a folder's `tabs`, returns an `El`. What the row says about itself, for the caller's handlers, is a plain method (`lit`).

**A new row for the sidebar** starts from what every row there is made of: `shell`, `rest`, `highlight`, `held_over` and `keys_on` in `src/tab_row.rs`. `src/folder_row.rs` is the shortest one to read first.

**Rely on `rune-headless` for interactive behaviour:** `crates/ui` owns the look and Lointain-specific behaviour; roles, focus, keyboard activation, and disabled-safe wiring come from `rune-headless`. When a `rune-headless` primitive doesn't fit a standard control, file an upstream issue on `anomalyco/rune` and document the reason beside the component (and in `ALLOW_RAW_ROLE` in `crates/ui/src/lib.rs`, where the structural guard test enforces this). Escape ordering for the app's panels stays in `on_key` of `crates/app/src/lib.rs`, and non-floating lists (switcher, settings rail, the wizard's steps (`wizard::move_for_key`), agent card rows) keep keys of their own.

