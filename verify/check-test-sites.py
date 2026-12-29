#!/usr/bin/env python3
"""Property check for scripts/test-sites.py --watch-pid-file liveness & cleanup."""
import os, pathlib, signal, subprocess, sys, tempfile, time, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent

def main():
    with tempfile.TemporaryDirectory(prefix="lointain-ts-prop-") as tmp:
        tmp_path = pathlib.Path(tmp)
        pid_file = tmp_path / "pid"
        env_file = tmp_path / "env"

        # Spawn a starter subshell that starts test-sites.py --watch-pid-file and immediately exits,
        # mirroring `session.sh start --test-sites` returning while the watched process stays alive.
        watcher = subprocess.Popen(["sleep", "30"])
        try:
            starter = subprocess.Popen(
                [
                    "sh", "-c",
                    'python3 -I "$1" --watch-pid-file "$2" >"$3" 2>/dev/null </dev/null & echo $!',
                    "_", str(ROOT / "scripts/test-sites.py"), str(pid_file), str(env_file),
                ],
                stdout=subprocess.PIPE,
                text=True,
            )
            ts_pid_str = starter.communicate(timeout=5)[0].strip()
            assert ts_pid_str.isdigit(), f"FAIL: expected numeric server pid, got {ts_pid_str!r}"
            ts_pid = int(ts_pid_str)

            # Write watched PID shortly after start (just as session.sh launches lointain after test-sites).
            pid_file.write_text(f"{watcher.pid}\n")

            # Wait up to 2s for LOINTAIN_TEST_SITES mapping to be emitted.
            mapping = ""
            for _ in range(40):
                if env_file.exists() and env_file.stat().st_size > 0:
                    mapping = env_file.read_text().strip().splitlines()[0]
                    break
                time.sleep(0.05)
            assert mapping, "FAIL: test-sites.py emitted empty LOINTAIN_TEST_SITES mapping"
            parts = mapping.split(",")
            assert len(parts) == 3 and parts[0].isdigit() and parts[1].isdigit() and parts[2], (
                f"FAIL: unexpected mapping {mapping!r}"
            )
            http_port = int(parts[1])

            # Wait 1.2s (past two 0.5s watchdog polls): server must still be alive even though starter exited!
            time.sleep(1.2)
            try:
                os.kill(ts_pid, 0)
            except ProcessLookupError:
                raise AssertionError("FAIL: test-sites.py exited while watched PID was still alive")

            # Confirm it actually serves a real test-site page over plain HTTP.
            req = urllib.request.Request(f"http://127.0.0.1:{http_port}/", headers={"Host": "www.gnu.org"})
            with urllib.request.urlopen(req, timeout=2) as resp:
                body = resp.read().decode("utf-8", errors="replace")
                assert resp.status == 200 and "<title>" in body, f"FAIL: unexpected HTTP {resp.status}"

            # Now terminate the watched PID; test-sites.py must exit within 2.5s.
            watcher.terminate()
            watcher.wait(timeout=2)
            exited = False
            for _ in range(50):
                try:
                    os.kill(ts_pid, 0)
                    time.sleep(0.05)
                except ProcessLookupError:
                    exited = True
                    break
            if not exited:
                try:
                    os.kill(ts_pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                raise AssertionError("FAIL: test-sites.py did not exit within 2.5s after watched PID died")

            print("ok: test-sites.py stayed alive after starter exited, served HTTP, and exited after watched PID terminated (4/4 checks passed)")
        finally:
            if watcher.poll() is None:
                watcher.kill()
                watcher.wait()

if __name__ == "__main__":
    main()
