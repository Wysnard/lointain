# Changelog

## [0.2.2](https://github.com/Wysnard/lointain/compare/v0.2.1...v0.2.2) (2026-12-19)


### Bug Fixes

* **macos:** forward scroll events outside command bar card to Chromium ([#93](https://github.com/Wysnard/lointain/issues/93)) ([fd84489](https://github.com/Wysnard/lointain/commit/fd844892689b244633e25784bf2944d2aa4562fa))

## [0.2.1](https://github.com/Wysnard/lointain/compare/v0.2.0...v0.2.1) (2026-12-19)


### Bug Fixes

* **macos:** keep Lointain fullscreen and traffic lights intact on video Escape ([#91](https://github.com/Wysnard/lointain/issues/91)) ([e9e56f8](https://github.com/Wysnard/lointain/commit/e9e56f830b18bdac6402f8c7f1423e6362329d91))


### Performance Improvements

* reduce Lointain RAM footprint with safe tab sleeping ([#89](https://github.com/Wysnard/lointain/issues/89)) ([156aa29](https://github.com/Wysnard/lointain/commit/156aa2906f0b4d25deede38c0556667d1111a681))

## [0.2.0](https://github.com/Wysnard/lointain/compare/v0.1.0...v0.2.0) (2026-12-18)


### Features

* **bar:** group results by kind and quiet the command bar ([#27](https://github.com/Wysnard/lointain/issues/27)) ([9a4fe75](https://github.com/Wysnard/lointain/commit/9a4fe756cfb3c3e66615d4de922fe76caef2b5b7))
* **cli:** add lointain CLI for live control and headless browsing ([#22](https://github.com/Wysnard/lointain/issues/22)) ([3b8f570](https://github.com/Wysnard/lointain/commit/3b8f570f11c07e4c154e669dc3b00c64361cd126))
* **design:** generate the Stitch components design system from code ([#37](https://github.com/Wysnard/lointain/issues/37)) ([a07cf58](https://github.com/Wysnard/lointain/commit/a07cf5816191b71d542d9445e81f3fcbdd899e88))
* **extensions:** list Chromium profile extensions and reload live ([f889706](https://github.com/Wysnard/lointain/commit/f8897060e6cdafd42847891fe491bdd266dd58f9))
* **extensions:** move pinned extensions into a scrolling dock ([#41](https://github.com/Wysnard/lointain/issues/41)) ([5d2158f](https://github.com/Wysnard/lointain/commit/5d2158fc0c7cf06e03ca648e122f80602fc2eb68))
* **extensions:** open popups beside their sidebar tile ([#40](https://github.com/Wysnard/lointain/issues/40)) ([8b2b422](https://github.com/Wysnard/lointain/commit/8b2b422f4df81781e84a51ebda1d23f57c4f3834))
* **extensions:** pinned extension tiles, ext command bar entries, and tab-first opening ([#32](https://github.com/Wysnard/lointain/issues/32)) ([b386812](https://github.com/Wysnard/lointain/commit/b386812522ceb2d4027b8f73b5f7e103538c4c14))
* **icon:** redraw app icon as Beacon command bar ([#26](https://github.com/Wysnard/lointain/issues/26)) ([67799d3](https://github.com/Wysnard/lointain/commit/67799d34b9a477785d26f8fba94ea5869e43a8ea))
* **pdf:** preview web, local, and downloaded PDFs in Lointain tabs ([#25](https://github.com/Wysnard/lointain/issues/25)) ([2f22a29](https://github.com/Wysnard/lointain/commit/2f22a2907a382084e348ae4733c2999a70b16065))
* **settings:** add native Settings tab with live appearance, shortcuts, and config editing ([#21](https://github.com/Wysnard/lointain/issues/21)) ([0a7e3ad](https://github.com/Wysnard/lointain/commit/0a7e3ad7cffdca6eeeb7cee60d25ef4f169205f8))
* **settings:** full parity for config keys and shortcuts across Settings, command bar, and CLI ([#30](https://github.com/Wysnard/lointain/issues/30)) ([8b2d08d](https://github.com/Wysnard/lointain/commit/8b2d08d0e02c1f97ee65d93ac3eec627526b9068))
* **toast:** add bottom-center action-feedback toast notifications ([#28](https://github.com/Wysnard/lointain/issues/28)) ([3a08e54](https://github.com/Wysnard/lointain/commit/3a08e54528e324b8c4322d5df7c02deaf8b3817f))
* **toast:** tint action toasts with the active space ([#36](https://github.com/Wysnard/lointain/issues/36)) ([86d2513](https://github.com/Wysnard/lointain/commit/86d251353cd2d2a93dd30d0a33db013baac9c6a6))
* **ui:** Air Refined redesign with sleeping tabs, history, and sidebar peek ([#35](https://github.com/Wysnard/lointain/issues/35)) ([9e02aa2](https://github.com/Wysnard/lointain/commit/9e02aa29e528fb0e4e24542a1387dffdffa0a5a3))
* **ui:** minimalist icon-first browser, search and command bar ([#24](https://github.com/Wysnard/lointain/issues/24)) ([7cd9414](https://github.com/Wysnard/lointain/commit/7cd941401e7d759e4d9c915a4192cf7ccd3e9367))
* **welcome:** add first-run welcome for import, AI and default browser ([#23](https://github.com/Wysnard/lointain/issues/23)) ([577b411](https://github.com/Wysnard/lointain/commit/577b411c34f23d4ca2b0c5be6869d5ffb79fb28a))


### Bug Fixes

* **bar:** open Settings Shortcuts for keyboard shortcuts command ([#29](https://github.com/Wysnard/lointain/issues/29)) ([3f6ed93](https://github.com/Wysnard/lointain/commit/3f6ed9369a1d531fc544fa80538038c6b65aadf1))
* **drag:** tab drag slots, pin pairs, split drops, and cancel cleanup ([#20](https://github.com/Wysnard/lointain/issues/20)) ([89b10f1](https://github.com/Wysnard/lointain/commit/89b10f18a1256b0a8e2b35648a9b02b3ba750cc1))
* **pages:** follow the Mac's light or dark mode by default ([#38](https://github.com/Wysnard/lointain/issues/38)) ([730095b](https://github.com/Wysnard/lointain/commit/730095b982359358174be2902a30409b654fe27e))


### Performance Improvements

* 3x faster sidebar redraw and 2.8x faster command-bar ranking ([#42](https://github.com/Wysnard/lointain/issues/42)) ([aa798f1](https://github.com/Wysnard/lointain/commit/aa798f1182121ea4a88d7dd09ca377ee5f268bc5))

## Changelog

## Unreleased

- Each Space has its own logins: its own cookies, site storage, saved passwords, autofill and site permissions (see README, "Each Space has its own logins"). Upgrading keeps you signed in in every Space.
- `lointain spaces delete <name|id>` and `lointain spaces reset <name|id>` both need `--yes`, as each deletes logins (reset signs a Space out of every site). Without it, the command says what would go and prints the exact command to run.
- `lointain spaces jars` lists each Space's cookie jar, and any jar kept on disk that no Space uses now; `lointain spaces jars forget <jar> --yes` forgets one (also in Settings → General → Logins per Space, and the bar's "Forget unused logins…").
- Sleeping tabs: a tab holding a form field with text in it no longer sleeps, so that text is not lost.
