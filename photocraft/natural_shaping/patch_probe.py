"""Small native previews and conservative review cues for an unsaved composite."""
from base64 import b64encode
from .adaptive_patch import MIN_MATCH_PEAK, _vision
from .material_patch import _components, _registered_light
from .errors import WorkflowError


def _rim(valid, cv, np):
    # Count only edges adjacent to an unselected pixel along a shared side.
    # A diagonal corner alone does not put a pixel on this boundary.
    kernel = cv.getStructuringElement(cv.MORPH_CROSS, (3, 3))
    return valid & (cv.erode(valid.astype(np.uint8), kernel) == 0)


def _tail(before, after, valid, available, cv, np):
    # Detect a residual next to a change with similar RGB direction.
    # No expanding or editing a mask here. Endpoints can be intentional.
    delta = before - after
    energy = np.max(np.abs(delta), axis=2)
    active = valid & (energy >= 10)
    if not active.any():
        return None
    rim = _rim(valid, cv, np)
    if np.mean(energy[rim] > 10) < .10:
        # An unrelated strand or adjacent retained lettering may run right
        # up to the region. Require meaningful activity at its inner edge.
        return None
    peak = np.percentile(energy[active], 70)
    direction = np.median(delta[active & (energy >= peak)], axis=0)
    direction /= max(1., float(np.linalg.norm(direction)))
    radius = cv.distanceTransform((~active).astype(np.uint8), cv.DIST_L2, 5)
    band = (radius <= 4) & ~valid & available
    if not band.any():
        return None
    # Compare residuals to the local restored background, not the average
    # colour of the entire patch. Inspect narrow anomalies, not broad shading.
    gray = (after*direction).sum(axis=2).astype(np.float32)
    baseline = cv.medianBlur(gray, 5)
    score = gray - baseline
    # For a thin stroke the last covered pixels can still carry half the ink.
    evidence = (score >= max(7., min(22., float(peak)*.14))) & band
    if not evidence.any():
        return None
    if evidence.sum() == 1 and score[evidence].max() < 16:
        return None
    y, x = np.unravel_index(np.argmax(score * evidence), score.shape)
    return [int(x), int(y)]


