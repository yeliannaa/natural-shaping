"""Opt-in, mask-bounded material repairs and measurement of the rendered result."""
from PIL import Image

from .errors import WorkflowError
from .adaptive_patch import _vision, _blur, _tone, _translation, _inward

LOCAL = ("strand", "sample", "fine_light", "soft_print")
KINDS = LOCAL + ("gloss", "pattern", "chroma", "relight", "sheer", "fabric_light", "lettering", "two_tone")


def validate_material(kind, offset):
    if kind is not None and kind not in KINDS:
        raise WorkflowError("invalid_argument", "Unknown material repair.")
    if kind == "sample":
        if (not isinstance(offset, list) or len(offset) != 2 or
                any(type(x) is not int or abs(x) > 65535 for x in offset) or not any(offset)):
            raise WorkflowError("invalid_argument", "Specify a nonzero integer [source X - target X, source Y - target Y].")
    elif offset is not None:
        raise WorkflowError("invalid_argument", "Only same-image sampling accepts an offset.")


def _components(mask, cv, np):
    box = mask.getbbox()
    if not box:
        raise WorkflowError("empty_mask", "Select a visible material first.")
    l, t, r, b = box
    if (r-l)*(b-t) > 24000000:
        raise WorkflowError("invalid_argument", "Split widely separated repairs.")
    weights = np.asarray(mask.crop(box))
    count, labels, stats, _ = cv.connectedComponentsWithStats((weights > 0).astype(np.uint8))
    if count > 513 or sum(int(w)*int(h) for _, _, w, h, _ in stats[1:]) > 24000000:
        raise WorkflowError("invalid_argument", "Split complex selections.")
    for i, (x, y, w, h, _) in enumerate(stats[1:], 1):
        x, y, w, h = map(int, (x, y, w, h))
        crop = (slice(y, y+h), slice(x, x+w))
        yield (l+x, t+y, w, h), labels[crop] == i, weights[crop]


def _strand(base, mask, rect, selected, cv, np):
    # Reconstruct a thin unwanted flyaway from surrounding clean samples.
    # All selected pixels, including nearby disjoint targets, are excluded.
    x, y, w, h = rect
    margin = 14
    area = x-margin, y-margin, x+w+margin, y+h+margin
    rgba = np.asarray(base.crop(area))
    ok = (rgba[..., 3] == 255) & (np.asarray(mask.crop(area)) == 0)
    distances = cv.distanceTransform((~ok).astype(np.uint8), cv.DIST_L2, 5)
    core = slice(margin, margin+h), slice(margin, margin+w)
    if not ok.any() or distances[core][selected].max() > 10:
        raise WorkflowError("invalid_argument", "Trace a narrow strand with clean surroundings, or choose an explicit sample.")
    raw = rgba[..., :3].astype(np.float32)
    field = _blur(raw, ok.astype(np.float32), 4., cv, np)
    # Reduce the influence of other bright hairs crossing the background.
    weight = ok * np.minimum(1., 8. / np.maximum(1., np.max(np.abs(raw-field), axis=2)))
    return _blur(raw, weight, 4., cv, np)[core]


