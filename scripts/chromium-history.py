#!/usr/bin/env python3
"""Prints the addresses Chromium's own history holds in one profile folder (`History`, and the
pages in `Favicons`), one per line. Reads a copy, so it is safe while Chromium has them open.
With BEFORE (Unix seconds), only pages visited before it, and no favicon rows.
Usage: python3 -I scripts/chromium-history.py PROFILE_DIR [BEFORE]"""
import pathlib, shutil, sqlite3, sys, tempfile

CHROMIUM_EPOCH = 11644473600  # 1601-01-01 to 1970-01-01, in seconds

folder = pathlib.Path(sys.argv[1])
before = float(sys.argv[2]) if len(sys.argv) > 2 else None
found = set()
with tempfile.TemporaryDirectory() as tmp:
    for name in ("History", "Favicons"):
        # The journal too: Chromium may have left one to roll back.
        for f in (name, name + "-journal"):
            if (folder / f).exists():
                shutil.copy(folder / f, tmp)
    db = sqlite3.connect(f"{tmp}/History")
    limit = "" if before is None else f"WHERE v.visit_time < {int((before + CHROMIUM_EPOCH) * 1_000_000)}"
    found |= {u for (u,) in db.execute(f"SELECT u.url FROM urls u JOIN visits v ON v.url = u.id {limit}")}
    if before is None:
        found |= {u for (u,) in db.execute("SELECT url FROM urls")}
        found |= {u for (u,) in sqlite3.connect(f"{tmp}/Favicons").execute("SELECT page_url FROM icon_mapping")}
print("\n".join(sorted(found)))
