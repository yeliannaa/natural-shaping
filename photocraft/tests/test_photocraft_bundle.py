import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from natural_shaping.__main__ import dispatch
from natural_shaping.photocraft_bundle import CLI, CORE, DIST, GUI, MANIFEST, file_hash, install, prepare_settings


class PhotoCraftBundleTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.bundle = self.root / "PhotoCraft-Natural-Shaping-0.12.0"
        self.bundle.mkdir()
        for name in (CORE, GUI):
            (self.bundle / name).write_bytes(f"local release {name}".encode())
        self.official = self.root / "photocraft-0.11.1-windows-x64-portable"
        self.official.mkdir()
        for name in (CLI, GUI):
            (self.official / name).write_bytes(f"official {name}".encode())
        self.archive = self.root / "official.zip"
        with ZipFile(self.archive, "w") as writer:
            writer.write(self.official / CLI, f"{self.official.name}/{CLI}")
        data = {
            "distribution": DIST, "tag": "v0.11.1", "core_protocol": 1,
            "files": {name: file_hash(self.bundle / name) for name in (GUI, CORE)},
            "official": {
                "platform": "windows-x64", "tag": "v0.11.1", "folder": self.official.name,
                "gui_sha256": file_hash(self.official / GUI), "cli_sha256": file_hash(self.official / CLI),
                "zip_sha256": file_hash(self.archive),
            },
        }
        (self.bundle / MANIFEST).write_text(json.dumps(data), encoding="utf8")
        env = patch.dict(os.environ, {"NATURAL_SHAPING_REGISTRY_DIR": str(self.root / "registrations")})
        env.start()
        self.addCleanup(env.stop)

    def test_install_hashes_the_official_zip_and_registers_a_distinct_bundle(self):
        initial = install(self.bundle, self.archive)
        self.assertEqual((self.bundle / CLI).read_bytes(), (self.official / CLI).read_bytes())
        self.assertEqual(initial, install(self.bundle, self.official))
        receipt = json.loads(Path(initial["registration"]).read_text("utf8"))
        self.assertEqual(receipt["manifest_sha256"], file_hash(self.bundle / MANIFEST))
        self.assertNotEqual((self.bundle / GUI).read_bytes(), (self.official / GUI).read_bytes())

    def test_install_accepts_a_flat_official_zip(self):
        with ZipFile(self.archive, "w") as writer:
            writer.write(self.official / CLI, CLI)
        manifest = self.bundle / MANIFEST
        data = json.loads(manifest.read_text("utf8"))
        data["official"]["zip_sha256"] = file_hash(self.archive)
        manifest.write_text(json.dumps(data), encoding="utf8")

        install(self.bundle, self.archive)
        self.assertEqual(file_hash(self.bundle / CLI), data["official"]["cli_sha256"])

    def test_wrong_version_or_damaged_cli_creates_no_installation(self):
        (self.official / CLI).write_bytes(b"different CLI")
        with self.assertRaisesRegex(ValueError, "官方文件或版本"):
            install(self.bundle, self.official)
        self.assertFalse((self.bundle / CLI).exists())
        self.assertFalse((self.root / "registrations").exists())
        self.archive.write_bytes(b"not the verified archive")
        with self.assertRaisesRegex(ValueError, "官方 ZIP"):
            install(self.bundle, self.archive)

    def test_migration_preserves_data_and_restores_only_managed_paths(self):
        data = self.root / "shared"
        data.mkdir()
        old = self.root / "natural-shaping-0.11.0"
        config = data / "natural-shaping-settings.json"
        config.write_text(json.dumps({"core_executable": str(old / CORE), "photocraft_cli": str(old / CLI),
            "core_arguments": ["request"], "project_root": "custom-projects",
            "shared_presets_dir": "custom-library"}), encoding="utf8")
        prepare_settings(self.bundle.resolve(), data.resolve())
        self.assertEqual(json.loads(config.read_text("utf8")), {"core_arguments": ["request"],
            "project_root": "custom-projects", "shared_presets_dir": "custom-library"})

        custom = {"core_executable": str(old / CORE), "core_arguments": ["other-tool"],
                  "photocraft_cli": str(self.root / "tools" / CLI), "model_root": "custom-models"}
        config.write_text(json.dumps(custom), encoding="utf8")
        prepare_settings(self.bundle.resolve(), data.resolve())
        self.assertEqual(json.loads(config.read_text("utf8")), custom)

    def test_migration_recognizes_cli_from_a_split_bundle_in_another_directory(self):
        install(self.bundle, self.archive)
        new_bundle = self.root / "other-location" / "PhotoCraft-Natural-Shaping-0.12.0"
        data = self.root / "data-location" / "shared"
        data.mkdir(parents=True)
        config = data / "natural-shaping-settings.json"
        config.write_text(json.dumps({"photocraft_cli": str(self.bundle / CLI),
                                     "project_root": "custom-projects"}), encoding="utf8")

        prepare_settings(new_bundle, data)
        self.assertEqual(json.loads(config.read_text("utf8")), {"project_root": "custom-projects"})

    def test_capabilities_lists_file_workflows(self):
        operations = dispatch({"op": "capabilities"})["operations"]
        for prefix in ("edge_workflow", "photo_workflow"):
            self.assertTrue(all(f"{prefix}_{op}" in operations
                                for op in ("prepare", "read", "render", "accept_preview")))
