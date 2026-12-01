import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts/skill-monitor"))
import inventory


class InventoryTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        fixture_root = Path(temp.name).resolve()
        self.repo = fixture_root / "project"
        self.home = fixture_root / "home"
        self.vault = fixture_root / "vault"
        self.repo.mkdir()
        self.home.mkdir()
        patcher = patch.dict("os.environ", {"CODEX_HOME": str(self.home / ".codex"),
                                           "CLAUDE_CONFIG_DIR": str(self.home / ".claude")})
        patcher.start()
        self.addCleanup(patcher.stop)

    def write(self, path, content):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content if isinstance(content, str) else json.dumps(content))
        return path

    def discover(self):
        return inventory.discover(self.repo, self.home, self.vault)

    def test_aliases_same_name_and_vault_guides(self):
        text = "---\nname: example\ndescription: >\n  Watch the first line\n  and the second.\n---\n"
        project = self.write(self.repo / ".claude/skills/example/SKILL.md", text)
        alias = self.repo / ".agents/skills/example"
        alias.parent.mkdir(parents=True)
        alias.symlink_to(project.parent, target_is_directory=True)
        other = self.write(self.home / ".codex/skills/independent/SKILL.md", text)
        guide = self.write(self.vault / "skills/example.md", "# A guide\n\n**Purpose:** Teach the examples.\n")
        self.write(self.vault / "skills/_archive/SKILL.md", text)
        rows = self.discover()["skills"]
        self.assertEqual(len(rows), 3)
        shared = next(r for r in rows if str(project) in r["paths"])
        self.assertEqual(shared["harnesses"], ["Claude", "Codex"])
        self.assertIn(str(alias / "SKILL.md"), shared["paths"])
        self.assertEqual(shared["trigger"], "Watch the first line and the second.")
        self.assertNotEqual(shared["id"], next(r["id"] for r in rows if str(other) in r["paths"]))
        ref = next(r for r in rows if str(guide) in r["paths"])
        self.assertEqual((ref["harnesses"], ref["status"], ref["trigger"]), ([], "Reference only", "Teach the examples."))

    def test_host_names_with_omitted_descriptions_and_disabled_plugin(self):
        claude = self.home / ".claude"
        proj = claude / "projects" / inventory.re.sub(r"[^a-zA-Z0-9]", "-", str(self.repo))
        listing = dict(type="skill_listing", isInitial=True, names=["builtin", "anthropic-skills:example", "old:ghost"],
                       content="- builtin: From the host.\n- anthropic-skills:example\n- old:ghost: No longer enabled.")
        self.write(proj / "run.jsonl", json.dumps(dict(timestamp="2026-11-30T11:10:02Z", attachment=listing)) + "\n")
        root = claude / "skills/synced"
        self.write(root / ".bucket-current", "")
        self.write(root / "current/manifest.json", {"skills": [{"name": "example"}]})
        self.write(root / "current/example/SKILL.md", "---\nname: example\ndescription: Actual trigger\n---\n")
        self.write(claude / "settings.json", {"enabledPlugins": {"old@market": False}})
        rows = {r["name"]: r for r in self.discover()["skills"]}
        self.assertEqual(set(rows), {"builtin", "example"})
        self.assertEqual(rows["builtin"]["paths"], [])
        self.assertEqual(rows["example"]["invocationNames"], {"Claude": ["anthropic-skills:example"]})
        self.assertEqual(rows["example"]["trigger"], "Actual trigger")

    def test_dual_manifest_plugin_hooks_use_the_configured_harness(self):
        root = self.home / ".claude/plugins/cache/market/pack/2"
        self.write(root / ".codex-plugin/plugin.json", {"name": "pack", "hooks": {}})
        self.write(root / ".claude-plugin/plugin.json", {"name": "pack"})
        hook_config = {"hooks": {"SessionStart": [{"matcher": "startup|resume", "hooks": [
            {"type": "command", "command": '"${CLAUDE_PLUGIN_ROOT}/hooks/run-hook.cmd" init'}]}]}}
        self.write(root / "hooks/hooks.json", hook_config)
        self.write(self.home / ".claude/plugins/installed_plugins.json", {"plugins": {
            "pack@market": [{"scope": "user", "installPath": str(root)}]}})
        self.write(self.repo / ".claude/settings.json", {"enabledPlugins": {"pack@market": True}})
        self.write(self.repo / ".codex/hooks.json", {"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": "/missing/my-script.sh secret-not-for-rendering"}]}]}})
        rows = self.discover()["hooks"]
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0]["receiptKey"], "run-hook.cmd")
        self.assertEqual(rows[0]["matcher"], "startup|resume")
        self.assertEqual(rows[1]["status"], "Target missing")
        self.assertNotIn("secret-not-for-rendering", json.dumps(rows))

    def test_enabled_codex_package_respects_individually_disabled_sibling(self):
        codex = self.home / ".codex"
        root = codex / "plugins/cache/market/pack/1"
        self.write(root / ".codex-plugin/plugin.json", {"name": "pack", "skills": "./skills"})
        paths = {name: self.write(root / "skills" / name / "SKILL.md",
                                  f"---\nname: {name}\ndescription: Use for {name}.\n---\n")
                 for name in ("enabled-sibling", "disabled-sibling")}
        self.write(codex / "config.toml", '[plugins."pack@market"]\nenabled = true\n')
        self.write(self.repo / ".codex/config.toml",
                   f'[[skills.config]]\npath = "{paths["disabled-sibling"]}"\nenabled = false\n')
        catalog = {path: f"pack:{name}" for name, path in paths.items()}
        for recorded in (catalog, {}):
            with self.subTest(has_catalog=bool(recorded)), patch.object(inventory, "host_catalog", return_value=(recorded, "")):
                self.assertEqual([s["name"] for s in self.discover()["skills"]], ["enabled-sibling"])

    def test_user_project_setting_environment_and_scoped_hook_markers(self):
        config_home = self.home / "settings"
        config = config_home / "pocket-office/skill-monitor.json"
        marker = {"event": "Stop", "name": "fixture.py", "line": "Finished {session_id}"}
        self.write(self.repo / ".codex/hooks.json", {"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": "python fixture.py"}]}]}})
        self.write(config, {"project": str(self.repo), "codexHookOutput": [marker, {**marker, "name": "absent.py"}],
                            "previewIgnorePrefixes": ["Private fixture prefix"]})
        with patch.dict("os.environ", {"XDG_CONFIG_HOME": str(config_home), "POCKET_OFFICE_SKILL_PROJECT": ""}):
            result = inventory.discover(home=self.home)
            self.assertEqual(result["hookMarkers"], (("Stop", "fixture.py", "Finished {session_id}", "exact"),))
            self.assertEqual(result["previewIgnorePrefixes"], ("Private fixture prefix",))
            self.write(self.repo / ".pocket-office/skill-monitor.json", {
                "codexHookOutput": [{**marker, "line": "Alternate ", "match": "prefix"}]})
            self.assertEqual(inventory.discover(home=self.home)["hookMarkers"],
                             (("Stop", "fixture.py", "Alternate ", "prefix"),))
            with patch.dict("os.environ", {"POCKET_OFFICE_SKILL_PROJECT": str(self.home / "another-project")}):
                self.assertEqual(inventory.discover(home=self.home)["hookMarkers"], ())


if __name__ == "__main__":
    unittest.main()
