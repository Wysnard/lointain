# Spike: Lointain's website as a Rune `web_document` app

Rune rev `554c6fd` (the one this workspace pins). Measured on 2026-12-10, macOS, M-series, release build.

## Verdict: go for the page, with one condition on weight

**Go.** The SEO side holds: crawlers and readers without wasm get a complete, semantic page. The build is one
script, and the existing crates don't notice the new member. **The condition:** the wasm is 3.2 MB gzip, the
weight of a large SPA. That's fine because the static HTML paints first, and the wasm loads only after the
largest paint and only where WebGPU hands out a hardware adapter. A browser with no adapter, or only a software
one, downloads none of it. It's not fine if the canvas has to be interactive on a
slow phone link. Shipping needs a Brotli host and `wasm-opt`; neither was measured here.

What decides it: the page and the browser share one look (the Dusk theme file), and the hero runs the browser's
real command ranker (`lointain_core::commands::rank`). A plain HTML site would have to copy both by hand.

## Numbers

| | raw | gzip -9 |
|---|---|---|
| wasm, Rune default features (`--full`), opt-level s, thin LTO | 12,279,332 | 4,429,630 |
| wasm, slim Rune (`accessibility`, `embedded-fonts`), s, thin | 10,482,411 | 3,742,014 |
| **wasm, slim, opt-level z, fat LTO (`site/build.sh` default, in `target/site/`)** | **9,163,279** | **3,189,499** |
| app.js (wasm-bindgen glue) | 141,171 | 21,693 |
| index.html (static export, widths 280/320/360/760/1040) | about 28 KB | about 5.4 KB |
| Inter faces (3 TTFs), fetched by the static page's `@font-face`; Rune's later fetch hits the cache | 888,696 | (not measured) |

- The wasm's code section is 9.05 MB of 10.48 MB in the s/thin build (3.2 MB gzip). Its data section (the cut Inter
  and tables) is 1.36 MB. Rune's stack (wgpu, naga, text, layout, accesskit) is the floor. The page's own code
  is noise beside it.
