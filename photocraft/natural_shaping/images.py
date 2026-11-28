"""Explicit 8-bit image operations. PSD/16-bit processing belongs to an editor adapter."""

from io import BytesIO
from pathlib import Path
import math

from PIL import Image, ImageChops, ImageCms, ImageOps, UnidentifiedImageError

from .errors import WorkflowError
from .storage import digest, put_asset


MAX_PIXELS = 100_000_000


def size_pair(value, label="size"):
    if not isinstance(value, (list, tuple)) or len(value) != 2:
        raise WorkflowError("invalid_argument", label + " must be [width, height].")
    if any(isinstance(x, bool) or not isinstance(x, int) or x < 1 or x > 32768 for x in value):
        raise WorkflowError("invalid_argument", label + " dimensions must be positive integers up to 32768.")
    if value[0] * value[1] > MAX_PIXELS:
        raise WorkflowError("image_too_large", "This operation is limited to 100 million pixels.")
    return tuple(value)


def load_image(path):
    path = Path(path).resolve()
    if not path.is_file():
        raise WorkflowError("not_found", "Image file does not exist: " + str(path))
    try:
        with path.open("rb") as stream:
            header = stream.read(32)
        # Pillow can silently reduce RGB16 PNG to 8 bits. Reject before decode.
        if header[:8] == b"\x89PNG\r\n\x1a\n" and len(header) > 24 and header[24] == 16:
            raise WorkflowError("unsupported_depth", "16-bit PNG must use the editor adapter; the raster core never silently reduces depth.")
        with Image.open(path) as original:
            # Some cameras store the main photograph plus auxiliary images in
            # a JPEG/MPO container, often still named .jpg. Only its first
            # primary frame is the editable raster; Project.create separately
            # archives the complete original bytes, including the extra frames.
            # This is not HDR/depth reconstruction or preservation in exports.
            primary_mpo = original.format == "MPO" and header.startswith(b"\xff\xd8")
            if original.format not in ("PNG", "JPEG", "WEBP", "BMP", "TIFF") and not primary_mpo:
                raise WorkflowError("unsupported_format", "Use PNG, JPEG, WebP, BMP or 8-bit TIFF raster input; layered files use the editor adapter.")
            if primary_mpo:
                original.seek(0)
            if original.mode not in ("RGB", "RGBA", "L", "LA", "P", "1"):
                raise WorkflowError("unsupported_depth", "The raster core accepts 8-bit RGB/RGBA images only; convert other modes explicitly in the editor.")
            bits = getattr(original, "tag_v2", {}).get(258, (8,))
            if isinstance(bits, int):
                bits = (bits,)
            if any(x > 8 for x in bits):
                raise WorkflowError("unsupported_depth", "High-depth images must use the editor adapter.")
            if not primary_mpo and getattr(original, "n_frames", 1) != 1:
                raise WorkflowError("unsupported_format", "Animated or multi-page images need an explicit frame selection.")
            size_pair(list(original.size))
            profile = original.info.get("icc_profile")
            image = ImageOps.exif_transpose(original).convert("RGBA")
            image.load()
            image.info = {"icc_profile": profile} if profile else {}
            return image
    except WorkflowError:
        raise
    except (UnidentifiedImageError, OSError, ValueError, Image.DecompressionBombError) as exc:
        raise WorkflowError("invalid_image", "Image could not be decoded: " + str(exc))


def png_bytes(image):
    stream = BytesIO()
    image.save(stream, format="PNG", compress_level=6, icc_profile=image.info.get("icc_profile"))
    return stream.getvalue()


def image_asset(root, image):
    record = put_asset(root, png_bytes(image))
    record.update({"width": image.width, "height": image.height, "mode": image.mode,
                   "icc_sha256": digest(image.info["icc_profile"]) if image.info.get("icc_profile") else None})
    return record