def _fine_light(base, rect, selected, kind, cv, np):
    """Retain the topology of overlapping fine lines on an opaque surface."""
    x, y, w, h = rect
    pad = 4
    tile = np.asarray(base.crop((x-pad, y-pad, x+w+pad, y+h+pad)))
    rgb = tile[..., :3].astype(np.float32)
    core = slice(pad, pad+h), slice(pad, pad+w)
    clear = (tile[..., 3] != 255).astype(np.uint8)
    if cv.dilate(clear, np.ones((9, 9), np.uint8))[core][selected].any():
        raise WorkflowError("invalid_argument", "Keep a four-pixel opaque margin around fine lines.")
    if kind == "fine_light":
        # White top-hat suppresses small positive ridges without smearing
        # the entire background or replacing the dark side of a crossing.
        kernel = cv.getStructuringElement(cv.MORPH_ELLIPSE, (5, 5))
        floor = cv.morphologyEx(rgb, cv.MORPH_OPEN, kernel)
        excess = rgb - floor
        level = np.clip((excess.mean(axis=2)-4.)/12., 0., 1.)
        return (rgb - .76 * level[..., None] * excess)[core]
    # Widen existing white ink slightly. Leave unrelated saturated threads
    # alone, and avoid turning an entire strip into a tinted donor patch.
    score = rgb.min(axis=2)
    peak = cv.dilate(score, cv.getStructuringElement(cv.MORPH_ELLIPSE, (3, 3)))
    ink = np.clip((peak-115.)/65., 0., 1.) * np.clip((peak-score)/150., 0., 1.)
    spread = rgb + .38 * ink[..., None] * np.maximum(peak[..., None] - rgb, 0.)
    gentle = cv.GaussianBlur(spread, (3, 3), .68)
    return (rgb + (gentle-rgb) * np.clip((peak-115.)/65., 0., 1.)[..., None])[core]


def _light_field(master, source, weight, cv, np):
    """Estimate the broad missing reflection without copying donor detail."""
    sigma = max(2., min(9., min(weight.shape) * .08))
    difference = (source - master).mean(axis=2)
    # Normalised convolution excludes protected holes and other components.
    def smooth(plane):
        return cv.GaussianBlur(plane, (0, 0), sigma, borderType=cv.BORDER_CONSTANT)
    return smooth(difference * weight) / np.maximum(smooth(weight), 1e-6)


def _registered_light(master, source, weight, cv, np):
    """Require matching fine structure and a predominantly brighter reference."""
    core = cv.erode((weight > 0).astype(np.uint8), np.ones((5, 5), np.uint8),
                    borderType=cv.BORDER_CONSTANT, borderValue=0) > 0
    if core.sum() < 96:
        return None
    def detail(rgb):
        gray = rgb.mean(axis=2)
        return (gray - cv.GaussianBlur(gray, (5, 5), 1.))[core]
    a, b = detail(master), detail(source)
    if min(np.abs(a).mean(), np.abs(b).mean()) < .6:
        return None
    corr = float(np.sum(a*b) / max(float(np.linalg.norm(a)*np.linalg.norm(b)), 1e-6))
    difference = (source-master).mean(axis=2)[core]
    eligible = (corr >= .97 and np.percentile(difference, 10) >= -1.
                and np.median(difference) >= 3.)
    return dict(reference_texture=round(min(1., corr), 4), registered_lift=bool(eligible))


def _two_tone(master, source, weight, cv, np):
    """Use the donor's visible stencil and the master's ink/background colours."""
    valid = weight > 0
    if valid.sum() < 60:
        raise WorkflowError("invalid_argument", "Include both ink and background in a larger selection.")
    def levels(a):
        light = a.mean(axis=2)
        low, high = np.percentile(light[valid], [15,90])
        if high-low < 70:
            raise WorkflowError("invalid_argument", "Two-tone transfer needs high contrast in both images.")
        return np.clip((light-low)/(high-low), 0., 1.).astype(np.float32)
    shape, old = levels(source), levels(master)
    def color(mask):
        w = (mask & valid).astype(np.float32)
        average = np.median(master[w>0], axis=0)
        def blur(a):
            return cv.GaussianBlur(a,(0,0),4.,borderType=cv.BORDER_CONSTANT)
        return (blur(master*w[...,None]) + .025*average)/(blur(w)[...,None]+.025)
    ink = color(old > .9)
    fabric = color(old < .10)
    # Compress antialiasing gently without guessing any missing stroke.
    alpha = np.clip((shape-.38)/.46,0.,1.)[...,None]
    return fabric + alpha*(ink-fabric)


