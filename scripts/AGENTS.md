# Scripts (`scripts`)

## Merging verification records

`scripts/install-hooks.sh` also registers `scripts/merge-verify.py` in this worktree. Setup runs it for new worktrees. Run the installer once in older worktrees after updating. GitHub does not run local drivers, so merge the base branch locally when a PR conflicts.

`verify/history.tsv` is a local audit log in each worktree. 100x creates it on the first write. Keep it ignored, including when resolving a merge from a branch that still tracks it.

The driver merges `verify/ledger.tsv` by claim ID. If two passing runs disagree on the code checked, the claim becomes unchecked. After merging, use `100x verify status`, read the combined changes, then run and sync the affected claims. Resolve conflicting definitions, failures and edit versus retirement by hand. Never run two ledger writers in the same checkout. Test with `python3 scripts/test-merge-verify.py`.

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder. The live check scripts: "Only when needed" there, then `docs/agents/live-checks.md`.

## Worktrees

T3 runs `scripts/worktree-setup.sh` in each new worktree (safe to run again, and in the main checkout). It prints each step's time:
- **CEF:** one cache for every checkout at `/Users/Shared/lointain/cef-cache` (`CEF_PATH` in `.cargo/config.toml`, an absolute path on purpose: CEF's build script reruns, and CMake rebuilds its wrapper and everything above it, whenever that value changes). The setup makes its folder owner-only and fills it from an older cache instead of downloading.
- **target/debug:** an APFS clone of the **target seed** (`~/Library/Caches/lointain/target-seed/current`), built from scratch from one commit of `main` by `scripts/target-seed.sh`, so the dependencies are compiled and only the workspace's crates build. The post-merge hook on `main` rebuilds the seed in the background when `Cargo.lock`, a `Cargo.toml`, `rust-toolchain.toml` or `.cargo/config.toml` changed, and so does the setup of each new worktree, because a pull made with hooks off (as T3 runs git) skips that hook (log `seed.log` beside it; off with `LOINTAIN_TARGET_SEED=0`); `scripts/target-seed.sh --force` rebuilds it by hand. With no seed yet, the setup clones the most recently built checkout's `target/debug` instead (slow: it carries every build that checkout made).
- **`cargo fetch`**, alongside the clone, and **the git hooks** (`scripts/install-hooks.sh`).

`scripts/worktree-gc.sh` reports the build output that piles up in worktrees (`verify-copies`, `compare-base-*`, run outputs, and the whole `target/` of a worktree whose branch is in `main`, merged or squashed), and deletes it with `--yes`. It never touches source, git state or a worktree itself, and skips any worktree where a process is working. Give worktree paths to limit it to those. When a thread settles, T3 runs `scripts/worktree-gc.sh --settle` in its worktree (a project script, run on settle): the run outputs go and `target/debug` goes back to a fresh clone of the seed, so a resumed thread rebuilds only the workspace's crates; nothing happens while cargo or another process works there, and the main checkout keeps its `target/debug`.