def match_profile(image, master):
    """Explicitly assume untagged external images are sRGB, then convert if needed."""
    incoming = image.info.get("icc_profile")
    destination = master.info.get("icc_profile")
    policy = {"untagged_assumption": "sRGB", "source_icc_sha256": digest(incoming) if incoming else None,
              "destination_icc_sha256": digest(destination) if destination else None, "converted": False}
    if incoming == destination:
        return image, policy
    try:
        source_profile = ImageCms.ImageCmsProfile(BytesIO(incoming)) if incoming else ImageCms.createProfile("sRGB")
        target_profile = ImageCms.ImageCmsProfile(BytesIO(destination)) if destination else ImageCms.createProfile("sRGB")
        rgb = ImageCms.profileToProfile(image.convert("RGB"), source_profile, target_profile,
                                       outputMode="RGB", renderingIntent=0)
        rgb.putalpha(image.getchannel("A"))
        rgb.info = {"icc_profile": destination} if destination else {}
        policy["converted"] = True
        return rgb, policy
    except (ImageCms.PyCMSError, OSError, ValueError) as exc:
        raise WorkflowError("color_profile_mismatch", "Candidate could not be converted to the master color profile. Convert explicitly in the editor: " + str(exc))


def number(value, label, minimum, maximum):
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value) or not minimum <= value <= maximum:
        raise WorkflowError("invalid_argument", f"{label} must be a finite number between {minimum} and {maximum}.")
    return float(value)


def normalize_mask(path, base_size, job):
    """Accept grayscale masks only; black is protected, white is replaceable."""
    path = Path(path).resolve()
    try:
        with Image.open(path) as source:
            if source.mode not in ("1", "L") or source.format not in ("PNG", "TIFF", "BMP"):
                raise WorkflowError("invalid_mask", "Mask must be a lossless 8-bit grayscale image (L or 1), not RGB or RGBA.")
            bits = getattr(source, "tag_v2", {}).get(258, (8,))
            bits = (bits,) if isinstance(bits, int) else bits
            if source.format == "TIFF" and any(x > 8 for x in bits):
                raise WorkflowError("invalid_mask", "Mask must be 8-bit grayscale.")
            source.load()
            mask = source.convert("L")
    except WorkflowError:
        raise
    except (OSError, ValueError) as exc:
        raise WorkflowError("invalid_mask", "Could not load mask: " + str(exc))
    if mask.size == base_size:
        return mask
    rect = job["rect"]
    if mask.size == tuple(rect[2:]):
        whole = Image.new("L", base_size, 0)
        whole.paste(mask, tuple(rect[:2]))
        return whole
    raise WorkflowError("mask_size_mismatch", "Mask must match the complete master canvas or the unpadded edit rectangle.")


