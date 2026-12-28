# Shared components (`crates/ui`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder.

- **A component is a UI piece reused across the project.** Some are made from several smaller ones, with states and keys of their own, such as the command bar and the sidebar: the docs group them under "Full examples". A piece used in one place only is not a component: it stays in its view and needs no docs page.
- **It is made in three layers,** each of which knows nothing of the next. Read "How a component is made" below before adding one or an option to one.
- **A new shared component** needs a page in `crates/docs/src/pages.rs` with its examples, in the same change; a new public function that draws a piece of one goes in a page's `pieces` or in an example. `every_component_in_the_code_has_its_docs` (`crates/docs/src/lib.rs`, in the `test` check a pull request needs) reads `crates/ui` and fails on one without: `cargo test -p lointain-docs`. A changed option needs nothing: its page reads the code. Components are named for what they are, never for where they show.
- **It also needs a preview and a behaviour test,** in the same change: `crates/docs/AGENTS.md`.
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
| a place for other things | named slots that take an `El` | `Card`, `Dialog`, `Popover`, `Sidebar`, `CommandBar` |
| several pieces that follow one state | parts from one value | `TabRow`, `FolderRow`, `PinTile`, `SpaceDot`, `ResultRow`, `BarParts`, `AgentCard` |
| a piece that depends on nothing but the look | a function | `bar::hint`, `sidebar::rule`, `menu::line` |

**An option or a part?** A fact about the thing that more than one part follows is an option. Something put in it is a part, and one that only a single caller has, such as the bin on a row of the shelf, is that caller's own `El` in the list. Every part that goes in `view` returns `Option<El>` and decides by itself whether it shows, so a caller gives it every time and never tests the state again. One with a place of its own, such as a folder's `tabs`, returns an `El`. What the row says about itself, for the caller's handlers, is a plain method (`lit`).

**A new row for the sidebar** starts from what every row there is made of: `shell`, `rest`, `highlight`, `held_over` and `keys_on` in `src/tab_row.rs`. `src/folder_row.rs` is the shortest one to read first.

**What uses `rune-headless` and what stays outside it:**
- **Adopted:** `Button`, `IconButton`, `Notice` actions, `TabRow` mark/close and `horizontal_list::arrow` use `rune_headless::Button`; `Switch` uses `rune_headless::Switch`; `Checkbox` uses `rune_headless::Checkbox` (with `.press_on_return()` chained until `anomalyco/rune#13052`); `Segmented` uses `rune_headless::Segmented`; `Swatch` uses `rune_headless::RadioItem`; `Field` uses `rune_headless::TextField` and `TextField::textbox_container`; `Notice` uses `rune_headless::Toast`. A structural guard test in `crates/ui/src/lib.rs` fails on raw `.role("button" | "checkbox" | "switch" | "dialog" | "radiogroup" | "textbox")` or `.focusable(false)` + `.on_press(...tx.focus(...))` outside its allowlist.
- **Not adopted (tracked upstream):**
  - `Dialog` (`dialog.rs`): `rune_headless::Dialog` mounts a two-element backdrop/layer pair with a modal focus trap and its own Escape handler, while Lointain's `Dialog::card` returns a standalone card and `Dialog::over` leaves Escape to `on_key` in `crates/app/src/lib.rs` (which alone knows the panel close order) — `anomalyco/rune#13048`.
  - `Popover` (`popover.rs`): `rune_headless::Popover` wraps its trigger in a row of its own, which a caller's width then lands on; Lointain's `Popover` is a standalone panel placed by `behaviour::Popup` or an overlay window — `anomalyco/rune#13050`.
  - `CommandBar` (`bar.rs`), `ResultRow::options` (`result_row.rs`), `AgentCard::choice` (`agent_pill.rs`), `WindowButtons` (`window_buttons.rs`): standalone `role="dialog"` card (`anomalyco/rune#13048`) or non-focusable / focus-preserving `role="button"` controls (`anomalyco/rune#13049`).
  - `ColorPicker` (`color_picker.rs`): its sliders over `Picked` need `on_hold` (gating drags against Chromium underneath), `on_escape`, custom hue thumb inset and custom Shift steps (`anomalyco/rune#13051`); its hex field (`Field`), Apply button (`Button`) and `Swatch` (`RadioItem`) use `rune-headless`.
  - `Select`, `Menu`, `Listbox`: `rune_headless::Select` names its elements itself, separates the picked value from the label, and makes the rest of the window inert; its `Menu` and `Listbox` pick the first line on Return even when keys are on none (which `ListKeys` leaves to a pull-down's button), and neither knows a menu opened under the mouse (`glanced`) — `anomalyco/rune#13050`. `Dropdown` is built from the same smaller behaviours (`ListKeys` + `Popup`).
  - The switcher, the settings rail, the welcome's steps and the agent card's rows keep keys of their own: they are not lists that float, and the last share theirs with a text field.
  - Non-interactive / layout components (`Badge`, `Dot`, `Message`, `Card`, `ControlRow`, `EmptyState`, `Sidebar`, `CodeBlock`) carry no interactive primitive to replace.

