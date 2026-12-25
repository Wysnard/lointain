# Development

[← Lointain](../README.md)

The first build downloads the CEF binary distribution (~300 MB) into `/Users/Shared/lointain/cef-cache` (shared across checkouts). Debug builds (`scripts/run.sh`) use bundle ID `app.lointain.browser.dev` (`Lointain Dev`), skip Sparkle, and keep data in `~/Library/Application Support/Lointain-Dev` so you can run a dev build side by side with an installed release.

To point the CLI at a running dev build:

```sh
LOINTAIN_HOME="$HOME/Library/Application Support/Lointain-Dev" \
  dist/Lointain.app/Contents/MacOS/lointain status
```

The two profiles drift apart as you use them. To replace one with a copy of the other (tabs, Spaces, history, logins, extensions, settings), quit both apps and run:

```sh
scripts/copy-profile.sh installed-to-dev --yes   # or dev-to-installed; without --yes it only shows the plan
```

The replaced profile is kept beside it as `<folder>.backup-<date>`. Logins carry over only between builds that use the real keychain, not ad-hoc signed ones.

<details>
<summary><strong>Dev scripts and test suite</strong></summary>

| Script | What it does |
|---|---|
| `scripts/run.sh [--release]` | Builds, bundles `dist/Lointain.app`, and launches with an isolated dev profile |
| `scripts/bundle.sh [--release]` | Builds and signs `dist/Lointain.app` without launching it |
| `scripts/copy-profile.sh` | Copies the installed app's profile over the dev one, or back, with a backup |
| `scripts/session.sh start [name] [url]` | Runs a separate background session with its own profile: temporary in `/tmp`, or kept under a name (no focus) |
| `scripts/live.sh [url]` | Launches the bundle, muted, against a scratch config in `target/live-home` |
| `scripts/check-traces.sh` | Replays recorded Chromium traces against real, hidden Chromium (no focus) |
| `scripts/check-live.sh` | Runs live background checks against real Chromium and AppKit (no focus) |
| `scripts/check-live-focus.sh` | Runs the live checks that require keyboard focus (~25 s) |
| `scripts/perf-audit.sh` | Scrolls a video page in hidden Chromium against `verify/perf-budget.tsv` |
| `scripts/perf-live.sh [secs]` | Same scroll audit through the real app (~15 s, takes focus) |
| `scripts/snapshots.sh [dir]` | Renders every headless UI scene to PNG (no Chromium) |
| `scripts/install-hooks.sh` | Installs git hooks (replay tests + perf gate on commit) |

```sh
# Core model, ranking, config, session, mods, UI flows
cargo test
# Headless browser flows against recorded Chromium traces
cargo test -p lointain --test engine_replay
# Verify traces still match real hidden Chromium
scripts/bundle.sh && scripts/check-traces.sh
# Full live background checks (no focus taken)
scripts/bundle.sh && scripts/check-live.sh
```

`run.sh`, `live.sh`, and `check-live-focus.sh` refuse to launch from an agent shell unless `LOINTAIN_E2E=1` is set so agents never steal focus.

</details>

<details>
<summary><strong>Updates, Chromium services, and release flow</strong></summary>

- App updates: Packaged releases use Sparkle 2 (`appcast.xml`, Ed25519-verified) on GitHub Releases (in-app updates start once the first release is published). Releasable commits pushed to `main` automatically bump versions via `release-please`, update `CHANGELOG.md`, tag `vX.Y.Z`, build `Lointain.app`, sign `appcast.xml`, and update `Casks/lointain.rb`.
- Chromium updates: Pinned via `cef = "=158.1.1"` in `Cargo.toml`.
- Stock Chromium services: Safe Browsing, component updates, Variations, and optimization hints stay on as in Chrome. Google sign-in and sync stay off (no Google API keys), and Lointain opens no remote debugging port.

</details>

## README pictures

They are drawn headlessly from the demo scenes. After a visible change, draw them again:

```sh
cargo build -p lointain --features tooling
L=target/debug/lointain
$L --scene start --script crates/app/tests/steps/readme-bar.json --video target/bar.mp4 --fps 20 --frames 250 --size 1100x700 --scale 2
ffmpeg -y -i target/bar.mp4 -vf scale=1540:-1:flags=lanczos -c:v libwebp_anim -loop 0 -quality 80 docs/images/command-bar.webp
swift scripts/icon.swift target/Lointain.iconset && cp target/Lointain.iconset/icon_256x256.png docs/images/icon.png
$L --scene settings-logins --snap docs/images/space-logins.png --settle --size 1100x640 --scale 2
$L --scene agent-chat --snap docs/images/ask-your-agent.png --settle --size 1100x560 --scale 2
$L --scene folders-bar-scope --snap docs/images/folders.png --settle --size 1100x716 --scale 2
```

## Workspace layout

```text
crates/core    Browser model, ranking, Spaces/jars, config, keys, CLI parser
crates/ui      Shared Air design tokens, icons, sidebar, and command bar UI
crates/engine  CEF integration, message pump, Space profiles, site scripts, macOS
crates/app     Rune UI: sidebar, bar, splits, Link Preview, Settings, History, CLI
defaults/      Bundled config, keys, Air tokens, example mods, test extension
site/          Lointain website (https://lointain.pages.dev/), built in Rune
```

## Performance

The Rune UI shares the main thread with Chromium's browser work and input. The pre-commit hook runs headless replay tests and `perf_gate` on every commit touching `crates/`. The pre-push hook reminds you to run the live scroll and video smoothness audit (`scripts/perf-audit.sh`), or blocks on it when `LOINTAIN_PUSH_AUDIT=1`:

| Metric | Budget | What it guards |
|---|---|---|
| Idle redraws | **0** | Zero UI redraws or Chromium calls while you only read |
| Frame `poll` | **< 0.5 ms** | UI share of a 16.6 ms (60 fps) frame on average |
| 200-tab redraw | **< 1.3 ms** | Full view and layout redraw with 200 tabs open |
