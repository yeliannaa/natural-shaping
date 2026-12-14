"""Regression coverage for goal-specific light and lettering repairs."""
import unittest
from PIL import Image
from natural_shaping.material_patch import material_patch
from natural_shaping.patch_probe import inspect
try:
    import cv2 as cv
    import numpy as np
except ImportError:
    cv = None


@unittest.skipIf(cv is None, "requires vision")
class SheerTests(unittest.TestCase):
    def setUp(self):
        self.m = Image.new("L", (94, 80))
        self.m.paste(255, (14, 9, 80, 70))
        self.a = Image.new("RGBA", self.m.size, (61, 80, 91, 255))

    def test_sheer_does_not_copy_holes_and_donor_hue(self):
        self.m.paste(0, (42, 25, 50, 51))
        for x in range(20, 78, 2):
            self.a.paste((104, 123, 134, 255), (x, 20, x+1, 64))
        b = Image.new("RGBA", self.a.size, (244, 190, 172, 255))
        other = b.copy()
        other.paste("black", (42, 25, 50, 51))
        def run(donor):
            return material_patch(self.a, donor, self.m, (0,0), 3., {}, "sheer", None, False)
        out, mask, data = run(b)
        self.assertEqual(data["components"][0]["sample_offset"], [0,0])
        self.assertEqual(mask.getpixel((45,30)), 0)
        valid = np.array(mask)>0
        delta = np.asarray(out).astype(int)-np.asarray(self.a)
        self.assertTrue((np.asarray(out)[valid]==np.asarray(run(other)[0])[valid]).all())
        self.assertTrue((np.ptp(delta[:,:,:3][valid],axis=1)==0).all())
        self.assertLessEqual(delta[valid].max(), 44)
        self.assertGreater(delta[valid].mean(), 8)
        self.assertGreaterEqual(delta[valid].min(), 0)

    def test_black_reference_never_darkens(self):
        b=Image.new("RGBA",self.a.size,"black")
        out, mask, _=material_patch(self.a,b,self.m,(0,0),2.,{},"sheer",None,False)
        valid=np.array(mask)>0
        self.assertTrue((np.asarray(out)[valid]==np.asarray(self.a)[valid]).all())

    def test_registered_weave_and_guarded_reference(self):
        for x in range(15,78,3):
            self.a.paste((99,118,129,255),(x,9,x+1,70))
        self.m.paste(0,(38,30,46,47))
        donor = self.a.point(lambda v: min(255, v+20))
        def run(other):
            out, mask, meta = material_patch(self.a,other,self.m,(0,0),5.,{},"sheer",None,True)
            return np.asarray(out)[np.array(mask)>0], meta["components"]
        original, components = run(donor)
        self.assertTrue(components[0]["registered_lift"])
        other = donor.copy()
        other.paste("black",(38,30,46,47))
        self.assertTrue(np.array_equal(original,run(other)[0]))
        def cues(b,opacity=1.):
            return inspect(self.a,b,self.m,self.m,"sheer",5,components,
                           opacity,donor)["screening"]["codes"]
        weak=self.a.point(lambda v:min(255,v+4))
        self.assertIn("low_recovery",cues(weak))
        self.assertNotIn("low_recovery",cues(weak,.5))
        self.assertNotIn("low_recovery",cues(donor))
        self.assertGreater((original.astype(int)-np.asarray(self.a)[np.array(self.m)>0])[:,:3].mean(),14)

    def test_uncorrelated_pattern_not_eligible(self):
        for x in range(15,78,3):
            self.a.paste((100,119,130,255),(x,9,x+1,70))
        other = Image.new("RGBA",self.a.size,"white")
        for y in range(9,70,3):
            other.paste((200,219,230,255),(14,y,80,y+1))
        _,_,data=material_patch(self.a,other,self.m,(0,0),5.,{},"sheer",None,False)
        self.assertFalse(data["components"][0]["registered_lift"])

    def test_ink_core_uses_offset_and_ignores_feather_rim(self):
        ref=Image.new("RGBA",(70,67),"white")
        comp=[dict(rect=[14,9,66,61],sample_offset=[0,0])]
        out=self.a.copy()
        out.paste("white",(15,10,79,69))
        def flags():
            return inspect(self.a,out,self.m,self.m,"lettering",1,comp,
                           reference=ref,origin=(12,7))["screening"]["codes"]
        self.assertNotIn("ink_fade",flags())
        out.putpixel((42,23),(210,210,210,255))
        self.assertIn("ink_fade",flags())

    def test_exact_ink_core_checks_only_the_marked_glyph(self):
        from natural_shaping.errors import WorkflowError
        ref = Image.new("RGBA",self.a.size,"white")
        out = ref.copy()
        comp = [dict(rect=[14,9,66,61],sample_offset=[0,0])]
        def check(rect):
            return inspect(self.a,out,self.m,self.m,"lettering",3,comp,
                           reference=ref,lettering_rect=rect)["screening"]["codes"]
        out.putpixel((23,16),(254,255,255,255))
        self.assertIn("ink_fade",check(None))
        self.assertNotIn("ink_fade",check([30,20,10,10]))
        self.assertIn("ink_fade",check([23,16,2,1]))
        with self.assertRaises(WorkflowError):
            check([8,15,9,10])

    def test_fixed_reference_disables_translation(self):
        b = self.a.copy()
        b.paste("white",(30,20,43,49))
        out,mask,d=material_patch(self.a,b,self.m,(0,0),2.,{},"lettering",None,True)
        self.assertEqual(out.tobytes(),b.tobytes())
        self.assertEqual(mask.getpixel((34,28)),255)
        self.assertEqual(d["components"][0]["alignment"]["reason"],"fixed_mapping")

    def test_requested_opacity_and_actual_mask_are_separate(self):
        b=Image.new("RGBA",self.a.size,"white")
        faint=self.m.point(lambda x:round(x*.32))
        def cues(op):
            return inspect(self.a,b,self.m,faint,None,4,opacity=op)["screening"]["codes"]
        self.assertNotIn("attenuated",cues(.32))
        self.assertIn("attenuated",cues(1.))

    def test_area_and_illumination_goal_must_match(self):
        b=Image.new("RGBA",self.a.size,(64,84,95,255))
        component={"rect":[14,9,66,61],"alignment":{"reason":"manual"},"reference_lift_p90":65}
        def warn(e):
            return inspect(self.a,b,self.m,self.m,"relight",3,[e])["screening"]["codes"]
        self.assertIn("missing_light",warn(component))
        self.assertNotIn("missing_light",warn(dict(component,rect=[12,12,50,50])))
        self.assertNotIn("missing_light",warn(dict(component,reference_lift_p90=9)))

    def test_tint_reversal_requires_coherent_bright_prior(self):
        a=Image.new("RGBA",self.a.size,(123,133,148,255))
        b=Image.new("RGBA",self.a.size,(137,134,132,255))
        def warn(a,b):
            return inspect(a,b,self.m,self.m,"chroma",2)["screening"]["codes"]
        self.assertIn("tint_reversal",warn(a,b))
        self.assertNotIn("tint_reversal",warn(a,Image.blend(a,b,.5)))

    def test_flattened_knot_vs_thin_strand(self):
        a=self.a.copy()
        for i in range(15,80,2):
            a.paste((90,109,120,255),(i,9,i+1,70))
        thin=Image.new("L",a.size)
        thin.paste(255,(16,21,72,29))
        def warn(area):
            return inspect(a,self.a,area,area,"fine_light",1)["screening"]["codes"]
        self.assertIn("flat_detail",warn(self.m))
        self.assertNotIn("flat_detail",warn(thin))