def _material_checks(before, after, valid, kind, cv, np):
    """Measure a single component after compositing; never infer acceptance of the photo."""
    if kind not in ("gloss", "relight", "sheer", "chroma", "fine_light") or valid.sum() < 16:
        return {}, []
    metrics, flags = {}, []
    if kind == "chroma":
        # Remove the common brightness term via RGB range of the delta.
        shifts = np.ptp(after[valid] - before[valid], axis=1)
        peak = float(np.percentile(shifts, 95))
        metrics["chroma_shift_p95"] = round(peak, 2)
        if peak >= 40 and (shifts >= 40).sum() >= 4:
            flags.append(("chroma_spike", "局部颜色偏移集中，查看亮带末端与暗底是否出现色斑。"))
        # A coherent cool/warm reflection can turn muddy with a modest RGB
        # change. Only test a consistent highlight against its own prior hue.
        lum = before.mean(axis=2)
        bright = valid & (lum >= np.percentile(lum[valid], 70))
        if bright.sum() >= 16:
            def tint(image):
                px = image[bright]
                return px - px.mean(axis=1, keepdims=True)
            previous = tint(before)
            axis = np.median(previous, axis=0)
            norm = float(np.linalg.norm(axis))
            if norm > 12:
                axis /= norm
                prior, current = previous @ axis, tint(after) @ axis
                metrics["highlight_tint_retained"] = round(float(np.median(current)/norm), 3)
                if (np.percentile(prior, 15) > .65*norm and
                        np.median(current) < .3*norm and (current < 0).mean() > .1):
                    flags.append(("tint_reversal", "部分反光转为相反色，检查亮斑与周围皮革的冷暖衔接。"))
    else:
        a, b = before.mean(axis=2), after.mean(axis=2)
        if kind == "fine_light":
            fall = float(np.percentile(a[valid], 95) - np.percentile(b[valid], 95))
            dim = float((a[valid] - b[valid]).mean())
            metrics.update(peak_drop=round(fall, 2), mean_drop=round(dim, 2))
            if fall > 45 and dim > 15:
                flags.append(("highlight_drop", "亮点与整段同时变暗，查看金线转角或发束是否发乌。"))
            # Thin crossing hairs are meant to disappear. Only flag texture
            # flattening where there is a genuinely two-dimensional interior.
            core = cv.erode(valid.astype(np.uint8), np.ones((5,5),np.uint8)) > 0
            # A broad diagonal strand can also have a thick core. Reject
            # elongated masks irrespective of their angle to the canvas.
            moments = cv.moments(valid.astype(np.uint8), binaryImage=True)
            spread = moments["mu20"] + moments["mu02"]
            anisotropy = np.hypot(moments["mu20"] - moments["mu02"], 2*moments["mu11"])
            # Curved wisps can have a nearly round covariance too.
            _, _, width, height = cv.boundingRect(valid.astype(np.uint8))
            occupancy = valid.sum() / (width * height)
            if core.sum() >= 12 and occupancy > .4 and anisotropy < .8*spread:
                def energy(z):
                    return float(np.abs(z-cv.GaussianBlur(z,(5,5),1.))[core].mean())
                old, new = energy(a), energy(b)
                metrics["core_texture_ratio"] = round(new/max(old,.1), 3)
                if old > 5 and new < old*.55 and dim > 8:
                    flags.append(("flat_detail", "亮斑减弱的同时内部纹理变平，核对金结、珠面和刺绣。"))
        else:
            def residual(z):
                return (z - cv.GaussianBlur(z, (5, 5), 1.))[valid]
            old, new = residual(a), residual(b)
            # Total edge energy can stay high while individual pores disappear.
            energy = float(np.mean(np.abs(old)))
            if energy >= 4 and valid.sum() >= 48:
                denom = max(float(np.linalg.norm(old) * np.linalg.norm(new)), 1e-6)
                same = float(np.clip(np.sum(old * new) / denom, -1., 1.))
                metrics["texture_similarity"] = round(same, 4)
                if same < .90 and float(np.mean(np.abs(old-new))) > 3:
                    flags.append(("texture_shift", "细纹位置发生变化，检查亮带下的孔眼或皮纹是否接得上。"))
    return metrics, flags


def _area(before, after, rect, valid, available, kind, feather, effective, cv, np, opacity=1.):
    x, y, w, h = rect
    flags = []
    def mark(code, note):
        flags.append(dict(code=code, note=note))
    strength = np.max(np.abs(before-after), axis=2)[valid]
    if np.percentile(strength, 95) <= 3 and strength.max() <= 10:
        mark("weak", "变化很弱，检查目标是否仍在。")
    if effective[valid].max() < 95 * opacity and feather > 0:
        mark("attenuated", "最高覆盖不足设定强度的四成，复核羽化与蒙版。")
    point = None
    if kind == "strand":
        point = _tail(before, after, valid, available, cv, np)
        if point:
            point = [point[0]+x-6, point[1]+y-6]
            mark("possible_tip", "边界外仍有相近细线。核对端点和保护区，避免切断原线。")
    if kind in ("strand", "gloss", "pattern", "two_tone", "relight", "sheer"):
        def texture(a):
            luma = a.mean(axis=2).astype(np.float32)
            return float(np.mean(np.abs(luma - cv.GaussianBlur(luma, (5, 5), 1.))[valid]))
        old, new = texture(before), texture(after)
        if old > 2. and new < old*.64 and kind != "strand":
            mark("texture_loss", "细节衰减明显，检查皮纹、毛边与纹样的清晰度。")
    if kind=="strand" and max(w,h)>32:
        # Large changes straddling a sharp colour boundary are particularly
        # susceptible to an inpainted bridge. Prefer attenuation for crossings.
        ring = (cv.dilate(valid.astype(np.uint8), np.ones((5,5), np.uint8)) != 0) & ~valid & available
        if ring.any():
            q = np.percentile(before[ring], [10,90], axis=0)
            if np.max(q[1]-q[0])>55:
                mark("crossing", "细线跨过不同底色。需保留交叉关系时可改用淡化交叉亮丝。")
    if kind in ("pattern","two_tone"):
        rim = _rim(valid, cv, np)
        if rim.any() and np.mean(np.max(np.abs(before-after),axis=2)[rim]>20)>.25:
            mark("ink_edge", "边缘变化偏强。核对轮廓，完好的金边可留在选区外。")
    metrics, cues = _material_checks(before, after, valid, kind, cv, np)
    for code, note in cues:
        mark(code, note)
    if kind=="gloss" and any(a["code"] in ("texture_loss","texture_shift") for a in flags):
        suggested = "relight"
    elif kind=="strand" and any(a["code"]=="crossing" for a in flags):
        suggested = "fine_light"
    else:
        suggested = None
    return dict(rect=list(rect), warnings=flags, inspect_xy=point, suggested_kind=suggested, metrics=metrics,
                changed=int(np.count_nonzero(strength)), pixels=int(valid.sum()))


