"""Opt-in local registration, colour matching and inward-only mask blending.

All coordinates are native context pixels. The mask belongs to the master:
we move only donor samples, never the approved target or protected holes.
"""
from PIL import Image

from .edge_registration import _vision
from .errors import WorkflowError


MIN_MATCH_PEAK = .48


def _translation(ref, donor, inside, bounds, cv, np):
    """Find a small integer donor sampling offset using contrast, not mean light."""
    x, y, w, h = bounds
    if min(w, h) < 12 or inside.sum() < 256:
        return (0, 0), {"reason": "small_area"}
    radius = min(10, max(3, min(w, h) // 4))
    x0, y0 = max(0, x-radius), max(0, y-radius)
    x1, y1 = min(donor.width, x+w+radius), min(donor.height, y+h+radius)
    search = donor.crop((x0, y0, x1, y1))
    if search.getchannel("A").getextrema()[0] != 255:
        return (0, 0), {"reason": "alpha_gap"}
    def detail(im):
        a = np.asarray(im.convert("L"), dtype=np.float32)
        return a - cv.GaussianBlur(a, (0, 0), 2.0)
    query = detail(ref)
    if np.std(query[inside]) < 2.0:
        return (0, 0), {"reason": "flat"}
    matches = cv.matchTemplate(detail(search), query, cv.TM_CCORR_NORMED,
                               mask=inside.astype(np.uint8))
    matches[~np.isfinite(matches)] = -1
    ix, iy = x-x0, y-y0
    py, px = np.unravel_index(matches.argmax(), matches.shape)
    best, initial = float(matches[py, px]), float(matches[iy, ix])
    dx, dy = int(px-ix), int(py-iy)
    # A repeated texture can be convincing at several distinct offsets.
    matches[max(0,py-1):py+2, max(0,px-1):px+2] = -1
    margin = best - float(matches.max())
    scores = dict(peak=round(best,4), initial=round(initial,4), margin=round(margin,4))
    if best < MIN_MATCH_PEAK or margin < .045 or best-initial < .055 or max(abs(dx), abs(dy)) >= radius:
        return (0, 0), dict(reason="unchanged_or_uncertain", **scores)
    return (dx, dy), dict(reason="matched", **scores)


def _blur(values, weight, sigma, cv, np):
    # Normalised convolution excludes protected pixels and transparent holes.
    def blur(a):
        return cv.GaussianBlur(a, (0, 0), sigma, borderType=cv.BORDER_CONSTANT)
    return blur(values * weight[..., None]) / np.maximum(blur(weight)[..., None], 1e-6)


def _tone(master, donor, weight, tone, sigma, cv, np, auto_exposure):
    """Match the low-frequency field. Reject isolated ink and specular residuals."""
    diff = master - donor
    local = _blur(diff, weight, sigma, cv, np)
    residual = np.max(np.abs(diff-local), axis=2)
    robust = weight * np.minimum(1., 14. / np.maximum(residual, 1.))
    field = _blur(diff, robust, sigma, cv, np)
    # A narrow strip on a newly darkened background can differ by much more
    # than 32 levels. Estimate a shared exposure correction only when most
    # valid samples agree on its sign. Never widen a user-supplied tone cap.
    exposure = 0.
    if auto_exposure:
        support = field[weight > 0].mean(axis=1)
        p25, p50, p75 = np.percentile(support, (25, 50, 75))
        if p25 > 32 or p75 < -32:
            exposure = float(np.clip(p50, -96, 96))
    cap = tone["max_shift"]
    shift = (exposure + np.clip(field-exposure, -cap, cap)) * tone["strength"]
    return np.clip(donor + shift, 0, 255), shift, exposure


def _inward(valid, width, residual, cv, np):
    # The canvas edge itself has no neighbouring protected pixels. Only fade
    # toward black mask samples, including holes and opaque/transparent joins.
    if not width:
        return valid.astype(np.float32)
    d = cv.distanceTransform(valid.astype(np.uint8), cv.DIST_L2, 5)
    radius = width * (1.0 + np.minimum(1., residual / 48.))
    f = np.clip((d - .5) / np.maximum(radius, .001), 0., 1.)
    return f * f * (3 - 2*f)


def adaptive_patch(base, donor, mask, origin, feather, tone, auto_align=True, auto_exposure=False,
                   detail_mode=False, repair_cores=None):
    """Return a context RGBA candidate and a bounded, already feathered master mask."""
    cv, np = _vision()
    from .detail_fusion import validate_cores, core_map, restore_core
    validate_cores(repair_cores, detail_mode)
    pending = set(range(len(repair_cores or [])))
    if not isinstance(detail_mode, bool) or (detail_mode and not auto_exposure):
        raise WorkflowError("invalid_argument", "Detail transfer requires automatic tone matching.")
    ox, oy = origin
    box = mask.getbbox()
    if not box:
        raise WorkflowError("empty_mask", "No editable mask pixels.")
    left, top, right, bottom = box
    if left < ox or top < oy or right > ox+donor.width or bottom > oy+donor.height:
        raise WorkflowError("invalid_argument", "Target lies outside the candidate context.")
    if (right-left)*(bottom-top) > 24000000:
        raise WorkflowError("invalid_argument", "Select a smaller local context for automatic blending.")
    region = np.asarray(mask.crop(box))
    count, labels, stats, _ = cv.connectedComponentsWithStats((region > 0).astype(np.uint8), connectivity=8)
    if count > 513 or sum(int(w)*int(h) for _,_,w,h,_ in stats[1:]) > 24000000:
        raise WorkflowError("invalid_argument", "Split this complex mask into smaller selections.")
    out = donor.copy()
    result = Image.new("L", mask.size)
    records = []
    for i, row in enumerate(stats[1:], 1):
        x, y, w, h, area = map(int, row)
        if w*h > 4000000:
            raise WorkflowError("invalid_argument", "Use a smaller selection for local colour matching.")
        if detail_mode and w*h > 1000000:
            raise WorkflowError("invalid_argument", "Split large texture selections into smaller patches.")
        mx, my = left+x, top+y
        px, py = mx-ox, my-oy
        bounds = (mx, my, mx+w, my+h)
        ref = base.crop(bounds)
        chosen = labels[y:y+h, x:x+w] == i
        opaque_base = np.asarray(ref.getchannel("A")) == 255
        if auto_align and opaque_base[chosen].all():
            (dx, dy), match = _translation(ref, donor, chosen, (px, py, w, h), cv, np)
        else:
            dx, dy = 0, 0
            match = {"reason": "manual_or_alpha"}
        sample = donor.crop((px+dx, py+dy, px+dx+w, py+dy+h))
        alpha = np.asarray(sample.getchannel("A"))
        cap = region[y:y+h, x:x+w]
        valid = chosen & (alpha > 0)
        weight = cap.astype(np.float32) * valid * opaque_base * alpha / 65025.
        a = np.asarray(ref.convert("RGB"), np.float32)
        b = np.asarray(sample.convert("RGB"), np.float32)
        raw = b
        correction = [0., 0., 0.]
        exposure = 0.
        if tone["enabled"] and tone["strength"] and weight.any():
            sigma = min(16., max(4., min(w,h) * .075))
            b, shift, exposure = _tone(a, b, weight, tone, sigma, cv, np, auto_exposure)
            correction = [round(float(c), 3) for c in shift[valid].mean(axis=0)]
        if detail_mode:
            from .detail_fusion import transfer_detail
            # Avoid transplanting alpha or flattening translucent boundaries.
            valid = valid & opaque_base & (alpha == 255)
            b, detail = transfer_detail(a, b, raw, weight*valid, cv, np)
        # A one-pixel rim encodes the real surroundings of this component.
        padded = np.pad(valid, 1, mode="edge")
        if mx: padded[:,0] = False
        if my: padded[0,:] = False
        if mx+w != base.width: padded[:,-1] = False
        if my+h != base.height: padded[-1,:] = False
        error = np.mean(np.abs(a-b), axis=2)
        ramp = _inward(padded, feather, np.pad(error, 1, mode="edge"), cv, np)[1:-1,1:-1]
        if repair_cores is not None:
            core = core_map(repair_cores, bounds, valid, pending, np)
            b, support = restore_core(a, raw, b, core, weight*valid, cv, np)
            valid &= support
            detail.update(core_pixels=int(core.sum()), support_pixels=int(valid.sum()))
        soft = np.where(valid, np.maximum(1, np.rint(cap*ramp)), 0).astype(np.uint8)
        target = Image.fromarray(chosen.astype(np.uint8)*255)
        result.paste(Image.fromarray(soft), (mx, my), target)
        tile = Image.fromarray(np.rint(b).astype(np.uint8)).convert("RGBA")
        tile.putalpha(sample.getchannel("A"))
        out.paste(tile, (px, py), target)
        records.append(dict(rect=[mx,my,w,h], pixels=area, sample_offset=[dx,dy],
                            alignment=match, exposure=round(exposure, 3), mean_tone_shift=correction))
        if detail_mode:
            records[-1]["detail"] = detail
    if pending:
        raise WorkflowError("invalid_argument", "Repair core intersects protection or lies outside valid opaque coverage.")
    return out, result, {"method": "detail_v3" if detail_mode else "local_v2", "components": records, "auto_exposure": auto_exposure,
                         "translated": sum(v["sample_offset"] != [0,0] for v in records)}
