"""Bounded, reversible raster cropping for candidate aspect mismatch.

This module never asserts image content registration, rescales pixels, writes
files, or imports a candidate. Callers must bind the proposal to a job and
explicitly decide whether to publish the returned image.
"""
from __future__ import annotations

from hashlib import sha256
from io import BytesIO
from pathlib import Path
import argparse
import json

from PIL import Image, ImageCms, ImageOps, UnidentifiedImageError

from .errors import WorkflowError
from .images import size_pair

MAX_BYTES = 128 * 1024 * 1024
MAX_PIXELS = 32_000_000


def _read(path):
    path = Path(path)
    try:
        with path.open('rb') as stream:
            raw = stream.read(MAX_BYTES + 1)
        if len(raw) > MAX_BYTES:
            raise WorkflowError('image_too_large', 'Candidate exceeds the 128 MiB input budget.')
        with Image.open(BytesIO(raw)) as src:
            if src.format not in ('PNG', 'JPEG') or src.mode not in ('RGB', 'RGBA'):
                raise WorkflowError('unsupported_format', 'Use an 8-bit RGB/RGBA PNG or JPEG candidate.')
            if getattr(src, 'n_frames', 1) != 1:
                raise WorkflowError('unsupported_format', 'Animated images cannot be cropped here.')
            if src.width * src.height > MAX_PIXELS:
                raise WorkflowError('image_too_large', 'Candidate exceeds the 32 megapixel crop budget.')
            # Pillow may silently down-convert RGB16 PNG. Inspect IHDR first.
            if raw.startswith(b'\x89PNG\r\n\x1a\n') and len(raw) > 24 and raw[24] != 8:
                raise WorkflowError('unsupported_depth', 'Only 8-bit PNG is supported.')
            if src.format == 'PNG':
                off = 8
                while off + 12 <= len(raw):
                    length = int.from_bytes(raw[off:off + 4], 'big')
                    end = off + 12 + length
                    if end > len(raw):
                        raise WorkflowError('invalid_image', 'Truncated PNG chunk.')
                    kind = raw[off + 4:off + 8]
                    if kind in (b'cICP', b'gAMA', b'cHRM', b'sRGB', b'mDCv', b'cLLi'):
                        raise WorkflowError('unsupported_color', 'PNG color metadata cannot be reconciled safely here.')
                    off = end
                    if kind == b'IEND':
                        break
                else:
                    raise WorkflowError('invalid_image', 'Incomplete PNG.')
            icc = src.info.get('icc_profile')
            if icc:
                profile = ImageCms.ImageCmsProfile(BytesIO(icc))
                if profile.profile.xcolor_space != 'RGB ':
                    raise WorkflowError('unsupported_color', 'Candidate ICC must describe an RGB color space.')
            else:
                exif = src.getexif()
                spaces = (exif.get(40961), exif.get_ifd(34665).get(40961))
                if any(value is not None and value != 1 for value in spaces):
                    raise WorkflowError('unsupported_color', 'Unprofiled candidate has an unsupported EXIF color space.')
            # Convert while transparency metadata is still attached: RGB PNG
            # may use a tRNS color key rather than an explicit alpha channel.
            image = ImageOps.exif_transpose(src).convert('RGBA')
            image.load()
            image.info = {'icc_profile': icc} if icc else {}
        return image, sha256(raw).hexdigest()
    except WorkflowError:
        raise
    except (OSError, ValueError, UnidentifiedImageError, ImageCms.PyCMSError) as exc:
        raise WorkflowError('invalid_image', 'Unable to inspect candidate: ' + str(exc)) from exc