def _reference_cues(area, component, a, b, valid, kind, reference, origin, opacity, cv, np,
                    lettering_rect=None):
    if reference is None or component.get("rect") != area["rect"]:
        return
    x, y, w, h = area["rect"]
    dx, dy = component.get("sample_offset", (0, 0))
    u, v = x + dx - origin[0], y + dy - origin[1]
    donor = np.asarray(reference.crop((u, v, u+w, v+h)).convert("RGB"), np.float32)
    metrics = area["metrics"]
    if kind == "lettering":
        # Ignore the outer antialiasing band. No OCR or inferred glyph shape.
        if lettering_rect is None:
            core = cv.erode(valid.astype(np.uint8), np.ones((3, 3), np.uint8),
                            borderType=cv.BORDER_CONSTANT, borderValue=0) > 0
        else:
            left, top, width, height = lettering_rect
            if not (x <= left and y <= top and left+width <= x+w and top+height <= y+h):
                return
            core = np.zeros_like(valid, dtype=bool)
            core[top-y:top-y+height, left-x:left-x+width] = True
            if not valid[core].all():
                return
            metrics["lettering_rect"] = list(lettering_rect)
        expected = a + opacity*(donor-a)
        errors = int((np.max(np.abs(b-expected), axis=2)[core] > .51).sum())
        metrics.update(ink_core=int(core.sum()), ink_changed=errors)
        if errors:
            area["warnings"].append(dict(code="ink_fade", note="内部笔画未达到指定覆盖率。检查细笔、羽化和蒙版强度。"))
        return
    if kind not in ("relight", "sheer"):
        return
    match = component if "registered_lift" in component else (
        _registered_light(a, donor, valid, cv, np) or {})
    if not match.get("registered_lift"):
        return
    def error(z):
        return float(np.abs((donor-z).mean(axis=2)[valid]).mean())
    before = error(a)
    if before < 3.:
        return
    ratio = 1. - error(b)/before
    metrics.update(reference_mae=round(before, 3), light_recovery=round(ratio, 4))
    if ratio < .25*opacity:
        area["warnings"].append(dict(code="low_recovery", note="两侧织纹吻合，恢复的亮度仍偏少。检查纱褶暗块与反光。"))


