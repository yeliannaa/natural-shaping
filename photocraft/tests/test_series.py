"""Local preset fit and advisory landmark confidence tests."""
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest

from PIL import Image

from natural_shaping import Project, WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.retouch import DEFAULTS, _tone
from scripts.pose_regions import suggestions


class SeriesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.a, self.b = self.root/"a.png", self.root/"b.png"
        photo = Image.new("RGBA", (96, 96))
        photo.putdata([(20+x*2, 15+y*2, 200-x, 255) for y in range(96) for x in range(96)])
        photo.save(self.a)
        _tone(photo, {**DEFAULTS, "warmth": .28, "saturation": -.15, "exposure": .25}).save(self.b)
        self.req = dict(op="series_match", reference_before=str(self.a), reference_after=str(self.b))

    def test_bounded_editable_fit_keeps_project(self):
        p = Project.create(self.root/"project", self.a)
        prev = p.manifest_path.read_bytes()
        q = dict(**self.req, project=str(p.root), expected_version=p._version()["id"], session_id="id", revision=3)
        res = dispatch(q)
        self.assertEqual(res["session_id"], "id")
        self.assertEqual(res["revision"], 3)
        self.assertLess(res["after_error"], .18*res["before_error"])
        self.assertGreater(res["parameters"]["warmth"], 0)
        self.assertFalse(res["automatic_adoption"])
        self.assertEqual(prev, p.manifest_path.read_bytes())
        with self.assertRaises(WorkflowError):
            dispatch({**q, "expected_version": "expired"})

    def test_identity_alignment_and_input(self):
        res = dispatch({**self.req, "reference_after": str(self.a)})
        self.assertEqual(res["parameters"], DEFAULTS)
        self.assertEqual(res["after_error"], 0)
        Image.new("RGB", (96, 100)).save(self.b)
        with self.assertRaises(WorkflowError):
            dispatch(self.req)
        with self.assertRaises(WorkflowError):
            dispatch({**self.req, "before_sha256": "0"*64})

    def test_profile_pose_rejects_collapsed_shoulders_and_low_visibility(self):
        def point(x, y, visibility=1):
            return SimpleNamespace(x=x, y=y, visibility=visibility, presence=1.)
        pose = [point(.1, .2, .1) for _ in range(33)]
        pose[11:13] = [point(.4,.3), point(.41,.31)]
        pose[23:25] = [point(.3,.65), point(.6,.65)]
        regions = suggestions([pose], (500, 800))
        self.assertEqual([r["role"] for r in regions], ["torso", "waist_hip"])
        pose[12] = point(.65, .3)
        self.assertTrue(any(r["role"] == "shoulder" for r in suggestions([pose], (500,800))))
