"""Run the workspace mutation check's test binaries side by side, as check-changed.sh does."""
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import tomllib


def main(args):
    split = args.index("--")
    started = time.monotonic()
    build = subprocess.run(
        ["cargo", "test", "--no-run", "--message-format=json-render-diagnostics", *args[:split]],
        stdout=subprocess.PIPE, text=True,
    )
    if build.returncode:
        print("verify/cargo-test.sh: the planted defect does not compile, so nothing caught it", file=sys.stderr)
        return 0
    suites = {}
    for line in build.stdout.splitlines():
        msg = json.loads(line)
        if msg["reason"] == "compiler-artifact" and msg["profile"]["test"] and msg["executable"]:
            suites[msg["executable"]] = Path(msg["manifest_path"]).parent
    if not suites:
        raise RuntimeError("Cargo produced no workspace test executables")
    print(f"Built {len(suites)} test binaries in {time.monotonic() - started:.1f}s", flush=True)
    env = os.environ.copy()
    for key, value in tomllib.loads(Path(".cargo/config.toml").read_text())["env"].items():
        env.setdefault(key, value)

    def run(exe):
        cwd = suites[exe]
        start = time.monotonic()
        result = subprocess.run(
            [exe, "-q", *args[split + 1:]], cwd=cwd,
            env=dict(env, CARGO_MANIFEST_DIR=str(cwd)), capture_output=True,
        )
        return Path(exe).name, time.monotonic() - start, result

    failed = False
    with ThreadPoolExecutor(max_workers=6) as pool:
        for future in as_completed([pool.submit(run, exe) for exe in suites]):
            name, elapsed, result = future.result()
            print(f"{name} {elapsed:.1f}s", flush=True)
            if result.returncode:
                sys.stdout.buffer.write(result.stdout + result.stderr)
                failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
