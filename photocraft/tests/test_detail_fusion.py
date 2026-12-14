"""Regression checks for the optional detail-preserving local compositor."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageDraw, ImageFilter

from natural_shaping import WorkflowError
from natural_shaping.adaptive_patch import adaptive_patch
from natural_shaping.presets import validate_tone
from natural_shaping.quality import Quality
from scripts.local_patch_preview import run

try:
    import numpy as np
    import cv2
except ImportError:
    np = None


@unittest.skipIf(np is None, "requires vision backend")
class DetailTests(unittest.TestCase):
    def setUp(self):
        self.tone = validate_tone(dict(enabled=True, strength=1, max_shift=32))
        self.size = (126, 98)
        self.base = Image.new("RGBA", self.size, (75, 77, 82, 255))
        self.mask = Image.new("L", self.size, 0)
        self.mask.paste(255, (9, 12, 108, 88))

    def patch(self, donor, cores=None, detail=True):
        return adaptive_patch(self.base, donor, self.mask, (0, 0), 4, self.tone,
                              auto_align=False, auto_exposure=True,
                              detail_mode=detail, repair_cores=cores)

    def test_soft_donor_cannot_erase_weave(self):
        for x in range(0, 126, 4):
            ImageDraw.Draw(self.base).line((x, 0, x, 97), fill="gray")
        soft = self.base.filter(ImageFilter.GaussianBlur(2))
        old, _, _ = self.patch(soft, detail=False)
        new, _, diag = self.patch(soft)
        def contrast(image):
            return np.std(np.asarray(image.convert("L"))[24:70, 20:100])
        self.assertLess(contrast(old), 1.)
        self.assertGreater(contrast(new), .85*contrast(self.base))
        self.assertEqual(diag["method"], "detail_v3")

    def test_glare_rejected_but_fine_line_restored(self):
        donor = self.base.copy()
        donor.paste((245, 245, 245, 255), (29, 14, 48, 85))
        donor.paste((175, 175, 175, 255), (80, 25, 82, 75))
        tile, _, diag = self.patch(donor)
        self.assertGreater(diag["components"][0]["detail"]["glare_pixels"], 300)
        self.assertLess(abs(tile.getpixel((38, 52))[0]-75), 4)
        self.assertGreater(tile.getpixel((80, 52))[0]-75, 50)

    def test_target_and_ring_use_different_light(self):
        donor = Image.new("RGBA", self.size, (138, 140, 145, 255))
        self.base.paste((12, 12, 12, 255), (59, 37, 62, 40))
        tile, mask, d = self.patch(donor, [[58, 36, 5, 5]])
        self.assertEqual(tile.getpixel((60, 38)), (75, 77, 82, 255))
        self.assertEqual(mask.getpixel((60, 38)), 255)
        self.assertEqual(mask.getbbox(), (55, 33, 66, 44))
        self.assertEqual(d["components"][0]["detail"]["core_pixels"], 25)

    def test_scope_limits_and_context_offset(self):
        src = self.base.crop((4, 7, 120, 92))
        self.mask.paste(0, (43, 26, 49, 42))
        self.mask.paste(80, (73, 36, 77, 52))
        tile, mask, _ = adaptive_patch(self.base, src, self.mask, (4, 7), 2, self.tone,
                                      False, True, True, [[73, 40, 3, 3]])
        self.assertEqual(tile.size, src.size)
        self.assertEqual(mask.getpixel((74, 41)), 80)
        self.assertEqual(mask.getpixel((46, 31)), 0)
        self.assertEqual(mask.getbbox(), (70, 37, 79, 46))

    def test_core_must_be_inside_one_valid_opaque_component(self):
        donor = self.base.copy()
        self.mask.paste(0, (45, 35, 47, 39))
        donor.putpixel((28, 20), (200, 30, 6, 180))
        for boxes in ([], [[-1, 30, 2, 4]], [[True, 24, 5, 3]], [[44, 34, 6, 7]],
                      [[27, 20, 2, 5]], [[13, 18, 84, 60]], [[10, 5, 4, 3]], [[9, 20, 5, 4]]*129):
            with self.subTest(boxes=str(boxes)[:30]), self.assertRaises(WorkflowError):
                self.patch(donor, boxes)
        with self.assertRaises(WorkflowError):
            self.patch(donor, [[16, 38, 1, 1]], detail=False)

    def test_skips_disconnected_areas_without_core(self):
        donor = self.base.copy()
        self.mask.paste(0, (40, 0, 48, 98))
        box = [[58, 36, 5, 5]]
        _, mask, _ = self.patch(donor, box)
        self.assertIsNone(mask.crop((0, 0, 45, 98)).getbbox())
        self.assertIsNotNone(mask.getbbox())

    def test_manual_tone_is_not_silently_overridden(self):
        for opts in (dict(adaptive=False), dict(adaptive=True, tone={"enabled": False}),
                     dict(adaptive=True, tone={"max_shift": 12})):
            with self.assertRaises(WorkflowError):
                Quality.patch_preview(None, "id", "v", detail_mode=True, **opts)

    def test_cli_preview_bound_to_cores_and_mask(self):
        from natural_shaping import Project
        scratch = Path(__file__).parent / ".tmp"
        scratch.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=scratch) as tmp:
            folder = Path(tmp)
            master = Image.new("RGBA", (800, 800), (75, 77, 82, 255))
            master.save(folder/"orig.png")
            master.paste((0, 0, 0, 255), (394, 392, 397, 395))
            master.save(folder/"master.png")
            def meta(name):
                return dict(file=name, sha256=hashlib.sha256((folder/name).read_bytes()).hexdigest())
            cfg = dict(master=meta("master.png"), donor=meta("orig.png"), target="还原一个错点",
                       regions=[dict(mode="target", shape="rect", rect=[376, 369, 44, 49])],
                       feather=3, detail_mode=True, repair_cores=[[393, 391, 5, 5]])
            plan = folder/"plan.json"
            plan.write_text(json.dumps(cfg), "utf8")
            r = run(plan, folder/"output")
            self.assertTrue(r["diagnostics"]["outside_mask_rgba_exact"])
            with Image.open(folder/"output"/"preview.png") as im:
                self.assertEqual(im.getpixel((395, 393))[:3], (75, 77, 82))
            tree = json.loads((folder/"output"/"job"/"project.json").read_bytes())
            version = next(v for v in tree["versions"] if v["id"] == r["version"])
            self.assertEqual(version["parameters"]["repair_cores"], cfg["repair_cores"])
            crops = tree["quality_reports"][-1]["crops"]
            self.assertEqual(len(crops), 1)
            self.assertEqual(crops[0]["rect"][2:], [512, 512])
            x, y = crops[0]["rect"][:2]
            self.assertTrue(x+32 <= 393 <= x+475 and y+32 <= 391 <= y+475)
            self.assertEqual(tree["current_version"], r["base"])
            q = Quality(Project(folder/"output"/"job"))
            q.issue_add(r["base"], r["base"], [8, 5, 40, 20], "保留单独复核")
            report = q.quality_report(r["version"])["report"]
            self.assertEqual(len(report["crops"]), 2)
            self.assertEqual(report["crops"][0]["rect"], [8, 5, 40, 20])
            cfg["keep_color"] = True
            plan.write_text(json.dumps(cfg), "utf8")
            with self.assertRaises(ValueError):
                run(plan, folder/"rejected")
            self.assertFalse((folder/"rejected").exists())
