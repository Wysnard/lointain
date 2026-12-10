# Spike: Lointain's website as a Rune `web_document` app

Rune rev `554c6fd` (the one this workspace pins). Measured on 2026-12-10, macOS, M-series, release build.

## Verdict: go for the page, with one condition on weight

**Go.** The SEO side holds: crawlers and readers without wasm get a complete, semantic page. The build is one
script, and the existing crates don't notice the new member. **The condition:** the wasm is 3.2 MB gzip, the
weight of a large SPA. That's fine because the static HTML paints first and the wasm loads only after the
largest paint and only where `navigator.gpu` exists. It's not fine if the canvas has to be interactive on a
slow phone link. Shipping needs a Brotli host and `wasm-opt`; neither was measured here.

What decides it: the page and the browser share one look (the Dusk theme file), and the hero runs the browser's
real command ranker (`lointain_core::commands::rank`). A plain HTML site would have to copy both by hand.

## Numbers

| | raw | gzip -9 |
|---|---|---|
| wasm, Rune default features (`--full`), opt-level s, thin LTO | 12,279,332 | 4,429,630 |
| wasm, slim Rune (`accessibility`, `embedded-fonts`), s, thin | 10,482,411 | 3,742,014 |
| **wasm, slim, opt-level z, fat LTO (`site/build.sh` default)** | **9,162,650** | **3,189,473** |
| app.js (wasm-bindgen glue) | 141,171 | 21,693 |
| index.html (static export, 3 widths) | 27,198 | 5,188 |
| Inter faces fetched after first frame (3 TTFs) | 888,696 | (not measured) |

- The wasm's code section is 9.05 MB of 10.48 MB in the s/thin build (3.2 MB gzip). Its data section (the cut Inter
  and tables) is 1.36 MB. Rune's stack (wgpu, naga, text, layout, accesskit) is the floor. The page's own code
  is noise beside it.
- `wasm-opt -Oz` (`site/build.sh --opt`) wasn't run: binaryen isn't installed here. Rune's own site uses it.
- Build time, clean: about 4 min for the first wasm release build (4m08s), about 2.5 min for z/fat with a warm
  registry. The native `--html` export run is seconds once built. Slim Rune means a second native Rune build
  (its features differ from the app's).
- First frame in headless Chromium (WebGPU on, localhost): `runepresent` at about 5.1 s after navigation. Most of
  that is fetching and compiling a 9–10 MB wasm. The static page has painted long before.

## SEO: what a crawler sees

`curl` of the served `index.html`, tags stripped: `target/site-report/crawler.txt`. In order: the nav, the h1, the
lede, both buttons, the three features (eyebrow, h2, paragraph, figure text each), the footer. Every word of
copy is there as real text in real tags: `header`, `nav`, `main`, `h1`, three `h2`s, `section` (regions),
`figure`, `footer`, `a href`.

Head: `<title>`, `meta description`, `link rel=canonical`, `og:type/site_name/locale/title/description/url`
and `twitter:*`. These come from `site/index.html`, filled in by `site/build.sh` (`SITE_URL` sets the canonical,
default `https://lointain.app/`). `robots.txt` and `sitemap.xml` sit beside it.

Served locally: `/` text/html, `/app_bg.wasm` application/wasm, `/robots.txt`, `/sitemap.xml`, the Inter TTFs:
all 200.

Not done: `og:image` (no image yet), JSON-LD, a 404 page (rune-www exports one with an env switch).

## Checks

- `cargo test -p lointain-site`: 13 tests. Same tree at every width; hero, features and footer present; no colour
  literal in the sources; the look is Dusk; the bar's rows are `rank`'s; the script plays through Rune's own
  headless runtime and opens a result; ticks between beats ask for no frame; reduced motion and the native
  export rest; 4 script unit tests.
- In headless Chromium with WebGPU (`target/site-report/probe/`): the canvas mounts, the DOM mirror has the h1,
  and no `[data-rune-error]`. The bar opens, types, moves its highlight down and back, opens "Zoom Earth" in the
  page card and the sidebar's tab, then closes (`live-1.png`, `live-2.png`). With `reducedMotion: 'reduce'`, two
  screenshots 5 s apart are identical, with 0 `requestAnimationFrame` calls in between.
- Existing crates: `cargo build` passes; `cargo test` passes (app 17, replay 83, perf gate 8, core 60, engine 31).
  The `accesskit_atspi_common` "patch was not used" warning already shows on `main`.
- `Cargo.lock`: +10 lines, only the new `lointain-site` package. `wasm-bindgen` 0.2.130 was already locked (the
  CLI matched). `rune-motion` was already in the graph.
- Root `Cargo.toml`: `site` added to `members` only. Nothing under `crates/` changed.
- `verify/ledger.tsv`: `site-script-transitions` and `site-rest-and-colours`, with mutation edit lists.

## What was rough

1. **Size floor.** Rune default features cost 0.7 MB gzip over slim; past that, there's nothing for a page to
   turn off. A static page pays for a GPU renderer, a text engine and accesskit.
2. **`Color` is linear.** `Color { r, g, b, a }` from sRGB hex values renders washed out. Go through
   `rune::color::hex`, as `crates/app/src/look.rs` does. It cost one wrong first snapshot.
3. **The export writes all painted text.** `a11y_hidden()` on the mock window adds `aria-hidden` but keeps its
   text (tab names, "Zoom in", "Command"). Crawlers still read it. Rich-text hit spans export one span per
   letter ("Z", "o", "o", "m"). Harmless here, noisy for SEO. A real fix would be an export opt-out in Rune, or
   drawing the mock as an image.
4. **Glyph coverage.** The embedded Inter cut has no `⌕`. It drew a box, and nothing warns you except a snapshot.
5. **`--html` needs a debug build or Rune's `tooling` feature.** `build.sh` uses `cargo run` (dev profile), which
   is fine but non-obvious.
6. **web-build.sh writes into the output folder** (`app.d.ts`, `app_bg.wasm.d.ts` ship too) and recompiles with
   its own `CARGO_PROFILE_RELEASE_*` env, separate from the workspace's release profile.
7. Headless snapshots (`--snap`, `--tree`) and `App::headless_runtime` worked first time. That made the page
   cheap to check without a browser.

## Next, if go

- `wasm-opt -Oz` and Brotli measured on a real host (expect roughly 2.4–2.7 MB over the wire; a guess).
- An `og:image` rendered with `--snap`, a 404, JSON-LD.
- Pull the bar view out of `crates/app` into a shared UI crate, so the hero draws the real bar, not a copy.
