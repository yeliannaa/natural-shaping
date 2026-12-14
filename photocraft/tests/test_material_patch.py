"""Native compositor and CLI tests. No downloaded fixtures required."""
import json
import tempfile
import unittest
from pathlib import Path

from PIL import Image, ImageDraw

from natural_shaping import WorkflowError
from natural_shaping.material_patch import inspect_effect, material_patch, validate_material
from natural_shaping.quality import Quality
from scripts.local_patch_preview import run, digest

try:
    import cv2
    import numpy as np
except ImportError:
    np = None


@unittest.skipIf(np is None, "vision dependencies")
class MaterialTests(unittest.TestCase):
    def setUp(self):
        self.base = Image.new("RGBA", (112, 96), (80, 105, 120, 255))
        self.mask = Image.new("L", self.base.size, 0)
        self.mask.paste(255, (11, 12, 18, 46))
        self.mask.paste(255, (36, 40, 44, 51))

    def test_measurement_is_component_wise(self):
        out = self.base.copy()
        out.paste((81, 105, 120, 255), (11, 12, 18, 46))
        out.paste("white", (66, 50, 73, 76))
        effect = inspect_effect(self.base, out, self.mask)
        self.assertEqual([s["state"] for s in effect["regions"]], ["weak", "unchanged"])
        self.assertEqual(effect["warnings"], 2)
        self.assertTrue(effect["needs_visual_review"])

    def test_fail_closed(self):
        for kind, xy in [("sample", None), ("sample", [0, 0]), ("sample", [True, 1]),
                         ("strand", [1, 3]), ("ink", None), (None, [1, 1])]:
            with self.assertRaises(WorkflowError):
                validate_material(kind, xy)
        for opts in [{"detail_mode": True}, {"tone": {}}, {"adaptive": False}, {"mask_id": None}]:
            q = dict(mask_id="m", adaptive=True, repair_kind="pattern")
            with self.assertRaises(WorkflowError):
                Quality.patch_preview(None, "c", "v", **(q | opts))

    def test_sample_is_native_master_relative_and_respects_holes(self):
        self.mask.paste(0, (12, 13, 14, 22))
        self.base.paste("red", (61, 22, 68, 56))
        box = (10, 10, 55, 60)
        donor = self.base.crop(box)
        result, mask, _ = material_patch(self.base, donor, self.mask, box[:2], 0, {}, "sample", [50,10], False)
        self.assertEqual(result.getpixel((1,2)), (255,0,0,255))
        self.assertEqual(mask.tobytes(), self.mask.tobytes())
        for dx in (96, -12):
            with self.assertRaises(WorkflowError):
                material_patch(self.base, donor, self.mask, box[:2], 0, {}, "sample", [dx,0], False)
        self.base.putpixel((61,22), (255,255,255,0))
        with self.assertRaises(WorkflowError):
            material_patch(self.base, donor, self.mask, box[:2], 0, {}, "sample", [50,10], False)

    def test_chroma_preserves_luminance(self):
        raw = Image.new("RGBA", self.base.size, (100, 62, 108, 255))
        out, _, _ = material_patch(self.base, raw, self.mask, (0,0), 0, {}, "chroma", None, False)
        def lab(im):
            return cv2.cvtColor(np.array(im.convert("RGB")), cv2.COLOR_RGB2LAB)[15,13].astype(int)
        self.assertLessEqual(abs(lab(out)[0]-lab(self.base)[0]), 2)
        self.assertTrue((np.abs(lab(out)[1:]-lab(raw)[1:]) <= 2).all())

    def test_strand_keeps_protected_bits_and_rejects_broad_area(self):
        ImageDraw.Draw(self.base).line((14,12,14,45), fill="white")
        result, _, _ = material_patch(self.base, self.base, self.mask, (0,0), 1, {}, "strand", None, False)
        self.assertEqual(result.getpixel((14,20)), (80,105,120,255))
        self.mask.paste(255, (0,0,42,42))
        with self.assertRaises(WorkflowError):
            material_patch(self.base, self.base, self.mask, (0,0), 1, {}, "strand", None, False)

    def test_crossings_fade_without_cutting_or_bleeding(self):
        draw = ImageDraw.Draw(self.base)
        draw.line((14, 10, 14, 50), fill="white")
        draw.line((6, 27, 21, 27), fill="white")
        for kind in ("fine_light", "soft_print"):
            tile, used, _ = material_patch(self.base, self.base, self.mask, (0, 0), 1, {}, kind, None, False)
            self.assertEqual(tile.getpixel((9, 27)), self.base.getpixel((9, 27)))
            self.assertTrue((np.asarray(used) <= np.asarray(self.mask)).all())
            if kind == "fine_light":
                self.assertTrue(80 < tile.getpixel((14, 27))[0] < 220)
                self.assertEqual(tile.getpixel((13, 18)), self.base.getpixel((13, 18)))
            else:
                self.assertGreater(tile.getpixel((13, 18))[0], 80)
                self.assertLess(tile.getpixel((14, 18))[0], 255)

    def test_fine_filter_requires_opaque_context(self):
        self.base.putpixel((9, 14), (0, 0, 0, 0))
        with self.assertRaises(WorkflowError):
            material_patch(self.base, self.base, self.mask, (0, 0), 0, {}, "fine_light", None, False)

    def test_relight_keeps_grain_and_limits_drift(self):
        raw = Image.new("RGBA", self.base.size, (80, 105, 120, 255))
        raw.paste("white", (11, 22, 18, 30))
        for x in range(12, 18, 2):
            self.base.paste((95, 120, 135, 255), (x, 12, x+1, 46))
        tone = dict(strength=1, max_shift=32)
        out, _, _ = material_patch(self.base, raw, self.mask, (0,0), 1, tone, "relight", None, False)
        delta = np.asarray(out, dtype=int)-np.asarray(self.base, dtype=int)
        self.assertLessEqual(np.max(np.abs(delta)), 44)
        self.assertGreater(delta[26,14,0], 5)
        self.assertGreater(out.getpixel((14,26))[0] - out.getpixel((15,26))[0], 10)

    def test_cli_no_external_donor_or_master_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            self.base.paste("red", (61,22,68,56))
            self.base.save(d/"base.png")
            f = d/"job.json"
            cfg = dict(master=dict(file="base.png", sha256=digest(d/"base.png")), target="restore",
                       repair_kind="sample", sample_offset=[50,10], feather=0,
                       regions=[dict(mode="target", shape="rect", rect=[11,12,7,34]),
                                dict(mode="protect", shape="rect", rect=[12,15,1,1])])
            f.write_text(json.dumps(cfg), encoding="utf8")
            r=run(f, d/"preview")
            self.assertEqual(r["status"], "preview")
            with Image.open(d/"preview"/"preview.png") as result:
                self.assertEqual(result.convert("RGBA").getpixel((12,15)),self.base.getpixel((12,15)))
                self.assertEqual(result.getpixel((13,15))[:3],(255,0,0))
            self.assertEqual(digest(d/"base.png"), cfg["master"]["sha256"])
            self.assertEqual(r["diagnostics"]["effect"]["warnings"], 0)
