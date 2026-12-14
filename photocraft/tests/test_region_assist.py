"""Actual-pixel segmentation, scope protection and immutable-location tests."""

import copy
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageChops, ImageCms, ImageDraw

from natural_shaping import Project, WorkflowError
from natural_shaping.quality import Quality
from natural_shaping.region_assist import RegionAssist, dispatch, seeded_mask
from natural_shaping.storage import file_digest


class RegionAssistTests(unittest.TestCase):
    def setUp(self):
        root = Path(__file__).parent / ".tmp"
        root.mkdir(exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="regions-", dir=root)
        self.root = Path(self.temporary.name)
        self.source = self.root / "source.png"
        image = Image.new("RGBA", (96, 80), (20, 40, 80, 255))
        draw = ImageDraw.Draw(image)
        draw.rectangle((25, 15, 60, 68), fill=(210, 170, 145, 255))
        draw.rectangle((58, 35, 80, 45), fill=(210, 170, 145, 255))
        image.putpixel((40, 41), (210, 170, 145, 0))
        image.putpixel((40, 42), (210, 170, 145, 127))
        image.info["icc_profile"] = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
        image.save(self.source, icc_profile=image.info["icc_profile"])
        self.project = Project.create(self.root / "project", self.source)
        self.base = self.project.status()["current_version"]
        self.flow = RegionAssist(self.project)
        self.sha = self.project.status()["versions"][0]["image"]["sha256"]
        self.original_hash = file_digest(self.source)
        self.regions = [{"id": "wrist", "label": "Wrist and complete cuff context", "role": "wrist",
                         "rect": [20, 10, 65, 63], "context_rect": [10, 5, 80, 70],
                         "anchors": [{"id": "grip", "point": [65, 40], "label": "visible grip"}]}]

    def tearDown(self):
        self.temporary.cleanup()

    def assert_code(self, code, function, *args, **kwargs):
        with self.assertRaises(WorkflowError) as exception:
            function(*args, **kwargs)
        self.assertEqual(exception.exception.code, code)

    def suggestion(self, **kwargs):
        return self.flow.region_assist_import(self.base, self.regions, self.sha, [96, 80], **kwargs)["suggestion"]

    def preview(self, **kwargs):
        suggestion = self.suggestion()
        return self.flow.region_assist_refine(self.base, suggestion["id"], "wrist", [[30, 30]], [[15, 10]],
                                             feather=kwargs.pop("feather", 0), **kwargs)["preview"]

    def job(self, rect=None):
        plan = self.project.plan("Inspect and repair the visible wrist in context.")["plan"]
        self.project.confirm_plan(plan["id"])
        return self.project.prepare_patch(rect or [20, 10, 65, 63], self.base)["job"]

    def test_capabilities_are_honest_offline_no_models(self):
        result = self.flow.region_assist_capabilities(self.base)
        self.assertFalse(result["automatic_body_detection"])
        self.assertFalse(result["automatic_face_detection"])
        self.assertFalse(result["uses_gpu"])
        self.assertFalse(result["downloads_models"])
        self.assertEqual(result["source_sha256"], self.sha)
        self.assertEqual(result["native_size"], [96, 80])

    def test_prepared_actual_photo_task_binds_external_visual_review(self):
        task = self.flow.region_assist_prepare(self.base, ["wrist", "forearm"])["task"]
        with Image.open(task["source_path"]) as actual, Image.open(self.source) as original:
            self.assertEqual(actual.tobytes(), original.tobytes())
        suggestion = self.suggestion(provider="external_visual_review", request_id=task["id"])
        self.assertEqual(suggestion["request_id"], task["id"])
        self.assertEqual(suggestion["provider"], "external_visual_review")
        self.assert_code("region_task_required", self.suggestion, provider="external_visual_review")
        task = self.flow.region_assist_prepare(self.base, ["face"])["task"]
        self.assert_code("invalid_region", self.suggestion, provider="external_visual_review", request_id=task["id"])

    def test_provider_size_and_hash_cannot_silently_rebase(self):
        self.assert_code("invalid_argument", self.suggestion, provider="automatic_detector")
        self.assert_code("stale_evidence", self.flow.region_assist_import, self.base, self.regions, "0" * 64, [96, 80])
        self.assert_code("stale_evidence", self.flow.region_assist_import, self.base, self.regions, self.sha, [192, 160])
        self.assert_code("stale_evidence", self.flow.region_assist_import, self.base, self.regions, self.sha, [96.0, 80])

    def test_unknown_duplicate_invalid_context_and_anchor_rejected(self):
        for mutation in (lambda r: r[0].update(path="escape"), lambda r: r.append(copy.deepcopy(r[0])),
                         lambda r: r[0].update(context_rect=[20, 10, 10, 10]),
                         lambda r: r[0].update(role="guessed_hidden_hip"),
                         lambda r: r[0]["anchors"][0].update(point=[95, 79])):
            regions = copy.deepcopy(self.regions)
            mutation(regions)
            with self.assertRaises(WorkflowError):
                self.flow.region_assist_import(self.base, regions, self.sha, [96, 80])

    def test_imported_roles_do_not_control_pixel_segmentation(self):
        one = self.preview()
        self.regions[0]["role"] = "hair"
        two = self.preview()
        self.assertEqual(one["mask"]["sha256"], two["mask"]["sha256"])
        self.assertFalse(one["diagnostics"]["semantic_role_used_for_segmentation"])

    def test_actual_edge_selection_keeps_connected_branch_and_excludes_background(self):
        preview = self.preview()
        with Image.open(preview["mask_path"]) as mask:
            self.assertEqual(mask.getpixel((35, 35)), 255)
            self.assertEqual(mask.getpixel((75, 40)), 255)
            self.assertEqual(mask.getpixel((75, 25)), 0)
            self.assertEqual(mask.getpixel((15, 40)), 0)
            self.assertEqual(mask.getpixel((40, 41)), 0)
            self.assertEqual(mask.getpixel((40, 42)), 0)
        self.assertEqual(preview["diagnostics"]["working_size"], [80, 70])

    def test_geodesic_boundary_follows_pixels_with_shifted_silhouette(self):
        a = Image.new("RGBA", (80, 60), (0, 0, 180, 255))
        ImageDraw.Draw(a).rectangle((20, 10, 40, 49), fill=(200, 170, 130, 255))
        b = Image.new("RGBA", a.size, (0, 0, 180, 255))
        ImageDraw.Draw(b).rectangle((35, 10, 55, 49), fill=(200, 170, 130, 255))
        m1, _ = seeded_mask(a, [0, 0, 80, 60], [[30, 30]], [[10, 30]])
        m2, _ = seeded_mask(b, [0, 0, 80, 60], [[45, 30]], [[10, 30]])
        self.assertEqual(m1.getbbox(), (20, 10, 41, 50))
        self.assertEqual(m2.getbbox(), (35, 10, 56, 50))

    def test_mild_sensor_noise_does_not_break_connected_target(self):
        image = Image.new("RGBA", (64, 64), (20, 30, 60, 255))
        for y in range(12, 52):
            for x in range(20, 44):
                noise = ((x * 17 + y * 11) % 9) - 4
                image.putpixel((x, y), (200 + noise, 160 + noise, 130 + noise, 255))
        mask, _ = seeded_mask(image, [0, 0, 64, 64], [[30, 30]], [[5, 5]])
        self.assertEqual(mask.getbbox(), (20, 12, 44, 52))

    def test_foreground_background_conflict_and_outside_seeds_rejected(self):
        suggestion = self.suggestion()
        self.assert_code("seed_collision", self.flow.region_assist_refine, self.base, suggestion["id"], "wrist", [[30, 30]], [[30, 30]])
        self.assert_code("invalid_seed", self.flow.region_assist_refine, self.base, suggestion["id"], "wrist", [[2, 2]], [[15, 10]])
        self.assert_code("invalid_seed", self.flow.region_assist_refine, self.base, suggestion["id"], "wrist", [], [[15, 10]])

    def test_working_grid_collisions_are_not_silently_ignored(self):
        image = Image.new("RGBA", (2000, 1000), (50, 60, 70, 255))
        self.assert_code("seed_collision", seeded_mask, image, [0, 0, 2000, 1000], [[50, 50]], [[51, 51]], 64)

    def test_distant_context_does_not_expand_responsibility(self):
        self.regions[0]["rect"] = [30, 25, 10, 10]
        preview = self.preview()
        with Image.open(preview["mask_path"]) as mask:
            self.assertEqual(mask.getbbox(), (30, 25, 40, 35))
            self.assertEqual(mask.getpixel((75, 40)), 0)

    def test_hard_protection_is_union_and_wins_after_feather(self):
        preview = self.preview(feather=3, protect_regions=[{"mode": "protect", "shape": "rect", "rect": [32, 32, 5, 5]}],
                               protect_strokes=[{"mode": "protect", "points": [[50, 40]], "radius": 3}])
        with Image.open(preview["mask_path"]) as mask:
            self.assertEqual(mask.getpixel((34, 34)), 0)
            self.assertEqual(mask.getpixel((50, 40)), 0)
            self.assertEqual(mask.getpixel((19, 40)), 0)
        self.assert_code("protected_seed", self.preview, protect_regions=[{"mode": "protect", "shape": "rect", "rect": [25, 25, 10, 10]}])

    def test_confirm_requires_actual_explicit_review_and_existing_job(self):
        preview, job = self.preview(), self.job()
        self.assert_code("region_review_required", self.flow.region_assist_confirm, self.base, preview["id"], job["id"])
        self.assert_code("region_review_required", self.flow.region_assist_confirm, self.base, preview["id"], job["id"], reviewed=1)
        result = self.flow.region_assist_confirm(self.base, preview["id"], job["id"], reviewed=True)
        self.assertEqual(result["mask"]["base_version"], self.base)
        self.assertEqual(result["native_anchors"][0]["point"], [65.0, 40.0])
        self.assertFalse(result["source_pixels_modified"])
        self.assertFalse(result["confirmation"]["photograph_accepted"])
        self.assertEqual(self.project.status()["current_version"], self.base)
        self.assertEqual(self.project.status()["versions"][0]["reviews"]["training"]["state"], "not_authorized")

    def test_job_bounds_limit_the_final_quality_mask(self):
        preview, job = self.preview(), self.job([30, 25, 10, 10])
        self.assert_code("region_job_preview_required", self.flow.region_assist_confirm, self.base,
                         preview["id"], job["id"], reviewed=True)
        preview = self.preview(job_id=job["id"])
        result = self.flow.region_assist_confirm(self.base, preview["id"], job["id"], reviewed=True)
        with Image.open(result["mask"]["mask_path"]) as mask:
            self.assertEqual(mask.getbbox(), (30, 25, 40, 35))
            with Image.open(preview["mask_path"]) as viewed:
                self.assertEqual(mask.tobytes(), viewed.tobytes())

    def test_existing_saved_mask_is_applied_and_cannot_cross_jobs(self):
        job = self.job()
        saved = Quality(self.project).region_mask(job["id"], self.base, regions=[{"mode": "protect", "shape": "rect", "rect": [50, 30, 10, 20]}])["mask"]
        preview = self.preview(mask_id=saved["id"])
        result = self.flow.region_assist_confirm(self.base, preview["id"], job["id"], reviewed=True)
        with Image.open(result["mask"]["mask_path"]) as mask:
            self.assertEqual(mask.getpixel((55, 40)), 0)
        other = self.project.prepare_patch([20, 10, 65, 63], self.base)["job"]
        self.assert_code("stale_mask", self.flow.region_assist_confirm, self.base, preview["id"], other["id"], reviewed=True)

    def test_saved_soft_weights_are_not_applied_twice_at_confirmation(self):
        job = self.job()
        first = self.preview(job_id=job["id"], feather=3)
        saved = self.flow.region_assist_confirm(self.base, first["id"], job["id"], reviewed=True)["mask"]
        second = self.preview(job_id=job["id"], mask_id=saved["id"], feather=2)
        result = self.flow.region_assist_confirm(self.base, second["id"], job["id"], reviewed=True)["mask"]
        with Image.open(second["mask_path"]) as viewed, Image.open(result["mask_path"]) as actual:
            self.assertEqual(viewed.tobytes(), actual.tobytes())
            self.assertGreater(sum(viewed.histogram()[1:255]), 0)

    def test_immutable_evidence_and_source_hash_are_checked(self):
        preview = self.preview()
        path = self.project.root / "region_refinements" / (preview["id"] + ".json")
        data = json.loads(path.read_text(encoding="utf-8"))
        data["region_id"] = "other"
        path.write_text(json.dumps(data), encoding="utf-8")
        self.assert_code("integrity_error", self.flow.region_assist_state, self.base)

    def test_preview_assets_tampering_prevents_confirmation(self):
        preview, job = self.preview(), self.job()
        Path(preview["mask_path"]).write_bytes(b"tampered")
        self.assert_code("integrity_error", self.flow.region_assist_confirm, self.base, preview["id"], job["id"], reviewed=True)

    def test_original_pixels_icc_and_file_never_change(self):
        preview, job = self.preview(), self.job()
        self.flow.region_assist_confirm(self.base, preview["id"], job["id"], reviewed=True)
        with Image.open(self.source) as original, Image.open(self.project.status()["versions"][0]["image_path"]) as current:
            self.assertEqual(original.tobytes(), current.tobytes())
            self.assertEqual(original.info["icc_profile"], current.info["icc_profile"])
        self.assertEqual(file_digest(self.source), self.original_hash)

    def test_stale_expected_version_does_not_create_records(self):
        self.assert_code("stale_version", self.flow.region_assist_prepare, "other-version")
        self.assertEqual(self.flow.region_assist_state(self.base)["region_requests"], [])

    def test_unknown_dispatch_fields_are_structured_errors(self):
        self.assert_code("invalid_argument", dispatch, {"op": "region_assist_prepare", "project": str(self.project.root),
                                                       "expected_version": self.base, "unexpected": True})

    def test_extreme_values_and_invalid_protection_rejected(self):
        for kwargs in ({"max_side": True}, {"max_side": 5000}, {"edge_weight": float("nan")}, {"feather": 100},
                       {"protect_regions": {}}, {"protect_strokes": [{"mode": "target", "points": [[2, 2]]}]}):
            with self.assertRaises(WorkflowError):
                self.preview(**kwargs)

    def confirmed_treatment(self):
        from natural_shaping.treatment import Treatment
        treatment_flow = Treatment(self.project)
        objective = {"id": "wrist", "kind": "body", "label": "Visible wrist connection",
            "rect": [20, 10, 65, 63], "target": "Refine the wrist connection with the original grip intact.",
            "acceptance": "A continuous wrist and sleeve with unchanged grip texture.",
            "linked": [{"id": "context", "kind": "body", "label": "Complete forearm context", "rect": [10, 5, 80, 70]}],
            "protect": [{"id": "grip", "kind": "body", "label": "Hard protected grip", "rect": [50, 35, 5, 8]}]}
        record = treatment_flow.treatment_prepare(self.base, "natural", [objective])["treatment"]
        treatment_flow.treatment_confirm(record["id"], self.base)
        return record

    def test_execution_intrinsic_shape_and_hard_mask_cannot_be_bypassed(self):
        from natural_shaping.execution import Execution
        treatment = self.confirmed_treatment()
        execution = Execution(self.project).execution_prepare(treatment["id"], self.base)["execution"]
        objective = execution["objectives"][0]
        preview = self.preview(job_id=objective["job_id"], feather=3)
        result = self.flow.region_assist_confirm(self.base, preview["id"], objective["job_id"], reviewed=True)
        with Image.open(result["mask"]["mask_path"]) as mask, Image.open(objective["mask"]["mask_path"]) as intrinsic:
            inverse = ImageChops.invert(intrinsic.point([0] + [255] * 255))
            self.assertIsNone(ImageChops.multiply(mask, inverse).getbbox())
            self.assertEqual(mask.getpixel((52, 40)), 0)
            self.assertLess(mask.getpixel((49, 39)), 255)
            with Image.open(preview["mask_path"]) as viewed:
                self.assertEqual(mask.tobytes(), viewed.tobytes())

    def test_generic_job_does_not_drop_current_plan_hard_protection(self):
        self.confirmed_treatment()
        job = self.project.prepare_patch([20, 10, 65, 63], self.base)["job"]
        preview = self.preview()
        with Image.open(preview["mask_path"]) as mask:
            self.assertEqual(mask.getpixel((52, 40)), 0)
        result = self.flow.region_assist_confirm(self.base, preview["id"], job["id"], reviewed=True)
        with Image.open(result["mask"]["mask_path"]) as mask:
            self.assertEqual(mask.getpixel((52, 40)), 0)

    def test_actual_treatment_repair_mask_and_cancelled_round_are_mandatory(self):
        # Reuse the existing real workflow fixture rather than fabricating
        # provenance records: it prepares, records failure and adopts that
        # exact failed synthetic candidate through the public APIs.
        from tests.test_repair_strategy import RepairStrategyTests
        fixture = RepairStrategyTests()
        fixture.setUp()
        try:
            prepared = fixture.prepare(strategy_id="rebuild-connection")
            flow = RegionAssist(fixture.project)
            cap = flow.region_assist_capabilities(fixture.failed)
            regions = [{"id": "wrist", "role": "wrist", "label": "Complete cuff",
                        "rect": [20, 20, 70, 70], "context_rect": [5, 5, 118, 145]}]
            suggestion = flow.region_assist_import(fixture.failed, regions, cap["source_sha256"], [128, 160])["suggestion"]
            preview = flow.region_assist_refine(fixture.failed, suggestion["id"], "wrist", [[35, 45]], [[6, 6]], feather=3,
                                               job_id=prepared["job"]["id"])["preview"]
            result = flow.region_assist_confirm(fixture.failed, preview["id"], prepared["job"]["id"], reviewed=True)
            with Image.open(result["mask"]["mask_path"]) as mask:
                self.assertEqual(mask.getpixel((44, 40)), 0)
            fixture.strategy.repair_strategy_cancel(prepared["strategy"]["id"], fixture.failed, "Fixture round cancelled with no generated result.")
            self.assert_code("repair_round_cancelled", flow.region_assist_confirm, fixture.failed,
                             preview["id"], prepared["job"]["id"], reviewed=True)
        finally:
            fixture.tearDown()


if __name__ == "__main__":
    unittest.main()
