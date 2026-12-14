import hashlib
import importlib.util
import json
import sys
from pathlib import Path
import tempfile
import unittest

from PIL import Image

from natural_shaping.errors import WorkflowError

module_path = Path(__file__).resolve().parents[1] / "scripts" / "series_review.py"
spec = importlib.util.spec_from_file_location("series_review", module_path)
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)


class SeriesReviewTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.src = self.folder / "test #原.png"
        self.second = self.folder / "test after.png"
        self.plan, self.output = self.folder / "group.json", self.folder / "review.html"
        Image.new("RGB", (80, 120), (170, 189, 132)).save(self.src)
        Image.new("RGB", (161, 240), (114, 126, 156)).save(self.second)
        self.original = hashlib.sha256(self.src.read_bytes()).hexdigest()
        self.items = [dict(id=name, source={"path": self.src.name, "sha256": self.original},
                           versions=[self.second.name], same_frame=True, cue="check the gaze",
                           regions=[[11, 10, 34, 46, "expression", "portrait"]])
                      for name in ("a", "b")]
        self.group = dict(title="one", items=self.items, stages=["source", "chosen"])
        self.doc = dict(title="portrait", groups=[self.group])

    def build(self):
        self.plan.write_text(json.dumps(self.doc), "utf-8")
        return tool.build(self.plan, self.output)["groups"][0]

    def test_image_identity_and_idempotence(self):
        view = self.build()
        self.assertTrue(view["focus"])
        self.assertEqual(view, self.build())
        self.assertEqual(hashlib.sha256(self.src.read_bytes()).hexdigest(), self.original)
        img = view["items"][0]["files"][0]
        self.assertEqual(img["sha256"], self.original)
        self.assertEqual(img["size"], [80, 120])
        self.assertEqual(img["src"], "test%20%23%E5%8E%9F.png")
        self.assertNotIn(str(self.folder), self.output.read_text("utf-8"))

    def test_nested_output_keeps_sibling_links_relative(self):
        folder = self.folder / "review #"
        folder.mkdir()
        self.output = folder / self.output.name
        image = self.build()["items"][0]["files"][0]
        self.assertEqual(image["src"], "../test%20%23%E5%8E%9F.png")

    @unittest.skipUnless(sys.platform == "win32", "Windows 8.3 path alias")
    def test_short_output_parent_does_not_embed_the_user_directory(self):
        import ctypes
        parent = self.folder / "Long local review name"
        parent.mkdir()
        long_path = parent.resolve(strict=True)
        buffer = ctypes.create_unicode_buffer(32768)
        size = ctypes.windll.kernel32.GetShortPathNameW(str(long_path), buffer, len(buffer))
        if not 0 < size < len(buffer) or Path(buffer.value) == long_path:
            self.skipTest("This volume has no 8.3 aliases")
        self.output = Path(buffer.value) / self.output.name
        image = self.build()["items"][0]["files"][0]
        self.assertEqual(image["src"], "../test%20%23%E5%8E%9F.png")
        self.assertEqual((long_path / self.output.name).read_bytes(), self.output.read_bytes())

    def test_reject_stale_input(self):
        self.items[1]["source"]["sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "hash mismatch"):
            self.build()
        self.assertFalse(self.output.exists())

    def test_do_not_replace_other_review(self):
        self.output.write_text("other", "utf-8")
        with self.assertRaises(FileExistsError):
            self.build()
        self.assertEqual(self.output.read_text("utf-8"), "other")

    def test_disable_crop_for_mismatched_frame(self):
        Image.new("RGB", (154, 240)).save(self.second)
        self.assertFalse(self.build()["focus"])

    def test_no_implicit_confirmation(self):
        self.items[1].pop("same_frame")
        self.assertFalse(self.build()["focus"])

    def test_no_implicit_face_for_multiple_sitters(self):
        self.items[0]["regions"].append([1, 1, 9, 9, "second", "portrait"])
        self.assertFalse(self.build()["focus"])

    def test_invalid_bounds_and_stage_counts(self):
        self.items[0]["regions"][0][0] = 1000
        with self.assertRaises(WorkflowError):
            self.build()
        self.items[0].pop("regions")
        self.items[1]["versions"] = []
        with self.assertRaisesRegex(ValueError, "same stages"):
            self.build()
        self.assertFalse(self.output.exists())

    def test_orientation(self):
        jpeg = self.folder / "rotated.jpg"
        exif = Image.Exif()
        exif[274] = 6
        Image.new("RGB", (240, 160)).save(jpeg, exif=exif)
        self.items[0]["versions"][0] = jpeg.name
        group = self.build()
        self.assertTrue(group["focus"])
        self.assertEqual(group["items"][0]["files"][1]["size"], [160, 240])

    def test_untrusted_titles_stay_text(self):
        self.items[1]["cue"] = "</script><p>not markup</p>"
        self.build()
        self.assertNotIn(self.items[1]["cue"], self.output.read_text("utf-8"))

    def test_no_remote_sources(self):
        self.items[1]["source"] = "https://example.invalid/test.jpg"
        with self.assertRaisesRegex(ValueError, "local files"):
            self.build()
        self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
