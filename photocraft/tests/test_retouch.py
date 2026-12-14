"""Native finishing must preserve geometry, protected pixels and donor texture."""

import itertools
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageChops, ImageCms

from natural_shaping import Project, WorkflowError
from natural_shaping.images import load_image
from natural_shaping.quality import Quality
from natural_shaping.retouch import Retouch, _parameters, _tone_lut, dispatch
from natural_shaping.storage import file_digest


class RetouchTests(unittest.TestCase):
    def setUp(self):
        temporary_root = Path(__file__).resolve().parent / ".tmp"
        temporary_root.mkdir(exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="retouch-", dir=temporary_root)
        self.root = Path(self.temporary.name)
        self.source = self.root / "source.png"
        image = Image.new("RGBA", (128, 96))
        for y in range(image.height):
            for x in range(image.width):
                value = 35 + (x % 9) + (y % 7)
                if x > 90:
                    value = 230 + (x + y) % 8
                image.putpixel((x, y), (value, value + 3, value + 6, 255))
        image.putpixel((24, 25), (37, 71, 119, 0))
        image.putpixel((25, 25), (22, 83, 18, 75))
        self.profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
        image.save(self.source, icc_profile=self.profile)
        self.project = Project.create(self.root / "project", self.source)
        self.retouch = Retouch(self.project)
        self.quality = Quality(self.project)
        self.base = self.project.status()["current_version"]
        self.original_sha = file_digest(self.source)
        self.plan = self.project.plan("Check whole-frame light, protected makeup and texture; stage before adoption.",
                                      [{"id": "makeup", "label": "Preserve eye and lip makeup"}])["plan"]
        self.project.confirm_plan(self.plan["id"])

    def tearDown(self):
        self.temporary.cleanup()

    def assert_code(self, code, function, *args, **kwargs):
        with self.assertRaises(WorkflowError) as error:
            function(*args, **kwargs)
        self.assertEqual(error.exception.code, code)

    def image(self, result):
        return load_image(result["version"]["image_path"])

    def mask(self, protection=None, rect=None):
        job = self.project.prepare_patch(rect or [10, 10, 85, 70], self.base)["job"]
        regions = [] if protection is None else [{"mode": "protect", "shape": "rect", "rect": protection}]
        return self.quality.region_mask(job["id"], self.base, regions=regions)["mask"]

    def test_defaults_are_read_only_portable_and_copy_safe(self):
        before = self.project.manifest_path.read_bytes()
        result = self.retouch.retouch_defaults(self.base)
        self.assertEqual(result["defaults"]["exposure"], 0)
        self.assertFalse(result["automatic_face_detection"])
        result["recipes"][0]["parameters"]["exposure"] = 1
        self.assertEqual(self.retouch.retouch_defaults()["recipes"][0]["parameters"]["exposure"], 0)
        self.assertEqual(self.project.manifest_path.read_bytes(), before)

    def test_neutral_preview_preserves_every_rgba_byte_icc_and_master(self):
        result = self.retouch.retouch_preview(self.base)
        before, after = load_image(self.source), self.image(result)
        self.assertEqual(before.tobytes(), after.tobytes())
        self.assertEqual(after.info["icc_profile"], self.profile)
        self.assertEqual(result["diagnostics"]["changed_pixels"], 0)
        self.assertEqual(self.project.status()["current_version"], self.base)
        self.assertEqual(file_digest(self.source), self.original_sha)
        self.project.verify(result["version"]["id"])

    def test_zero_opacity_is_exact_even_with_extreme_parameters(self):
        result = self.retouch.retouch_preview(self.base, {"exposure": 1.5, "tint": 1, "saturation": 1}, opacity=0)
        self.assertEqual(self.image(result).tobytes(), load_image(self.source).tobytes())
        self.assertEqual(result["diagnostics"]["changed_pixels"], 0)
        self.project.verify(result["version"]["id"])

    def test_tone_curve_is_monotone_and_endpoint_safe_across_extremes(self):
        for exposure, shadows, highlights, contrast in itertools.product((-1.5, 0, 1.5), (-1, 0, 1), (-1, 0, 1), (-1, 0, 1)):
            lut = _tone_lut(_parameters({"exposure": exposure, "shadows": shadows,
                                         "highlights": highlights, "contrast": contrast}))
            self.assertEqual((lut[0], lut[-1]), (0, 255))
            self.assertEqual(lut, sorted(lut))
        self.assertEqual(_tone_lut(_parameters({})), list(range(256)))

    def test_shadow_lift_preserves_bright_cloth_and_local_texture(self):
        result = self.retouch.retouch_preview(self.base, {"shadows": .4})
        before, after = load_image(self.source), self.image(result)
        self.assertGreater(after.getpixel((40, 40))[0], before.getpixel((40, 40))[0] + 5)
        self.assertLessEqual(abs(after.getpixel((110, 40))[0] - before.getpixel((110, 40))[0]), 1)
        self.assertNotEqual(after.getpixel((40, 40))[0], after.getpixel((41, 40))[0])
        self.assertEqual(result["diagnostics"]["clipping_before"], result["diagnostics"]["clipping_after"])
        self.assertFalse(result["diagnostics"]["smoothing"])

    def test_full_tone_preserves_alpha_hidden_pixels_profile_and_canvas(self):
        result = self.retouch.retouch_preview(self.base, {"exposure": .4, "warmth": -.3, "tint": -.2, "saturation": -.15})
        before, after = load_image(self.source), self.image(result)
        self.assertEqual(after.size, before.size)
        self.assertEqual(after.getchannel("A").tobytes(), before.getchannel("A").tobytes())
        for point in ((24, 25), (25, 25)):
            self.assertEqual(before.getpixel(point), after.getpixel(point))
        self.assertEqual(after.info["icc_profile"], self.profile)
        self.assertTrue(result["diagnostics"]["nonopaque_rgba_exact"])
        self.assertFalse(result["diagnostics"]["geometry_changed"])
        self.project.verify(result["version"]["id"])

    def test_saved_mask_and_protection_win_even_with_feather(self):
        mask = self.mask([35, 35, 12, 12])
        result = self.retouch.retouch_preview(self.base, {"exposure": .7}, mask_id=mask["id"], feather=5)
        before, after = load_image(self.source), self.image(result)
        for point in ((0, 0), (127, 95), (40, 40), (35, 35), (24, 25), (25, 25)):
            self.assertEqual(before.getpixel(point), after.getpixel(point))
        self.assertNotEqual(before.getpixel((65, 50)), after.getpixel((65, 50)))
        self.assertTrue(result["diagnostics"]["outside_mask_rgba_exact"])
        self.project.verify(result["version"]["id"])

    def test_stale_mask_cannot_follow_adopted_master(self):
        mask = self.mask()
        staged = self.retouch.retouch_preview(self.base, {"exposure": .1})["version"]
        self.project.adopt(staged["id"], self.base)
        self.assert_code("stale_mask", self.retouch.retouch_preview, staged["id"], {"exposure": .2}, mask_id=mask["id"])
        self.assert_code("stale_version", self.retouch.retouch_preview, self.base, {"exposure": .2})

    def test_tampered_mask_and_source_fail_without_saving_version(self):
        mask = self.mask()
        count = len(self.project.status()["versions"])
        Path(mask["mask_path"]).write_bytes(b"corrupt")
        self.assert_code("integrity_error", self.retouch.retouch_preview, self.base, {"shadows": .1}, mask_id=mask["id"])
        self.assertEqual(len(self.project.data["versions"]), count)
        base_path = self.project.root / self.project._version()["image"]["asset"]
        base_path.write_bytes(b"corrupt")
        self.assert_code("integrity_error", self.retouch.retouch_preview, self.base, {"shadows": .1})

    def test_parameters_reject_unknown_bool_nan_infinite_and_excess(self):
        for parameters in ([], {"beauty": 1}, {"exposure": True}, {"exposure": float("nan")},
                           {"warmth": float("inf")}, {"exposure": 1.51}, {"saturation": -1.01}):
            self.assert_code("invalid_argument", self.retouch.retouch_preview, self.base, parameters)
        self.assert_code("invalid_argument", self.retouch.retouch_preview, self.base, opacity=1.1)
        self.assert_code("invalid_argument", self.retouch.retouch_preview, self.base, feather=-1)

    def test_unconfirmed_plan_blocks_pixels_but_allows_defaults(self):
        project = Project.create(self.root / "unconfirmed", self.source)
        workflow = Retouch(project)
        base = project.status()["current_version"]
        self.assertIsInstance(workflow.retouch_defaults(base), dict)
        self.assert_code("plan_confirmation_required", workflow.retouch_preview, base)

    def test_heal_reduces_blemish_with_real_donor_texture_and_no_external_changes(self):
        before = load_image(self.source)
        for y in range(57, 64):
            for x in range(67, 74):
                before.putpixel((x, y), (8, 11, 14, 255))
        staged = self.project.checkpoint(self._save(before, "blemish.png"), self.base)["version"]
        self.project.adopt(staged["id"], self.base)
        result = self.retouch.retouch_heal(staged["id"], [43, 40], [70, 60], radius=8, feather=2)
        after = self.image(result)
        self.assertGreater(after.getpixel((70, 60))[0], before.getpixel((70, 60))[0] + 25)
        donor_values = [before.getpixel((43 + dx, 40))[0] for dx in (-2, -1, 0, 1, 2)]
        target_values = [after.getpixel((70 + dx, 60))[0] for dx in (-2, -1, 0, 1, 2)]
        self.assertGreater(len(set(target_values)), 1)
        self.assertLess(max(abs(a - b) for a, b in zip(donor_values, target_values)), 3)
        self.assertEqual(after.getpixel((43, 40)), before.getpixel((43, 40)))
        diff = ImageChops.difference(before, after)
        bbox = diff.getbbox(alpha_only=False)
        self.assertTrue(62 <= bbox[0] <= bbox[2] <= 79 and 52 <= bbox[1] <= bbox[3] <= 69)
        self.assertEqual(after.info["icc_profile"], self.profile)
        self.project.verify(result["version"]["id"])

    def _save(self, image, name):
        path = self.root / name
        image.save(path, icc_profile=image.info.get("icc_profile"))
        return path

    def test_heal_source_and_target_full_circle_bounds_are_strict(self):
        for source, target in (([-1, 40], [50, 50]), ([4, 40], [50, 50]), ([40, 40], [126, 50]),
                               ([40, 40], [50, 93]), ([40, 1], [50, 50])):
            self.assert_code("invalid_rectangle", self.retouch.retouch_heal, self.base, source, target)
        for kwargs in ({"radius": True}, {"radius": 129}, {"radius": 2.5}, {"feather": 9}, {"color_match": "yes"}):
            self.assert_code("invalid_argument", self.retouch.retouch_heal, self.base, [40, 40], [60, 60], **kwargs)
        self.assert_code("invalid_argument", self.retouch.retouch_heal, self.base, [True, 40], [60, 60])

    def test_heal_protection_and_donor_alpha_are_respected(self):
        mask = self.mask([65, 55, 12, 12])
        result = self.retouch.retouch_heal(self.base, [40, 40], [70, 60], mask_id=mask["id"])
        self.assertEqual(self.image(result).getpixel((70, 60)), load_image(self.source).getpixel((70, 60)))
        result = self.retouch.retouch_heal(self.base, [24, 25], [65, 50], radius=4, feather=0)
        before, after = load_image(self.source), self.image(result)
        self.assertEqual(after.getpixel((65, 50)), before.getpixel((65, 50)))
        self.assertEqual(after.getpixel((66, 50)), before.getpixel((66, 50)))
        self.assertEqual(after.getchannel("A").tobytes(), before.getchannel("A").tobytes())

    def test_heal_same_point_identity_and_bounded_optional_color_match(self):
        same = self.retouch.retouch_heal(self.base, [40, 40], [40, 40])
        self.assertEqual(self.image(same).tobytes(), load_image(self.source).tobytes())
        result = self.retouch.retouch_heal(self.base, [40, 40], [105, 50], color_match=True)
        self.assertTrue(all(abs(value) <= 12 for value in result["diagnostics"]["parameters"]["color_shift"]))
        self.assertEqual(result["diagnostics"]["parameters"]["max_color_shift"], 12)
        self.project.verify(result["version"]["id"])

    def test_stage_has_pending_acceptance_and_bound_native_report(self):
        result = self.retouch.retouch_preview(self.base, {"warmth": -.2, "saturation": -.05})
        self.assertEqual(result["version"]["reviews"]["visual"]["state"], "pending")
        self.assertEqual(result["version"]["reviews"]["user"]["state"], "pending")
        self.assertEqual(result["version"]["risks"][0]["state"], "pending")
        self.assertEqual(result["report"]["version_id"], result["version"]["id"])
        self.assertEqual(result["report"]["reference_version"], self.base)
        self.assertEqual(result["report"]["native_size"], [128, 96])
        self.assertGreater(result["diagnostics"]["changed_pixels"], 0)
        self.assertEqual(len(result["diagnostics"]["channel_before"]["mean"]), 3)
        self.assertIn("composite_replay_exact", self.project.verify(result["version"]["id"])["version"]["reviews"]["technical"]["checks"])

    def test_dispatch_rejects_unknown_fields_and_needs_project(self):
        self.assert_code("invalid_request", dispatch, {"op": "retouch_defaults"})
        self.assert_code("unknown_operation", dispatch, {"op": "bad", "project": str(self.project.root)})
        self.assert_code("invalid_argument", dispatch, {"op": "retouch_preview", "project": str(self.project.root),
                                                         "expected_version": self.base, "unexpected": 1})
        result = dispatch({"op": "retouch_preview", "project": str(self.project.root), "expected_version": self.base,
                           "parameters": {"exposure": .05}})
        self.assertEqual(result["version"]["parent_id"], self.base)


if __name__ == "__main__":
    unittest.main()
