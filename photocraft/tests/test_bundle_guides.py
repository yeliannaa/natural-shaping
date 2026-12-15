"""Exercise the packaged guides without downloading or running any executable."""
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest

from scripts.assemble_bundle import populate, sha


ROOT = Path(__file__).resolve().parents[1]


class BundleGuideTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.core = self.root / "core"
        self.core.mkdir()
        self.cli = self.root / "cli"
        self.gui = self.root / "gui"
        for path in (self.gui, self.cli, self.core / "natural-shaping-core.exe"):
            path.write_bytes(path.name.encode())

    def check_links(self, runtime):
        # Windows can give the temp directory an 8.3 alias. Compare canonical paths.
        runtime = runtime.resolve(strict=True)
        for path in runtime.rglob("*.md"):
            for target in re.findall(r"\]\((?!https?://)([^)]+)\)", path.read_text("utf-8")):
                dest = (path.parent / target.split("#", 1)[0]).resolve()
                self.assertTrue(dest.is_relative_to(runtime), f"{path.name} links outside the bundle: {target}")
                self.assertTrue(dest.exists(), f"{path.name} links to a missing file: {target}")

    def test_link_check_resolves_root_and_still_rejects_invalid_links(self):
        guide = self.core / "README.md"
        alias = self.core / ".." / self.core.name
        guide.write_text("[Local](natural-shaping-core.exe)", encoding="utf-8")
        self.check_links(alias)
        for target, reason in [("../cli", "outside the bundle"), ("missing.md", "missing file")]:
            with self.subTest(target=target), self.assertRaisesRegex(AssertionError, reason):
                guide.write_text(f"[Invalid]({target})", encoding="utf-8")
                self.check_links(alias)

    def test_split_guide_links_and_upstream_version(self):
        host = json.loads((ROOT / "integration" / "upstream.json").read_text("utf-8"))
        host["official"] = json.loads((ROOT / "integration" / "photocraft-windows.json").read_text("utf-8"))
        host["official"]["cli_sha256"] = sha(self.cli)
        config = self.root / "host.json"
        config.write_text(json.dumps(host), encoding="utf-8")
        runtime = self.root / "split"
        populate(ROOT, runtime, self.gui, self.cli, self.core, host_config=config)
        guide = (runtime / "README.md").read_text("utf-8")
        self.assertIn(host["official"]["download"], guide)
        self.assertIn("PhotoCraft " + host["tag"], guide)
        self.assertIn("storytold/photocraft/releases/tag/" + host["tag"], guide)
        self.assertIn("](skills/photocraft-natural-shaping/references/workflows.md#", guide)
        self.check_links(runtime)

    def test_native_guide_starts_the_bundled_cli(self):
        runtime = self.root / "native"
        populate(ROOT, runtime, self.gui, self.cli, self.core)
        guide = (runtime / "README.md").read_text("utf-8")
        self.assertIn("Launch-Natural-Shaping.cmd", guide)
        self.assertTrue((runtime / "Launch-Natural-Shaping.cmd").is_file())
        self.assertNotIn("Setup-Natural-Shaping.cmd", guide)
        self.check_links(runtime)
