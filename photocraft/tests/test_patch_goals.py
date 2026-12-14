"""Goal checks must not change the rendering and registration must be conservative."""
import unittest
from PIL import Image

from natural_shaping.errors import WorkflowError
from natural_shaping.material_patch import material_patch
from natural_shaping.patch_goals import validate_goal
from natural_shaping.patch_probe import inspect
from natural_shaping.fabric_light import weave_offset
try:
    import cv2 as cv
    import numpy as np
except ImportError:
    cv = None


@unittest.skipIf(cv is None, "requires vision")
class GoalTests(unittest.TestCase):
    def setUp(self):
        self.flat = Image.new("RGBA", (96,96), (60,74,85,255))
        self.mask = Image.new("L", self.flat.size, 0)
        self.mask.paste(255,(19,20,61,66))
        self.stripes = self.flat.copy()
        for x in range(19,60,3):
            self.stripes.paste((200,210,212,255),(x,20,x+1,66))
        self.comp = [dict(rect=[19,20,42,46],sample_offset=[0,0])]

    def codes(self, before, after, goal, reference=None):
        p=inspect(before,after,self.mask,self.mask,None,1,self.comp,
                  reference=reference,review_goal=goal)
        self.assertFalse(p["staged"])
        self.assertTrue(p["review_required"])
        return p["screening"]["codes"]

    def test_invalid_intent(self):
        validate_goal("light",None)
        validate_goal(None,"sheer")
        for goal,kind in [("unknown",None),("light","sheer"),("clean","strand"),([],None)]:
            with self.assertRaises(WorkflowError):
                validate_goal(goal,kind)

    def test_missing_ink_vs_original_detail(self):
        self.assertIn("detail_missing",self.codes(self.flat,self.flat,"detail",self.stripes))
        self.assertNotIn("detail_missing",self.codes(self.flat,self.stripes,"detail",self.stripes))
        self.assertNotIn("detail_missing",self.codes(self.flat,self.flat,None))

    def test_goal_is_opt_in_and_probe_pixels_match(self):
        p=inspect(self.flat,self.stripes,self.mask,self.mask,None,1,self.comp)
        z=inspect(self.flat,self.stripes,self.mask,self.mask,None,1,self.comp,
                  review_goal="light",reference=self.stripes)
        self.assertEqual(p["before"],z["before"])
        self.assertEqual(p["after"],z["after"])
        self.assertNotIn("review_goal",p["areas"][0]["metrics"])

    def test_explicit_repair_core_does_not_score_unedited_ring(self):
        out = self.flat.copy()
        box = (30,29,44,43)
        out.paste(self.stripes.crop(box),box)
        def probe(with_cores):
            return inspect(self.flat,out,self.mask,self.mask,None,1,self.comp,
                           review_goal="detail",reference=self.stripes,
                           repair_cores=with_cores)
        full = probe(None)
        focus = probe([[30,29,14,14]])
        self.assertEqual(focus["after"],full["after"])
        self.assertEqual(focus["areas"][0]["metrics"]["goal_pixels"],196)
        self.assertNotIn("detail_missing",focus["screening"]["codes"])
        self.assertIn("detail_missing",full["screening"]["codes"])

    def test_inadequate_source_marked_incomplete(self):
        self.assertIn("unmeasured",self.codes(self.flat,self.flat,"detail",None))
        self.assertIn("unmeasured",self.codes(self.flat,self.flat,"light",Image.new("RGBA",(9,9))))

    def test_review_for_removal_and_softening_are_distinct(self):
        self.assertIn("mark_remains",self.codes(self.stripes,self.stripes,"clean"))
        self.assertNotIn("mark_remains",self.codes(self.stripes,self.flat,"clean"))
        self.assertIn("edge_still_hard",self.codes(self.stripes,self.stripes,"soften"))
        self.assertNotIn("edge_still_hard",self.codes(self.stripes,self.stripes,"clean"))

    def test_missed_light_and_lost_weave(self):
        bright=Image.new("RGBA",self.flat.size,"white")
        self.assertIn("light_short",self.codes(self.flat,self.flat,"light",bright))
        self.assertIn("weave_changed",self.codes(self.stripes,bright,"light",bright))
        self.assertNotIn("light_short",self.codes(self.flat,bright,"light",bright))

    def test_fabric_registration_recovers_wide_shift(self):
        rng=np.random.default_rng(124)
        noise=rng.integers(32,149,size=(96,96,3),dtype=np.uint8)
        base=Image.fromarray(noise).convert("RGBA")
        donor=base.copy()
        donor.paste(Image.fromarray(noise[20:66,19:61]+23).convert("RGBA"),(33,11))
        out, effective, meta=material_patch(base,donor,self.mask,(0,0),5.,{},"fabric_light",None,True)
        row=meta["components"][0]
        self.assertEqual([14,-9],row["sample_offset"])
        self.assertTrue(row["registered_lift"])
        self.assertEqual(effective.getbbox(),self.mask.getbbox())
        self.assertGreater(out.getpixel((35,35))[0],base.getpixel((35,35))[0])
        manual=material_patch(base,donor,self.mask,(0,0),5.,{},"fabric_light",None,False)[2]
        self.assertEqual([0,0],manual["components"][0]["sample_offset"])

    def test_periodic_weave_and_alpha_gaps_do_not_jump(self):
        y,x=np.mgrid[:96,:96]
        plane=np.uint8(50+100*(x%3==1))
        donor=Image.fromarray(plane).convert("RGBA")
        ref=donor.crop((20,20,62,66))
        args=(np.ones((46,42),bool),(19,20,42,46),cv,np)
        self.assertEqual(weave_offset(ref,donor,*args)[0],(0,0))
        donor.putpixel((25,25),(123,45,67,0))
        self.assertEqual(weave_offset(ref,donor,*args)[1]["reason"],"alpha_gap")

    def test_light_cannot_cross_hole_or_add_chroma(self):
        self.mask.paste(0,(26,24,42,52))
        a=Image.new("RGBA",self.flat.size,(189,203,240,255))
        b=a.copy()
        b.paste("black",(26,24,42,52))
        def render(src):
            return material_patch(self.flat,src,self.mask,(0,0),5.,{},"fabric_light",None,False)
        out,m,_=render(a)
        inside=np.asarray(m)>0
        self.assertFalse(inside[36,32])
        picked=np.asarray(out)[inside,:3]
        self.assertTrue(np.array_equal(picked,np.asarray(render(b)[0])[inside,:3]))
        diff=picked.astype(int)-np.asarray(self.flat)[inside,:3]
        self.assertTrue((np.ptp(diff,axis=1)==0).all())
        self.assertGreater(diff.min(),0)
        self.assertLessEqual(diff.max(),44)
