import unittest
from PIL import Image, ImageDraw
from natural_shaping.errors import WorkflowError
from natural_shaping.selection_draft import propose

class SelectionDraft(unittest.TestCase):
    def setUp(self):
        self.base=Image.new('RGBA',(120,120),(30,30,30,255))
        self.guard=Image.new('L',self.base.size)
        self.pin=[dict(kind='points',points=[[12,12]])]
        self.guide=[dict(kind='band',points=[[10,50],[100,50]])]

    def draft(self,t,r=8,regions=None):
        return propose(self.base,t,r,self.guard,regions or [],[])

    def test_route_and_protection(self):
        self.assertEqual(self.draft(self.pin)['route'],'quick')
        self.assertEqual(self.draft(self.pin,9)['route'],'preflight')
        self.guard.putpixel((14,15),255)
        self.assertEqual(self.draft(self.pin)['route'],'preflight')
        hard=dict(mode='protect',shape='rect',rect=[10,10,5,5])
        d=self.draft(self.pin,regions=[hard])
        self.assertTrue(d['intersects_protection'])
        self.assertEqual(d['coverage']['screening']['codes'],['protected_target'])
        self.assertFalse(d['staged'])
        self.assertEqual(self.guard.getpixel((12,12)),0)

    def test_tracking_near_curve_and_fallback(self):
        flat=self.draft(self.guide)
        self.assertEqual(flat['trace'],['weak_signal'])
        ImageDraw.Draw(self.base).line([(10,50),(60,53),(100,50)],fill='white',width=2)
        a=self.draft(self.guide,10)
        self.assertEqual(a['trace'],['traced'])
        self.assertTrue(any(y>50 for x,y in a['add_strokes'][0]['points']))
        self.assertEqual(a['coverage']['screening']['codes'],[])

    def test_loop_and_pins(self):
        q=self.draft([dict(kind='loop',points=[[12,12],[90,20],[40,70]])])
        path=q['add_strokes'][0]['points']
        self.assertEqual(path[0],path[-1])
        self.assertEqual(q['route'],'preflight')
        q=self.draft([dict(kind='points',points=[[10,10],[90,90]])])
        self.assertEqual(len(q['add_strokes']),2)
        self.assertEqual(q['route'],'preflight')

    def test_rejects_invalid_inputs(self):
        for r in (0, True, float('nan'), 97):
            with self.assertRaises(WorkflowError):
                self.draft(self.pin,r)
        with self.assertRaises(WorkflowError):
            self.draft(self.pin,regions=[dict(mode='target')])
        with self.assertRaises(WorkflowError):
            self.draft([dict(kind='points',points=[[120,80]])])
