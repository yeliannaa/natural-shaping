"""Quality regressions: protected RGBA pixels, native mapping and version evidence."""

import copy
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageChops

from natural_shaping import Project, WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.quality import Quality
from natural_shaping.storage import file_digest


class QualityTests(unittest.TestCase):
    def setUp(self):
        temporary_root = Path(__file__).resolve().parent / ".tmp"
        temporary_root.mkdir(exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="quality-", dir=temporary_root)
        self.root = Path(self.temporary.name)
        self.source = self.root / "source.png"
        image = Image.new("RGBA", (96, 80), (100, 110, 120, 255))
        image.putpixel((24, 25), (37, 71, 119, 0))
        image.putpixel((25, 25), (22, 83, 18, 75))
        image.save(self.source)
        self.project = Project.create(self.root / "project", self.source)
        self.quality = Quality(self.project)
        self.base = self.project.status()["current_version"]
        self.original_sha = file_digest(self.source)

    def tearDown(self):
        self.temporary.cleanup()

    def assert_code(self, code, function, *args, **kwargs):
        with self.assertRaises(WorkflowError) as error:
            function(*args, **kwargs)
        self.assertEqual(error.exception.code, code)

    def job(self, padding=None):
        plan = self.project.plan("Repair the target; protect the eyes, fabric and prop.",
                                 [{"id": "edge", "label": "No edge seam"}])["plan"]
        self.project.confirm_plan(plan["id"])
        return self.project.prepare_patch([20, 20, 48, 40], self.base,
                                          padding=padding or [8, 8, 8, 8])["job"]

    def candidate(self, job, color=(125, 130, 135, 255)):
        path = self.root / ("candidate-" + job["id"] + ".png")
        Image.new("RGBA", job["target_size"], color).save(path)
        return self.project.import_candidate(job["id"], path)["candidate"]

    def test_material_probe_does_not_write_and_matches_real_preview(self):
        from base64 import b64decode
        job = self.job()
        mask = self.quality.region_mask(job["id"], self.base, "empty", regions=[
            {"mode":"target", "shape":"rect", "rect":[31,29,28,18]},
            {"mode":"protect", "shape":"rect", "rect":[40,31,2,10]}])["mask"]
        q = dict(project=str(self.root/"project"), expected_version=self.base, adaptive=True,
                 mask_id=mask["id"], candidate_id=self.candidate(job, (157,90,56,255))["id"],
                 repair_kind="chroma", feather=2, opacity=.78)
        def snapshot():
            return {p.relative_to(self.root):file_digest(p)for p in self.root.rglob("*") if p.is_file()}
        before = snapshot()
        probe = dispatch(dict(op="quality_patch_probe", **q))
        self.assertEqual(before, snapshot())
        self.assertFalse(probe["staged"])
        self.assertTrue(probe["review_required"] and probe["outside_mask_rgba_exact"])
        x,y,w,h = probe["crop"]
        raw = b64decode(probe["after"])
        self.assertNotEqual(raw, b64decode(probe["before"]))
        actual = dispatch(dict(op="patch_preview", **q))["version"]
        with Image.open(actual["image_path"]) as im:
            self.assertEqual(raw,im.convert("RGBA").crop((x,y,x+w,y+h)).tobytes())
            self.assertEqual(im.getpixel((40,33)),(100,110,120,255))

    def test_material_probe_requires_saved_scope_and_handles_stale_data(self):
        job = self.job()
        mask = self.quality.region_mask(job["id"], self.base, "empty", regions=[
            {"mode":"target","shape":"rect","rect":[32,28,8,11]}])["mask"]
        q = dict(op="quality_patch_probe",project=str(self.root/"project"), expected_version=self.base,
                 adaptive=True, mask_id=mask["id"], candidate_id=None, repair_kind="strand")
        result = dispatch(q.copy())
        self.assertEqual(result["areas"][0]["warnings"][0]["code"],"weak")
        for change in (dict(mask_id=None),dict(adaptive=False),dict(expected_version="old"),dict(mask_id="bad")):
            with self.assertRaises(WorkflowError):
                dispatch(q|change)
        self.assertEqual(self.project.status()["current_version"],self.base)

    def test_probe_reports_clipped_coverage_and_limits_disjoint_crops(self):
        from natural_shaping.patch_probe import inspect
        from base64 import b64decode
        base = Image.new("RGBA", (560, 96), (102, 144, 112, 255))
        mask = Image.new("L", base.size)
        for i in range(35):
            mask.putpixel((i*16, 95), 255)
        p = inspect(base, base, mask, mask, "strand", 1)
        self.assertFalse(p["all_in_crop"])
        self.assertEqual(p["screening"]["status"], "incomplete")
        self.assertEqual(len(p["areas"]), 33)
        self.assertEqual(p["areas"][-1]["warnings"][0]["code"], "unmeasured")
        x,y,w,h = p["crop"]
        self.assertTrue(0 <= x <= 560-w and 0 <= y <= 96-h)
        self.assertEqual(len(b64decode(p["after"])), 4*w*h)

    def test_probe_detects_displaced_texture_and_excludes_unselected_changes(self):
        from natural_shaping.patch_probe import inspect
        a = Image.new("RGBA", (64,64), (100,100,100,255))
        b = a.copy()
        m = Image.new("L", a.size)
        m.paste(255, (16,16,48,48))
        for j in range(16,48,3):
            for i in range(16,47,3):
                a.putpixel((i,j), (170,170,170,255))
                b.putpixel((i+1,j), (170,170,170,255))
        p = inspect(a, b, m, m, "gloss", 2)
        self.assertEqual(p["screening"], {"status":"inspect","codes":["texture_shift"]})
        self.assertEqual(p["areas"][0]["suggested_kind"], "relight")
        c = a.point(lambda x: min(255,x+7))
        c.paste((0,0,255,255),(0,0,16,64))
        p = inspect(a, c, m, m, "chroma", 2)
        self.assertEqual(p["screening"], {"status":"no_flag","codes":[]})
        self.assertTrue(p["review_required"])

    def test_probe_chroma_and_highlight_signals_are_mode_specific(self):
        from natural_shaping.patch_probe import inspect
        a = Image.new("RGBA", (60,60), (150,150,150,255))
        m = Image.new("L", a.size)
        m.paste(255,(15,15,45,45))
        for kind, color, flag in [("chroma",(113,138,185,255),"chroma_spike"),
                                   ("fine_light",(80,80,80,255),"highlight_drop")]:
            b = a.copy()
            b.paste(color,(15,15,45,45))
            with self.subTest(kind=kind):
                self.assertEqual(inspect(a,b,m,m,kind,1)["screening"]["codes"],[flag])
                self.assertNotIn(flag,inspect(a,b,m,m,"pattern",1)["screening"]["codes"])
                self.assertEqual(inspect(a,Image.blend(a,b,0.5),m,m,kind,1)["screening"]["status"],"no_flag")

    def test_probe_low_match_is_not_equivalent_to_zero_alignment(self):
        from natural_shaping.patch_probe import inspect
        a = Image.new("RGBA", (60,60), (100,100,100,255))
        b = Image.new("RGBA", (60,60), (115,115,115,255))
        mask = Image.new("L", a.size)
        mask.paste(255,(15,15,45,45))
        for cause, peak, warn in [("unchanged_or_uncertain", .34, True),
                                  ("unchanged_or_uncertain", .76, False),
                                  ("manual", .10, False)]:
            comp = dict(rect=[15,15,30,30], alignment=dict(reason=cause, peak=peak))
            r = inspect(a,b,mask,mask,"relight",2,[comp])
            self.assertEqual("uncertain_reflection" in r["screening"]["codes"],warn)

    def test_probe_distinguishes_attenuation_from_texture_loss(self):
        from natural_shaping.patch_probe import inspect
        plain = Image.new("RGBA", (60, 60), (110,110,110,255))
        grid = plain.copy()
        for j in range(12,44,2):
            for i in range(12,44,2):
                grid.putpixel((i,j), (220,220,220,255))
        mask = Image.new("L", plain.size)
        mask.paste(255, (12,12,44,44))
        p = inspect(grid, plain, mask, mask, "gloss", 2)["areas"][0]
        self.assertEqual(p["suggested_kind"], "relight")
        self.assertIn("texture_loss", {s["code"] for s in p["warnings"]})
        faded = mask.point(lambda v: v//5)
        q = inspect(grid, grid, mask, faded, "gloss", 2)["areas"][0]
        self.assertIsNone(q["suggested_kind"])
        self.assertEqual({"weak","attenuated"}, {s["code"] for s in q["warnings"]})

    def test_draft_plan_overlay_never_edits_or_confirms(self):
        plan = self.project.plan("Draft target and protected makeup.")["plan"]
        result = self.quality.plan_preview(self.base, plan_id=plan["id"], regions=[
            {"mode": "target", "shape": "rect", "rect": [20, 20, 30, 30]},
            {"mode": "protect", "shape": "ellipse", "rect": [25, 25, 10, 10]}])
        self.assertFalse(result["pixels_modified"])
        self.assertEqual(self.project.status()["current_version"], self.base)
        self.assertEqual(self.project.status()["plans"][0]["state"], "draft")
        self.assertEqual(file_digest(self.source), self.original_sha)
        self.assert_code("plan_confirmation_required", self.project.prepare_patch, [20, 20, 30, 30], self.base)

    def test_protect_wins_later_target_regions_and_strokes_exact_rgba(self):
        job, regions = self.job(), [
            {"mode": "protect", "shape": "rect", "rect": [24, 24, 12, 12]},
            {"mode": "target", "shape": "rect", "rect": [20, 20, 48, 40]}]
        mask = self.quality.region_mask(job["id"], self.base, "empty", regions=regions,
                    strokes=[{"mode": "target", "points": [[20, 25], [65, 25]], "radius": 4}])["mask"]
        with Image.open(mask["mask_path"]) as grayscale:
            self.assertEqual(grayscale.getpixel((25, 25)), 0)
            self.assertEqual(grayscale.getpixel((40, 40)), 255)
        candidate = self.candidate(job)
        result = self.quality.patch_preview(candidate["id"], self.base, mask_id=mask["id"], feather=4,
                                            opacity=.75, tone={"enabled": True, "max_shift": 10})
        with Image.open(result["version"]["image_path"]) as after, Image.open(self.source) as before:
            for pos in ((24, 25), (25, 25), (0, 0), (30, 30), (90, 70)):
                self.assertEqual(before.getpixel(pos), after.getpixel(pos))
            self.assertNotEqual(before.getpixel((50, 45)), after.getpixel((50, 45)))
        self.assertTrue(result["diagnostics"]["outside_mask_rgba_exact"])
        self.assertEqual(self.project.status()["current_version"], self.base)
        self.project.verify(result["version"]["id"])

    def test_zero_alignment_identity_candidate_is_exact(self):
        job = self.job()
        candidate = self.project.import_candidate(job["id"], job["input_path"])["candidate"]
        # Preserve nonopaque source samples explicitly: candidate alpha is a layer,
        # not an instruction to replace the base transparency representation.
        mask = self.quality.region_mask(job["id"], self.base, regions=[
            {"mode": "protect", "shape": "rect", "rect": [24, 24, 3, 3]}])["mask"]
        result = self.quality.patch_preview(candidate["id"], self.base, mask_id=mask["id"])
        with Image.open(result["version"]["image_path"]) as after, Image.open(self.source) as before:
            self.assertEqual(after.tobytes(), before.tobytes())
        self.assertEqual(result["report"]["metrics"]["changed_pixels"], 0)
        self.assertFalse(result["diagnostics"]["automatic_alignment"])

    def test_explicit_translation_uses_native_context_pixels(self):
        job = self.job()
        image = Image.new("RGBA", job["target_size"], (100, 110, 120, 255))
        # Master origin is (12, 12): this marker starts at native (40, 35).
        image.putpixel((28, 23), (0, 0, 255, 255))
        path = self.root / "marker.png"
        image.save(path)
        candidate = self.project.import_candidate(job["id"], path)["candidate"]
        result = self.quality.patch_preview(candidate["id"], self.base, alignment={"dx": 3, "dy": 2})
        with Image.open(result["version"]["image_path"]) as after:
            self.assertEqual(after.getpixel((43, 37)), (0, 0, 255, 255))
            self.assertEqual(after.getpixel((40, 35)), (100, 110, 120, 255))

    def test_alignment_uncovered_pixels_stay_source_no_black_fill(self):
        job = self.job(padding=[0, 0, 0, 0])
        candidate = self.candidate(job, (245, 10, 20, 255))
        result = self.quality.patch_preview(candidate["id"], self.base, alignment={"dx": 15})
        with Image.open(result["version"]["image_path"]) as after, Image.open(self.source) as before:
            self.assertEqual(after.getpixel((23, 40)), before.getpixel((23, 40)))
            self.assertEqual(after.getpixel((40, 40)), (245, 10, 20, 255))
        self.assert_code("invalid_argument", self.quality.patch_preview, candidate["id"], self.base,
                         alignment={"scale": 1.9})
        self.assert_code("invalid_argument", self.quality.patch_preview, candidate["id"], self.base,
                         alignment={"dx": float("nan")})

    def test_edge_tone_is_opt_in_bounded_and_same_metric_improves(self):
        job = self.job()
        candidate = self.candidate(job, (140, 140, 140, 255))
        raw = self.quality.patch_preview(candidate["id"], self.base)
        corrected = self.quality.patch_preview(candidate["id"], self.base,
                            tone={"enabled": True, "strength": 1, "max_shift": 12})
        self.assertEqual(raw["diagnostics"]["tone_shift"], [0, 0, 0])
        self.assertEqual(raw["diagnostics"]["seam_before"], raw["diagnostics"]["seam_after"])
        self.assertLess(corrected["diagnostics"]["seam_after"], corrected["diagnostics"]["seam_before"])
        self.assertTrue(all(abs(value) <= 12 for value in corrected["diagnostics"]["tone_shift"]))
        self.assertEqual(raw["diagnostics"]["seam_before"], corrected["diagnostics"]["seam_before"])
        with Image.open(corrected["version"]["image_path"]) as after, Image.open(self.source) as before:
            self.assertEqual(after.getpixel((0, 0)), before.getpixel((0, 0)))

    def test_mask_job_binding_and_tamper(self):
        job = self.job()
        mask = self.quality.region_mask(job["id"], self.base)["mask"]
        other = self.project.prepare_patch([20, 20, 48, 40], self.base)["job"]
        candidate = self.candidate(other)
        self.assert_code("stale_mask", self.quality.patch_preview, candidate["id"], self.base, mask_id=mask["id"])
        Path(mask["mask_path"]).write_bytes(b"tampered")
        self.assert_code("integrity_error", self.quality.quality_state)

    def test_adoption_invalidates_old_masks_and_candidates(self):
        job = self.job()
        mask = self.quality.region_mask(job["id"], self.base)["mask"]
        candidate = self.candidate(job)
        version = self.quality.patch_preview(candidate["id"], self.base, mask_id=mask["id"])["version"]
        self.project.adopt(version["id"], self.base)
        self.assert_code("stale_job", self.quality.region_mask, job["id"], version["id"])
        self.assert_code("stale_mask", self.quality.plan_preview, version["id"], mask_id=mask["id"])
        self.assert_code("stale_job", self.quality.patch_preview, candidate["id"], version["id"], mask_id=mask["id"])

    def test_report_native_crops_and_versions_are_bound(self):
        job = self.job()
        candidate = self.candidate(job)
        version = self.quality.patch_preview(candidate["id"], self.base)["version"]
        report = self.quality.quality_report(version["id"], rects=[[20, 20, 12, 10]])["report"]
        self.assertEqual(report["version_id"], version["id"])
        self.assertEqual(report["reference_version"], self.base)
        self.assertEqual(report["native_size"], [96, 80])
        with Image.open(report["crops"][0]["after_path"]) as crop:
            self.assertEqual(crop.size, (12, 10))
        self.assertGreater(report["metrics"]["changed_pixels"], 0)
        self.assertEqual(report["visual_acceptance"], "pending")

    def test_open_issue_resets_acceptance_and_training(self):
        plan = self.project.plan("Source check")["plan"]
        self.project.confirm_plan(plan["id"])
        self.project.review(self.base, "visual", "passed")
        self.project.review(self.base, "user", "accepted")
        self.project.review(self.base, "training", "authorized")
        result = self.quality.issue_add(self.base, self.base, [20, 20, 16, 16], "Wrist edge")
        reviews = result["version"]["reviews"]
        self.assertEqual(reviews["visual"]["state"], "pending")
        self.assertEqual(reviews["user"]["state"], "pending")
        self.assertEqual(reviews["training"]["state"], "not_authorized")
        self.assert_code("issue_review_required", self.project.risk, self.base, result["issue"]["id"],
                         "Wrist edge", "passed")
        self.project.review(self.base, "visual", "passed")
        self.assert_code("risk_review_required", self.project.review, self.base, "user", "accepted")

    def test_issue_on_staged_version_requires_adoption_before_repair(self):
        job = self.job()
        version = self.quality.patch_preview(self.candidate(job)["id"], self.base)["version"]
        report = self.quality.quality_report(version["id"])["report"]
        issue = self.quality.issue_add(version["id"], self.base, [24, 24, 12, 12], "Sleeve edge",
                                        evidence_report_id=report["id"])["issue"]
        self.assert_code("issue_version_not_current", self.quality.issue_prepare, issue["id"], self.base)
        self.project.adopt(version["id"], self.base)
        prepared = self.quality.issue_prepare(issue["id"], version["id"], padding=[5, 5, 5, 5])
        self.assertEqual(prepared["job"]["rect"], issue["rect"])
        self.assertEqual(prepared["job"]["base_version"], version["id"])
        self.assertEqual(prepared["issue"]["repair_jobs"], [prepared["job"]["id"]])
        self.assertEqual(prepared["job"]["mapping"]["input_size"], [22, 22])

    def test_resolution_requires_actual_repair_evidence_not_checkbox(self):
        job = self.job()
        issue = self.quality.issue_add(self.base, self.base, [20, 20, 20, 20], "Check wrist")["issue"]
        self.assert_code("repair_evidence_required", self.quality.issue_update, issue["id"], self.base, "resolved")
        self.assert_code("dismissal_reason_required", self.quality.issue_update, issue["id"], self.base, "dismissed")
        same = self.project.checkpoint(self.source, self.base)["version"]
        same_report = self.quality.quality_report(same["id"])["report"]
        self.assert_code("repair_evidence_required", self.quality.issue_update, issue["id"], self.base, "resolved",
                         repaired_version=same["id"], evidence_report_id=same_report["id"])
        fixed = self.quality.patch_preview(self.candidate(job)["id"], self.base)
        result = self.quality.issue_update(issue["id"], self.base, "resolved", notes="Compared the localized repair",
                        repaired_version=fixed["version"]["id"], evidence_report_id=fixed["report"]["id"])
        self.assertEqual(result["issue"]["state"], "resolved")
        self.assertEqual(result["version"]["reviews"]["user"]["state"], "pending")
        self.assertEqual(fixed["version"]["reviews"]["visual"]["state"], "pending")
        original_risk = next(risk for risk in result["version"]["risks"] if risk["id"] == issue["id"])
        self.assertEqual(original_risk["state"], "pending")
        self.assert_code("issue_review_required", self.project.risk, self.base, issue["id"], "Check wrist", "passed")
        fixed_record = next(item for item in self.project.status()["versions"] if item["id"] == fixed["version"]["id"])
        self.assertEqual(next(risk for risk in fixed_record["risks"] if risk["id"] == issue["id"])["state"], "passed")
        reopened = self.quality.issue_update(issue["id"], self.base, "open")
        self.assertNotIn("repaired_version", reopened["issue"])
        fixed_record = next(item for item in self.project.status()["versions"] if item["id"] == fixed["version"]["id"])
        self.assertEqual(next(risk for risk in fixed_record["risks"] if risk["id"] == issue["id"])["state"], "pending")

    def test_issue_crops_are_prioritized_and_new_versions_recheck_issue(self):
        job = self.job()
        issue = self.quality.issue_add(self.base, self.base, [24, 24, 10, 12], "Wrist joint")["issue"]
        fixed = self.quality.patch_preview(self.candidate(job)["id"], self.base)
        self.assertEqual(fixed["report"]["crops"][0]["rect"], issue["rect"])
        self.assertEqual(fixed["report"]["crops"][0]["issue_id"], issue["id"])
        self.assertEqual(next(item for item in fixed["version"]["risks"] if item["id"] == issue["id"])["state"], "pending")

    def test_missing_expected_version_and_bad_regions_rejected(self):
        job = self.job()
        self.assert_code("expected_version_required", self.quality.region_mask, job["id"], None)
        self.assert_code("invalid_region", self.quality.region_mask, job["id"], self.base,
                            regions=[{"mode": "target", "shape": "polygon", "points": [[1, 1], [4, 4]]}])
        self.assert_code("invalid_rectangle", self.quality.region_mask, job["id"], self.base,
                            regions=[{"mode": "protect", "shape": "rect", "rect": [-1, 0, 4, 4]}])

    def test_dispatch_contract_and_old_project_schema_stay_compatible(self):
        capabilities = dispatch({"op": "capabilities"})
        self.assertIn("region_mask", capabilities["operations"])
        state = dispatch({"op": "quality_state", "project": str(self.project.root)})
        self.assertEqual(state["masks"], [])
        self.assertEqual(self.project.status()["schema_version"], 1)
        self.assertEqual(self.project.status()["current_version"], self.base)
        self.assert_code("invalid_argument", dispatch, {"op": "quality_state", "project": str(self.project.root), "extra": 1})

    def test_report_is_json_canonical_before_project_reload(self):
        self.quality._load()
        version = self.project._version(self.base)
        report = self.quality._make_report(version, version, diagnostics={"bbox": (1, 2, 3, 4), "nested": {"samples": [(0, 1)]}})
        stored = self.project._find("quality_reports", report["id"])
        self.project._verify_record("quality_reports", stored)
        self.assertEqual(stored["diagnostics"]["bbox"], [1, 2, 3, 4])
        self.assertEqual(stored["diagnostics"]["nested"]["samples"], [[0, 1]])


if __name__ == "__main__":
    unittest.main()
