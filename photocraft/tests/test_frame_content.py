"""Numerical fixtures only. No photographs or model access needed."""
import unittest

try:
    import cv2
    import numpy as np
except ImportError:
    cv2 = np = None

from natural_shaping.frame_check import _content_geometry


@unittest.skipIf(cv2 is None, 'Optional vision components unavailable')
class FrameContentTest(unittest.TestCase):
    def setUp(self):
        self.points = np.array([(x/10, y/10) for y in range(1,10) for x in range(1,10)],
                               dtype=np.float32)

    def measure(self, pts, result, before=(600, 900), after=(660, 900)):
        return _content_geometry(pts, result.astype(np.float32), before, after, cv2, np)

    def test_distinguishes_extra_space_from_stretched_content(self):
        pts = self.points
        expanded = self.measure(pts, pts * [600/660, 1] + [5/660, 0])
        stretched = self.measure(pts, pts)
        self.assertAlmostEqual(expanded['x_vs_y'], 1, places=5)
        self.assertEqual(expanded['margins_ltrb_px'], [5, 0, 55, 0])
        self.assertAlmostEqual(stretched['x_vs_y'], 1.1, places=5)
        self.assertEqual(stretched['margins_ltrb_px'], [0, 0, 0, 0])

    def test_cut_at_top_and_resize(self):
        pts = self.points
        cropped = self.measure(pts, pts * [1, 900/850] - [0, 50/850], after=(1200,1700))
        self.assertEqual(cropped['xy_scale'], [2, 2])
        self.assertEqual(cropped['margins_ltrb_px'], [0, -100, 0, 0])

    def test_turn_not_counted_as_anisotropy(self):
        pts = self.points
        turned = self.measure(pts, np.c_[1-pts[:,1], pts[:,0]], after=(1800, 1200))
        self.assertEqual(turned['xy_scale'], [2,2])
        self.assertEqual(turned['x_vs_y'], 1)

    def test_declines_mirrors_and_nearly_collinear_support(self):
        pts = self.points
        self.assertIsNone(self.measure(pts, np.c_[1-pts[:,0], pts[:,1]]))
        strip = np.c_[pts[:,0], pts[:,0]+pts[:,1]*.006]
        self.assertIsNone(self.measure(strip, strip))

    def test_discards_false_matches(self):
        pts = self.points
        mixed = pts.copy()
        mixed[::5] += (.11, -.06)
        measured = self.measure(pts, mixed, after=(600,900))
        self.assertEqual(measured['x_vs_y'], 1)
        self.assertLess(measured['inliers'], len(pts))
        self.assertLess(measured['median_residual_px'], .05)
