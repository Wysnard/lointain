# Should Lointain use SQLite?

Study of 2026-12-23, at commit 5d70a80. No application code changed.

## Answer

**Yes for browsing history, no for everything else, and only once history should remember each visit.**

- **Speed is not a reason today.** With the current limit of 5,000 pages, the files we have are fast enough.
- **The reason is what history can't do.** It keeps one date per page, forgets past 5,000 pages, and is rewritten whole on every save. A real timeline, longer history, or an agent searching past pages needs a database.
- **Use `rusqlite` with SQLite bundled, not Turso.** Turso works, but costs far more in size and build time, isn't 1.0, and gives a browser nothing extra (see "SQLite or Turso").
- **Fix two history bugs first.** Neither needs a database (see "Two bugs found on the way").

## What Lointain stores today

| Data | Where | Move to SQLite? |
|---|---|---|
| Browsing history | `session.json` | **Yes** |
| Spaces, tabs, folders, archive | `session.json` | No. A few KB, always loaded whole, replaced in one atomic rename |
| Settings and keys | `config.toml`, `keys.toml` | No. People edit them by hand and they reload live |
| Space logins map | `Profile/jars.json` | No. Tiny, and read before Chromium starts |
| AI keys | `auth.json` | No. Tiny, with its own file permissions |
| Site icons | `favicons/<host>.rgba` | No. Small files, read once at start |
| Cookies, passwords, site storage | Chromium's profile | No. Chromium owns them |

History is already most of `session.json`: 91% of it in the installed profile (129 pages, 28 KB) and 96% in the dev profile (408 pages, 123 KB).

## What the current design costs

- **One date per page.** `HistoryEntry` has a visit count and a `last` date. A page read on Monday and again today shows only under today, and "Clear last hour" removes its whole past.
- **A hard limit.** `record_visit` drops the oldest pages past 5,000.
- **A full rewrite per save.** At 5,000 pages, each save writes 1.2 MB, and one page load can cause several saves.
- **Shared fate.** History and open tabs are one file, so if it breaks, both go. The broken file is kept aside, but nothing is restored from it.

## Measurements

Lointain's real `crates/core` code against SQLite 3.55.0, release build, made-up history (URLs of about 100 characters, 5 visits a page). These are best times on a busy Mac (load about 11), so read them as sizes, not exact values.

