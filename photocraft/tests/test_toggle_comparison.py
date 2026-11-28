import importlib.util
import base64
import io
import re
import tempfile
import unittest
from pathlib import Path

from PIL import Image, PngImagePlugin

module_path = Path(__file__).resolve().parents[1] / 'scripts' / 'make_toggle_comparison.py'
spec = importlib.util.spec_from_file_location('toggle_comparison', module_path)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


class ToggleComparisonTest(unittest.TestCase):
    def test_requires_matching_dimensions_and_checks_hash_before_writing(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.png', d / 'after.png', d / 'result.html'
            Image.new('RGB', (10, 12)).save(before)
            Image.new('RGB', (11, 12)).save(after)
            with self.assertRaisesRegex(ValueError, 'dimensions differ'):
                mod.build(before, after, output, 'test', 720, None, None)
            self.assertFalse(output.exists())
            Image.new('RGB', (10, 12)).save(after)
            with self.assertRaisesRegex(ValueError, 'SHA-256 mismatch'):
                mod.build(before, after, output, 'test', 720, '0' * 64, None)
            self.assertFalse(output.exists())

    def test_color_metadata_and_extreme_preview_fail_closed(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.png', d / 'after.png', d / 'result.html'
            info = PngImagePlugin.PngInfo()
            info.add(b'cICP', bytes([1, 13, 0, 1]))
            Image.new('RGB', (10, 12)).save(before, pnginfo=info)
            Image.new('RGB', (10, 12)).save(after)
            with self.assertRaisesRegex(ValueError, 'color metadata'):
                mod.build(before, after, output, 'test', 720, None, None)
            self.assertFalse(output.exists())
            Image.new('RGB', (200, 10)).save(before)
            Image.new('RGB', (200, 10)).save(after)
            with self.assertRaisesRegex(ValueError, 'preview exceeds'):
                mod.build(before, after, output, 'test', 720, None, None)
            self.assertFalse(output.exists())

    def test_output_exclusive_and_html_escapes_title(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.png', d / 'after.png', d / 'result.html'
            Image.new('RGB', (10, 12), 'red').save(before)
            Image.new('RGB', (10, 12), 'blue').save(after)
            result = mod.build(before, after, output, '<script>', 720, None, None)
            self.assertFalse(result['registration_verified'])
            self.assertIn('&lt;script&gt;', output.read_text(encoding='utf-8'))
            previous = output.read_bytes()
            with self.assertRaises(FileExistsError):
                mod.build(before, after, output, 'test', 720, None, None)
            self.assertEqual(output.read_bytes(), previous)

    def test_unprofiled_non_srgb_exif_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.jpg', d / 'after.jpg', d / 'result.html'
            exif = Image.Exif()
            exif[40961] = 65535
            Image.new('RGB', (10, 12)).save(before, exif=exif)
            Image.new('RGB', (10, 12)).save(after)
            with self.assertRaisesRegex(ValueError, 'EXIF ColorSpace'):
                mod.build(before, after, output, 'test', 720, None, None)
            self.assertFalse(output.exists())

    def test_crop_uses_same_original_coordinates_and_describes_extent(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.png', d / 'after.png', d / 'result.html'
            original = Image.new('RGB', (12, 12), 'red')
            for x in range(4, 8):
                for y in range(5, 9):
                    original.putpixel((x, y), (0, 0, 255))
            original.save(before)
            modified = original.copy()
            modified.putpixel((5, 6), (0, 255, 0))
            modified.save(after)
            result = mod.build(before, after, output, '脸部', 720, None, None, [4, 5, 4, 4])
            self.assertEqual(result['native_size'], [12, 12])
            self.assertEqual(result['crop_xywh'], [4, 5, 4, 4])
            page = output.read_text(encoding='utf-8')
            self.assertIn('同裁片：原图坐标 x=4，y=5，宽=4，高=4', page)
            encoded = re.findall(r'data:image/png;base64,([A-Za-z0-9+/=]+)', page)
            self.assertEqual(len(encoded), 2)
            with Image.open(io.BytesIO(base64.b64decode(encoded[0]))) as preview:
                self.assertEqual(preview.size, (720, 720))
                self.assertEqual(preview.getpixel((90, 90)), (0, 0, 255))
            with Image.open(io.BytesIO(base64.b64decode(encoded[1]))) as preview:
                self.assertGreater(preview.getpixel((270, 270))[1], 200)

    def test_crop_cannot_hide_mismatched_canvas_or_escape_image(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.png', d / 'after.png', d / 'result.html'
            Image.new('RGB', (12, 12)).save(before)
            Image.new('RGB', (13, 12)).save(after)
            with self.assertRaisesRegex(ValueError, 'dimensions differ'):
                mod.build(before, after, output, 'test', 720, None, None, [2, 2, 5, 5])
            self.assertFalse(output.exists())
            Image.new('RGB', (12, 12)).save(after)
            for crop in ([-1, 0, 5, 5], [0, 0, 0, 5], [10, 10, 3, 3], [0, 0, True, 5]):
                with self.subTest(crop=crop), self.assertRaises(ValueError):
                    mod.build(before, after, output, 'test', 720, None, None, crop)
                self.assertFalse(output.exists())

    def test_crop_coordinates_follow_exif_orientation(self):
        with tempfile.TemporaryDirectory() as directory:
            d = Path(directory)
            before, after, output = d / 'before.jpg', d / 'after.jpg', d / 'result.html'
            exif = Image.Exif()
            exif[274] = 6
            Image.new('RGB', (6, 10), 'red').save(before, exif=exif)
            Image.new('RGB', (6, 10), 'blue').save(after, exif=exif)
            result = mod.build(before, after, output, 'test', 720, None, None, [0, 0, 5, 3])
            self.assertEqual(result['native_size'], [10, 6])
            encoded = re.findall(r'data:image/png;base64,([A-Za-z0-9+/=]+)', output.read_text(encoding='utf-8'))
            with Image.open(io.BytesIO(base64.b64decode(encoded[0]))) as preview:
                self.assertEqual(preview.size, (1200, 720))


if __name__ == '__main__':
    unittest.main()
