# Shared components (`crates/ui`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder.

- **A component is a UI piece reused across the project.** Some are made from several smaller ones, with states and keys of their own, such as the command bar and the sidebar: the docs group them under "Put together". A piece used in one place only is not a component: it stays in its view and needs no docs page.
- **A new shared component** needs a page in `crates/docs/src/pages.rs` with its examples, in the same change; a new public function that draws a piece of one goes in a page's `pieces` or in an example. `every_component_in_the_code_has_its_docs` (`crates/docs/src/lib.rs`, in the `test` check a pull request needs) reads `crates/ui` and fails on one without: `cargo test -p lointain-docs`. A changed option needs nothing: its page reads the code. Components are named for what they are, never for where they show.
- **It also needs a preview and a behaviour test,** in the same change: `crates/docs/AGENTS.md`.
- **One component on its own** (`crates/app/src/stories.rs`): `scripts/components.sh --snap [DIR]` draws every story and variant as a PNG, no focus (`target/debug/lointain --playground "Actions/Button" --variant Primary --snap out.png --crop component` for one); without `--snap` it opens a window with live controls, for a person. Components only, never a whole screen, and a story calls the function the browser draws with, never a copy of it. Its tests need `cargo test -p lointain --features tooling --lib stories`.
