"""Create a local, self-contained before/after review from a known shared canvas.

This is a review utility; it cannot establish that two images are registered.
"""
from __future__ import annotations

import base64
import hashlib
import html
import io
import json
import math
from pathlib import Path

from PIL import Image, ImageCms, ImageOps

from .storage import publish_verified_copy


def comparison_path(image, key):
    return image.with_name(f"{image.stem}-{key}.html")


def publish_comparisons(preview, destination, reviewed):
    outputs, hashes, errors = {}, {}, {}
    for key in ("full", "detail"):
        final_page = comparison_path(destination, key)
        try:
            expected = reviewed[key]
            publish_verified_copy(comparison_path(preview, key), final_page, expected)
        except (OSError, ValueError, KeyError) as exc:
            errors[key] = str(exc)
        else:
            outputs[key] = str(final_page)
            hashes[key] = expected
    return outputs, hashes, errors


def check_png_color_chunks(raw: bytes, name: str):
    if not raw.startswith(b'\x89PNG\r\n\x1a\n'):
        return
    offset = 8
    unsupported = {b'cICP', b'gAMA', b'cHRM', b'sRGB', b'mDCv', b'cLLi'}
    while offset + 12 <= len(raw):
        length = int.from_bytes(raw[offset:offset + 4], 'big')
        end = offset + 12 + length
        if end > len(raw):
            raise ValueError(f'truncated PNG in {name}')
        kind = raw[offset + 4:offset + 8]
        if kind in unsupported:
            raise ValueError(f'unsupported PNG color metadata in {name}: {kind.decode("ascii")}')
        if kind == b'IEND':
            return
        offset = end
    raise ValueError(f'incomplete PNG in {name}')


def _read_review_image(path: Path):
    raw = path.read_bytes()
    digest = hashlib.sha256(raw).hexdigest()
    check_png_color_chunks(raw, path.name)
    with Image.open(io.BytesIO(raw)) as opened:
        if opened.mode not in ("RGB", "RGBA"):
            raise ValueError(f"unsupported image mode: {path.name}: {opened.mode}")
        # Refuse PNG transfer/chromaticity metadata that this utility does not
        # reconcile with ICC profiles; guessing here can make comparisons misleading.
        unsupported = set(opened.info).intersection({"cicp", "cICP", "gamma", "chromaticity", "srgb", "sRGB"})
        if opened.format == "PNG" and unsupported:
            raise ValueError(f"unsupported PNG color metadata in {path.name}: {sorted(unsupported)}")
        if opened.width * opened.height > 80_000_000:
            raise ValueError(f"image exceeds 80 million pixel review budget: {path.name}")
        profile = opened.info.get("icc_profile")
        # EXIF ColorSpace=1 explicitly denotes sRGB; other values are not a
        # safe basis for assuming sRGB when no ICC is present.
        exif = opened.getexif()
        exif_spaces = [exif.get(40961), exif.get_ifd(34665).get(40961)]
        if not profile and any(space is not None and space != 1 for space in exif_spaces):
            raise ValueError(f"unsupported unprofiled EXIF ColorSpace in {path.name}: {exif_spaces}")
        return ImageOps.exif_transpose(opened), digest, profile


def load_preview(path: Path, preview_height: int, crop=None, *, framing=None, decoded=None, fit=False):
    # Share one oriented decode across comparison pages within the same render.
    if decoded is None:
        image, digest, profile = _read_review_image(path)
    else:
        if path not in decoded:
            decoded[path] = _read_review_image(path)
        image, digest, profile = decoded[path]
    size = image.size
    if crop is not None:
        if (not isinstance(crop, (list, tuple)) or len(crop) != 4
                or any(isinstance(n, bool) or not isinstance(n, int) for n in crop)):
            raise ValueError("crop must be four integer values: x y width height")
        x, y, crop_width, crop_height = crop
        if (x < 0 or y < 0 or crop_width <= 0 or crop_height <= 0
                or x + crop_width > size[0] or y + crop_height > size[1]):
            raise ValueError("crop must fit entirely within the oriented source image")
        image = image.crop((x, y, x + crop_width, y + crop_height))
    alpha = image.getchannel("A") if image.mode == "RGBA" else None
    rgb = image.convert("RGB")
    if profile:
        rgb = ImageCms.profileToProfile(
            rgb, ImageCms.ImageCmsProfile(io.BytesIO(profile)),
            ImageCms.createProfile("sRGB"), outputMode="RGB")
        color = "embedded ICC converted to sRGB"
    else:
        color = "no ICC; assumed sRGB (other non-PNG color metadata not fully parsed)"
    if alpha is not None:
        rgb.putalpha(alpha)
    if framing is not None:
        frame_size, bounds = framing
        x, y, right, bottom = bounds
        if size != (right-x, bottom-y):
            raise ValueError("crop framing does not match the exported image")
        framed = Image.new("RGBA", frame_size, (0, 0, 0, 0))
        framed.paste(rgb, (x, y))
        rgb = framed
    width = max(1, round(rgb.width * preview_height / rgb.height))
    if width > 2400 or width * preview_height > 5_000_000:
        if not fit:
            raise ValueError("preview exceeds width or pixel budget; choose a smaller preview height")
        scale = min(preview_height / rgb.height, 2400 / rgb.width,
                    math.sqrt(5_000_000 / (rgb.width * rgb.height)))
        width = max(1, int(rgb.width * scale))
        preview_height = max(1, int(rgb.height * scale))
    preview = rgb.resize((width, preview_height), Image.Resampling.LANCZOS)
    data = io.BytesIO()
    preview.save(data, format="PNG", icc_profile=ImageCms.ImageCmsProfile(
        ImageCms.createProfile("sRGB")).tobytes())
    return size, digest, color, data.getvalue()


