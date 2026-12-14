"""Optional checks for a stated intent on a general adaptive patch."""
from .adaptive_patch import _blur
from .errors import WorkflowError

GOALS = ("clean", "soften", "light", "detail")


def validate_goal(goal, kind):
    if goal is not None and (goal not in GOALS or kind is not None):
        raise WorkflowError("invalid_argument", "Choose a general patch and one review goal.")


def inspect_goal(area, goal, component, master, output, valid, available, reference,
                 origin, opacity, cv, np):
    """Report local evidence only. All geometry belongs to the master."""
    def warn(code, note):
        area["warnings"].append(dict(code=code, note=note))
    metrics = area["metrics"]
    metrics["review_goal"] = goal
    if valid.sum() < 12:
        metrics["goal_status"] = "small"
        return
    before, after = master.mean(axis=2), output.mean(axis=2)

    def high(z):
        return z - cv.GaussianBlur(z, (5, 5), 1.)

    def rms(z):
        return float(np.sqrt(np.mean(z[valid]**2)))

    def save(name, value):
        metrics[name] = round(float(value), 4)

    old, new = high(before), high(after)
    old_energy, new_energy = rms(old), rms(new)
    gain = new_energy / max(1., old_energy)
    phase = float((old[valid]*new[valid]).mean()) / max(1., old_energy*new_energy)
    save("fine_energy_ratio", gain)
    save("fine_correlation", phase)
    metrics["goal_status"] = "measured"

    if goal == "clean":
        # Estimate local background using only available pixels, never a second
        # selected strand. Do not extrapolate across a wide missing interior.
        distance = cv.distanceTransform((~available).astype(np.uint8), cv.DIST_L2, 5)
        band = valid & (distance <= 6.)
        if band.sum() < 12:
            metrics["goal_status"] = "no_surround"
            return
        baseline = _blur(master, available.astype(np.float32), 2., cv, np)
        def departure(z):
            d = np.max(np.abs(z-baseline), axis=2)[band]
            return float(np.sqrt(np.mean(d*d)))
        pre, post = departure(master), departure(output)
        save("residual_ratio", post/max(pre, 1.))
        save("residual_level", post)
        # A pinpoint correction in a broad cheek selection should not have to
        # flatten the surrounding skin gradient. Also check concentrated ink
        # remnants that can hide under a large reduction in the overall RMS.
        activity = np.max(np.abs(output - master), axis=2)[valid]
        fraction = float(np.mean(activity >= 8.*opacity))
        save("strong_area_fraction", fraction)
        stain = (pre >= 8. and post >= 8. and post > pre*(1.-.40*opacity) and
                 (old_energy >= 5. or fraction >= .05))
        def peak(gray):
            return float(np.percentile(np.abs(gray-cv.medianBlur(gray, 5))[valid], 98))
        old_peak, new_peak = peak(before), peak(after)
        save("residual_local_p98", new_peak)
        specks = (old_peak >= 20. and new_peak >= 14. and
                  new_peak > old_peak*(1.-.80*opacity))
        if stain or specks:
            warn("mark_remains", "选区与邻近底色仍有明显差别。检查残线、色斑和两端。")
        return

    if goal == "soften":
        # Keep smoothed print distinct from clearance and avoid pink halos.
        tint = float(np.percentile(np.ptp(output[valid]-master[valid], axis=1), 95))
        save("edge_tint_change", tint)
        if old_energy > 5. and gain > 1.-.1*opacity and phase > .93:
            warn("edge_still_hard", "边缘锐度几乎没降，检查尖尾和分叉。")
        if old_energy > 5. and gain < .7 and tint > 40.:
            warn("edge_bleed", "边缘变软并明显偏色，检查图案周围是否晕染。")
        return

    if reference is None or component.get("rect") != area["rect"]:
        metrics["goal_status"] = "no_reference"
        return
    x, y, w, h = area["rect"]
    dx, dy = component["sample_offset"]
    left, top = x+dx-origin[0], y+dy-origin[1]
    target = np.asarray(reference.crop((left-6, top-6, left+w+6, top+h+6)), np.float32)
    visible = cv.erode((target[..., 3] == 255).astype(np.uint8), np.ones((5,5), np.uint8)) > 0
    use = valid & visible
    if use.sum() < 12:
        metrics["goal_status"] = "no_reference"
        return
    source = target[..., :3].mean(axis=2)
    if goal == "detail":
        ref = high(source)[use]
        def error(z):
            return float(np.sqrt(np.mean((ref-z[use])**2)))
        pre, post = error(old), error(new)
        save("detail_error_ratio", post/max(1., pre))
        if pre > 5. and post > pre*(1.-.20*opacity):
            warn("detail_missing", "参考纹样与成片的细节差别仍大，检查末梢、闭环和采样位置。")
        # An original photograph may have less crisp detail than generated
        # lettering. Do not demand the synthetic sharpness of a broad patch.
        # Use a smaller inset on small boxes. A compact 12-pixel motif should
        # not be classified as a thin filament just because it is small.
        radius = min(4, max(1, min(w, h)//7))
        core = cv.erode(valid.astype(np.uint8), np.ones((2*radius+1,)*2,np.uint8)) > 0
        thin = core.sum() < .4*valid.sum()
        if thin and old_energy >= 8. and gain < .70 and phase < .85 and post > 3.:
            warn("detail_blur", "纹样边缘变软且位置有变，检查金线外沿与相邻材质。")
        return

    delta = source - before
    bright = use & (delta >= max(8., float(np.percentile(delta[use], 65))))
    if bright.sum() >= 8:
        target_gain = float(delta[bright].mean())
        lift = float((after-before)[bright].mean())
        save("highlight_need", target_gain)
        save("highlight_lift", lift)
        if target_gain > 12. and lift < min(18., .2 * target_gain)*opacity:
            warn("light_short", "参考受光处提亮仍弱，检查亮带的起止点。")
    if old_energy > 4. and phase < .85 and gain < .80:
        warn("weave_changed", "亮度调整后高频结构有变化，检查网孔和皮纹。")
