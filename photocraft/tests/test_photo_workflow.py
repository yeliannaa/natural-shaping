import json
import tempfile
import unittest
from pathlib import Path
from random import Random
from unittest.mock import patch

from PIL import Image, ImageChops, ImageFilter

from natural_shaping import WorkflowError
from natural_shaping.edge_registration import recover_canvas
from natural_shaping.images import _inward_feather
from natural_shaping.photo_workflow import (
    _manifest_digest, _mask, _soften_regions, photo_workflow_prepare, photo_workflow_read, photo_workflow_render,
    photo_workflow_accept_preview,
)
from natural_shaping.storage import file_digest
from natural_shaping.workflow_presets import save_favorite


class PhotoWorkflowTests(unittest.TestCase):
    def setUp(self):
        base = Path(__file__).resolve().parent / ".tmp"
        base.mkdir(exist_ok=True)
        directory = tempfile.TemporaryDirectory(dir=base)
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.library = str(self.root / "library")
        self.source = self.root / "source.png"
        pixels = Random(106).randbytes(480 * 360)
        Image.frombytes("L", (480, 360), pixels).filter(ImageFilter.GaussianBlur(1)).convert("RGB").save(self.source)
        self.recipe = {"mode": "natural", "scope": "local", "prompt": "Lift local detail.",
                       "protect": ["original makeup"], "risks": [],
                       "tone": {"enabled": False, "strength": .5, "max_shift": 8}}

    def favorite(self, id, subject, parameters=None, delivery=None):
        return save_favorite(self.library, id, id, subject, self.recipe, parameters or {}, delivery)["preset"]

    def prepare(self, subject, plan):
        return photo_workflow_prepare(self.source, file_digest(self.source), self.root/"job",
                                      self.library, subject, plan)

    def test_guided_portrait_applies_saved_tone_and_limits_guide_to_marked_crop(self):
        self.favorite("guided", "portrait")
        zones = {"face_neck": [.10,.10,.38,.42], "background": [.08,.56,.38,.88]}
        with self.assertRaisesRegex(WorkflowError, "须在最终取景内"):
            self.prepare("portrait", {"target": [.63,.42,.78,.64], "image_context": [.50,.20,.70,.80]})
        result = self.prepare("portrait", {"tone_regions": zones, "target": [.63,.42,.78,.64],
                                           "image_context": [.45,.20,.94,.86]})
        x, y, x1, y1 = result["geometry"]["image_context"]
        with (Image.open(Path(result["job"]) / "master.png") as master, Image.open(self.source) as original,
              Image.open(result["guide"]) as guide):
            self.assertEqual(guide.size, (x1-x,y1-y))
            self.assertEqual(guide.tobytes(), master.crop((x,y,x1,y1)).tobytes())
            self.assertGreater(master.getpixel((115,92))[0], original.getpixel((115,92))[0])
            self.assertLess(master.getpixel((112,259))[0], original.getpixel((112,259))[0])
            self.assertEqual(master.getpixel((450,14))[:3], original.getpixel((450,14)))
        self.assertEqual(photo_workflow_read(result["job"]), result)

    def test_marked_light_only_review_exports_the_reviewed_bytes(self):
        self.favorite("guided", "portrait")
        task = self.prepare("portrait", {"tone_regions":{"arm":[.10,.10,.38,.42]}})
        self.assertFalse(task["needs_candidate"])
        preview = photo_workflow_render(task["job"], "local-light", preview_only=True)
        self.assertEqual(set(preview["comparisons"]), {"full", "detail"})
        final = photo_workflow_accept_preview(task["job"], preview["preview_id"], preview["sha256"])
        self.assertEqual(file_digest(final["destination"]), file_digest(preview["preview"]))

    def test_cropped_matte_matches_full_canvas_at_outer_and_overlapping_boundaries(self):
        size = (80,60)
        targets = [[0,0,40,30],[15,15,55,60],[70,20,80,33]]
        protect = [[0,2,15,13],[48,14,63,42],[72,1,78,12]]
        strengths = [1,.5,0]
        actual, widths = _soften_regions(size, targets, protect, 6, strengths, True)
        expected = Image.new("L",size)
        for target, strength, width in zip(targets, strengths, widths):
            local = _inward_feather(_mask(size,[target],protect),width).point([round(value*strength) for value in range(256)])
            expected = ImageChops.lighter(expected,local)
        self.assertEqual(actual.tobytes(),expected.tobytes())

    def test_portrait_keeps_saved_snapshot_and_hard_protection(self):
        self.favorite("original-preset", "portrait")
        result = self.prepare("portrait", {"target": [.32, .30, .64, .68],
                                           "protect": [[.35, .35, .42, .51]]})
        self.assertIn("original makeup", result["prompt"])
        self.assertIn("hard protection rectangles", result["prompt"])
        job = Path(result["job"])
        self.favorite("jpeg-later", "portrait", {"exposure": .2}, {"format":"JPEG", "jpeg_quality": 91})
        self.assertEqual(photo_workflow_read(job), result)
        candidate = self.root/"candidate.png"
        with Image.open(result["guide"]) as guide:
            guide.paste((235, 222, 200, 255), (140, 126, 228, 216))
            guide.save(candidate)
        render = photo_workflow_render(job, "round-one", candidate)
        self.assertEqual(set(render["comparisons"]), {"full", "detail"})
        self.assertEqual(render["comparison_errors"], {})
        self.assertTrue(render["checks"]["checks"]["outside_mask_rgba_exact_in_file"])
        with Image.open(render["destination"]) as output, Image.open(self.source) as original:
            a, b, c, d = result["geometry"]["protect"][0]
            self.assertIsNone(ImageChops.difference(output.crop((a,b,c,d)), original.crop((a,b,c,d))).getbbox())
            self.assertIsNotNone(ImageChops.difference(output, original).getbbox())
        with self.assertRaisesRegex(WorkflowError, "此导出已存在"):
            photo_workflow_render(job, "round-one", candidate)

    def test_figurine_rejects_candidate_and_exports_preset_jpeg_with_framing(self):
        self.favorite("figurine-cool", "figurine", {"warmth": -.2}, {"format":"JPEG", "jpeg_quality": 91})
        with self.assertRaises(WorkflowError) as raised:
            self.prepare("figurine", {"target": [.2,.2,.5,.5]})
        self.assertEqual(raised.exception.code, "figurine_geometry_locked")
        with self.assertRaises(WorkflowError) as raised:
            self.prepare("figurine", {"tone_regions":{"face_neck":[.2,.2,.5,.5]}})
        self.assertEqual(raised.exception.code, "figurine_geometry_locked")
        with self.assertRaises(WorkflowError) as raised:
            self.prepare("figurine", {"direction":"Sharpen the shape", "extra_targets":[[.2,.2,.5,.5]]})
        self.assertEqual(raised.exception.code, "figurine_geometry_locked")
        plan = self.prepare("figurine", {"crop": [.1,.1,.9,.9], "review": [.2,.2,.7,.7]})
        self.assertFalse(plan["needs_candidate"])
        self.assertIsNone(plan["guide"])
        with self.assertRaises(WorkflowError) as raised:
            photo_workflow_render(plan["job"], "candidate", self.source)
        self.assertEqual(raised.exception.code, "photo_candidate_mismatch")
        output = photo_workflow_render(plan["job"], "cool")
        with Image.open(output["destination"]) as image:
            self.assertEqual((image.format, image.size), ("JPEG", (384,288)))
        full = Path(output["comparisons"]["full"]).read_text("utf-8")
        self.assertIn("方格表示裁去的区域。两图按原位置和同尺度切换", full)
        path = Path(plan["job"])/"master.png"
        with path.open("ab") as handle:
            handle.write(b"modified")
        with self.assertRaises(WorkflowError) as raised:
            photo_workflow_read(plan["job"])
        self.assertEqual(raised.exception.code, "photo_workflow_integrity")

    def test_two_portrait_regions_share_one_candidate_and_leave_the_gap_untouched(self):
        self.favorite("two-zones", "portrait")
        plan = self.prepare("portrait", {
            "target":[.15,.26,.31,.57],
            "extra_targets":[[.65,.35,.86,.68]],
            "protect":[[.72,.45,.78,.52]],
            "direction":"1号框提亮，2号框压低背景亮部。",
        })
        self.assertEqual(len(plan["geometry"]["targets"]), 2)
        self.assertEqual(plan["geometry"]["review"], plan["geometry"]["target"])
        self.assertIn("1号框提亮，2号框压低背景亮部。",plan["prompt"])
        self.assertIn("2: ",plan["prompt"])
        job = Path(plan["job"])
        self.assertEqual(photo_workflow_read(job), plan)
        manifest = json.loads((job/"photo-workflow.json").read_text("utf-8"))
        ox, oy, _, _ = manifest["context"]
        candidate = self.root/"candidate.png"
        with Image.open(plan["guide"]) as guide:
            for box,color in zip(plan["geometry"]["targets"], ((232,212,182,255),(39,55,63,255))):
                x0,y0,x1,y1 = box
                guide.paste(color,(x0-ox,y0-oy,x1-ox,y1-oy))
            guide.paste((240,10,90,255),(202-ox,135-oy,248-ox,202-oy))
            guide.save(candidate)
        result = photo_workflow_render(job,"combined",candidate)
        self.assertTrue(result["checks"]["checks"]["outside_mask_rgba_exact_in_file"])
        self.assertEqual(len(result["checks"]["color"]["region_feather_px"]),2)
        with Image.open(result["destination"]) as output, Image.open(self.source) as original:
            self.assertNotEqual(output.getpixel((100,135)),original.getpixel((100,135)))
            self.assertNotEqual(output.getpixel((402,156)),original.getpixel((402,156)))
            self.assertIsNone(ImageChops.difference(output.crop((202,135,248,202)),
                                                    original.crop((202,135,248,202))).getbbox())
            protected = tuple(plan["geometry"]["protect"][0])
            self.assertIsNone(ImageChops.difference(output.crop(protected),original.crop(protected)).getbbox())
            x0,y0,x1,y1 = plan["geometry"]["targets"][0]
            mid = (y0+y1)//2
            near = sum(abs(a-b) for a,b in zip(output.getpixel((x0+2,mid)),original.getpixel((x0+2,mid))))
            interior = sum(abs(a-b) for a,b in zip(output.getpixel(((x0+x1)//2,mid)),original.getpixel(((x0+x1)//2,mid))))
            self.assertLess(near,interior)
        softened = photo_workflow_render(job,"softened-background",candidate,region_strengths=[1,.5])
        self.assertEqual(softened["checks"]["color"]["region_strengths"],[1,.5])
        with Image.open(softened["destination"]) as adjusted, Image.open(result["destination"]) as prior, Image.open(self.source) as original:
            self.assertIsNone(ImageChops.difference(adjusted.crop(tuple(plan["geometry"]["targets"][0])),
                                                    prior.crop(tuple(plan["geometry"]["targets"][0]))).getbbox())
            a, b, c = (im.getpixel((402,156)) for im in (adjusted,prior,original))
            self.assertLess(sum(abs(x-y) for x,y in zip(a,c)), sum(abs(x-y) for x,y in zip(b,c)))
            self.assertIsNone(ImageChops.difference(adjusted.crop(protected),original.crop(protected)).getbbox())
        for invalid in ([1], [1,1.1], [1,True], [0,0]):
            with self.assertRaises(WorkflowError):
                photo_workflow_render(job,"invalid-strength",candidate,region_strengths=invalid)

        first_review = photo_workflow_render(job,"repeat-registration",candidate,preview_only=True)
        self.assertFalse(first_review["checks"]["registration_reused"])
        with patch("natural_shaping.photo_workflow.recover_canvas", side_effect=AssertionError("feature search repeated")):
            repeated = photo_workflow_render(job,"repeat-adjusted",candidate,preview_only=True,region_strengths=[1,.5],
                                             reuse_preview_id=first_review["preview_id"])
        self.assertTrue(repeated["checks"]["registration_reused"])
        self.assertEqual(repeated["sha256"],softened["sha256"])

        receipt = Path(first_review["preview"]).with_suffix(".json")
        record = json.loads(receipt.read_text("utf-8"))
        record["checks"]["registration"]["matrix"][0][2] += 2
        receipt.write_text(json.dumps(record),"utf-8")
        with patch("natural_shaping.photo_workflow.recover_canvas", wraps=recover_canvas) as search:
            recovered = photo_workflow_render(job,"repeat-tampered",candidate,preview_only=True,region_strengths=[1,.5],
                                              reuse_preview_id=first_review["preview_id"])
        search.assert_called_once()
        self.assertFalse(recovered["checks"]["registration_reused"])
        self.assertEqual(recovered["sha256"],softened["sha256"])

        with Image.open(candidate) as image:
            altered = image.copy()
        altered.putpixel((50-ox,100-oy),(16,32,48,255))
        altered.save(candidate)
        with patch("natural_shaping.photo_workflow.recover_canvas", wraps=recover_canvas) as search:
            after_replace = photo_workflow_render(job,"repeat-new-image",candidate,preview_only=True,
                                                  reuse_preview_id=repeated["preview_id"])
        search.assert_called_once()
        self.assertFalse(after_replace["checks"]["registration_reused"])

    def test_gentle_darkening_applies_on_first_return_and_can_be_overridden(self):
        self.favorite("gentle-background", "portrait")
        zones = {"target":[.10,.15,.35,.47], "extra_targets":[[.60,.40,.90,.77]],
                 "protect":[[.68,.49,.74,.58]], "direction":"2 号区轻压暗。"}
        for selected in ([0],[3],[2,2],[True],"2"):
            with self.assertRaises(WorkflowError):
                self.prepare("portrait", {**zones, "gentle_darkening":selected})
        prepared = self.prepare("portrait", {**zones, "gentle_darkening":[2]})
        job = Path(prepared["job"])
        self.assertEqual(photo_workflow_read(job)["gentle_darkening"], [2])
        origin = json.loads((job/"photo-workflow.json").read_text("utf-8"))["context"][:2]
        candidate = self.root/"dark-candidate.png"
        with Image.open(prepared["guide"]) as guide:
            for zone, color in zip(prepared["geometry"]["targets"], ((180,165,155,255),(9,12,16,255))):
                guide.paste(color, tuple(value-origin[i%2] for i,value in enumerate(zone)))
            guide.save(candidate)
        gentle = photo_workflow_render(job,"gentle-first",candidate,preview_only=True)
        full = photo_workflow_render(job,"deliberate-full",candidate,preview_only=True,
                                     region_strengths=[1,1],reuse_preview_id=gentle["preview_id"])
        self.assertEqual(gentle["checks"]["color"]["gentle_darkening"],[2])
        first, second = gentle["checks"]["color"]["region_strengths"]
        self.assertEqual(first,1)
        self.assertTrue(0 < second < 1)
        self.assertTrue(full["checks"]["registration_reused"])
        with Image.open(gentle["preview"]) as limited, Image.open(full["preview"]) as manual:
            face, background = map(tuple,prepared["geometry"]["targets"])
            self.assertIsNone(ImageChops.difference(limited.crop(face),manual.crop(face)).getbbox())
            self.assertIsNotNone(ImageChops.difference(limited.crop(background),manual.crop(background)).getbbox())
            with Image.open(self.source) as original:
                protected = tuple(prepared["geometry"]["protect"][0])
                self.assertIsNone(ImageChops.difference(limited.crop(protected),original.crop(protected)).getbbox())
        final = photo_workflow_accept_preview(job,gentle["preview_id"],gentle["sha256"])
        self.assertEqual(file_digest(final["destination"]),gentle["sha256"])

    def test_legacy_record_with_one_target_still_reads_and_renders(self):
        self.favorite("old-one-zone","portrait")
        plan = self.prepare("portrait",{"target":[.3,.3,.6,.6]})
        job = Path(plan["job"])
        path = job/"photo-workflow.json"
        record = json.loads(path.read_text("utf-8"))
        record.pop("integrity")
        record["geometry"].pop("targets")
        record["integrity"] = _manifest_digest(record)
        path.write_text(json.dumps(record),"utf-8")
        candidate = self.root/"candidate.png"
        with Image.open(plan["guide"]) as guide:
            guide.save(candidate)
        self.assertEqual(photo_workflow_read(job)["geometry"]["target"],plan["geometry"]["target"])
        result = photo_workflow_render(job,"legacy-resume",candidate)
        self.assertTrue(Path(result["destination"]).is_file())

    def test_portrait_publish_accepts_only_exact_review_and_reuses_comparisons(self):
        self.recipe["tone"]["enabled"] = True
        self.favorite("preview-review", "portrait", delivery={"format": "JPEG", "jpeg_quality": 92})
        plan = self.prepare("portrait", {"target": [.30, .30, .60, .60]})
        job = Path(plan["job"])
        candidate = self.root / "candidate.png"
        with Image.open(plan["guide"]) as guide:
            channels = [channel.point([min(255,value+12) for value in range(256)])
                        for channel in guide.convert("RGB").split()]
            brighter = Image.merge("RGBA", (*channels, guide.getchannel("A")))
            brighter.paste((230, 214, 190, 255), (145, 120, 205, 188))
            brighter.save(candidate)
        review = photo_workflow_render(job, "reviewed", candidate, preview_only=True)
        self.assertTrue(any(review["checks"]["color"]["tone_shift"]))
        with patch("natural_shaping.photo_workflow._boundary_match", side_effect=AssertionError("second tone calibration")):
            tone_replay = photo_workflow_render(job, "replay-tone", candidate, preview_only=True,
                                                 reuse_preview_id=review["preview_id"])
        self.assertTrue(tone_replay["checks"]["registration_reused"])
        self.assertEqual(tone_replay["sha256"],review["sha256"])
        raster = Path(review["preview"])
        self.assertEqual(raster.suffix, ".jpg")
        self.assertNotIn("destination", review)
        self.assertEqual(list(job.glob("finish-*")), [])
        with self.assertRaises(WorkflowError) as caught:
            photo_workflow_accept_preview(job, "reviewed", "0" * 64)
        self.assertEqual(caught.exception.code, "photo_preview_integrity")
        with raster.open("ab") as stream:
            stream.write(b"changed")
        with self.assertRaises(WorkflowError) as caught:
            photo_workflow_accept_preview(job, "reviewed", review["sha256"])
        self.assertEqual(caught.exception.code, "photo_preview_integrity")
        self.assertEqual(list(job.glob("finish-*")), [])

        review = photo_workflow_render(job, "next", candidate, preview_only=True)
        old_hashes = {key: file_digest(path) for key, path in review["comparisons"].items()}
        with patch("natural_shaping.photo_workflow._return", side_effect=AssertionError("second composite")), \
                patch("natural_shaping.photo_workflow.build", side_effect=AssertionError("second comparison build")):
            accepted = photo_workflow_accept_preview(job, review["preview_id"], review["sha256"])
            self.assertEqual(photo_workflow_accept_preview(job, review["preview_id"], review["sha256"]), accepted)
        self.assertEqual(file_digest(accepted["destination"]), review["sha256"])
        self.assertEqual({key: file_digest(path) for key, path in accepted["comparisons"].items()}, old_hashes)
        self.assertEqual(accepted["comparison_errors"], {})


if __name__ == "__main__":
    unittest.main()