def build(before: Path, after: Path, output: Path, title: str, height: int,
          before_hash: str | None, after_hash: str | None, crop=None, *, after_frame=None, decoded=None, fit=False):
    if not 720 <= height <= 2400:
        raise ValueError("preview height must be 720–2400 pixels")
    before_size, before_digest, before_color, before_data = load_preview(before, height, crop, decoded=decoded, fit=fit)
    framing = None
    if after_frame is not None:
        if (crop is not None or not isinstance(after_frame, (tuple, list)) or len(after_frame) != 4
                or any(type(value) is not int for value in after_frame)):
            raise ValueError("framing comparison needs a crop rectangle on the complete original")
        x, y, right, bottom = after_frame
        if not (0 <= x < right <= before_size[0] and 0 <= y < bottom <= before_size[1]):
            raise ValueError("cropped image must fit inside the original")
        framing = before_size, after_frame
    after_size, after_digest, after_color, after_data = load_preview(
        after, height, crop, framing=framing, decoded=decoded, fit=fit)
    if before_size != after_size and framing is None:
        raise ValueError("input dimensions differ; align to a shared canvas before comparing")
    if before_hash and before_digest.lower() != before_hash.lower():
        raise ValueError("before SHA-256 mismatch")
    if after_hash and after_digest.lower() != after_hash.lower():
        raise ValueError("after SHA-256 mismatch")
    uris = ["data:image/png;base64," + base64.b64encode(x).decode("ascii")
            for x in (before_data, after_data)]
    width, native_height = (crop[2], crop[3]) if crop is not None else before_size
    escaped_title = html.escape(title)
    color_note = html.escape(f"修前：{before_color}；修后：{after_color}")
    crop_note = (f"同裁片：原图坐标 x={crop[0]}，y={crop[1]}，宽={crop[2]}，高={crop[3]}；"
                 "此页不展示裁幅变化。" if crop is not None else "全图对照。")
    if framing:
        canvas_note = (f"原图 {before_size[0]}×{before_size[1]}，成片 {after_size[0]}×{after_size[1]}。"
                       "方格表示裁去的区域。两图按原位置和同尺度切换。")
    else:
        canvas_note = "两图按所提供的同画布展示；此页面不进行配准。"
    document = f'''<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{escaped_title}</title><style>
body{{font:16px system-ui,sans-serif;background:#f4f4f4;color:#1d2228;margin:20px}}
button{{font:inherit;padding:9px 18px;margin:8px 12px 12px 0}}
.frame{{position:relative;height:720px;width:calc(720px * {width} / {native_height});max-width:100%;background:#eee}}
.framing img{{background:repeating-conic-gradient(#ddd 0 25%,#f4f4f4 0 50%) 0 / 20px 20px}}
.frame img{{position:absolute;inset:0;width:100%;height:100%;object-fit:contain}}
@media(max-width:600px){{.frame{{width:100%;height:auto;aspect-ratio:{width} / {native_height}}}}}
</style></head><body><h2>{escaped_title}</h2><p>当前显示：<strong id="state">修后</strong>。{canvas_note}{crop_note}</p>
<button id="toggle" type="button" disabled>对照看图</button><span id="load-status" role="status">正在加载两张图片…</span><div class="frame{' framing' if framing else ''}"><img id="before" alt="修前" hidden><img id="after" alt="修后"></div>
<p>色彩：{color_note}。预览不代表原尺寸验收。</p>
<noscript>需要启用 JavaScript 才能切换修前和修后。</noscript>
<script>const src={json.dumps(uris)};const b=document.getElementById('before'),a=document.getElementById('after'),s=document.getElementById('state'),button=document.getElementById('toggle'),status=document.getElementById('load-status');b.src=src[0];a.src=src[1];let showingAfter=true;button.onclick=()=>{{showingAfter=!showingAfter;b.hidden=showingAfter;a.hidden=!showingAfter;s.textContent=showingAfter?'修后':'修前';}};Promise.all([b.decode(),a.decode()]).then(()=>{{status.textContent='';button.disabled=false;}}).catch(()=>{{status.textContent='图片加载失败，无法切换；请重新生成对照。';}});</script></body></html>'''
    # Exclusive create prevents accidental replacement of another comparison or source.
    encoded = document.encode("utf-8")
    with output.open("xb") as handle:
        handle.write(encoded)
    return {"before_sha256": before_digest, "after_sha256": after_digest,
            "native_size": list(before_size), "crop_xywh": list(crop) if crop is not None else None,
            "preview_height": height,
            "before_color": before_color, "after_color": after_color,
            "registration_verified": False, "output": str(output), "after_frame": after_frame,
            "page_sha256": hashlib.sha256(encoded).hexdigest()}