- `wasm-opt -Oz` (`site/build.sh --opt`) wasn't run: binaryen isn't installed here. Rune's own site uses it.
- Build time, clean: about 4 min for the first wasm release build (4m08s), about 2.5 min for z/fat with a warm
  registry. The native `--html` export run is seconds once built. Slim Rune means a second native Rune build
  (its features differ from the app's).
- First frame in headless Chromium (hardware WebGPU via Metal, localhost, `performance.now()` from navigation):
  static first contentful paint at 44 ms, Rune's `runepresent` at 206 ms on a warm browser. The very first
  navigation of a freshly started browser took 4.0 s for the static paint and 4.4 s for Rune; that is browser
  start-up, not the page. Over a real network, the 3.2 MB wasm sets Rune's time; the static paint doesn't wait
  for it.

## SEO: what a crawler sees

`curl` of the served `index.html`, tags stripped: `target/site-report/crawler.txt`. In order: the nav, the h1, the
lede, both buttons, the three features (eyebrow, h2, paragraph, figure text each), the footer. Every word of
copy is there as real text in real tags: `header`, `nav`, `main`, `h1`, three `h2`s, `section` (regions),
`figure`, `footer`, `a href`.

Head: `<title>`, `meta description`, `link rel=canonical`, `og:type/site_name/locale/title/description/url`
and `twitter:*`. These come from `site/index.html`, filled in by `site/build.sh` (`SITE_URL` sets the canonical,
default `https://lointain.app/`; a URL with a query, fragment or markup is refused). `robots.txt` and an
XML-escaped `sitemap.xml` sit beside it. The build fails if an in-page `href="#x"` has no `id="x"` in the export.

Served locally: `/` text/html, `/app_bg.wasm` application/wasm, `/robots.txt`, `/sitemap.xml`, the Inter TTFs:
all 200.

Not done: `og:image` (no image yet), JSON-LD, a 404 page (rune-www exports one with an env switch).

## Checks

- `cargo test -p lointain-site`: 13 tests. Same tree at every width; hero, features and footer present; no colour
  literal in the sources; the look is Dusk; the bar's rows are `rank`'s; the script plays through Rune's own
  headless runtime and opens a result; ticks between beats ask for no frame; reduced motion and the native
  export rest; 4 script unit tests.
- `100x shots`, 15 viewports from 280×653 to 3440×1440, static page: 0 broken. 72 weak: small tap targets on the
  text links, and 11 px labels. Left alone, since this is a spike.
- `python3 -I site/check-static.py <url>`: the crawler contract (title, description, canonical, OG, one h1, three
  h2s, the paragraphs, landmarks, no dead in-page link). It passes on the build and fails on a copy with a meta tag
  and an h2 removed.
- Browser runs (`target/site-report/probe/final.cjs`): with no adapter and with SwiftShader, no wasm request and no
  console error; "See how it works" scrolls to the features in all three. With a hardware adapter
  (`target/site-report/probe/`): the canvas mounts, the DOM mirror has the h1,
  and no `[data-rune-error]`. The bar opens, types, moves its highlight down and back, opens "Zoom Earth" in the
  page card and the sidebar's tab, then closes (`live-1.png`, `live-2.png`). With `reducedMotion: 'reduce'`, two
  screenshots 5 s apart are identical, with 0 `requestAnimationFrame` calls in between.
- Existing crates: `cargo build` passes; `cargo test` passes (app 17, replay 83, perf gate 8, core 60, engine 31).
  The `accesskit_atspi_common` "patch was not used" warning already shows on `main`.
- `Cargo.lock`: +10 lines, only the new `lointain-site` package. `wasm-bindgen` 0.2.130 was already locked (the
  CLI matched). `rune-motion` was already in the graph.
- Root `Cargo.toml`: `site` added to `members` only. Nothing under `crates/` changed.
- `verify/ledger.tsv`: `site-script-transitions` (7 of 7 planted defects caught) and `site-rest-and-colours` (5 of 5),
  with mutation edit lists in `verify/edits/`.
- Colour rule, what is and isn't guarded: the Rust sources are scanned for colour literals; the template's three CSS
  colours (`--rune-focus`, background, text) are read from `defaults/themes/dusk.toml` by `build.sh` with `sed`, not
  through `lointain_core::theme`. The values match Dusk today; the guard on that path is weaker.

## What was rough

1. **Size floor.** Rune default features cost 0.7 MB gzip over slim; past that, there's nothing for a page to
   turn off. A static page pays for a GPU renderer, a text engine and accesskit.
2. **`navigator.gpu` is not enough to start Rune.** Headless Chromium without a GPU exposes `navigator.gpu` and
   then has no adapter (the whole wasm downloaded, then an error), or offers SwiftShader, where Rune at this rev
   logs `GPUValidationError: [Invalid Texture]` every frame. The template asks for an adapter and refuses a
   fallback one before loading anything (`site/index.html`). `web_document` pages always start on the GPU, so
   Rune's own CPU-first path doesn't cover this.
3. **Sizes measured in layout are baked in.** The bar's width comes from `cx.layout_size`, so the static export
   holds pixels for the widths it exported. Under 360 px the mock overflowed until 320 was added to
   `--html-widths` (now 280, 320, 360, 760, 1040). Between exported widths, the static page is only as fluid as its
   percentage styles. Text that isn't `.wrap()`ped doesn't wrap, and the export doesn't clip what the canvas
   covers: a long caption and the mock's tab title overflowed at 280 until they wrapped and clipped.
4. **Section ids need a role.** A key becomes an `id` in the export only on an element with a role. `#features`
   linked nowhere until the column got `role("region")`.
5. **`Color` is linear.** `Color { r, g, b, a }` from sRGB hex values renders washed out. Go through
   `rune::color::hex`, as `crates/app/src/look.rs` does. It cost one wrong first snapshot.
6. **The export writes all painted text.** `a11y_hidden()` on the mock window adds `aria-hidden` but keeps its
   text (tab names, "Zoom in", "Command"). Crawlers still read it. Hit letters are now joined into one span per
   run, so the export writes "Zoom", not "Z o o m". The rest needs an export opt-out in Rune, or the mock drawn as
   an image.
7. **Glyph coverage.** The embedded Inter cut has no `⌕`. It drew a box, and nothing warns you except a snapshot.
8. **`--html` needs a debug build or Rune's `tooling` feature.** `build.sh` uses `cargo run` (dev profile), which
   is fine but non-obvious.
9. **web-build.sh writes into the output folder** (`app.d.ts`, `app_bg.wasm.d.ts`; `build.sh` deletes them) and recompiles with
   its own `CARGO_PROFILE_RELEASE_*` env, separate from the workspace's release profile.
10. Headless snapshots (`--snap`, `--tree`) and `App::headless_runtime` worked first time. That made the page
   cheap to check without a browser.

## Next, if go

- `wasm-opt -Oz` and Brotli measured on a real host (expect roughly 2.4–2.7 MB over the wire; a guess).
- An `og:image` rendered with `--snap`, a 404, JSON-LD.
- Pull the bar view out of `crates/app` into a shared UI crate, so the hero draws the real bar, not a copy.