def inspect(path, target_size, offset=None):
    """Return a minimal-loss central crop in oriented candidate coordinates."""
    image, digest = _read(path)
    tw, th = size_pair(target_size, 'task input')
    w, h = image.size
    choices = []
    for cw, ch in ((w, round(w * th / tw)), (round(h * tw / th), h)):
        if 0 < cw <= w and 0 < ch <= h and abs(cw * th - ch * tw) <= max(tw, th):
            choices.append((cw * ch, cw, ch))
    if not choices:
        raise WorkflowError('aspect_ratio_mismatch', 'No integer crop fits this task within the import tolerance.')
    _, cw, ch = max(choices)
    x, y = (w - cw) // 2, (h - ch) // 2
    if offset is None:
        offset = [0, 0]
    if (not isinstance(offset, (list, tuple)) or len(offset) != 2
            or any(isinstance(v, bool) or not isinstance(v, int) for v in offset)):
        raise WorkflowError('invalid_argument', 'Offset must contain two integers in source pixels.')
    x += offset[0]
    y += offset[1]
    if x < 0 or y < 0 or x + cw > w or y + ch > h:
        raise WorkflowError('invalid_rectangle', 'Offset moves the proposed crop outside the candidate.')
    return {'source_sha256': digest, 'source_size': [w, h], 'target_size': [tw, th],
            'crop_rect': [x, y, cw, ch], 'discarded_edges': [x, y, w - x - cw, h - y - ch],
            'offset': list(offset),
            'color_policy': 'embedded ICC preserved' if image.info.get('icc_profile') else 'untagged; assumed sRGB',
            'content_registration_verified': False, 'resampled': False}


def crop(path, target_size, crop_rect, expected_sha256):
    """Crop a matching source snapshot in memory, never overwrite the input."""
    image, digest = _read(path)
    if not isinstance(expected_sha256, str) or len(expected_sha256) != 64 or digest != expected_sha256.lower():
        raise WorkflowError('source_changed', 'Candidate bytes changed since inspection.')
    tw, th = size_pair(target_size, 'task input')
    if (not isinstance(crop_rect, (list, tuple)) or len(crop_rect) != 4
            or any(isinstance(v, bool) or not isinstance(v, int) for v in crop_rect)):
        raise WorkflowError('invalid_rectangle', 'Crop must be integer [x, y, width, height].')
    x, y, w, h = crop_rect
    if x < 0 or y < 0 or w < 1 or h < 1 or x + w > image.width or y + h > image.height:
        raise WorkflowError('invalid_rectangle', 'Crop must lie wholly inside the candidate.')
    if abs(w * th - h * tw) > max(tw, th):
        raise WorkflowError('aspect_ratio_mismatch', 'Crop does not meet task aspect tolerance.')
    result = image.crop((x, y, x + w, y + h))
    result.info = dict(image.info)
    return result


def main():
    parser = argparse.ArgumentParser(description='Inspect/crop an external candidate without stretching or overwriting it. This does not verify image registration.')
    parser.add_argument('mode', choices=('inspect', 'crop'))
    parser.add_argument('--image', required=True)
    parser.add_argument('--target', required=True, nargs=2, type=int, metavar=('WIDTH', 'HEIGHT'))
    parser.add_argument('--rect', nargs=4, type=int, metavar=('X', 'Y', 'WIDTH', 'HEIGHT'))
    parser.add_argument('--expected-sha256')
    parser.add_argument('--output')
    args = parser.parse_args()
    try:
        if args.mode == 'inspect':
            if args.rect is not None or args.expected_sha256 or args.output:
                parser.error('inspect does not accept --rect, --expected-sha256, or --output')
            print(json.dumps(inspect(args.image, args.target), ensure_ascii=False))
            return
        if args.rect is None or not args.expected_sha256 or not args.output:
            parser.error('crop requires --rect, --expected-sha256, and --output')
        image = crop(args.image, args.target, args.rect, args.expected_sha256)
        buffer = BytesIO()
        image.save(buffer, format='PNG', icc_profile=image.info.get('icc_profile'))
        payload = buffer.getvalue()
        # 'xb' never replaces an existing file, including the original.
        with Path(args.output).open('xb') as stream:
            stream.write(payload)
        print(json.dumps({'output': str(Path(args.output).resolve()), 'sha256': sha256(payload).hexdigest(),
                          'source_sha256': args.expected_sha256.lower(), 'crop_rect': args.rect,
                          'target_size': args.target, 'resampled': False,
                          'content_registration_verified': False}, ensure_ascii=False))
    except (WorkflowError, OSError) as exc:
        parser.exit(2, 'candidate crop: ' + str(exc) + '\n')


if __name__ == '__main__':
    main()