def _external(kind, master, source, weight, tone, cv, np, field=None, registered=False):
    if kind == "two_tone":
        return _two_tone(master,source,weight,cv,np)
    if kind == "lettering":
        return source
    if kind in ("sheer", "fabric_light"):
        if registered:
            # Estimate a local gain. Scale by the master, so an illuminated
            # thread cannot paint a second line in the shadow beside it.
            gray = master.mean(axis=2)
            def smooth(a):
                return cv.GaussianBlur(a, (0, 0), 1.35, borderType=cv.BORDER_CONSTANT)
            gain = smooth((source.mean(axis=2) - gray)*weight) / np.maximum(
                smooth((gray+4.)*weight), 1e-6)
            lift = np.clip(.88 * gain * (gray+4.), 0., 44.)
            return master + np.minimum(lift, 255. - master.max(axis=2))[..., None]
        # A local tone match would subtract the light we are trying to restore.
        # Ignore a small exposure bias and lift only the brighter part of the
        # field. Use the same increment in all channels with common headroom.
        if field is None:
            field = _light_field(master, source, weight, cv, np)
        if kind == "fabric_light":
            from .fabric_light import broad_lift
            return broad_lift(master, field, weight, np)
        floor = np.clip(np.percentile(field[weight > 0], 15), 0., 24.)
        lift = 44. * np.tanh(np.maximum(field - floor, 0.) / 90.)
        headroom = 255. - master.max(axis=2)
        return master + np.minimum(lift, headroom)[..., None]
    if kind == "chroma":
        # Preserve the master's luminance, texture, and neutral highlights.
        lab = cv.cvtColor(master / 255., cv.COLOR_RGB2Lab)
        other = cv.cvtColor(source / 255., cv.COLOR_RGB2Lab)
        lab[..., 1:] = other[..., 1:]
        return cv.cvtColor(lab, cv.COLOR_Lab2RGB) * 255.
    sigma = max(4., min(16., min(weight.shape)*.075))
    corrected, _, _ = _tone(master, source, weight, tone, sigma, cv, np, True)
    if kind == "relight":
        # Transfer the location and extent of a reflection while keeping
        # the master grain and colour. Limit changes near crushed blacks.
        delta = _blur(corrected - master, weight, 2.1, cv, np).mean(axis=2)
        return master + np.clip(.78 * delta, -44., 44.)[..., None]
    if kind == "gloss":
        # Keep fine grain where both surfaces agree, not the erroneous second ridge.
        close = np.clip(1. - np.max(np.abs(master-corrected), axis=2)/35., 0., 1.)
        grain = master - _blur(master, weight, 1., cv, np)
        return corrected + np.clip(grain, -6., 6.) * close[..., None] * .6
    # Draw ink from the aligned donor, even when it disagrees with the master.
    # Bound the sharpening to avoid haloing along the masked edge.
    detail = corrected - _blur(corrected, weight, 1., cv, np)
    return corrected + np.clip(.6*detail, -16., 16.)


