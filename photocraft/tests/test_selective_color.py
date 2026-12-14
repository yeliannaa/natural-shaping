"""Real saved masks and confirmed protection bound the selective-colour edit."""
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageCms, ImageChops

from natural_shaping import Project, WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.images import load_image
from natural_shaping.quality import Quality
from natural_shaping.selective_color import SelectiveColor, _warm_neutral
from natural_shaping.treatment import Treatment


class SelectiveColorTests(unittest.TestCase):
    def setUp(self):
        folder = Path(__file__).parent / ".tmp"
        folder.mkdir(exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="selective-color-", dir=folder)
        self.root = Path(self.tmp.name)
        self.source = self.root / "source.png"
        image = Image.new("RGBA", (128, 96), (155, 100, 95, 255))
        for y in range(20, 40):
            for x in range(15, 35):
                image.putpixel((x, y), (20, 105, 110, 255))
        image.putpixel((40, 40), (160, 100, 95, 0))
        image.putpixel((41, 40), (160, 100, 95, 75))
        self.icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
        image.save(self.source, icc_profile=self.icc)
        self.project = Project.create(self.root / "project", self.source)
        self.base = self.project.status()["current_version"]
        plan = self.project.plan("Warm background correction; keep the subject and its original colour.",
                                 [{"id": "whole", "label": "Whole photograph"}])["plan"]
        self.project.confirm_plan(plan["id"])
        self.engine = SelectiveColor(self.project)

    def tearDown(self):
        self.tmp.cleanup()

    def make_mask(self, rect=(0, 0, 128, 96), protect=None):
        job = self.project.prepare_patch(list(rect), self.base)["job"]
        regions = [] if protect is None else [{"mode": "protect", "shape": "rect", "rect": protect}]
        return Quality(self.project).region_mask(job["id"], self.base, regions=regions)["mask"]

    def assert_code(self, code, function, *args, **kwargs):
        with self.assertRaises(WorkflowError) as caught:
            function(*args, **kwargs)
        self.assertEqual(caught.exception.code, code)

    def test_capabilities_and_defaults_are_read_only(self):
        manifest = self.project.manifest_path.read_bytes()
        defaults = self.engine.selective_color_defaults(self.base)
        self.assertTrue(defaults["requires_saved_responsibility_mask"])
        self.assertFalse(defaults["automatic_semantic_detection"])
        self.assertIn("selective_color_preview", dispatch({"op": "capabilities"})["operations"])
        self.assertEqual(self.project.manifest_path.read_bytes(), manifest)

    def test_neutral_is_exact_and_does_not_adopt(self):
        mask = self.make_mask()
        result = self.engine.selective_color_preview(self.base, mask["id"], strength=0)
        self.assertEqual(load_image(result["version"]["image_path"]).tobytes(), load_image(self.source).tobytes())
        self.assertEqual(result["diagnostics"]["changed_pixels"], 0)
        self.assertEqual(self.project.status()["current_version"], self.base)
        self.project.verify(result["version"]["id"])

    def test_local_hsl_replays_and_preserves_frozen_and_transparent_samples(self):
        mask = self.make_mask(rect=(8, 8, 100, 80), protect=[55, 45, 15, 12])
        result = self.engine.selective_color_preview(self.base, mask["id"], mode="hsl",
                                                    hue=15, saturation=-20, lightness=-10, feather=3)
        before = load_image(self.source)
        after = load_image(result["version"]["image_path"])
        self.assertEqual(result["diagnostics"]["outside"]["changed"], 0)
        self.assertGreater(result["diagnostics"]["inside"]["over_8"], 0)
        for point in [(40, 40), (41, 40), (60, 50), (0, 0)]:
            self.assertEqual(before.getpixel(point), after.getpixel(point))
        self.assertEqual(after.info["icc_profile"], self.icc)
        self.project.verify(result["version"]["id"])
        for key, value in (("strength", .5), ("hue", 181), ("saturation", 101), ("lightness", True)):
            self.assert_code("invalid_argument", self.engine.selective_color_preview, self.base,
                             mask["id"], mode="hsl", **{key: value})

    def test_actual_warm_correction_keeps_teal_alpha_icc_and_saved_protection(self):
        mask = self.make_mask(protect=[55, 45, 15, 12])
        result = self.engine.selective_color_preview(self.base, mask["id"], strength=.85)
        before = load_image(self.source)
        after = load_image(result["version"]["image_path"])
        self.assertNotEqual(before.getpixel((80, 50)), after.getpixel((80, 50)))
        self.assertLess(after.getpixel((80, 50))[0] - after.getpixel((80, 50))[1],
                        before.getpixel((80, 50))[0] - before.getpixel((80, 50))[1])
        for point in ((20, 25), (40, 40), (41, 40), (60, 50)):
            self.assertEqual(before.getpixel(point), after.getpixel(point))
        self.assertEqual(before.getchannel("A").tobytes(), after.getchannel("A").tobytes())
        self.assertEqual(after.info["icc_profile"], self.icc)
        self.assertTrue(result["diagnostics"]["outside_mask_rgba_exact"])
        self.assertFalse(result["diagnostics"]["geometry_changed"])
        self.project.verify(result["version"]["id"])

    def test_confirmed_treatment_hard_protection_is_enforced(self):
        flow = Treatment(self.project)
        objective = {"id": "whole", "kind": "canvas", "label": "Whole photo",
            "rect": [0, 0, 128, 96], "target": "Reduce warm background only.",
            "acceptance": "Keep the protected figure exactly unchanged.", "linked": [],
            "protect": [{"id": "figure", "kind": "prop", "label": "Figure",
                         "rect": [50, 30, 30, 30]}]}
        treatment = flow.treatment_prepare(self.base, "natural", [objective])["treatment"]
        flow.treatment_confirm(treatment["id"], self.base)
        mask = self.make_mask()
        result = self.engine.selective_color_preview(self.base, mask["id"], strength=1)
        before, after = load_image(self.source), load_image(result["version"]["image_path"])
        self.assertEqual(before.crop((50, 30, 80, 60)).tobytes(), after.crop((50, 30, 80, 60)).tobytes())
        self.assertNotEqual(before.getpixel((100, 70)), after.getpixel((100, 70)))
        self.assertEqual(result["version"]["parameters"]["treatment_id"], treatment["id"])
        self.project.verify(result["version"]["id"])

    def test_missing_mask_invalid_strength_and_stale_version_fail(self):
        self.assert_code("invalid_argument", self.engine.selective_color_preview, self.base, "")
        mask = self.make_mask()
        for value in (True, -0.01, 1.01, float("nan")):
            self.assert_code("invalid_argument", self.engine.selective_color_preview, self.base, mask["id"], strength=value)
        result = self.engine.selective_color_preview(self.base, mask["id"], strength=.3)
        self.project.adopt(result["version"]["id"], self.base)
        self.assert_code("stale_mask", self.engine.selective_color_preview, result["version"]["id"], mask["id"])

    def test_feather_remains_inside_responsibility_and_protection(self):
        mask = self.make_mask(rect=(8, 8, 100, 80), protect=[50, 40, 12, 12])
        result = self.engine.selective_color_preview(self.base, mask["id"], strength=1, feather=12)
        before, after = load_image(self.source), load_image(result["version"]["image_path"])
        self.assertEqual(before.getpixel((7, 60)), after.getpixel((7, 60)))
        self.assertEqual(before.getpixel((55, 45)), after.getpixel((55, 45)))
        def change(x, y):
            return sum(abs(a-b) for a,b in zip(before.getpixel((x,y)),after.getpixel((x,y))))
        self.assertGreater(change(30, 60), change(8, 60))
        self.assertGreater(change(30, 60), 0)
        self.project.verify(result["version"]["id"])
        for value in (-1, 257, True, float("nan")):
            self.assert_code("invalid_argument", self.engine.selective_color_preview, self.base, mask["id"], feather=value)

    def test_old_mask_is_rejected_after_new_confirmed_structured_plan_on_same_source(self):
        old_mask = self.make_mask()
        flow = Treatment(self.project)
        objective = {"id": "whole", "kind": "canvas", "label": "New whole photo plan",
            "rect": [0, 0, 128, 96], "target": "A new confirmed treatment for the photo.",
            "acceptance": "The new protection cannot be bypassed.", "linked": [],
            "protect": [{"id": "figure", "kind": "prop", "label": "Figure", "rect": [30, 30, 25, 25]}]}
        treatment = flow.treatment_prepare(self.base, "natural", [objective])["treatment"]
        flow.treatment_confirm(treatment["id"], self.base)
        versions = len(self.project.status()["versions"])
        self.assert_code("stale_treatment", self.engine.selective_color_preview, self.base, old_mask["id"])
        self.assertEqual(len(self.project.status()["versions"]), versions)

    def test_legacy_new_plan_cannot_reuse_previous_plans_mask(self):
        old_mask = self.make_mask()
        plan = self.project.plan("A new source-bound plan with a different task.",
                                 [{"id": "new-target", "label": "New task"}])["plan"]
        self.project.confirm_plan(plan["id"])
        versions = len(self.project.status()["versions"])
        self.assert_code("stale_plan", self.engine.selective_color_preview, self.base, old_mask["id"])
        self.assertEqual(len(self.project.status()["versions"]), versions)
        new_mask = self.make_mask()
        result = self.engine.selective_color_preview(self.base, new_mask["id"], strength=.6)
        self.assertEqual(result["version"]["parameters"]["plan_id"], plan["id"])
        self.project.verify(result["version"]["id"])

    def test_bounded_candidate_matches_full_frame_reference(self):
        mask = self.make_mask(rect=(8, 8, 100, 80), protect=[50, 40, 12, 12])
        result = self.engine.selective_color_preview(self.base, mask["id"], strength=.85)
        source = load_image(self.source)
        with Image.open(mask["mask_path"]) as saved:
            alpha = source.getchannel("A").point([0] * 255 + [255])
            effective = ImageChops.multiply(saved.convert("L"), alpha)
        expected = Image.composite(_warm_neutral(source, .85), source, effective)
        after = load_image(result["version"]["image_path"])
        self.assertEqual(after.tobytes(), expected.tobytes())


if __name__ == "__main__":
    unittest.main()
