"""Test true high-depth transport with exact low bits and a synthetic CFA."""
from importlib.util import find_spec
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from PIL import Image, ImageCms

from natural_shaping import WorkflowError
from natural_shaping.__main__ import dispatch
from natural_shaping.storage import file_digest
from scripts.check_raw_core import make_dng


class DecoderProbeTests(unittest.TestCase):
    def test_raw_is_optional_and_probe_is_explicit(self):
        with patch("natural_shaping.raw_adapter.import_module") as load:
            caps = dispatch({"op": "capabilities"})
            load.assert_not_called()
        self.assertIn("raw_prepare", caps["optional_adapter_operations"])
        self.assertEqual(caps["raw_input_probe"], "raw_capabilities")
        self.assertIn(caps["raw_input_probe"], caps["operations"])

    def test_missing_or_broken_dependencies_are_reported_per_format(self):
        for module, failure, available in (
            ("rawpy", OSError, {"tiff16", "png16"}),
            ("cv2", ImportError, {"camera_raw", "tiff16"}),
            ("tifffile", ImportError, set()),
            ("numpy", ValueError, set()),
        ):
            def load(name):
                if name == module:
                    raise failure("synthetic import failure")

            with self.subTest(module=module), patch("natural_shaping.raw_adapter.import_module", load):
                probe = dispatch({"op": "raw_capabilities"})
                self.assertEqual(probe["unavailable_modules"], [module])
                self.assertEqual({k for k, v in probe["formats"].items() if v}, available)

    def test_loadable_adapters_enable_all_three_formats(self):
        with patch("natural_shaping.raw_adapter.import_module"):
            result = dispatch({"op": "raw_capabilities"})
        self.assertEqual(result, {"unavailable_modules": [], "formats": {
            "camera_raw": True, "tiff16": True, "png16": True,
        }})


@unittest.skipUnless(find_spec("tifffile") and find_spec("numpy"), "optional raw-input")
class DepthTests(unittest.TestCase):
    def setUp(self):
        import numpy as np
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.pixels = np.random.default_rng(512).integers(0, 65536, size=(35, 40, 3), dtype=np.uint16)
        self.icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()

    def prepare(self, p):
        before = file_digest(p)
        result = dispatch(dict(op="raw_prepare", source=str(p), job=str(self.root/"job"), source_sha256=before))
        self.assertEqual(file_digest(p), before)
        self.assertTrue(result["verified"])
        self.assertEqual(result["master_bits"], 16)
        self.assertEqual(result["core_bits"], 8)
        return result

    def test_tiff_oriented_with_profile(self):
        import tifffile
        import numpy as np
        p = self.root/"test.tif"
        tifffile.imwrite(p, self.pixels, photometric="rgb", metadata=None, iccprofile=self.icc,
                         extratags=[(274, "H", 1, 6, False)])
        result = self.prepare(p)
        self.assertFalse(result["srgb_assumed"])
        expected = np.rot90(self.pixels, -1)
        np.testing.assert_array_equal(tifffile.imread(result["master"]), expected)
        with Image.open(result["working"]) as work:
            self.assertEqual(work.info["icc_profile"], self.icc)
            np.testing.assert_array_equal(np.asarray(work), np.rint(expected/257).astype(np.uint8))
        with self.assertRaises(WorkflowError):
            self.prepare(p)

    @unittest.skipUnless(find_spec("cv2"), "optional PNG16")
    def test_png_exact_channels(self):
        import cv2
        import tifffile
        import numpy as np
        p = self.root/"图.png"
        cv2.imencode(".png", self.pixels[:, :, ::-1])[1].tofile(p)
        result = self.prepare(p)
        np.testing.assert_array_equal(tifffile.imread(result["master"]), self.pixels)
        self.assertTrue(result["srgb_assumed"])

    @unittest.skipUnless(find_spec("rawpy"), "optional libraw")
    def test_real_decoder_with_synthetic_dng(self):
        import tifffile
        import numpy as np
        p = self.root/"test.dng"
        make_dng(p)
        result = self.prepare(p)
        self.assertEqual(result["dimensions"], [128, 96])
        pixels = tifffile.imread(result["master"])
        self.assertEqual(pixels.dtype, np.uint16)
        self.assertTrue((pixels % 257 != 0).any())

    def test_no_silent_low_depth_or_multipage_or_wrong_hash(self):
        import tifffile
        p = self.root/"eight.png"
        Image.new("RGB", (128, 64)).save(p)
        with self.assertRaises(WorkflowError):
            self.prepare(p)
        q = self.root/"multi.tif"
        with tifffile.TiffWriter(q) as t:
            t.write(self.pixels)
            t.write(self.pixels)
        with self.assertRaises(WorkflowError):
            self.prepare(q)
        with self.assertRaises(WorkflowError):
            dispatch(dict(op="raw_prepare", source=str(q), job=str(self.root/"job"), source_sha256="0"*64))
        self.assertFalse((self.root/"job").exists())