def material_patch(base, donor, mask, origin, feather, tone, kind, offset, auto_align):
    validate_material(kind, offset)
    cv, np = _vision()
    ox, oy = origin
    result = donor.copy()
    effective = Image.new("L", mask.size)
    records = []
    for rect, selected, cap in _components(mask, cv, np):
        x, y, w, h = rect
        px, py = x-ox, y-oy
        if w*h > 1000000 or min(px, py) < 0 or px+w > donor.width or py+h > donor.height:
            raise WorkflowError("invalid_argument", "Use a smaller selection within the prepared context.")
        ref = base.crop((x, y, x+w, y+h))
        master = np.asarray(ref.convert("RGB"), np.float32)
        if not (np.asarray(ref.getchannel("A"))[selected] == 255).all():
            raise WorkflowError("invalid_argument", "Material repair requires opaque destination pixels.")
        dx, dy = 0, 0
        match = {"reason": "manual"}
        light = {}
        if kind == "strand":
            patch = _strand(base, mask, rect, selected, cv, np)
            match = {"reason": "local_background"}
        elif kind in ("fine_light", "soft_print"):
            patch = _fine_light(base, rect, selected, kind, cv, np)
            match = {"reason": "local_contrast"}
        else:
            if kind == "sample":
                dx, dy = offset
                match = {"reason": "master_sample"}
                sample = base.crop((x+dx, y+dy, x+dx+w, y+dy+h))
            else:
                if kind == "lettering":
                    match = {"reason": "fixed_mapping"}
                elif auto_align and kind == "fabric_light":
                    from .fabric_light import weave_offset
                    (dx, dy), match = weave_offset(ref, donor, selected, (px, py, w, h), cv, np)
                elif auto_align:
                    (dx, dy), match = _translation(ref, donor, selected, (px, py, w, h), cv, np)
                sample = donor.crop((px+dx, py+dy, px+dx+w, py+dy+h))
            if not (np.asarray(sample.getchannel("A"))[selected] == 255).all():
                raise WorkflowError("invalid_argument", "Requested sample is transparent or outside the image.")
            patch = np.asarray(sample.convert("RGB"), np.float32)
            if kind != "sample":
                weight = selected*cap.astype(np.float32)/255.
                field = None
                if kind in ("relight", "sheer", "fabric_light"):
                    field = _light_field(master, patch, weight, cv, np)
                    light["reference_lift_p90"] = round(float(np.percentile(field[selected], 90)), 3)
                    light.update(_registered_light(master, patch, weight, cv, np) or {})
                patch = _external(kind, master, patch, weight, tone, cv, np, field,
                                  light.get("registered_lift", False))
        patch = np.clip(patch, 0, 255)
        residual = np.mean(np.abs(patch-master), axis=2)
        if kind in ("strand", "pattern", "two_tone", "chroma", "fine_light", "soft_print", "relight", "sheer", "fabric_light", "lettering"):
            # A feather larger than the stroke must not erase the entire repair.
            distance = cv.distanceTransform(np.pad(selected, 1).astype(np.uint8), cv.DIST_L2, 5)
            radius = min(feather, max(1., float(distance.max())-1.))
            residual.fill(0.)
        else:
            radius = feather
        ramp = _inward(np.pad(selected, 1), radius, np.pad(residual, 1), cv, np)[1:-1, 1:-1]
        stencil = Image.fromarray(selected.astype(np.uint8)*255)
        effective.paste(Image.fromarray(np.maximum(1, np.rint(cap*ramp)).astype(np.uint8)), (x,y), stencil)
        tile = Image.fromarray(np.rint(patch).astype(np.uint8)).convert("RGBA")
        result.paste(tile, (px, py), stencil)
        records.append(dict(rect=list(rect), pixels=int(selected.sum()), sample_offset=[dx,dy],
                            alignment=match, feather_used=radius, **light))
    return result, effective, dict(method="material_v4", kind=kind, components=records,
                                   translated=sum(c["alignment"]["reason"] == "matched" for c in records))


def inspect_effect(base, output, allowed):
    """Measure post-opacity RGB differences per original region, even on null output."""
    cv, np = _vision()
    notes = []
    for (x, y, w, h), valid, _ in _components(allowed, cv, np):
        rect = (x, y, x+w, y+h)
        # Limit allocations on legacy large masks.
        if w*h > 4000000:
            notes.append(dict(rect=[x,y,w,h], state="unmeasured"))
            continue
        a = np.asarray(base.crop(rect).convert("RGB"), np.int16)
        b = np.asarray(output.crop(rect).convert("RGB"), np.int16)
        delta = np.max(np.abs(b-a), axis=2)[valid]
        n = int(np.count_nonzero(delta))
        p95 = round(float(np.percentile(delta, 95)), 2)
        strong = int((delta > 10).sum())
        state = "unchanged" if not n else "weak" if p95 <= 3 and strong == 0 else "review"
        notes.append(dict(rect=[x,y,w,h], pixels=int(valid.sum()), changed=n, above10=strong,
                          p95=p95, state=state))
    return dict(regions=notes, warnings=sum(q["state"] != "review" for q in notes),
                needs_visual_review=True)
