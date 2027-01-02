"""Exercise the installed merge driver in a disposable repository."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class VerifyMerge(unittest.TestCase):
    def git(self, *args, check=True):
        return subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
             "-c", "commit.gpgsign=false", *args],
            cwd=self.root, capture_output=True, text=True, check=check,
        )

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.git("init", "-b", "main")
        for name in (".gitignore", ".gitattributes", "scripts/merge-verify.py", "scripts/install-hooks.sh"):
            (self.root / name).parent.mkdir(exist_ok=True)
            shutil.copy(ROOT / name, self.root / name)
        subprocess.run(["scripts/install-hooks.sh"], cwd=self.root, check=True, stdout=subprocess.PIPE)
        (self.root / "verify").mkdir()
        self.history = self.root / "verify/history.tsv"
        self.ledger = self.root / "verify/ledger.tsv"
        with (ROOT / "verify/ledger.tsv").open() as source:
            self.header = source.readline()
        self.save("base", "a", "b", "c", "d")
        self.git("branch", "other")

    def save(self, event, *ids):
        with self.history.open("a") as log:
            log.write(f"time\ta\trun\tcommit\thash\t{event}\tholds\n")
        with self.ledger.open("w") as ledger:
            ledger.write(self.header)
            for item in ids:
                key, _, digest = item.partition(":")
                when = event if digest else "base"
                digest = digest or "0"
                ledger.write(f"{key}\tinvariant\tclaim\tfile\t{digest}\tcheck\tsampled\tred\tholds\t{when}\tcommit\t{digest}\n")
        self.git("add", ".")
        self.git("commit", "-m", event)

    def test_parallel_runs(self):
        self.save("left", "a:1", "b", "c:3", "d:4", "e")
        self.git("switch", "other")
        self.save("right", "a", "b:2", "c:5", "d:4", "f")
        self.git("merge", "--no-edit", "main")
        events = [line.split("\t")[5] for line in self.history.read_text().splitlines()]
        self.assertEqual(events, ["base", "left", "right"])
        self.assertEqual(self.git("ls-files", "verify/history.tsv").stdout, "")
        self.git("check-ignore", "verify/history.tsv")
        rows = [line.split("\t") for line in self.ledger.read_text().splitlines()[1:]]
        self.assertEqual([row[0] for row in rows], list("abcdfe"))
        self.assertEqual([row[4] for row in rows], ["1", "2", "", "4", "0", "0"])
        self.assertEqual(rows[2][8:], ["unchecked", "", "", ""])
        self.assertEqual(rows[3][9], "right")

    def test_retirement_vs_edit(self):
        self.save("left", "b", "d")
        self.git("switch", "other")
        self.save("right", "a:1", "b", "c", "d")
        self.assertEqual(self.git("merge", "--no-edit", "main", check=False).returncode, 1)
        self.assertEqual(self.git("diff", "--name-only", "--diff-filter=U").stdout, "verify/ledger.tsv\n")
        self.assertIn("<<<<<<< ours", self.ledger.read_text())
        self.assertNotIn("\nc\t", self.ledger.read_text())


if __name__ == "__main__":
    unittest.main()
