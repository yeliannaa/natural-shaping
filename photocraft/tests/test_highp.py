"""Image handoff, strict pixel protection, and directly measured colour samples."""
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image

from natural_shaping import WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.images import load_image
from natural_shaping.selective_color import _hsl
from natural_shaping.storage import file_digest


class HighPTests(unittest.TestCase):
    def setUp(self):
        temp = Path(__file__).parent / ".tmp"
        temp.mkdir(exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(dir=temp)
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.source = self.root / "source.png"
        self.sketch = self.root / "sketch.png"
        self.input = self.root / "input"
        self.job = self.root / "review"
        self.candidate = self.root / "candidate.png"
        Image.new("RGB", (160, 110), (20, 40, 60)).save(self.source)
        Image.new("RGB", (80, 55), "white").save(self.sketch)
        Image.new("RGB", (240, 200), (70, 70, 80)).save(self.candidate)
        self.plan = dict(style="highp", choice="B", version="V2", confirmation="fixture B",
                         source_sha256=file_digest(self.source), sketch_sha256=file_digest(self.sketch),
                         crop_xyxy=[30, 5, 150, 105], review_xyxy=[45, 25, 120, 93],
                         protect_xyxy=[[30, 5, 50, 25]], design="Keep the left edge.")
        self.request = dict(op="highp_prepare", source=str(self.source), sketch=str(self.sketch),
                            job=str(self.input), plan=self.plan)

    def preview(self, prepared, **opts):
        return dispatch(dict(op="highp_preview", prepared=prepared["job"], plan_digest=prepared["plan_digest"],
                             candidate=str(self.candidate), job=str(self.job), **opts))

    def test_documented_plan_prepares_a_real_crop(self):
        guide = Path(__file__).resolve().parents[1] / "skills/photocraft-natural-shaping/references/workflows.md"
        example = guide.read_text("utf-8").split("```json", 1)[1].split("```", 1)[0]
        plan = json.loads(example)
        for key in ("source_sha256", "sketch_sha256", "confirmation", "design"):
            self.assertTrue(plan[key].startswith("<"))
            plan[key] = self.plan[key]
        prepared = dispatch({**self.request, "plan": plan})
        self.assertEqual(prepared["dimensions"], [120, 100])
        self.assertEqual(prepared["crop"], self.plan["crop_xyxy"])
        self.assertIn(plan["design"], prepared["prompt"])

    def test_crop_handoff_mask_restore_diff_and_verified_export(self):
        plan_path = self.root / "plan.json"
        plan_path.write_text(json.dumps(self.plan), encoding="utf8")
        prepared = dispatch({**self.request, "plan": str(plan_path)})
        self.assertEqual(prepared["crop"], self.plan["crop_xyxy"])
        self.assertEqual(prepared["dimensions"], [120, 100])
        self.assertIn(self.plan["design"], prepared["prompt"])
        mask = Image.new("L", (120, 100), 0)
        mask.paste(255, (0, 0, 80, 100))
        path = self.root / "mask.png"
        mask.save(path)
        result = self.preview(prepared, mask=str(path), feather=3)
        self.assertEqual(result["comparison_errors"], {})
        self.assertEqual(set(result["comparisons"]), {"full", "detail"})
        self.assertEqual(result["raw"]["outside"]["over_16"], 4400)
        self.assertEqual(result["final"]["outside"]["changed"], 0)
        self.assertEqual(result["final"]["inside"]["pixels"], 7600)
        self.assertFalse(result["automatic_adoption"])
        image = load_image(result["preview"])
        self.assertEqual(image.getpixel((10, 10)), (20, 40, 60, 255))
        self.assertEqual(image.getpixel((105, 10)), (20, 40, 60, 255))
        self.assertEqual(image.getpixel((40, 40)), (70, 70, 80, 255))
        report = dispatch(dict(op="review_difference", before=prepared["input"], after=result["preview"], mask=str(path)))
        self.assertTrue(report["outside_exact"])
        args = dict(op="highp_export", job=result["job"], expected_sha256=result["sha256"],
                    destination=str(self.root/"export.png"))
        self.assertEqual(dispatch(args)["sha256"], file_digest(self.root/"export.png"))
        with self.assertRaises(WorkflowError):
            dispatch({**args, "destination": str(self.source)})
        Path(result["preview"]).write_bytes(b"changed")
        with self.assertRaises(WorkflowError):
            dispatch(args)

    def test_unmasked_larger_whole_candidate_keeps_its_native_details(self):
        self.plan["protect_xyxy"] = []
        prepared = dispatch(self.request)
        result = self.preview(prepared)
        self.assertEqual(result["input_dimensions"], [120, 100])
        self.assertEqual(result["dimensions"], [240, 200])
        self.assertEqual(result["review"], [30, 40, 180, 176])
        self.assertEqual(load_image(result["preview"]).tobytes(), load_image(self.candidate).tobytes())
        self.assertEqual(result["comparison_errors"], {})
        self.assertNotIn("保护范围变化", result["note"])

    def test_invalid_confirmation_source_geometry_and_sketch(self):
        for key, value in [("choice", " "), ("confirmation", ""), ("style", "natural"),
                           ("protect_xyxy", [[0, 0, 10, 10]]), ("source_sha256", "0"*64),
                           ("sketch_sha256", "1"*64), ("crop_xyxy", [0, 0, 161, 110]),
                           ("crop_xyxy", [0, False, 100, 90])]:
            with self.subTest(key=key), self.assertRaises(WorkflowError):
                dispatch({**self.request, "plan": {**self.plan, key: value}})
            self.assertFalse(self.input.exists())

    def test_wrong_aspect_or_stale_inputs_do_not_write(self):
        prepared = dispatch(self.request)
        Image.new("RGB", (121, 100), "black").save(self.candidate)
        with self.assertRaisesRegex(WorkflowError, "比例"):
            self.preview(prepared)
        self.assertFalse(self.job.exists())
        with self.assertRaises(WorkflowError):
            self.preview({**prepared, "plan_digest": "0"*64})
        with self.assertRaisesRegex(WorkflowError, "确认"):
            self.preview(prepared, candidate_sha256="f"*64)
        Path(prepared["input"]).write_bytes(b"corrupt")
        with self.assertRaisesRegex(WorkflowError, "确认"):
            self.preview(prepared)
        self.assertFalse(self.job.exists())

    def test_empty_mask_and_wrong_mask_fail_before_render(self):
        prepared = dispatch(self.request)
        path = self.root/"mask.png"
        for mode, size in [("RGB", (120, 100)), ("L", (121, 100)), ("L", (120, 100))]:
            Image.new(mode, size, 0).save(path)
            with self.assertRaises(WorkflowError):
                self.preview(prepared, mask=str(path))
        self.assertFalse(self.job.exists())

    def test_local_photoshop_21_srgb_reference(self):
        # Eight opaque sRGB chips sampled in an isolated 8-bit document.
        data = """192,44,58 165,54,70 67,33,44 200,146,126 171,197,211 77,92,158 127,127,127 240,240,240
177,58,69 154,65,78 63,36,45 192,149,133 175,196,207 85,97,150 127,127,127 240,240,240
173,40,52 149,49,63 60,30,40 180,132,114 154,178,190 69,83,143 115,115,115 216,216,216
192,67,44 165,66,54 67,33,36 200,164,126 171,187,211 82,77,158 127,127,127 240,240,240
216,19,37 183,36,57 72,27,42 212,140,114 164,198,217 63,83,171 127,127,127 240,240,240
160,70,53 139,68,59 57,33,35 173,148,120 157,169,186 80,76,135 115,115,115 216,216,216"""
        rows = [bytes(map(int, line.replace(",", " ").split())) for line in data.splitlines()]
        source = Image.frombytes("RGB", (8, 1), rows[0]).convert("RGBA")
        for params, expected in zip([(0,-20,0), (0,0,-10), (15,0,0), (0,25,0), (15,-20,-10)], rows[1:]):
            actual = _hsl(source, *params).convert("RGB").tobytes()
            self.assertLessEqual(max(abs(a-b) for a, b in zip(actual, expected)), 1)
