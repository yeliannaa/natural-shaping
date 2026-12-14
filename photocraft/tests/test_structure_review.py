import unittest
import tempfile
from pathlib import Path
from PIL import Image

from natural_shaping.errors import WorkflowError
from natural_shaping.frame_check import quality_frame_check
from natural_shaping.structure_review import evaluate, samples, _runs, registered_crop


class StructureTests(unittest.TestCase):
    def setUp(self):
        self.image = Image.new("RGBA",(80,80),(80,80,80,255))
        self.mask = Image.new("L",self.image.size,255)
        self.path = [dict(kind="band", points=[[20,30],[60,30]])]

    def test_separate_coverage_and_protection(self):
        self.mask.putpixel((20,30),0)
        self.mask.putpixel((60,30),0)
        protect=Image.new("L",self.mask.size,0)
        protect.putpixel((60,30),255)
        report=evaluate(self.path,self.mask,protect)
        self.assertEqual(report['screening']['codes'],['band_uncovered','protected_target'])
        self.assertEqual(report['tracks'][0]['missing'],1)
        self.assertEqual(self.mask.getpixel((20,30)),0)

    def test_cyclic_gap(self):
        loop=[dict(kind="loop",points=[[10,10],[40,10],[40,40],[10,40]])]
        self.mask.paste(0,(10,9,14,15))
        r=evaluate(loop,self.mask)['tracks'][0]
        self.assertEqual(r['samples'],120)
        self.assertEqual(r['warnings'][0]['longest'],8)
        self.assertEqual(r['warnings'][0]['code'],'loop_uncovered')
        self.assertEqual(_runs([True]*12,True),[list(range(12))])
        self.assertEqual(_runs([True,False,True],False),[[0],[2]])

    def test_distinct_points_not_joined(self):
        self.mask.paste(0,(25,0,43,80))
        track=[dict(kind="points",points=[[15,30],[55,30]])]
        self.assertEqual(evaluate(track,self.mask)['screening']['codes'],[])
        self.mask.putpixel((55,30),0)
        self.assertEqual(evaluate(track,self.mask)['screening']['codes'],['target_missed'])

    def test_registration_local_origin_and_missing_reference(self):
        ref=Image.new("RGBA",(50,40),(80,80,80,255))
        ref.paste((255,255,255,255),(14,9,23,12))
        def codes(out):
            return evaluate(self.path,self.mask,base=self.image,output=out,
                            reference=ref,origin=(15,20))['screening']['codes']
        self.assertIn('band_break',codes(self.image))
        fixed=self.image.copy()
        fixed.paste(ref,(15,20))
        self.assertEqual(codes(fixed),[])
        ref.putpixel((15,10),(0,0,0,0))
        self.assertIn('unmeasured',codes(fixed))

    def test_closed_path_residual(self):
        loop=[dict(kind="loop",points=[[10,10],[40,10],[40,40],[10,40]])]
        ref=self.image.copy()
        ref.paste((255,255,255,255),(9,25,12,31))
        r=evaluate(loop,self.mask,base=self.image,output=self.image,reference=ref)
        self.assertIn('loop_break',r['screening']['codes'])

    def test_bounds(self):
        for pts in ([],[[1,1],[1,1]],[[0,0],[True,2]],[[0,0],[80,1]],[[0,-1],[0,1]]):
            with self.assertRaises(WorkflowError):
                list(samples([dict(kind="band",points=pts)],(80,80)))
        with self.assertRaises(WorkflowError):
            list(samples([dict(kind="band",points=[[0,0],[19000,0]])],(20000,1)))

    def preview(self, codes):
        return dict(crop=[10,10,40,40], all_in_crop=True,
                    areas=[dict(rect=[10,10,40,40],warnings=[dict(code=c) for c in codes])],
                    screening=dict(status='inspect' if codes else 'no_flag', codes=codes))

    def check_crop(self, probe, ref, registered=True, status="no_flag", opacity=1):
        report = dict(compared_reference=registered,screening=dict(status=status))
        registered_crop(probe, report, self.image, self.image, ref, (10,10), self.mask, opacity)
        return probe['screening']['codes']

    def test_quiet_only_exact_registered_crop(self):
        codes=['weak','weave_changed','detail_missing']
        ref=self.image.crop((10,10,50,50))
        self.assertEqual(self.check_crop(self.preview(codes),ref,False),codes)
        self.assertEqual(self.check_crop(self.preview(codes),ref,status='inspect'),codes)
        p=self.preview(codes)
        p['all_in_crop']=False
        self.assertEqual(self.check_crop(p,ref),codes)
        p=self.preview(codes)
        self.assertEqual(self.check_crop(p,ref),['detail_missing'])
        self.assertEqual(len(p['areas'][0]['resolved_by_exact_reference']),2)
        ref.putpixel((0,0),(81,80,80,255))
        self.assertEqual(self.check_crop(self.preview(codes),ref),codes)
        ref.putpixel((0,0),(80,80,80,0))
        self.assertEqual(self.check_crop(self.preview(codes),ref),codes)

    def test_edge_only_in_registered_feather(self):
        ref=self.image.crop((10,10,50,50))
        ref.paste((255,255,255,255),(2,2,3,10))
        self.assertEqual(self.check_crop(self.preview([]),ref),[])
        self.mask.paste(120,(12,12,13,19))
        self.assertEqual(self.check_crop(self.preview([]),ref,opacity=.25),[])
        p=self.preview([])
        self.assertEqual(self.check_crop(p,ref),['edge_residual'])
        self.assertEqual(p['areas'][0]['warnings'][0]['at'][0],12)
        self.mask.paste(0,(12,14,13,16))
        self.assertEqual(self.check_crop(self.preview([]),ref),[])

    def test_frame_check(self):
        with tempfile.TemporaryDirectory() as td:
            a=Path(td)/"a.png"
            b=Path(td)/"b.png"
            self.image.save(a)
            Image.new("RGBA",(401,400)).save(b)
            self.assertEqual(quality_frame_check(str(a),str(b),False)['screening']['codes'],[])
            Image.new("RGBA",(380,400)).save(b)
            self.assertEqual(quality_frame_check(str(a),str(b),False)['screening']['codes'],['frame_ratio'])
            with self.assertRaises(WorkflowError):
                quality_frame_check(str(a),str(b),1)
