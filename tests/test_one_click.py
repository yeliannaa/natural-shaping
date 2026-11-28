from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
from unittest import TestCase, mock

from PIL import Image

from natural_shaping.errors import WorkflowError
from natural_shaping.one_click import TONE_LIMITS, _normalise, one_click_export, one_click_preview, one_click_recent, one_click_refine
from natural_shaping.storage import file_digest


def plan(subject="portrait"):
    return {
        "subject": subject, "crop": None, "note": "提升主体光线",
        "tone": {key: .25 if key == "exposure" else 0 for key in TONE_LIMITS},
        "light": {"box": [.2, .2, .4, .4], "exposure": .36},
        "repair": {"box": [.65, .25, .72, .31], "direction": "去掉孤立污点"},
    }


class OneClickTests(TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.source = self.root / "source.png"
        Image.new("RGB", (240, 280), "#587195").save(self.source)
        login = mock.patch("natural_shaping.one_click._require_login")
        login.start()
        self.addCleanup(login.stop)

    def test_no_click_authorization_or_cancel_creates_no_preview(self):
        job = self.root / "job"
        with self.assertRaisesRegex(WorkflowError, "生成预览"):
            one_click_preview(self.source, job)
        cancelled = Event()
        cancelled.set()
        with mock.patch("natural_shaping.one_click._codex", return_value="codex"):
            with self.assertRaisesRegex(WorkflowError, "已取消"):
                one_click_preview(self.source, job, authorize_ai=True, cancel=cancelled)
        self.assertFalse(job.exists())

    def test_figurine_cannot_call_image_and_figure_bounds_are_clamped(self):
        request = plan("figurine")
        request["tone"]["warmth"] = 12
        request["crop"] = [.2, .2, .8, .8]
        result = _normalise(request, (240, 280))
        self.assertEqual(result[1]["warmth"], TONE_LIMITS["warmth"])
        self.assertEqual(result[2], [0, 0, 240, 280])
        self.assertIsNone(result[5])

    def test_figure_preview_keeps_source_and_saves_only_after_choice(self):
        source_hash = file_digest(self.source)
        job = self.root / "job"
        target = self.root / "selected-output.png"
        with mock.patch("natural_shaping.one_click._codex", return_value="codex"), \
             mock.patch("natural_shaping.one_click._model", return_value=plan("figurine")) as model:
            result = one_click_preview(self.source, job, "稍微提亮", authorize_ai=True)
        model.assert_called_once()
        self.assertEqual(result["image_status"], "skipped")
        self.assertEqual(set(result["comparisons"]), {"full", "detail"})
        self.assertEqual(file_digest(self.source), source_hash)
        self.assertFalse(target.exists())
        one_click_export(job, result["sha256"], target)
        self.assertEqual(file_digest(target), result["sha256"])
        with self.assertRaises(WorkflowError):
            one_click_export(job, result["sha256"], self.source)

    def test_failed_image_candidate_leaves_the_already_available_first_preview(self):
        job = self.root / "job"
        with mock.patch("natural_shaping.one_click._codex", return_value="codex"), \
             mock.patch("natural_shaping.one_click._model", return_value=plan()), \
             mock.patch("natural_shaping.one_click._image_repair", side_effect=WorkflowError("alignment", "No match")) as image:
            result = one_click_preview(self.source, job, authorize_ai=True)
            image.assert_not_called()
            candidate = one_click_refine(job, result["sha256"], authorize_ai=True)
            image.assert_called_once()
        self.assertEqual(result["image_status"], "pending")
        self.assertEqual(candidate["image_status"], "fallback")
        self.assertEqual(file_digest(job / "preview.png"), result["sha256"])
        self.assertNotEqual(result["sha256"], file_digest(self.source))
        self.assertEqual(one_click_recent(self.root)["sha256"], result["sha256"])

    def test_wide_preview_completes_and_remains_exportable_with_a_missing_page(self):
        Image.new("RGB", (900, 300), "#587195").save(self.source)
        with mock.patch("natural_shaping.one_click._codex", return_value="codex"), \
             mock.patch("natural_shaping.one_click._model", return_value=plan("figurine")):
            wide = one_click_preview(self.source, self.root / "wide", authorize_ai=True)
            with mock.patch("natural_shaping.one_click._comparisons", return_value=({}, {}, {"full": "simulated"})):
                partial = one_click_preview(self.source, self.root / "partial", authorize_ai=True)
        self.assertEqual(set(wide["comparisons"]), {"full", "detail"})
        self.assertEqual(wide["dimensions"], [900, 300])
        output = self.root / "still-exportable.png"
        one_click_export(partial["job"], partial["sha256"], output)
        self.assertEqual(file_digest(output), partial["sha256"])
