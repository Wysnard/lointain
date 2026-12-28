# Plan: browsing history in SQLite

Written 2026-12-23 against `main` at da26cd9 (after #112). Background: `docs/reports/sqlite-study-2026-12-23.md`.

**Goal:** history remembers every visit, for as long as a setting says. Nothing else moves to the database: tabs, Spaces, folders, settings and keys stay in their files.

**Decided by the owner (2026-12-23)**
- Existing history may be lost: start empty, no migration.
- How long history is kept is a setting.
- No syncing between devices, so no Turso.
- Chromium's own copy is kept and cleared on request (#112).

**Not in this plan:** better command bar ranking (step 2) and search by meaning (step 3).

## What changes for the person

- The History tab shows a page on each day it was visited. Several visits on one day are one row.
- "Clear last hour" removes that hour only. A page also visited last week stays there.
- Search covers everything kept, not only the newest 5,000 pages.
- "Remove from history" on a row still removes the page entirely, every day of it.
- New setting **Keep history for**: 30 days, 90 days, 6 months, 1 year (default), forever.

## The database

`history.db` in the config folder, through `rusqlite` with SQLite bundled.

    page (id, key unique, url, title, visits, last)
    visit(id, page, at, jar)

- `key` is the address as `same_page` compares it today (the slash of a bare site dropped).
- `page.id` never changes and is never reused, so later tables (embeddings, a word index) can point to it.
- `jar` is the Space's login jar. Space ids change at every restart and names can be edited; jar numbers are permanent and never reused.
- `visits` and `last` are kept on the page, so the bar loads its list without counting visits.
- Write-ahead log on, `secure_delete` on, and `user_version` for later format changes. File readable by its owner only.

## How the app uses it

- **New module `crates/app/src/history_store.rs`.** `crates/core` stays free of SQLite, because the site builds it for the web.
- **One thread owns the connection.** The UI sends it changes and questions and never waits for it. Answers arrive in `poll`, only when there are some.
- **`State::history` stays**, as the newest 5,000 pages in memory. The bar and name completion keep reading it, unchanged. (The start screen did too; since then it reads its Space's pages from the database.)
- **The History tab asks the database** for its rows, 200 at a time, with search, dates, sorting and grouping done there. Local days are worked out in Rust and passed as time ranges, so clock changes stay right. An answer to an outdated search is dropped.
- **Tests and scenes** use an in-memory database that answers at once, so they stay repeatable and write no files.

## Steps, one pull request each

1. **Store visits.** The module, the thread, recording, titles, failed pages, import, removal and Undo. History leaves `session.json`. The History tab still looks the same.
2. **Show visits.** The History tab reads from the database, and clearing works by visit.
3. **Keep history for.** The setting, in Settings, the command bar and the CLI, plus the expiry itself.

Step 1 goes first and soon: visits not recorded can't be recovered.

## Details that are easy to get wrong

- **Clearing Chromium's copy.** `Sweep::cleared` sends the pages cleared as well as the time range, and Chromium then forgets those pages altogether. Once we clear by visit, it must send the range only.
- **Undo.** Rows are deleted at once and the removed pages and visits kept in memory until the Undo is gone. Undo puts back the visits, and keeps any made since.
- **Expiry** runs at start and once a day, never at the moment the setting changes, so a wrong choice can be put right first. Below 90 days it also sweeps Chromium's copy, which otherwise keeps 90.
- **Imported pages** have a last visit and a count, but no other visits. Bookmarks have no date and stay under "Earlier"; expiry leaves them.
- **The config watcher** (`stamp` in `files.rs`) must ignore `history.db`, `-wal` and `-shm`, or every visit reloads the config.
- **Quitting** waits for the last write (`on_quit`), with a time limit.
- **A file that can't be read** is set aside as `history.broken-<seconds>.db` with a notice, and a new one starts. If no file can be opened, history works in memory for that run and says so.
- **Private browsing** never reaches the module: `record_visit` is only called for normal tabs, and the module checks again.
- **`scripts/copy-profile.sh`** needs no change: it copies every file while both apps are closed, so the database and its log stay together.

## How we check it

- Unit tests for the store: record, same page, retitle, remove and Undo, clear each range, expiry, a damaged file.
- A random test: any sequence of visits, clears and Undos gives the same pages, counts and dates as a simple list kept beside it.
- The History, private browsing and import flows, updated where they now see visits.
- The perf gate: recording a visit does no database work on the UI thread, and idle frames still do nothing.
- Hidden live runs: a visit survives a quit and a kill, and clearing leaves the address in neither `history.db`, its log, nor Chromium's files (check 13, extended).
- `scripts/perf-audit.sh` and `scripts/mem-audit.sh` before each merge.
- The code map, `verify/ledger.tsv`, the README and Stitch (the new setting row).

## Cost

About 1.8 MB in the app, and about 32 s of CPU time once per clean build.
