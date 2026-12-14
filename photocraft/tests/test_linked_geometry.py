"""Linked controls change actual pixels while stable anchors and source persist."""

import copy
import json
import math
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from PIL import Image, ImageCms

from natural_shaping import Project, WorkflowError
from natural_shaping.geometry import Geometry, KERNEL_GRADIENT, _field, _kernel, _solve
from natural_shaping.images import load_image
from natural_shaping.inspection import Inspection
from natural_shaping.linked_geometry import LinkedGeometry, _compile_groups, dispatch
from natural_shaping.quality import Quality
from natural_shaping.render_stack import RenderStack
from natural_shaping.retouch import Retouch
from natural_shaping.storage import file_digest


class LinkedGeometryTests(unittest.TestCase):
    def setUp(self):
        temporary_root = Path(__file__).resolve().parent / ".tmp"
        temporary_root.mkdir(exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(prefix="linked-", dir=temporary_root)
        self.root = Path(self.temp.name)
        self.source = self.root / "source.png"
        image = Image.new("RGBA", (256, 256))
        for y in range(256):
            for x in range(256):
                image.putpixel((x, y), (x, y, 30 + (x * 7 + y * 17) % 160, 255))
        image.putpixel((230, 230), (81, 9, 188, 0))
        image.putpixel((231, 230), (118, 29, 8, 79))
        self.profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
        image.save(self.source, icc_profile=self.profile)
        self.source_sha = file_digest(self.source)
        self.project = Project.create(self.root / "project", self.source)
        self.linked = LinkedGeometry(self.project)
        self.base = self.current = self.project.status()["current_version"]
        plan = self.project.plan("Review whole face, wig, neck and shoulder relationships.",
                                 [{"id": "linked", "label": "Linked shape and unchanged contacts"}])["plan"]
        self.project.confirm_plan(plan["id"])
        self.face = {"id": "face-group", "label": "Whole face and adjacent outline", "kind": "face_head", "scope": "face", "strength": 1,
                     "drags": [{"id": "left", "label": "Left whole outline", "source": [85, 80], "target": [87, 80], "radius": 32},
                               {"id": "right", "label": "Right whole outline", "source": [135, 80], "target": [133, 80], "radius": 32}],
                     "stable_anchors": [{"id": "neck", "label": "Stable neck junction", "point": [110, 115], "radius": 32}],
                     "control_regions": [{"id": "face", "role": "face", "kind": "face", "label": "Full face axis", "rect": [50, 50, 130, 95]},
                                         {"id": "wig", "role": "hair", "kind": "hair", "label": "Wig outer contour", "rect": [35, 30, 145, 110]},
                                         {"id": "neck", "role": "neck_shoulder", "kind": "body", "label": "Ear neck shoulder connection", "rect": [55, 90, 120, 70]}]}
        self.waist = {"id": "waist-group", "label": "Waist hip clothing", "kind": "waist_hip", "scope": "body", "strength": 1,
                      "drags": [{"id": "left", "label": "Left waist contour", "source": [85, 180], "target": [87, 180], "radius": 30},
                                {"id": "right", "label": "Right hip contour", "source": [135, 180], "target": [133, 180], "radius": 30}],
                      "stable_anchors": [{"id": "hip", "label": "Stable seated contact", "point": [110, 215], "radius": 30}],
                      "control_regions": [{"id": "waist", "role": "waist_hip", "kind": "body", "label": "Whole waist hip", "rect": [35, 145, 145, 105]},
                                          {"id": "cloth", "role": "cloth", "kind": "body", "label": "Whole clothing and seam", "rect": [35, 145, 145, 105]}]}

    def tearDown(self):
        self.temp.cleanup()

    def preview(self, groups=None, **kwargs):
        return self.linked.linked_geometry_preview(kwargs.pop("expected_version", self.current), kwargs.pop("base_version", self.base),
                                                    [copy.deepcopy(self.face)] if groups is None else groups, **kwargs)

    def image(self, result):
        return load_image(result["version"]["image_path"])

    def adopt(self, result):
        self.project.adopt(result["version"]["id"], self.current)
        self.current = result["version"]["id"]

    def assert_code(self, code, function, *args, **kwargs):
        with self.assertRaises(WorkflowError) as error:
            function(*args, **kwargs)
        self.assertEqual(error.exception.code, code)

    def mask(self, protection=None):
        job = self.project.prepare_patch([0, 0, 256, 256], self.current)["job"]
        regions = [] if protection is None else [{"mode": "protect", "shape": "rect", "rect": protection}]
        return Quality(self.project).region_mask(job["id"], self.current, regions=regions)["mask"]

    def test_expression_review_requires_distinct_lip_and_upper_controls(self):
        group = copy.deepcopy(self.face)
        group["kind"] = "expression"
        group["control_regions"] = [
            {"role": key, "rect": rect, "id": key, "label": key, "kind": "face"}
            for key, rect in [("face", [28, 25, 175, 145]), ("eyelid", [90, 42, 34, 15]),
                              ("cheek", [95, 56, 28, 12]), ("lip_seam", [75, 70, 75, 20])]]
        self.assert_code("linked_region_required", self.preview, [group])
        group["stable_anchors"][0]["point"] = [108, 60]
        group["stable_anchors"][0]["radius"] = 24
        result = self.preview([group])
        report = result["diagnostics"]["deformation_review"]
        self.assertTrue(report["advisory_only"])
        self.assertTrue(any("唇区" in msg for msg in report["warnings"]))
        self.assertEqual(len(report["lip_regions"]), 1)
        self.assertGreater(report["lip_regions"][0]["width_ratio"], 0)
        self.assertIn("edge_height_change_px", report["lip_regions"][0])
        self.assertGreater(report["sample_count"], 0)
        self.assertLess(report["min_stretch"], 1)
        self.assertGreater(report["max_stretch"], 1)
        self.project.verify(result["version"]["id"])

    def test_defaults_are_readonly_manual_and_current_source(self):
        before = self.project.manifest_path.read_bytes()
        result = self.linked.linked_geometry_defaults(self.current)
        self.assertEqual(result["base_version"], self.base)
        self.assertTrue(Path(result["stable_base"]["image_path"]).is_file())
        self.assertEqual({item["kind"] for item in result["templates"]}, {"face_head", "waist_hip", "leg_balance", "expression"})
        self.assertFalse(result["automatic_body_detection"])
        self.assertFalse(result["fixed_target_proportions"])
        self.assertEqual(self.project.manifest_path.read_bytes(), before)

    def test_joint_moving_points_and_stable_anchor_constrain_actual_field(self):
        result = self.preview()
        operation = result["version"]["parameters"]["operations"][0]
        for control in result["actual_drags"]:
            dx, dy = _field(*control["source"], operation["drags"], operation["coefficients"])
            self.assertAlmostEqual(control["source"][0] + dx, control["effective_target"][0], places=8)
            self.assertAlmostEqual(control["source"][1] + dy, control["effective_target"][1], places=8)
        before, after = load_image(self.source), self.image(result)
        self.assertEqual(after.getpixel((87, 80))[0], before.getpixel((85, 80))[0])
        self.assertLessEqual(abs(after.getpixel((133, 80))[0] - before.getpixel((135, 80))[0]), 1)
        self.assertEqual(after.getpixel((110, 115)), before.getpixel((110, 115)))
        self.assertLess(result["stable_anchors"][0]["displacement_pixels"], 1e-7)
        self.assertEqual(result["diagnostics"]["sampling_passes"], 1)
        self.assertEqual(result["diagnostics"]["joint_field_count"], 1)
        self.project.verify(result["version"]["id"])

    def test_global_group_strength_moves_both_controls(self):
        group = copy.deepcopy(self.face)
        group["strength"] = .5
        result = self.preview([group])
        moving = [item for item in result["actual_drags"] if not item["stable_anchor"]]
        self.assertEqual([item["effective_target"] for item in moving], [[86, 80], [134, 80]])
        after = self.image(result)
        self.assertEqual(after.getpixel((86, 80))[0], 85)
        self.assertLessEqual(abs(after.getpixel((134, 80))[0] - 135), 1)

    def test_two_face_body_groups_share_single_solve_and_sample(self):
        from natural_shaping import linked_geometry
        original = linked_geometry._solve
        with patch("natural_shaping.linked_geometry._solve", wraps=original) as solve:
            result = self.preview([self.face, self.waist])
        self.assertEqual(solve.call_count, 1)
        self.assertEqual(len(result["version"]["parameters"]["operations"]), 1)
        self.assertEqual(result["diagnostics"]["linked_group_count"], 2)
        self.assertEqual(result["diagnostics"]["sampling_passes"], 1)
        self.assertEqual(result["version"]["parameters"]["scopes"], ["body", "face"])
        self.assertEqual(self.image(result).getpixel((87, 180))[0], 85)
        self.assertEqual(self.image(result).getpixel((110, 215)), load_image(self.source).getpixel((110, 215)))

    def test_stable_anchor_changes_nonzero_unconstrained_field_to_actual_zero(self):
        group = copy.deepcopy(self.face)
        group["stable_anchors"][0]["point"] = [102, 88]
        result = self.preview([group])
        operation = result["version"]["parameters"]["operations"][0]
        moving = [control for control in operation["drags"] if not control["stable_anchor"]]
        coefficients = _solve([[_kernel(*control["source"], basis) for basis in moving] for control in moving],
                              [[control["effective_target"][axis] - control["source"][axis] for axis in range(2)] for control in moving])
        self.assertGreater(math.hypot(*_field(102, 88, moving, coefficients)), .1)
        self.assertLess(math.hypot(*_field(102, 88, operation["drags"], operation["coefficients"])), 1e-8)
        before_pixel, after_pixel = load_image(self.source).getpixel((102, 88)), self.image(result).getpixel((102, 88))
        self.assertLessEqual(max(abs(a - b) for a, b in zip(before_pixel, after_pixel)), 1)

    def test_disjoint_groups_have_safe_overlap_bound_not_global_strength_sum(self):
        operation = _compile_groups([self.face, self.waist], (256, 256))
        global_sum = sum(KERNEL_GRADIENT * math.hypot(*coefficient) / control["radius"]
                         for control, coefficient in zip(operation["drags"], operation["coefficients"]))
        self.assertGreater(global_sum, .35)
        self.assertLess(operation["mapping"]["gradient_bound"], .35)
        # Check the continuous field numerically at subpixel positions as a
        # separate sanity check on the conservative rectangle-overlap bound.
        for y in range(45, 235, 9):
            for x in range(50, 165, 9):
                point = [x + .31, y + .47]
                centre = _field(*point, operation["drags"], operation["coefficients"])
                px = _field(point[0] + .0001, point[1], operation["drags"], operation["coefficients"])
                py = _field(point[0], point[1] + .0001, operation["drags"], operation["coefficients"])
                norm = math.sqrt(sum(((a - b) / .0001) ** 2 for a, b in zip(px + py, centre + centre)))
                self.assertLessEqual(norm, operation["mapping"]["gradient_bound"] + 1e-4)

    def test_empty_recipe_is_exact_and_no_mesh(self):
        result = self.preview([])
        self.assertEqual(self.image(result).tobytes(), load_image(self.source).tobytes())
        self.assertEqual(result["actual_drags"], [])
        self.assertEqual(result["diagnostics"]["sampling_passes"], 0)
        self.project.verify(result["version"]["id"])

    def test_zero_strength_exact_including_alpha_hidden_rgb_icc(self):
        group = copy.deepcopy(self.face)
        group["strength"] = 0
        result = self.preview([group])
        self.assertEqual(self.image(result).tobytes(), load_image(self.source).tobytes())
        self.assertEqual(self.image(result).info["icc_profile"], self.profile)
        self.assertEqual(result["diagnostics"]["mesh_cells"], 0)

    def test_same_source_same_parameters_repeat_is_pixel_exact(self):
        first = self.preview()
        for _ in range(3):
            self.assertEqual(self.image(self.preview()).tobytes(), self.image(first).tobytes())
        self.assertEqual(self.project.status()["current_version"], self.base)

    def test_adopt_edit_restore_and_repeat_do_not_accumulate_softening(self):
        first = self.preview()
        self.adopt(first)
        weaker = copy.deepcopy(self.face)
        weaker["strength"] = .4
        self.adopt(self.preview([weaker]))
        restored = self.preview()
        self.assertEqual(self.image(restored).tobytes(), self.image(first).tobytes())
        self.adopt(restored)
        self.assertEqual(self.linked.linked_geometry_defaults(self.current)["base_version"], self.base)
        for _ in range(3):
            again = self.preview()
            self.assertEqual(self.image(again).tobytes(), self.image(first).tobytes())
            self.adopt(again)

    def test_empty_after_adoption_restores_original_without_sampling(self):
        self.adopt(self.preview())
        result = self.preview([])
        self.assertEqual(self.image(result).tobytes(), load_image(self.source).tobytes())
        self.assertEqual(result["diagnostics"]["sampling_passes"], 0)
        self.project.verify(result["version"]["id"])

    def test_source_size_alpha_icc_and_source_file_stay_unchanged(self):
        result = self.preview()
        before, after = load_image(self.source), self.image(result)
        self.assertEqual(after.size, before.size)
        self.assertEqual(after.getchannel("A").tobytes(), before.getchannel("A").tobytes())
        self.assertEqual(after.info["icc_profile"], self.profile)
        for point in [(0, 0), (230, 230), (231, 230), (255, 255)]:
            self.assertEqual(after.getpixel(point), before.getpixel(point))
        self.assertEqual(file_digest(self.source), self.source_sha)

    def test_protected_area_and_nonopaque_are_exact(self):
        mask = self.mask([198, 20, 20, 200])
        result = self.preview(mask_id=mask["id"])
        before, after = load_image(self.source), self.image(result)
        for y in range(20, 220):
            for x in range(198, 218):
                self.assertEqual(after.getpixel((x, y)), before.getpixel((x, y)))

    def test_frozen_moving_control_is_rejected_before_version_stage(self):
        mask = self.mask([85, 79, 1, 3])
        count = len(self.project.status()["versions"])
        self.assert_code("linked_frozen_control", self.preview, mask_id=mask["id"])
        self.assertEqual(len(self.project.status()["versions"]), count)

    def test_native_one_pixel_freeze_boundary_with_visible_displacement_is_rejected(self):
        mask = self.mask([89, 67, 1, 28])
        self.assert_code("linked_frozen_boundary", self.preview, mask_id=mask["id"])

    def test_stable_anchor_can_lie_on_protected_pixel_with_safe_boundary(self):
        group = copy.deepcopy(self.face)
        group["stable_anchors"][0]["point"] = [102, 88]
        mask = self.mask([102, 88, 1, 1])
        result = self.preview([group], mask_id=mask["id"])
        self.assertEqual(self.image(result).getpixel((102, 88)), load_image(self.source).getpixel((102, 88)))
        self.assertGreater(result["diagnostics"]["freeze_boundary_check"]["native_samples_checked"], 0)

    def test_lower_strength_can_resolve_freeze_boundary_safely(self):
        mask = self.mask([89, 67, 1, 28])
        group = copy.deepcopy(self.face)
        group["strength"] = .05
        result = self.preview([group], mask_id=mask["id"])
        check = result["diagnostics"]["freeze_boundary_check"]
        self.assertGreater(check["native_samples_checked"], 0)
        self.assertLessEqual(check["maximum_displacement_pixels"], .35)
        before, after = load_image(self.source), self.image(result)
        self.assertEqual(before.crop((89, 67, 90, 95)).tobytes(), after.crop((89, 67, 90, 95)).tobytes())

    def test_moving_source_on_stable_anchor_conflicts_even_across_groups(self):
        second = copy.deepcopy(self.waist)
        second["drags"] = copy.deepcopy(self.face["drags"])
        second["drags"][0]["target"] = [83, 80]
        for region in second["control_regions"]:
            region["rect"] = [0, 0, 256, 256]
        self.assert_code("linked_control_conflict", self.preview, [self.face, second])

    def test_shared_identical_control_can_be_owned_by_two_groups(self):
        second = copy.deepcopy(self.face)
        second["id"] = "face-alt"
        result = self.preview([self.face, second])
        self.assertEqual(len(result["actual_drags"]), 3)
        self.assertEqual(result["actual_drags"][0]["group_ids"], ["face-group", "face-alt"])

    def test_too_close_opposing_controls_fail_no_fold_bound(self):
        group = copy.deepcopy(self.face)
        group["drags"][1]["source"] = [90, 80]
        group["drags"][1]["target"] = [88, 80]
        self.assert_code("unsafe_linked_geometry", self.preview, [group])

    def test_unapproved_relation_kind_scope_and_missing_context_fail(self):
        group = copy.deepcopy(self.face)
        group["scope"] = "scene"
        self.assert_code("invalid_argument", self.preview, [group])
        group["scope"] = "face"
        group["control_regions"] = group["control_regions"][:1]
        self.assert_code("linked_region_required", self.preview, [group])

    def test_anchor_only_region_without_complete_influence_is_rejected(self):
        group = copy.deepcopy(self.face)
        for region in group["control_regions"]:
            region["rect"] = [80, 75, 60, 45]
        self.assert_code("linked_region_required", self.preview, [group])

    def test_one_drag_or_missing_stable_anchor_is_not_linked(self):
        group = copy.deepcopy(self.face)
        group["drags"] = group["drags"][:1]
        self.assert_code("linked_controls_required", self.preview, [group])
        group = copy.deepcopy(self.face)
        group["stable_anchors"] = []
        self.assert_code("linked_anchors_required", self.preview, [group])

    def test_leg_group_requires_explicit_knee_ankle_and_ground_context(self):
        leg = copy.deepcopy(self.waist)
        leg.update(id="leg", kind="leg_balance", label="Leg joint and contact")
        leg["control_regions"][0].update(role="leg")
        leg["control_regions"][1].update(role="knee_ankle")
        self.assert_code("linked_region_required", self.preview, [leg])
        leg["control_regions"].append({"id": "ground", "kind": "floor", "role": "ground", "label": "Actual foot contact and floor",
                                       "rect": [35, 145, 145, 105]})
        result = self.preview([leg])
        self.assertIn("floor", {region["kind"] for region in result["control_regions"]})

    def test_saved_stable_mask_is_inherited_and_cannot_be_switched_mid_recipe(self):
        mask = self.mask([198, 20, 20, 200])
        other = self.mask([200, 20, 20, 200])
        self.adopt(self.preview(mask_id=mask["id"]))
        defaults = self.linked.linked_geometry_defaults(self.current)
        self.assertEqual(defaults["mask_id"], mask["id"])
        self.assertEqual(self.preview()["version"]["parameters"]["mask_id"], mask["id"])
        self.assert_code("render_mask_conflict", self.preview, mask_id=other["id"])

    def test_tone_is_barrier_and_defaults_start_from_finished_raster(self):
        self.adopt(self.preview())
        tone = Retouch(self.project).retouch_preview(self.current, {"exposure": .1})
        self.adopt(tone)
        self.assert_code("render_barrier", self.preview)
        self.assertEqual(self.linked.linked_geometry_defaults(self.current)["base_version"], self.current)

    def test_unrelated_native_geometry_cannot_be_silently_replaced(self):
        native = Geometry(self.project).geometry_preview(self.current, self.face["drags"], "face",
                    [{key: value for key, value in region.items() if key != "role"} for region in self.face["control_regions"]])
        self.adopt(native)
        self.assert_code("linked_render_barrier", self.preview)

    def test_legacy_stack_can_read_and_replay_linked_recipe_without_losing_groups(self):
        first = self.preview([self.face, self.waist])
        self.adopt(first)
        stack = RenderStack(self.project)
        defaults = stack.render_stack_defaults(self.current)
        self.assertEqual(defaults["operations"][0]["linked_groups"][0]["id"], self.face["id"])
        replay = stack.render_stack_preview(self.current, self.base, defaults["operations"])
        self.assertEqual(self.image(replay).tobytes(), self.image(first).tobytes())

    def test_generic_stack_cannot_bypass_linked_raster_tail_restriction(self):
        native = Geometry(self.project).geometry_preview(self.current, self.face["drags"], "face",
                    [{key: value for key, value in region.items() if key != "role"} for region in self.face["control_regions"]])
        self.adopt(native)
        self.assert_code("linked_render_barrier", RenderStack(self.project).render_stack_preview,
                         self.current, self.base, [{"id": "linked", "linked_groups": [self.face]}])

    def test_generic_context_cannot_authorize_moving_controls_elsewhere(self):
        group = copy.deepcopy(self.face)
        for region in group["control_regions"]:
            region["rect"] = [30, 30, 10, 10]
        group["control_regions"].append({"id": "context", "kind": "canvas", "role": "context",
                                         "label": "Entire scene context", "rect": [0, 0, 256, 256]})
        self.assert_code("linked_region_required", self.preview, [group])

    def test_linked_groups_cannot_mix_with_sequential_warp_to_invalidate_anchors(self):
        operation = {"id": "other", "scope": "face", "drags": self.face["drags"],
                     "control_regions": [{key: value for key, value in region.items() if key != "role"}
                                         for region in self.face["control_regions"]]}
        self.assert_code("linked_recipe_conflict", RenderStack(self.project).render_stack_preview,
                         self.current, self.base, [{"id": "linked", "linked_groups": [self.face]}, operation])

    def test_geometry_inspection_requires_full_linked_stage_and_stable_context(self):
        result = self.preview([self.face, self.waist])
        pack = Inspection(self.project).inspection_prepare(result["version"]["id"])["inspection"]
        checks = pack["checks"]
        ids = {item["id"] for item in checks}
        for kind in ("face", "hair", "body"):
            self.assertIn("geometry-stage:geometry-" + kind, ids)
            self.assertIn("geometry-stable:geometry-" + kind, ids)
        self.assertIn("geometry-stable-whole", ids)
        self.assertEqual(result["report"]["diagnostics"]["linked_group_count"], 2)

    def test_invalid_numeric_metadata_unknown_fields_and_dispatch_fail_closed(self):
        group = copy.deepcopy(self.face)
        group["strength"] = float("nan")
        self.assert_code("invalid_argument", self.preview, [group])
        group = copy.deepcopy(self.face)
        group["target_proportions"] = "fixed"
        self.assert_code("invalid_argument", self.preview, [group])
        self.assert_code("invalid_argument", dispatch, {"op": "linked_geometry_preview", "project": str(self.project.root),
                                                         "expected_version": self.current, "base_version": self.base, "groups": [], "unknown": 1})

    def test_parameter_tamper_and_stale_master_are_rejected(self):
        result = self.preview()
        self.adopt(result)
        self.assert_code("stale_version", self.linked.linked_geometry_defaults, self.base)
        manifest = json.loads(self.project.manifest_path.read_text(encoding="utf-8"))
        record = next(item for item in manifest["versions"] if item["id"] == self.current)
        record["parameters"]["operations"][0]["linked_groups"][0]["strength"] = .5
        self.project.manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
        self.assert_code("integrity_error", self.linked.linked_geometry_defaults, self.current)


if __name__ == "__main__":
    unittest.main()
