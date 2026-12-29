#!/usr/bin/env python3
"""Visual PNG pixel diff and structural --tree JSON diff for headless scenes.

Usage:
  scripts/scene-diff.py png <base.png> <now.png> [diff-out.png]
  scripts/scene-diff.py tree <base-tree.json> <now-tree.json> [--max N]
"""

import json
import pathlib
import struct
import subprocess
import sys
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SWIFT_SRC = ROOT / "scripts" / "diff-png.swift"
SWIFT_BIN = ROOT / "target" / "diff-png"


def ensure_swift_diff() -> pathlib.Path | None:
    if sys.platform != "darwin" or not SWIFT_SRC.exists():
        return None
    if SWIFT_BIN.exists() and SWIFT_BIN.stat().st_mtime >= SWIFT_SRC.stat().st_mtime:
        return SWIFT_BIN
    SWIFT_BIN.parent.mkdir(parents=True, exist_ok=True)
    r = subprocess.run(["swiftc", "-O", str(SWIFT_SRC), "-o", str(SWIFT_BIN)], capture_output=True, text=True)
    if r.returncode != 0:
        return None
    return SWIFT_BIN


def decode_png_rgba_py(path: pathlib.Path) -> tuple[int, int, bytes]:
    """Minimal pure-Python PNG decoder (8-bit RGB/RGBA/Gray/GrayA) for non-macOS fallback."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"not a PNG: {path}")
    pos = 8
    w = h = bd = ct = 0
    idat = bytearray()
    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bd, ct = struct.unpack(">IIBB", chunk[:10])
            if bd != 8 or ct not in (0, 2, 4, 6):
                raise ValueError(f"unsupported PNG format bit_depth={bd} color_type={ct}")
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    bpp = {0: 1, 2: 3, 4: 2, 6: 4}[ct]
    stride = w * bpp
    raw = zlib.decompress(bytes(idat))
    out = bytearray(w * h * 4)
    prev = bytearray(stride)
    idx = 0
    for y in range(h):
        flt = raw[idx]
        idx += 1
        row = bytearray(raw[idx : idx + stride])
        idx += stride
        if flt == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif flt == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif flt == 3:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif flt == 4:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[i] = (row[i] + pr) & 0xFF
        prev = row
        base_o = y * w * 4
        if ct == 6:
            out[base_o : base_o + w * 4] = row
        elif ct == 2:
            for x in range(w):
                out[base_o + x * 4 : base_o + x * 4 + 3] = row[x * 3 : x * 3 + 3]
                out[base_o + x * 4 + 3] = 255
        elif ct == 0:
            for x in range(w):
                g = row[x]
                out[base_o + x * 4 : base_o + x * 4 + 4] = bytes((g, g, g, 255))
        elif ct == 4:
            for x in range(w):
                g, a = row[x * 2], row[x * 2 + 1]
                out[base_o + x * 4 : base_o + x * 4 + 4] = bytes((g, g, g, a))
    return w, h, bytes(out)


def diff_png(base: pathlib.Path, now: pathlib.Path, out: pathlib.Path | None = None) -> dict:
    tool = ensure_swift_diff()
    if tool is not None:
        cmd = [str(tool), str(base), str(now)] + ([str(out)] if out else [])
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode == 0 and r.stdout.strip():
            return json.loads(r.stdout.strip())
    # Pure-Python fallback (metrics only on Linux)
    w1, h1, b1 = decode_png_rgba_py(base)
    w2, h2, b2 = decode_png_rgba_py(now)
    w, h = max(w1, w2), max(h1, h2)
    changed = 0
    max_delta = 0
    min_x, min_y, max_x, max_y = w, h, -1, -1
    for y in range(h):
        for x in range(w):
            in1 = x < w1 and y < h1
            in2 = x < w2 and y < h2
            p1 = b1[(y * w1 + x) * 4 : (y * w1 + x) * 4 + 4] if in1 else b"\x00\x00\x00\x00"
            p2 = b2[(y * w2 + x) * 4 : (y * w2 + x) * 4 + 4] if in2 else b"\x00\x00\x00\x00"
            if p1 != p2 or in1 != in2:
                changed += 1
                d = max(abs(a - b) for a, b in zip(p1, p2))
                if d > max_delta:
                    max_delta = d
                if x < min_x: min_x = x
                if y < min_y: min_y = y
                if x > max_x: max_x = x
                if y > max_y: max_y = y
    total = w * h
    bbox = [min_x, min_y, max_x - min_x + 1, max_y - min_y + 1] if changed else None
    return {
        "width": w,
        "height": h,
        "base_size": [w1, h1],
        "now_size": [w2, h2],
        "size_mismatch": (w1 != w2 or h1 != h2),
        "changed_px": changed,
        "total_px": total,
        "pct": round(changed * 100.0 / total, 4) if total else 0.0,
        "max_delta": max_delta,
        "bbox": bbox,
    }


def elem_id(e: dict, seen: dict[str, int]) -> str:
    raw = e.get("key") or e.get("path") or e.get("role") or "el"
    n = seen.get(raw, 0)
    seen[raw] = n + 1
    return raw if n == 0 else f"{raw}[{n}]"


def short_name(e: dict, eid: str) -> str:
    if e.get("key"):
        return f'key="{e["key"]}"'
    # Trim the verbose root prefix for readability
    p = eid.removeprefix("inline-root/main-layer/")
    if len(p) > 55:
        p = "..." + p[-52:]
    return p


def fmt_rect(r: list[float]) -> str:
    return "[" + ",".join(f"{v:.0f}" if abs(v - round(v)) < 0.05 else f"{v:.1f}" for v in r) + "]"


def diff_tree(base_path: pathlib.Path, now_path: pathlib.Path, max_lines: int = 10) -> list[str]:
    a = json.loads(base_path.read_text())
    b = json.loads(now_path.read_text())
    notes: list[str] = []

    if a.get("viewport") != b.get("viewport"):
        notes.append(f"viewport: {a.get('viewport')} -> {b.get('viewport')}")

    wa, wb = set(a.get("warnings") or []), set(b.get("warnings") or [])
    for w in sorted(wb - wa):
        notes.append(f"new warning: {w}")
    for w in sorted(wa - wb):
        notes.append(f"fixed warning: {w}")

    seen_a: dict[str, int] = {}
    seen_b: dict[str, int] = {}
    ea = {elem_id(e, seen_a): e for e in a.get("elements") or []}
    eb = {elem_id(e, seen_b): e for e in b.get("elements") or []}

    added = [k for k in eb if k not in ea]
    removed = [k for k in ea if k not in eb]
    common = [k for k in eb if k in ea]

    text_changes = []
    geom_changes = []
    style_changes = []

    for k in common:
        oa, ob = ea[k], eb[k]
        label = short_name(ob, k)
        ta, tb = oa.get("text"), ob.get("text")
        if ta != tb:
            text_changes.append(f"text {label}: {ta!r} -> {tb!r}")
        ra, rb = oa.get("rect"), ob.get("rect")
        if ra and rb and len(ra) == 4 and len(rb) == 4:
            deltas = [rb[i] - ra[i] for i in range(4)]
            if any(abs(d) >= 0.5 for d in deltas):
                parts = [f"{n}={d:+.1f}" for n, d in zip(("dx", "dy", "dw", "dh"), deltas) if abs(d) >= 0.5]
                geom_changes.append(f"rect {label}: {fmt_rect(ra)} -> {fmt_rect(rb)} ({', '.join(parts)})")
        else:
            pass
        for field in ("fill", "opacity", "radius", "focused"):
            va, vb = oa.get(field), ob.get(field)
            if va != vb:
                if isinstance(va, (int, float)) and isinstance(vb, (int, float)) and abs(va - vb) < 0.005:
                    continue
                style_changes.append(f"{field} {label}: {va!r} -> {vb!r}")
                break

    for item in text_changes:
        notes.append(item)
    if added:
        sample = ", ".join(short_name(eb[k], k) for k in added[:3])
        extra = f" (+{len(added) - 3} more)" if len(added) > 3 else ""
        notes.append(f"added {len(added)} el(s): {sample}{extra}")
    if removed:
        sample = ", ".join(short_name(ea[k], k) for k in removed[:3])
        extra = f" (+{len(removed) - 3} more)" if len(removed) > 3 else ""
        notes.append(f"removed {len(removed)} el(s): {sample}{extra}")
    for item in geom_changes:
        notes.append(item)
    for item in style_changes:
        notes.append(item)

    if not notes:
        notes.append("(same element tree; pixel-only / paint / font / effect change)")
    if len(notes) > max_lines:
        extra = len(notes) - max_lines
        notes = notes[:max_lines] + [f"... (+{extra} more tree diffs)"]
    return notes


def main():
    if len(sys.argv) < 4:
        print(__doc__.strip(), file=sys.stderr)
        sys.exit(2)
    cmd = sys.argv[1]
    if cmd == "png":
        base = pathlib.Path(sys.argv[2])
        now = pathlib.Path(sys.argv[3])
        out = pathlib.Path(sys.argv[4]) if len(sys.argv) > 4 else None
        print(json.dumps(diff_png(base, now, out)))
    elif cmd == "tree":
        base = pathlib.Path(sys.argv[2])
        now = pathlib.Path(sys.argv[3])
        max_lines = 10
        if "--max" in sys.argv:
            max_lines = int(sys.argv[sys.argv.index("--max") + 1])
        for line in diff_tree(base, now, max_lines=max_lines):
            print(line)
    else:
        print(f"unknown subcommand: {cmd}", file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
