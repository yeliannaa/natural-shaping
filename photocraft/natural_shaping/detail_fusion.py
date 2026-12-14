"""Conservative texture transfer for aligned photographs of the same scene.

The editing mask grants permission, not a request to replace every pixel.
Retain the high-resolution master where the donor has lost detail. An
explicit literal replacement still uses the ordinary adaptive compositor.
"""

from .errors import WorkflowError


def validate_cores(cores, enabled):
    """Coordinates are master-native. Geometry and coverage are checked after mapping."""
    if cores is None:
        return
    if not enabled or not isinstance(cores, list) or not 1 <= len(cores) <= 128:
        raise WorkflowError("invalid_argument", "Provide 1 to 128 repair cores with detail mode.")
    for box in cores:
        if (not isinstance(box, list) or len(box) != 4
                or any(type(v) is not int for v in box)
                or min(box[:2]) < 0 or min(box[2:]) < 1 or max(box[2:]) > 256):
            raise WorkflowError("invalid_argument", "Invalid native repair core [x,y,width,height].")


def core_map(cores, bounds, valid, pending, np):
    x, y, right, bottom = bounds
    core = np.zeros(valid.shape, dtype=bool)
    for i in tuple(pending):
        u, v, w, h = cores[i]
        if u < x or v < y or u+w > right or v+h > bottom:
            continue
        target = (slice(v-y, v-y+h), slice(u-x, u-x+w))
        if valid[target].all():
            core[target] = True
            pending.remove(i)
    return core


def restore_core(master, raw, fused, core, weights, cv, np):
    """Restore the requested motif even when its structure disagrees with the master.

    Infer the lighting difference from an annulus only. Including the erroneous
    pixels biases the fit toward the defect we are trying to replace.
    """
    if not core.any():
        return master, core
    dist = cv.distanceTransform((~core).astype(np.uint8), cv.DIST_L2, 5)
    ring = weights * (dist >= 1.5) * (dist <= 10.)
    if (ring > 0).sum() < 12:
        raise WorkflowError("invalid_argument", "Leave room around the core for colour matching.")
    delta = master - raw
    field = _mean(delta, ring, 4., cv, np)
    residual = np.max(np.abs(delta-field), axis=2)
    robust = ring * np.minimum(1., 10. / np.maximum(residual, 1.))
    field = _mean(delta, robust, 4., cv, np)
    if (cv.GaussianBlur(robust, (0, 0), 4., borderType=cv.BORDER_CONSTANT)[core] < .001).any():
        raise WorkflowError("invalid_argument", "Core lacks nearby reference. Split it or use literal replacement.")
    corrected = np.clip(raw + np.clip(field, -96., 96.), 0., 255.)
    # Crossfade through the texture-preserving result and return to the
    # master within four pixels. Never reach past the outer approved mask.
    mix = _rise(dist, 0., 2.5, np)[..., None]
    patch = corrected + (fused-corrected)*mix
    falloff = 1.-_rise(dist, 1., 4., np)[..., None]
    return master + (patch-master)*falloff, (dist < 4.)


def _mean(image, weights, sigma, cv, np):
    def blur(a):
        return cv.GaussianBlur(a, (0, 0), sigma, borderType=cv.BORDER_CONSTANT)
    norm = np.maximum(blur(weights), 1e-6)
    if image.ndim == 3:
        weights, norm = weights[..., None], norm[..., None]
    return blur(image * weights) / norm


def _luma(a):
    return .299 * a[..., 0] + .587 * a[..., 1] + .114 * a[..., 2]


def _rise(a, lo, hi, np):
    t = np.clip((a - lo) / (hi - lo), 0., 1.)
    return t*t*(3. - 2.*t)


def transfer_detail(master, corrected, raw, weights, cv, np):
    """Fuse signed detail bands; preserve broad light and unmatched glossy ridges."""
    valid = weights > 0
    if not valid.any():
        return corrected, {"state": "no_opaque_support"}
    # Detect broad positive streaks before exposure compensation. A tiny bright
    # pin on dark fabric is useful detail, so require nearby support as well.
    bright = np.minimum.reduce(raw, axis=2)
    excess = np.minimum(_luma(raw)-_luma(master), bright-115.)
    reflection = _mean(_rise(excess, 30., 88., np), weights, 3., cv, np)
    reflection = _rise(reflection, .26, .62, np)
    # A large low-detail patch is particularly likely to blur fabric and hair.
    # Estimate support on several scales; a soft donor may still supply a
    # missing mid-scale motif. Do not inject its low-frequency light field.
    a, b = master, corrected
    out = master.copy()
    mixes = []
    for sigma, maximum in ((.95, 1.), (2.3, .94), (5., .76)):
        ma = _mean(master, weights, sigma, cv, np)
        mb = _mean(corrected, weights, sigma, cv, np)
        da, db = a-ma, b-mb
        la, lb = _luma(da), _luma(db)
        moments = np.stack((la*la, lb*lb, la*lb), axis=-1)
        stats = _mean(moments, weights, max(1.5, sigma), cv, np)
        sa, sb = np.sqrt(stats[..., 0]), np.sqrt(stats[..., 1])
        agreement = np.clip(stats[..., 2]/(sa*sb + .25), 0., 1.)
        # Strong existing ridges win when the two structures disagree.
        # Missing edges can be supplied by a locally stronger donor.
        fidelity = _rise((sb+.6)/(sa+.6), .52, 1.12, np)
        missing = _rise(sb-sa, 1.5, 7., np) * (1.-_rise(sa, 1., 7., np))
        confidence = np.maximum(fidelity * (.12 + .68*agreement), missing)
        mix = maximum * (1.-reflection) * confidence
        mixes.append(round(float(mix[valid].mean()), 4))
        out += (db-da)*mix[..., None]
        a, b = ma, mb
    # No transfer over transparent holes or transparent destination pixels.
    out[~valid] = master[~valid]
    return np.clip(out, 0, 255), dict(state="review", band_mix=mixes,
                                    glare_pixels=int(((reflection > .5) & valid).sum()))