def _inward_feather(mask, feather):
    """Fade from protected pixels using a bounded Manhattan distance ramp.

    A clipped Gaussian leaves roughly half coverage just inside a binary edge.
    This ramp starts at the pixel centre's half-sample distance instead. Pillow
    C operations propagate truncated min-plus distances in logarithmic passes;
    there is no Python loop over native image pixels or additional dependency.
    Original grey coverage is multiplied, never converted into an opaque mask.
    Canvas exterior is neutral, so an edge touching the canvas does not fade.
    """
    if not feather:
        return mask.copy()
    bbox = mask.getbbox()
    if bbox is None:
        return mask.copy()
    # One existing zero sample around the support is enough for its boundary;
    # do not invent a zero border where the support reaches the native canvas.
    box = (max(0, bbox[0] - 1), max(0, bbox[1] - 1),
           min(mask.width, bbox[2] + 1), min(mask.height, bbox[3] + 1))
    selected = mask.crop(box)
    support = selected.point([0] + [255] * 255)
    if support.getextrema() == (255, 255):
        return mask.copy()
    cap = min(255, max(1, math.ceil(feather + .5)))
    distance = support.point([0] + [cap] * 255)
    for axis in (0, 1):
        step = 1
        while step < cap:
            costs = [min(cap, value + step) for value in range(256)]
            positive = ((1, 0, step, 0, 1, 0) if axis == 0
                        else (1, 0, 0, 0, 1, step))
            negative = ((1, 0, -step, 0, 1, 0) if axis == 0
                        else (1, 0, 0, 0, 1, -step))
            forward = distance.transform(distance.size, Image.Transform.AFFINE, positive,
                Image.Resampling.NEAREST, fillcolor=cap).point(costs)
            backward = distance.transform(distance.size, Image.Transform.AFFINE, negative,
                Image.Resampling.NEAREST, fillcolor=cap).point(costs)
            distance = ImageChops.darker(distance, ImageChops.darker(forward, backward))
            step *= 2
    levels = [round(255 * max(0, min((value - .5) / feather, 1))) for value in range(256)]
    ramp = distance.point(levels)
    if levels[cap] < 255:
        # Only the maximum-radius case can hit L's 255 distance cap before
        # reaching full opacity. A 255 sample whose four neighbours are all
        # 255 is at least 256 samples from a protected pixel.
        neighbours = distance
        for shift in ((1, 0, 1, 0, 1, 0), (1, 0, -1, 0, 1, 0),
                      (1, 0, 0, 0, 1, 1), (1, 0, 0, 0, 1, -1)):
            neighbours = ImageChops.darker(neighbours, distance.transform(
                distance.size, Image.Transform.AFFINE, shift,
                Image.Resampling.NEAREST, fillcolor=255))
        ramp = ImageChops.lighter(ramp, neighbours.point([0] * 255 + [255]))
    softened = ImageChops.multiply(selected, ramp)
    # Sub-sample positive coverage cannot be represented below 1/255. Keep
    # narrow soft responsibility areas nonempty without raising original zero
    # coverage or exceeding any original grey sample.
    softened = ImageChops.lighter(softened, support.point([0] + [1] * 255))
    result = Image.new("L", mask.size, 0)
    result.paste(softened, box[:2])
    return result


def composite_patch(base, candidate, job, mask, feather=0, opacity=1):
    """Map generated context to the master, preserve every zero-mask RGBA sample."""
    feather = number(feather, "feather", 0, 256)
    opacity = number(opacity, "opacity", 0, 1)
    x, y, width, height = job["rect"]
    allowed = Image.new("L", base.size, 0)
    allowed.paste(255, (x, y, x + width, y + height))
    mask = ImageChops.multiply(mask, allowed)
    # Inward-only softening: original black regions stay exactly protected.
    if feather:
        mask = _inward_feather(mask, feather)
    if opacity != 1:
        mask = mask.point([round(i * opacity) for i in range(256)])
    input_size = tuple(job["mapping"]["input_size"])
    mapped = candidate.resize(input_size, Image.Resampling.LANCZOS) if candidate.size != input_size else candidate.copy()
    patch = Image.new("RGBA", base.size, (0, 0, 0, 0))
    patch.paste(mapped, tuple(job["mapping"]["origin"]))
    patch.putalpha(ImageChops.multiply(patch.getchannel("A"), mask))
    output = Image.alpha_composite(base, patch)
    output.info = dict(base.info)
    patch.info = dict(base.info)
    difference = ImageChops.difference(base, output)
    protected = mask.point([255 if i == 0 else 0 for i in range(256)])
    changed_protected = Image.new("L", base.size, 0)
    for channel in difference.split():
        changed_protected = ImageChops.lighter(changed_protected, channel)
    changed_protected = ImageChops.multiply(changed_protected, protected)
    if changed_protected.getbbox() is not None:
        raise WorkflowError("protection_failed", "A protected RGBA sample changed; the candidate was not saved.")
    return output, patch, mask, {"outside_mask_rgba_exact": True, "changed_bbox": difference.getbbox(alpha_only=False),
                                 "effective_mask_bbox": mask.getbbox(), "frame_preserved": output.size == base.size,
                                 "bit_depth": 8, "feather_inward_only": True}