| | 5,000 pages (today's limit) | 50,000 | 200,000 |
|---|---|---|---|
| **Now:** record a visit, UI thread | 0.6 ms | 5.7 ms | 22 ms |
| **Now:** copy history for a save, UI thread | 0.3 ms | 3.0 ms | 11 ms |
| **Now:** write the file, save thread | 1.0 ms, 1.2 MB | 11 ms, 12 MB | 40 ms, 49 MB |
| **Now:** command bar, one search | 1.3-4.0 ms | 15-45 ms | 53-157 ms |
| **SQLite:** record a visit | 0.07 ms | 0.06 ms | 0.06 ms |
| **SQLite:** load the newest 5,000 pages | 1.4 ms | 1.4 ms | 2.3 ms |
| **SQLite:** newest 200 visits for the History tab | 0.07 ms | 0.07 ms | 0.09 ms |

- At the current limit, SQLite would save about 1 ms of UI-thread time per visit. That is welcome against the 0.5 ms average budget for `poll`, but nobody would notice it.
- Raising the limit without a database is not an option: at 50,000 pages, recording and saving one visit takes about 9 ms of the UI thread, half a frame at 60 Hz.
- **SQLite does not speed up the command bar.** Its fuzzy ranking runs in Rust over a list in memory, and SQL can't reproduce it. The bar would keep the newest 5,000 pages in memory, exactly as now.
- Disk use at 50,000 pages with 250,000 visits: 25 MB, or 31 MB with a word search index. A plain `LIKE` search over all of it takes about 10 ms, so the index can wait.

## SQLite or Turso

[Turso](https://github.com/tursodatabase/turso) is a rewrite of SQLite in Rust that also runs in process. I tested the stable crate, 0.8.4.

| | rusqlite, bundled | rusqlite, macOS's SQLite | Turso, minimal | Turso, default |
|---|---|---|---|---|
| Added to the binary | 1.8 MB | 0.04 MB | 15 MB | 19 MB |
| Clean build, CPU time | 32 s | 7 s | 633 s | 676 s |
| Crates in the dependency tree | 10 | 10 | 232 | 314 |
| Record a visit, 5,000 pages | 0.07 ms | not measured | not measured | 0.35 ms |
| Load the newest 5,000 pages | 1.4 ms | not measured | not measured | 2.3 ms |

SQLite's visit also updated a search index; Turso's did not.

**For Turso:** pure Rust, no C compiler, used in production by several companies, and files stay readable by SQLite (`integrity_check` passed on both files it wrote). It is quick enough for us.

**Against it, for Lointain:**
- **Not 1.0.** Its README recommends keeping independent backups until then. History is data people can't recreate.
- **Its strengths don't apply.** Concurrent writers, async I/O and cloud sync help servers. Lointain has one writer on one thread.
- **It can't replace the importer safely.** Reading a Chrome-style file switched that file to another journal mode on disk, and a file with SQLite's FTS5 search tables failed to open.
- **Full-text search is experimental** and differs from SQLite's, so using it would tie the file to Turso.
- **The API is async,** and the default features replace the whole app's memory allocator (this can be turned off).

Because the file format is shared, starting with SQLite keeps Turso open for later. Look again at 1.0, or if Lointain should ever sync between devices (the owner doesn't want that for now, 2026-12-23).

**Bundled or macOS's SQLite?** Bundled. macOS's version depends on the person's system, so a bug could appear on one Mac only. 1.8 MB is small next to Chromium's 340 MB.

## Why not read Chromium's own history?

Chromium already keeps a SQLite history in each profile. It doesn't fit:
- It deletes visits after 90 days (`kExpireDaysThreshold`).
- It holds a lock on the file while running.
- It is split by login jar, knows nothing of Spaces, and its format can change with any Chromium upgrade.

## Two bugs found on the way

1. **Importing can delete history.** Importing from another browser applies a limit of 2,000 pages, while browsing allows 5,000 (`crates/app/src/welcome/mod.rs:735`). I ran the real import with one bookmark against 5,000 pages: 2,000 were left. The welcome screen can be reopened at any time, so this can hit an existing user.
2. **"Clear history" leaves Chromium's copy.** It only edits Lointain's list, and nothing in `crates/` asks Chromium to clear its own. Both real profiles hold a Chromium `History` file, with 186 addresses in the installed one's first Space. This comes from reading the code and the files; I did not click through it in the app.

## If we do it

1. **One file, `history.db`,** with a `page` table (address, title, count, last visit) and a `visit` table (page, time, Space).
2. **Keep it in `crates/app`.** The site builds `crates/core` for the web, so the database can't go there.
3. **One background thread owns it.** The UI thread never waits on it. Memory keeps the newest 5,000 pages, so the bar, its tests and the scenes stay as they are.
4. **The History tab asks for pages of results** instead of building every row.
5. **Move old history once,** and keep it in `session.json` for one release, so going back a version loses nothing.

Easy to miss:
- **The config watcher** (`stamp` in `files.rs`) reloads settings when an unknown file in the folder changes. `history.db` and its `-wal` and `-shm` files must be on its ignore list, or every visit reloads the config.
- **Clearing must really erase:** turn on `secure_delete` and empty the write-ahead log.
- **Undo after removing history** must bring back the visits too, not only the page.
- **Quitting** must wait for the last write.
- **A damaged file** must be set aside and replaced, as `session.json` is today.

The importer could then use the same library instead of launching `/usr/bin/sqlite3` in two places (`migrate.rs`, `bookmark_import.rs`).
