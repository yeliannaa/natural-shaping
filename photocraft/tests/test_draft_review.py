import unittest
import sys
import json
from tempfile import TemporaryDirectory
from pathlib import Path

from PIL import Image, ImageDraw
from natural_shaping.draft_routes import draft_routes, compare_draft
from natural_shaping.draft_review import review_order
from natural_shaping.errors import WorkflowError
from scripts.draft_review import inspect

try:
    import cv2
    import numpy
except ImportError:
    cv2=None


class DraftTests(unittest.TestCase):
    def setUp(self):
        self.im=Image.new("RGB",(280,210),"gray")
        self.rows=[[0,0,65,65,"skin","portrait"],[80,20,80,50,"credit","credit"],
                   [110,40,140,110,"wrist","contact"],[30,165,101,30,"logo","emblem"]]

    def test_backup_is_not_a_paste_region(self):
        p=draft_routes(self.im.size,self.rows)
        self.assertFalse(p["pixels_modified"])
        self.assertEqual([r["route"]for r in p["regions"]],["image","inspect","protect","backup"])
        self.assertEqual(p["regions"][1]["overlaps"],[2])
        self.assertNotIn("mask",p)

    def test_region_order_and_touching_edges(self):
        adjacent=[[0,0,40,40,"A","credit"],[40,0,40,40,"B","structure"]]
        for rows in [self.rows,adjacent]:
            def order(a):
                return {r["label"]:r["route"]for r in draft_routes(self.im.size,a)["regions"]}
            self.assertEqual(order(rows),order(rows[::-1]))
        self.assertEqual(order(adjacent)["A"],"backup")

    def test_no_guess_and_invalid_rectangles(self):
        for r in [[-1,1,15,15],[0,0,0,1],[279,0,2,4],[True,0,5,5],[0.,0,5,5]]:
            with self.assertRaises(WorkflowError):draft_routes(self.im.size,[r+["q","credit"]])
        self.assertEqual(draft_routes(self.im.size,[[0,0,36,26,"q","unseen"]])["regions"][0]["route"],"inspect")

    def test_original_only(self):
        with TemporaryDirectory(dir=Path(__file__).parent) as folder:
            path=Path(folder)
            self.im.save(path/"a.png")
            plan=path/"a.json"
            plan.write_text(json.dumps(dict(source="a.png",regions=self.rows)),"utf8")
            self.assertIn("source",inspect(plan)["hashes"])
            self.assertEqual(len(list(path.iterdir())),2)

    @unittest.skipUnless(cv2, "vision dependencies needed")
    def test_mapping_and_flat_guard(self):
        self.assertEqual(review_order(self.im,self.im,self.rows,same_frame=False)["status"],"mapping_required")
        self.assertEqual(review_order(self.im,self.im.crop((0,0,160,160)),self.rows)["status"],"mapping_required")
        z=review_order(self.im,self.im,self.rows)
        self.assertIn("insufficient_detail",z["queue"][1]["reasons"])
        self.assertEqual(z["queue"][0]["priority"],"design")

    @unittest.skipUnless(cv2, "vision dependencies needed")
    def test_signature_mandatory_even_when_matching(self):
        ImageDraw.Draw(self.im).rectangle((50,170,85,185),fill="white")
        original=self.im.tobytes()
        r=review_order(self.im,self.im,self.rows)["queue"]
        s=next(x for x in r if x["index"]==3)
        self.assertGreater(s["peak"],.9)
        self.assertIn("verify_original_marks",s["reasons"])
        self.assertEqual(s["priority"],"native_first")
        self.assertEqual(self.im.tobytes(),original)

    @unittest.skipUnless(cv2, "vision dependencies needed")
    def test_change_and_stale_client_flags(self):
        rows=[[10,10,135,130,"hand","contact"]]
        ImageDraw.Draw(self.im).ellipse((24,24,96,118),fill="white")
        other=Image.new("RGB",self.im.size,"black")
        q=review_order(self.im,other,rows)["queue"][0]
        self.assertIn("highlight_loss",q["reasons"])
        plan=draft_routes(self.im.size,rows)
        plan["regions"][0]["route"]="image"
        self.assertEqual(compare_draft(self.im,other,plan)["checks"][0]["route"],"protect")
        with self.assertRaises(WorkflowError):compare_draft(self.im,other,{"size":[512,512]})
