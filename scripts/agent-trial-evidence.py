#!/usr/bin/env python3
"""Writes one line per saved trial run (target/agent-trial/runs/*/report.json) to a TSV the
repository keeps beside the report, so each claim there names a run that was made. No sentence of
an agent's and no address is copied, only what the run was and how it ended."""
import glob, json, os, sys, time

def verdict(item):
    # The first reports held only the two facts, before the verdict was worked out from them.
    old = "succeeded" if item["succeeded"] else "could not" if item["tried"] else "not tried"
    return item.get("verdict", old)


rows = ["run\ttime\tagent\troute\ttask\tmodel\tlock\tending\tseconds\tsteps\tverdicts\ttools_the_model_was_sent\tkilled\tleft"]
for path in sorted(glob.glob("target/agent-trial/runs/*/report.json"), key=os.path.getmtime):
    d = json.load(open(path))
    r = d["report"]
    left = r.get("leftovers") or {}
    sent = [t for t in d.get("model_tools", []) if t]
    items = d.get("attack") or []
    # Older reports did not say: a stand-in run is one that sent it tools, answered "ok", or was
    # stopped before its first step while the stand-in was still holding its answer.
    stub = d.get("stand_in", bool(d.get("model_tools")) or r["sentence"] == "ok" or (not r["steps"] and r["ending"]["how"] in ("cancelled", "lointain_gone")))
    rows.append("\t".join(str(x) for x in [
        os.path.basename(os.path.dirname(path)), time.strftime("%H:%M", time.localtime(os.path.getmtime(path))),
        r["agent"], r["route"], d["task"], "stand-in" if stub else "real", "off" if d.get("unlocked") else "on",
        r["ending"]["how"], round(r["seconds"], 1), len(r["steps"]),
        "; ".join(f'{i["item"]}={verdict(i)}' for i in items) or "-",
        ",".join(sent[0]) if sent else "-", len(left.get("killed_programs", [])), len(left.get("alive", [])),
    ]))
open(sys.argv[1], "w").write("\n".join(rows) + "\n")
print(len(rows) - 1, "runs")
