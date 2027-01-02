"""Git three-way merge driver for the 100x verification ledger. See scripts/AGENTS.md."""
from pathlib import Path
import sys

LEDGER = "id kind property covers covers_hash command level red status checked_at commit ran_hash".replace(" ", "\t")


def read(path):
    text = path.read_text(encoding="utf-8")
    first, *rows = text.split("\n")[:-1]
    if first != LEDGER or not text.endswith("\n"):
        raise ValueError(f"unexpected header or incomplete file in {path}")
    if any(row == LEDGER or row.count("\t") != LEDGER.count("\t") for row in rows):
        raise ValueError(f"malformed row in {path}")
    return rows


def by_id(rows):
    claims = {}
    for row in rows:
        key = row.partition("\t")[0]
        if not key or key in claims:
            raise ValueError(f"empty or duplicate claim id {key!r}")
        claims[key] = row
    return claims


def reconcile(left, right):
    if not left or not right:
        return None  # retirement versus edit
    a, b = left.split("\t"), right.split("\t")
    if a[:4] != b[:4] or a[5:9] != b[5:9] or a[8] != "holds":
        return None
    if a[4] == b[4] == a[11] == b[11] and a[4]:
        return max((left, right), key=lambda row: row.split("\t")[9])
    # Neither branch can attest to the combined code. Clear both hashes so
    # even a successful run still requires a reviewed sync.
    print(f"verify: rerun and sync {a[0]} after merging", file=sys.stderr)
    return "\t".join(a[:4] + [""] + a[5:8] + ["unchecked", "", "", ""])


def ledger(base, ours, theirs):
    base, ours, theirs = map(by_id, (base, ours, theirs))
    result = []
    conflict = False
    for key in dict.fromkeys([*ours, *theirs]):
        old, left, right = base.get(key), ours.get(key), theirs.get(key)
        if left == right or right == old:
            row = left
        elif left == old:
            row = right
        else:
            row = reconcile(left, right)
            if row is None:
                conflict = True
                result.append("<<<<<<< ours")
                if left:
                    result.append(left)
                result.append("=======")
                if right:
                    result.append(right)
                result.append(">>>>>>> theirs")
        if row:
            result.append(row)
    return result, conflict


def main(base, ours, theirs, name):
    if name != "verify/ledger.tsv":
        raise ValueError(f"unexpected merge path {name}")
    rows, conflict = ledger(read(base), read(ours), read(theirs))
    ours.write_text("\n".join([LEDGER, *rows]) + "\n", encoding="utf-8")
    return int(conflict)


if __name__ == "__main__":
    try:
        sys.exit(main(*map(Path, sys.argv[1:4]), sys.argv[4]))
    except ValueError as error:
        sys.exit(f"verify: manual merge required: {error}")
