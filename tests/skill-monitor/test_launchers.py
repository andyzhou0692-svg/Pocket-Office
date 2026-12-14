"""Exercise the Finder shortcuts with stand-ins; never open an office or a socket."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


HERE = Path(__file__).resolve().parents[2] / "scripts" / "skill-monitor"
BROWSER = "Open Skill Monitor.command"
OFFICE = "Open Pocket Office Dashboard.command"


class Shortcuts(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        for name in (BROWSER, OFFICE, "launch.sh"):
            text = (HERE / name).read_text()
            if "/opt/homebrew" in text or "cargo build" in text:
                raise AssertionError(f"{name} may build or select a package manager; refusing to run it")

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.work = self.root / "scripts" / "skill-monitor"
        self.work.mkdir(parents=True)
        for name in (BROWSER, OFFICE, "launch.sh"):
            shutil.copyfile(HERE / name, self.work / name)
        # Fail even if a regression invokes the checked-out true server.
        (self.work / "server.py").write_text('raise SystemExit("real server forbidden")')
        self.home = self.root / "home"
        self.python = self.stub("approved python", """
case "$1" in
    -I) exit 0 ;;
    server.py) printf 'monitor:%s:%s\n' "$2" "${3:-}" ;;
    -) /bin/cat >/dev/null ;;
    *) exit 23 ;;
esac
""")
        self.env = {"PATH": "/usr/bin:/bin", "HOME": str(self.home),
                    "TMPDIR": str(self.root), "POCKET_OFFICE_PYTHON": str(self.python)}

    def stub(self, relative, source):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("#!/bin/sh\n" + source)
        path.chmod(0o700)
        return path

    def shortcut(self, name, **extra):
        return subprocess.run(["/bin/sh", str(self.work / name)], cwd=self.root,
                              env={**self.env, **extra}, capture_output=True, text=True,
                              timeout=5)

    def test_browser_reuses_and_opens_without_an_office_binary(self):
        run = self.shortcut(BROWSER)
        self.assertEqual((run.returncode, run.stdout.strip()), (0, "monitor:--reuse:--open"))

    def test_invalid_runtime_fails_before_opening_either_view(self):
        for shortcut in (BROWSER, OFFICE):
            for runtime in ("python3", "/usr/bin/false"):
                run = self.shortcut(shortcut, POCKET_OFFICE_PYTHON=runtime)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn("POCKET_OFFICE_PYTHON", run.stderr)

    def test_office_prefers_install_and_honors_explicit_executable(self):
        args = """printf '%s:%s:%s:%s\n' "$0" "$1" "$2" "$POCKET_OFFICE_OPEN_SKILLS"
test -d "$(/usr/bin/dirname "$3")" && test "$(/usr/bin/basename "$3")" = office.sock
"""
        installed = self.stub("home/.local/bin/pocket-office", args)
        other = self.stub("approved office", args)
        self.stub("target/release/pixtuoid", "exit 33")
        for path, override in ((installed, {}), (other, {"POCKET_OFFICE_BIN": str(other)})):
            run = self.shortcut(OFFICE, **override)
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertEqual(run.stdout.strip(), f"{path}:run:--socket:1")
        run = self.shortcut(OFFICE, POCKET_OFFICE_BIN=str(self.root / "missing"))
        self.assertNotEqual(run.returncode, 0)
        self.assertIn("POCKET_OFFICE_BIN", run.stderr)

    def test_prebuilt_checkout_works_but_missing_binary_never_triggers_a_build(self):
        missing = self.shortcut(OFFICE)
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("POCKET_OFFICE_BIN", missing.stderr)
        self.stub("target/debug/pocket-office", "printf 'prebuilt\\n'")
        built = self.shortcut(OFFICE)
        self.assertEqual((built.returncode, built.stdout.strip()), (0, "prebuilt"))


if __name__ == "__main__":
    unittest.main()
