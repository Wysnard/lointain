# Shared components (`crates/ui`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder.

- **A component is a UI piece reused across the project.** Some are made from several smaller ones, with states and keys of their own, such as the command bar and the sidebar: the docs group them under "Put together". A piece used in one place only is not a component: it stays in its view and needs no docs page.
- **It is made in three layers,** each of which knows nothing of the next. Read "How a component is made" below before adding one or an option to one.
- **A new shared component** needs a page in `crates/docs/src/pages.rs` with its examples, in the same change; a new public function that draws a piece of one goes in a page's `pieces` or in an example. `every_component_in_the_code_has_its_docs` (`crates/docs/src/lib.rs`, in the `test` check a pull request needs) reads `crates/ui` and fails on one without: `cargo test -p lointain-docs`. A changed option needs nothing: its page reads the code. Components are named for what they are, never for where they show.
- **It also needs a preview and a behaviour test,** in the same change: `crates/docs/AGENTS.md`.
- **One component on its own** (`crates/app/src/stories.rs`): `scripts/components.sh --snap [DIR]` draws every story and variant as a PNG, no focus (`target/debug/lointain --playground "Actions/Button" --variant Primary --snap out.png --crop component` for one); without `--snap` it opens a window with live controls, for a person. Components only, never a whole screen, and a story calls the function the browser draws with, never a copy of it. Its tests need `cargo test -p lointain --features tooling --lib stories`.

## How a component is made

1. **Behaviour** (`src/behaviour/`): what a key or a press means, with no colour, font or size. `ListKeys` for the keys of a list that floats, `Popup` for a card placed by what opened it. Never write `Key::Down` for such a list again: build a `List` (`menu`, `pull_down` or `options`) and act on the `Hit` it answers. It is ours and not `rune-headless`, which made the site's download 2.8% larger (2026-12-27): measure again before bringing it in.
2. **Look** (the component's file): the parts. A component told its state once hands out parts that read it, as `TabRow` does: `row.view([row.mark(..), row.title(..), row.close()])`. The state's fields are private and no public function takes a piece of it (a title's ink, a row's fill), so no two parts can disagree.
3. **Screen** (`crates/app`, `site`, `crates/docs`): which parts, in which order, their keys and labels, and what a press does to its own state.

**Which form a component takes:**

| It is | Its form | Such as |
|---|---|---|
| one small control | options on a builder, ended by `press`, `pick` or `view` | `Button`, `Switch`, `Badge`, `MenuItem` |
| a place for other things | named slots that take an `El` | `Card`, `Dialog`, `Popover`, `Sidebar`, `CommandBar` |
| several pieces that follow one state | parts from one value | `TabRow`, `FolderRow`, `PinTile`, `SpaceDot`, `ResultRow`, `BarParts`, `AgentCard` |
| a piece that depends on nothing but the look | a function | `bar::hint`, `sidebar::rule`, `menu::line` |

**Before adding an option,** ask whether one caller wants it. If so it is a part that caller makes and puts in the list, not an option: that is how `ResultRow` went from 20 options to 12, and why a row of the shelf has a bin without the row knowing. A part that shows only in some states returns `Option<El>` and decides by itself, so a caller gives it every time.

**What was looked at on 2026-12-27 and left as it is:** `Button`, `IconButton`, `Switch`, `Checkbox`, `Segmented`, `Field`, `Badge`, `Dot`, `Message`, `Swatch`, `WindowButtons` and `MenuItem` (small controls), `Card`, `ControlRow`, `EmptyState`, `Dialog`, `Popover`, `Notice`, `Sidebar` and `CommandBar` (slots), `CodeBlock` (one thing, drawn from a string), `ColorPicker` over `Picked` and `HorizontalList` over `ListScroll` (each already a state with no look and a view of it). Escape for the app's panels stays in `on_key` of `crates/app/src/lib.rs`, which alone knows the order they close in. The switcher, the settings rail, the welcome's steps and the agent card's rows keep keys of their own: they are not lists that float, and the last share theirs with a text field.

