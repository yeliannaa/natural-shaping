"""Validate the static Pages tree, including nested demos, without network access."""

import argparse
from html.parser import HTMLParser
import json
import os
from pathlib import Path
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree

from PIL import Image, ImageChops, ImageStat

SITE = 'https://yeliannaa.github.io/natural-shaping/'


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.refs, self.images, self.targets = [], [], []
        self.ids, self.duplicates = set(), set()

    def handle_starttag(self, tag, attributes):
        attrs = dict(attributes)
        key = attrs.get('id')
        if key:
            if key in self.ids:
                self.duplicates.add(key)
            self.ids.add(key)
        self.refs.extend(attrs[k] for k in ('src', 'srcset', 'href') if attrs.get(k))
        for attr in ('aria-labelledby', 'aria-describedby', 'aria-controls', 'data-copy', 'for'):
            self.targets.extend((attrs.get(attr) or '').split())
        if tag == 'img':
            self.images.append(attrs)
        if tag == 'meta' and attrs.get('property') == 'og:image':
            self.refs.append(attrs.get('content', ''))


def matches_preview(original, preview):
    # A small color grid catches mismatched before/after images without testing visual quality.
    w, h = original.size
    x, y = preview.size
    if 2 * abs(w * y - h * x) > max(w, h):
        return False

    def grid(image):
        return image.convert('RGB').resize((24, 24), Image.Resampling.BOX)

    diff = ImageChops.difference(grid(original), grid(preview))
    return max(ImageStat.Stat(diff).mean) <= 3


def check(root):
    docs = (root / 'docs').resolve()
    pages, errors, links = {}, [], 0
    # Preserve case on Windows so misspelled links cannot pass before publication.
    files = {f.relative_to(docs).as_posix() for f in docs.rglob('*') if f.is_file()}
    for name in sorted(files):
        if not name.endswith('.html'):
            continue
        page = Page()
        page.feed((docs / name).read_text(encoding='utf-8-sig'))
        page.close()
        pages[name] = page
    if not pages:
        errors.append({'missing': 'docs/*.html'})

    if 'sitemap.xml' in files:
        tree = ElementTree.parse(docs / 'sitemap.xml')
        actual = [node.text for node in tree.findall('.//{*}loc')]
        expected = {SITE + ('' if name == 'index.html' else name) for name in pages if '/' not in name}
        if set(actual) != expected or len(actual) != len(expected):
            errors.append({'sitemap': sorted(set(actual) ^ expected), 'count': len(actual)})

    for name, page in pages.items():
        path = docs / name

        def report(issue, value):
            errors.append({'page': name, issue: value})

        for key in sorted(page.duplicates):
            report('duplicate_id', key)
        for key in sorted(set(page.targets) - page.ids):
            report('missing_target', key)

        for value in page.refs:
            local = value.startswith(SITE)
            parsed = urlsplit(value.removeprefix(SITE))
            if parsed.scheme or parsed.netloc:
                continue
            links += 1
            base = docs if local else path.parent
            target = Path(os.path.abspath(base / unquote(parsed.path))) if parsed.path else (docs if local else path)
            if target.is_dir():
                target /= 'index.html'
            if docs not in target.parents or docs not in target.resolve().parents:
                report('unsafe', value)
                continue
            dest = target.relative_to(docs).as_posix()
            if dest not in files:
                report('missing', value)
            elif parsed.fragment and dest in pages and unquote(parsed.fragment) not in pages[dest].ids:
                report('missing_anchor', value)

        for attrs in page.images:
            value = attrs.get('src')
            if not value or 'alt' not in attrs:
                report('missing_src_or_alt', value)
                continue
            parsed = urlsplit(value)
            if parsed.scheme or parsed.netloc:
                continue
            image = (path.parent / unquote(parsed.path)).resolve()
            if docs not in image.parents or not image.is_file() or image.suffix == '.svg':
                continue
            try:
                with Image.open(image) as im:
                    im.load()
                    if im.size != (int(attrs.get('width', 0)), int(attrs.get('height', 0))):
                        report('image_size', {'src': value, 'actual': list(im.size)})
                    # Each srcset is one page preview. src remains the full-resolution fallback.
                    if attrs.get('srcset'):
                        small = (path.parent / unquote(urlsplit(attrs['srcset']).path)).resolve()
                        if docs in small.parents and small.is_file():
                            with Image.open(small) as preview:
                                if not matches_preview(im, preview):
                                    report('preview_mismatch', attrs['srcset'])
            except (OSError, ValueError, TypeError) as exc:
                report('image', {'src': value, 'error': str(exc)})
    return {'passed': not errors, 'pages': len(pages), 'local_links': links, 'errors': errors}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[1])
    result = check(parser.parse_args().root)
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0 if result['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
