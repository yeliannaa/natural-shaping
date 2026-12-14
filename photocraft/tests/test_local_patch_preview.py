import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from PIL import Image, ImageDraw

from scripts.local_patch_preview import run

try:
    import cv2
    import numpy
except ImportError:
    cv2 = None


@unittest.skipIf(cv2 is None, "requires optional edge dependencies")
class TestLocalPatchPreview(unittest.TestCase):
    def setUp(self):
        tmp = Path(__file__).parent / ".tmp"
        tmp.mkdir(exist_ok=True)
        folder = TemporaryDirectory(dir=tmp)
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        im = Image.new("RGB", (420, 490), "black")
        ImageDraw.Draw(im).polygon([(0,0),(220,0),(145,460),(0,460)],fill="white")
        im.save(self.root/"master.png")
        Image.new("RGB", im.size, (101, 33, 47)).save(self.root/"donor.png")

        def ref(n):
            return dict(file=n, sha256=hashlib.sha256((self.root/n).read_bytes()).hexdigest())
        polygon = dict(mode="target",shape="polygon",points=[[0,0],[196,0],[144,460],[0,460]])
        self.cfg = dict(master=ref("master.png"), donor=ref("donor.png"), target="试验保留面料色",
                        regions=[polygon], feather=4, keep_color=True)

    def execute(self, dest):
        f = self.root/"plan.json"
        f.write_text(json.dumps(self.cfg), "utf8")
        return run(f, self.root/dest)

    def test_no_implicit_supplement_and_no_overwrite(self):
        a = self.execute("draft")
        self.assertEqual(a["status"], "review_draft")
        self.assertFalse((self.root/"draft"/"preview.png").exists())
        self.cfg["review"] = dict(draft_sha256=a["draft_sha256"], include=a["suggestions"])
        b = self.execute("joined")
        self.assertEqual(b["status"], "preview")
        self.assertEqual(len(b["regions"]), 2)
        self.assertFalse(b["diagnostics"]["tone_enabled"])
        with Image.open(self.root/"joined"/"preview.png") as im:
            self.assertEqual(im.getpixel((58,65))[:3], (101,33,47))
            self.assertEqual(im.getpixel((390,230))[:3], (0,0,0))
        with self.assertRaises(FileExistsError):
            self.execute("joined")
        self.cfg["review"]["include"] = []
        self.assertEqual(len(self.execute("skip")["regions"]), 1)

    def test_reject_changed_draft_extra_region_and_changed_file(self):
        a = self.execute("draft")
        self.cfg["review"] = dict(draft_sha256="0"*64, include=a["suggestions"])
        with self.assertRaisesRegex(ValueError, "Draft"):
            self.execute("stale")
        self.cfg["review"] = dict(draft_sha256=a["draft_sha256"], include=[self.cfg["regions"][0]])
        with self.assertRaisesRegex(ValueError, "supplement"):
            self.execute("invalid")
        self.cfg["donor"]["sha256"] = "0"*64
        with self.assertRaisesRegex(ValueError, "hash"):
            self.execute("nojob")
        self.assertFalse((self.root/"nojob").exists())
