"""Tests for the optional, mask-bounded patch compositor."""
import unittest
from pathlib import Path
import tempfile

from PIL import Image, ImageChops, ImageDraw
from natural_shaping import Project, WorkflowError
from natural_shaping.adaptive_patch import adaptive_patch
from natural_shaping.quality import Quality
from natural_shaping.presets import validate_tone
from natural_shaping.__main__ import dispatch

try:
    import numpy as np
    import cv2
except ImportError:
    np = None


@unittest.skipIf(np is None, "edge-workflow dependencies not installed")
class AdaptiveTests(unittest.TestCase):
    def setUp(self):
        self.size = 180, 126
        self.ref = Image.new("RGBA", self.size, (90, 135, 160, 255))
        self.mask = Image.new("L",self.size,0)
        self.tone = validate_tone(dict(enabled=True, strength=1, max_shift=32))

    def apply(self, donor, feather=6, auto=True):
        return adaptive_patch(self.ref, donor, self.mask, (0,0), feather, self.tone, auto)

    def test_two_offsets_and_protected_hole(self):
        rng = np.random.default_rng(71)
        self.ref = Image.fromarray(rng.integers(0,255,(126,180,3),dtype=np.uint8)).convert("RGBA")
        donor = self.ref.copy()
        for x,dx,dy in [(16,3,-2),(107,-4,1)]:
            donor.paste(self.ref.crop((x,22,x+54,102)),(x+dx,22+dy))
            self.mask.paste(255,(x,22,x+54,102))
        self.mask.paste(0,(30,31,40,53))
        tile, mask, data = self.apply(donor)
        self.assertEqual([r["sample_offset"] for r in data["components"]],[[3,-2],[-4,1]])
        use = np.asarray(mask)>0
        self.assertTrue(np.array_equal(np.asarray(tile)[use],np.asarray(self.ref)[use]))
        self.assertFalse(np.any(use & (np.asarray(self.mask)==0)))
        self.assertEqual(self.apply(donor,auto=False)[2]["translated"],0)

    def test_local_tone_opposite_lighting_in_one_selection(self):
        self.mask.paste(255,(12,10,168,120))
        donor = Image.new("RGBA", self.size, (60,115,171,255))
        donor.paste((117,147,140,255),(90,0,180,126))
        tile, soft, data = self.apply(donor)
        self.assertEqual(data["translated"],0)
        for xy in [(27,60),(146,60)]:
            self.assertEqual(tile.getpixel(xy),self.ref.getpixel(xy))
        self.assertLess(soft.getpixel((12,40)),soft.getpixel((17,40)))
        self.assertEqual(soft.getpixel((11,40)),0)

    def test_alpha_gaps_ink_and_frame_edge(self):
        self.mask.paste(192,(0,0,32,126))
        donor = Image.new("RGBA", self.size, (75,115,150,255))
        ImageDraw.Draw(donor).line((8,4,8,122),fill="white")
        donor.paste((90,135,160,0),(14,33,23,43))
        tile, soft, diag = self.apply(donor)
        self.assertEqual(soft.getpixel((0,40)),192)
        self.assertLessEqual(soft.getextrema()[1],192)
        self.assertEqual(soft.getpixel((16,38)),0)
        self.assertGreater(tile.getpixel((8,31))[0],245)
        self.assertEqual(diag["components"][0]["alignment"]["reason"],"alpha_gap")

    def test_periodic_texture_and_small_mask(self):
        for x in range(0,180,5):
            ImageDraw.Draw(self.ref).line((x,0,x,125),fill="white")
        donor = ImageChops.offset(self.ref, 2,0)
        self.mask.paste(255,(30,20,142,109))
        self.mask.paste(16,(1,1,2,2))
        out, soft, diag = self.apply(donor,feather=32)
        self.assertEqual(diag["translated"],0)
        self.assertGreater(soft.getpixel((1,1)),0)
        self.assertLessEqual(soft.getpixel((1,1)),16)

    def test_narrow_strip_exposure_and_explicit_limit(self):
        donor = Image.new("RGBA",self.size,(170,215,240,255))
        self.mask.paste(255,(154,6,180,120))
        tile, _, d = adaptive_patch(self.ref,donor,self.mask,(0,0),6,self.tone,auto_exposure=True)
        self.assertEqual(d["components"][0]["exposure"],-80.)
        self.assertEqual(tile.getpixel((171,56)), self.ref.getpixel((171,56)))
        capped, _, d = self.apply(donor)
        self.assertEqual(d["components"][0]["exposure"],0.)
        self.assertEqual(capped.getpixel((171,56))[0],138)

    def test_margin_hints_respect_protection_and_stay_on_draft(self):
        scratch = Path(__file__).parent / ".tmp"
        scratch.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=scratch) as folder:
            root = Path(folder)
            src = Image.new("RGB",(420,490),"black")
            ImageDraw.Draw(src).polygon([(0,0),(220,0),(145,460),(0,460)],fill="white")
            src.save(root/"src.png")
            p = Project.create(root/"job",root/"src.png")
            v = p.status()["current_version"]
            q = Quality(p)
            polygon = dict(mode="target",shape="polygon",points=[[0,0],[196,0],[144,460],[0,460]])
            hints = q.plan_preview(v,regions=[polygon],inspect_margins=True)["margin_hints"]
            self.assertEqual(len(hints),1)
            self.assertGreater(hints[0]["gap_pixels"][0],15)
            self.assertEqual(hints[0]["region"]["points"][-1][1],0)
            protect = dict(mode="protect",shape="rect",rect=[201,0,14,52])
            self.assertFalse(q.plan_preview(v,regions=[polygon,protect],inspect_margins=True)["margin_hints"])
            self.assertNotIn("margin_hints",q.plan_preview(v,regions=[polygon]))
            with self.assertRaises(WorkflowError):
                q.plan_preview(v,mask_id="saved",inspect_margins=True)
            self.assertEqual(len(p.status()["versions"]),1)

    def test_real_project_context_and_replay(self):
        scratch = Path(__file__).parent / ".tmp"
        scratch.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=scratch) as folder:
            root = Path(folder)
            self.ref.save(root/"src.png")
            p = Project.create(root/"job",root/"src.png")
            v = p.status()["current_version"]
            plan = p.plan("Preserve crease and background.")["plan"]
            p.confirm_plan(plan["id"])
            j = p.prepare_patch([22,18,90,70],v,padding=[5]*4)["job"]
            q = Quality(p)
            m = q.region_mask(j["id"],v,"empty", regions=[
                dict(mode="target",shape="rect",rect=[26,22,67,50]),
                dict(mode="protect",shape="rect",rect=[50,30,21,18])])["mask"]
            src = Image.new("RGBA",j["target_size"],(123,140,177,255))
            src.save(root/"patch.png")
            c = p.import_candidate(j["id"],root/"patch.png")["candidate"]
            req = dict(project=str(root/"job"),op="patch_preview",expected_version=v,
                       candidate_id=c["id"],mask_id=m["id"],adaptive=True,feather=5)
            a = dispatch(req)
            b = dispatch(req)
            self.assertTrue(a["diagnostics"]["automatic_alignment"])
            self.assertLess(a["diagnostics"]["seam_after"], a["diagnostics"]["seam_before"])
            with Image.open(a["version"]["image_path"]) as im, Image.open(b["version"]["image_path"]) as other:
                self.assertEqual(im.tobytes(),other.tobytes())
                self.assertEqual(im.getpixel((55,35)), self.ref.getpixel((55,35)))
                self.assertNotEqual(im.getpixel((40,53)), self.ref.getpixel((40,53)))
            self.assertEqual(p.status()["current_version"],v)
            self.assertFalse(dispatch(dict(req,alignment={"dx":1}))["diagnostics"]["automatic_alignment"])
            with self.assertRaises(WorkflowError):
                dispatch(dict(req,adaptive="yes"))
            with self.assertRaises(WorkflowError):
                dispatch(dict(req,expected_version="old"))