def inspect(base, output, selected, effective, kind, feather, components=(), opacity=1.,
            reference=None, origin=(0, 0), lettering_rect=None, review_goal=None, repair_cores=None):
    cv, np = _vision()
    # Both modes share the same post-composite safety checks.
    if kind == "fabric_light":
        kind = "sheer"
    areas = []
    pending = set(range(len(repair_cores or ())))
    for rect, part, _ in _components(selected, cv, np):
        x, y, w, h = rect
        if len(areas) >= 32 or w*h > 600_000:
            areas.append(dict(rect=list(rect), warnings=[dict(code="unmeasured",note="选区过大或过多，余下部分请分块复查。")]))
            break
        box = x-6,y-6,x+w+6,y+h+6
        orig = np.asarray(base.crop(box))
        a = orig[..., :3].astype(np.float32)
        b = np.asarray(output.crop(box).convert("RGB"), np.float32)
        mask = np.asarray(selected.crop(box))
        available = (orig[...,3]==255) & (mask==0)
        valid = np.pad(part, 6)
        area = _area(a, b, rect, valid, available, kind, feather,
                     np.asarray(effective.crop(box)), cv, np, opacity)
        if review_goal is not None:
            from .patch_goals import inspect_goal
            component = components[len(areas)] if len(areas) < len(components) else {}
            focus = valid
            if repair_cores and review_goal == "detail":
                # The permitted region includes the colour-matching annulus.
                # It is not the motif the user requested to restore.
                from .detail_fusion import core_map
                core = core_map(repair_cores, (x,y,x+w,y+h), part, pending, np)
                focus = np.pad(core, 6)
                area["metrics"]["goal_pixels"] = int(core.sum())
            if focus.any():
                inspect_goal(area, review_goal, component, a, b, focus, available, reference,
                             origin, opacity, cv, np)
            else:
                area["metrics"]["goal_status"] = "outside_cores"
            if area["metrics"].get("goal_status") not in ("measured", "outside_cores"):
                area["warnings"].append(dict(code="unmeasured",
                    note="当前选区或参考范围不足以核对所选目标，请查看原尺寸局部。"))
        if len(areas) < len(components):
            _reference_cues(area, components[len(areas)], a[6:-6,6:-6], b[6:-6,6:-6],
                            part, kind, reference, origin, opacity, cv, np, lettering_rect)
        if kind in ("relight", "sheer") and len(areas) < len(components):
            component = components[len(areas)]
            if component.get("rect") == area["rect"] and "reference_lift_p90" in component:
                requested = component["reference_lift_p90"]
                lift = float(np.percentile((b-a).mean(axis=2)[valid], 90))
                area["metrics"].update(reference_lift_p90=requested, actual_lift_p90=round(lift,3))
                if requested > 36 and lift < min(12., requested*.22)*opacity:
                    area["warnings"].append(dict(code="missing_light",
                        note="参考图有明显受光，输出提亮有限。检查亮带位置与长度，薄纱可试保纹提亮。"))
        if kind == "relight" and len(areas) < len(components):
            component = components[len(areas)]
            match = component.get("alignment", {})
            if (component.get("rect") == area["rect"] and
                    match.get("reason") == "unchanged_or_uncertain" and
                    match.get("peak", 1.) < MIN_MATCH_PEAK):
                area["metrics"]["alignment_peak"] = match["peak"]
                area["warnings"].append(dict(code="uncertain_reflection",
                    note="反光素材匹配较弱。先对照原照核实亮带的位置、长度和暗部过渡。"))
        areas.append(area)
    if lettering_rect is not None and not any("lettering_rect" in a.get("metrics", {}) for a in areas):
        raise WorkflowError("invalid_rectangle", "Keep the exact lettering core inside one measured selection.")
    rect = next((r["rect"] for r in areas if r["warnings"]), areas[0]["rect"])
    x,y,u,v = rect
    left,top,right,bottom = selected.getbbox()
    if max(right-left, bottom-top)<=184:
        x,y,u,v=left,top,right-left,bottom-top
    cw,ch = min(base.width,max(80,min(224,u+40))),min(base.height,max(80,min(224,v+40)))
    x = max(0,min(base.width-cw, x+(u-cw)//2))
    y = max(0,min(base.height-ch, y+(v-ch)//2))
    def inline(im):
        return b64encode(im.crop((x,y,x+cw,y+ch)).convert("RGBA").tobytes()).decode("ascii")
    whole = left >= x and top >= y and right <= x+cw and bottom <= y+ch
    codes = sorted({flag["code"] for area in areas for flag in area["warnings"]})
    status = ("incomplete" if not whole or "unmeasured" in codes else
              "inspect" if codes else "no_flag")
    return dict(areas=areas, crop=[x,y,cw,ch], before=inline(base), after=inline(output),
                all_in_crop=whole, screening=dict(status=status, codes=codes),
                review_required=True, staged=False)
