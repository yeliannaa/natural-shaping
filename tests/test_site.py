"""Guard public demos and documentation links without contacting external sites."""

import tempfile
import unittest
from pathlib import Path

from PIL import Image

from tools.check_site import check


class SiteTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.docs = self.root / 'docs'
        (self.docs / 'demos').mkdir(parents=True)
        (self.docs / 'index.html').write_text('<h1 id="start">Start</h1>', encoding='utf-8')
        self.child = self.docs / 'demos' / 'show.html'
        Image.new('RGB', (10, 8)).save(self.docs / 'test.png')

    def issues(self, html):
        self.child.write_text(html, encoding='utf-8')
        result = check(self.root)
        self.assertEqual(result['pages'], 2)
        return {key for row in result['errors'] for key in row if key != 'page'}

    def test_nested_demo(self):
        self.assertFalse(self.issues(
            '<a href="../index.html#start">Back</a><img src="../test.png" width="10" height="8" alt="demo">'
            '<h2 id="copy">Test</h2><button data-copy="copy">Copy</button>'))

    def test_broken_refs(self):
        self.assertEqual(self.issues(
            '<a href="../Index.html"></a><a href="../index.html#missing"></a>'
            '<img src="../test.png" width="8" height="10"><script src="../../test.js"></script>'),
            {'missing', 'missing_anchor', 'missing_src_or_alt', 'unsafe'})

    def test_controls_and_size(self):
        self.assertEqual(self.issues(
            '<h1 id="dup"></h1><p id="dup"></p><label for="absent">Test</label>'
            '<img src="../test.png" width="20" height="10" alt="example">'),
            {'duplicate_id', 'missing_target', 'image_size'})

    def test_preview_must_match_original(self):
        tag = '<img src="../test.png" srcset="../view.png" width="10" height="8" alt="sample">'
        self.assertEqual(self.issues(tag), {'missing'})
        for size, color in [((5, 5), 'black'), ((5, 4), 'white')]:
            Image.new('RGB', size, color).save(self.docs / 'view.png')
            self.assertEqual(self.issues(tag), {'preview_mismatch'})
        Image.new('RGB', (5, 4)).save(self.docs / 'view.png')
        self.assertFalse(self.issues(tag))
