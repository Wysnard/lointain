# The model and its rules (`crates/core`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder. After a change to `ext_manage.rs`: `scripts/check-ext-api.sh` (`crates/engine/AGENTS.md`).

## Settings parity: Native Settings, Command Bar, and CLI

- **Every settings parameter must be changeable from all three surfaces:** the native Settings screen (`lointain://settings`, `crates/app/src/settings/mod.rs` + `view.rs`), the command bar (`crates/app/src/state/bar.rs` / `crates/core/src/commands.rs` / `crates/core/src/scope.rs`), and the CLI (`crates/core/src/cli.rs` / `crates/app/src/cli.rs`).
- A list of settings on any surface goes through `settings::offered()`, never `SETTINGS`, so a hidden section stays hidden; its keys still load, keep their values through edits and resets, and answer `lointain config get|set` by exact name.
- Whenever you add, rename, or change a settings parameter, wire it through all three surfaces (and persist it to `config.toml` / `keys.toml` consistently) in the same task.
