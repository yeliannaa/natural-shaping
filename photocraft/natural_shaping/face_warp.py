"""Local, explicit face warp preview. No model, Photoshop or reference output at runtime."""
import math
from pathlib import Path

from .errors import WorkflowError
from .highp import _folder, _opaque, _read_json, _write
from .face_controls import EYES, FEATURES, SIDES, inspect_eyes, parse_controls, resolve
from .face_motion import RIM_TOP as UPPER_RIM, RIM_BOTTOM as LOWER_RIM, guard_opening, prepare_motion
from .pixel_review import checked_file, checked_image, checked_mask, difference_report
from .edge_return import save_new_png

GUIDES = (33, 133, 362, 263, 159, 145, 386, 374, 61, 291, 13, 17, 172, 397, 152, 468, 473,
          0, 14, 80, 82, 312, 310, 88, 87, 317, 318)


def _require(ok, reason):
    if not ok:
        raise WorkflowError("invalid_face_guides", reason)


def _frame(np, points, size):
    _require(isinstance(points, list) and len(points) == 478, "需要一张已复核的 478 点人脸。")
    for k in GUIDES:
        p = points[k]
        _require(isinstance(p, list) and len(p) == 2 and all(
            type(v) in (float, int) and 0 <= v < size[j] for j, v in enumerate(p)), "五官或下颌标记超出画布。")
    p = {k: np.asarray(points[k], dtype=np.float64) for k in GUIDES}
    # Canthi are more stable than the pupil vector for off-axis gaze.
    left, right = (p[33]+p[133])*.5, (p[362]+p[263])*.5
    scale = float(np.linalg.norm(right-left))
    _require(18 <= scale <= 1500, "眼距过小或过大，请改用更合适的原生尺寸。")
    e = (right-left)/scale
    axes = np.array([e, [-e[1], e[0]]])
    center = (right+left)*.5
    q = {i: ((v-center)@axes.T)/scale for i, v in p.items()}
    _require(.22 < q[133][0]-q[33][0] < .85 and .22 < q[263][0]-q[362][0] < .85
             and .35 < q[291][0]-q[61][0] < 1.3 and .45 < q[13][1] < 1.65
             and q[61][0] < q[13][0] < q[291][0] and q[13][1] < q[17][1] < q[152][1]
             and 1 < q[152][1] < 2.6 and q[397][0]-q[172][0] > 1
             and .3 < q[152][0]*.36-q[172][0] < 1.8 and .3 < q[397][0]-q[152][0]*.36 < 1.8
             and all(.25 < q[k][1] < q[152][1] for k in (172,397))
             and all(abs(q[k][1]-q[13][1]) < .26 for k in (61,291)),
             "标记几何异常或偏转过大，请检查双眼、唇缝和下颌定位。")
    for a, b, iris, upper, lower in ((33, 133, 468, 159, 145), (362, 263, 473, 386, 374)):
        _require(q[a][0] < q[iris][0] < q[b][0] and q[upper][1] < q[lower][1]
                 and abs(q[iris][1]) < .26 and q[lower][1]-q[upper][1] < .45,
                 "虹膜或眼睑定位异常，请人工核对。")
    return center, scale, axes, q


def _response(value):
    # A smaller reverse gain avoids a pinched eye or an exaggerated frown.
    return value if value > 0 else value*.5


def _lip_zone(np, x, y, p, protection, perspective=0.):
    """Smooth capsule between commissures. End before the nearest jaw anchor."""
    left, right = p[61], p[291]
    line = right-left
    width = float(np.linalg.norm(line))
    span_l = min(.42*width, .90*np.linalg.norm(p[172]-left))
    span_r = min(.42*width, .90*np.linalg.norm(p[397]-right))
    span = min(span_l, span_r)
    if span < .20*width:
        _require(not protection, "嘴角与下颌点过近，请核对标记或关闭唇周保护。")
        return 0.
    t = np.clip(((x-left[0])*line[0]+(y-left[1])*line[1])/(width**2), 0., 1.)
    if perspective:
        # A short far cheek must not constrain the transition width on
        # the other side. Zero tangents meet the two round end caps.
        local = span_l+(span_r-span_l)*t*t*(3.-2.*t)
        span = span+perspective*(local-span)
    distance = np.hypot(x-left[0]-t*line[0], y-left[1]-t*line[1])
    s = np.clip((span-distance)/(span-.105*width), 0., 1.)
    return s*s*(3-2*s)


def _contour(np, x, y, p, h, pose=0., perspective=0.):
    """Smooth lift around the mouth, continuous across the chin midline."""
    tx, ty = p[152]
    d = x-tx
    # The two spans meet on a flat central plateau.
    left = max(.30, tx-p[172][0])
    right = max(.30, p[397][0]-tx)
    t = np.where(d < 0, d/left, d/right)
    # Measure distance from the mouth. On the sides the jaw rises toward
    # the ears, so the lift should start higher there than below the lip.
    mouth_x = .5*(p[61][0]+p[291][0])
    half = .5*(p[291][0]-p[61][0])
    across = np.maximum(np.abs(x-mouth_x)-max(.83*half, abs(p[13][0]-mouth_x)), 0.)
    below = np.maximum(y-p[13][1], 0.)
    # The short projected span reaches its contour sooner than the near
    # side. Use a continuous ramp so no crease appears at the centre.
    short_side = np.clip((x-mouth_x)*pose/max(.20*h, half), 0., .40)
    across *= 1.+.55*perspective*short_side
    rise = np.clip(np.hypot(across, below)/max(.46*h, ty-p[13][1]), 0., 1.)
    top = np.clip((y-p[13][1]+.70*h)/(.72*h), 0., 1.)
    edge = np.clip((np.abs(t)-.58)/1.02, 0., 1.)
    lower = np.clip((y-ty+.33*across**2/h)/(.86*h), 0., 1.)
    band = top*top*(3.-2.*top)*(1.-lower*lower*(3.-2.*lower))
    return band*rise*rise*(3.-2.*rise)*(1.-edge*edge*(3.-2.*edge))


def _lip_edges(np, x, y, p, controls):
    """Displace outer lip edges without translating the exposed mouth interior."""
    width = p[291][0]-p[61][0]
    upper = p[13][1]-p[0][1]
    lower = p[17][1]-p[14][1]
    _require(.025*width < upper < .40*width and .025*width < lower < .45*width
             and -.025*width < p[14][1]-p[13][1] < .60*width
             and all(p[61][0] < p[k][0] < p[291][0] for k in (0, 14, 17)),
             "请核对上下唇内外缘的 0、13、14、17 号标记。")
    # Follow the actual inner rims. Both controls are zero inside the
    # opening, including when the tooth line is tilted or asymmetric.
    def rim(ids):
        xx, yy = np.asarray([p[i] for i in ids]).T
        _require(np.all(np.diff(xx) > .015*width)
                 and np.max(np.abs(yy-p[13][1])) < .65*width,
                 "唇内缘标记交叉或偏离嘴部，请复核后再调整唇缘。")
        return np.interp(x, xx, yy)

    top, bottom = rim(UPPER_RIM), rim(LOWER_RIM)
    cx = .5*(p[13][0]+p[14][0])
    left = x < cx
    reach = np.where(left, cx-p[61][0], p[291][0]-cx)
    t = np.clip(np.abs(x-cx)/reach, 0., 1.)
    envelope = (1.-t*t)**2
    displacement = 0.
    for name, side, depth, gain in (("upper_lip",-1,upper,.18),("lower_lip",1,lower,.22)):
        if not controls.get(name):
            continue
        # Zero slope at both the inner rim and vermilion border. Taper
        # back into adjacent skin well before the chin or nose.
        edge = np.minimum(top, bottom) if side < 0 else np.maximum(top, bottom)
        offset = side*(y-edge)
        u = np.clip(offset/depth, 0., 1.)
        v = np.clip((offset-depth)/(.32*width), 0., 1.)
        band = u*u*(3.-2.*u)*(1.-v*v*(3.-2.*v))
        displacement -= controls[name]*gain*depth*envelope*band
    return displacement


def _field(np, x, y, p, controls):
    """Forward displacements in a head-aligned frame, distances in inter-eye units."""
    dx, dy = np.zeros_like(x), np.zeros_like(y)

    def falloff(rx, ry):
        # Compact C2 ellipse, with a smooth taper back to zero.
        return np.maximum(1-(rx*rx+ry*ry)/6, 0)**3

    pose = controls.get("pose", 0.)
    perspective = controls.get("perspective", 0.)
    turn = controls.get("turn", 0.)
    # When one projected half is shorter than a third of the mouth,
    # avoid adding full jaw compression and corner lift on the same arc.
    skew = (2*p[13][0]-p[61][0]-p[291][0])/(p[291][0]-p[61][0])
    short = min(1., max(0., (abs(skew)-1./3.)*5.))
    foreshortened = turn*short**2*(3.-2.*short) if pose*skew > 0. else 0.
    crowding = foreshortened*max(0., -controls["jaw_width"])
    pitch = controls.get("pitch", 0.)
    smile_base = controls.get("smile_base", 0.)
    opening = controls.get("opening", 0.)
    low_detail = controls.get("low_detail", 0.)
    link = max(0., controls["smile"])*controls.get("expression_link", 0.)
    for side, name, (a, b, top, bottom, iris) in zip((-1, 1), SIDES, EYES):
        if controls.get(name+"_hidden"):
            continue
        width = p[b][0]-p[a][0]
        foreshortening = 1-side*pose*.5
        gain = _response(controls.get(name+"_eye_size", controls.get("eye_size", 0.)))
        if gain:
            cx = .20*p[iris][0]+.40*(p[a][0]+p[b][0]) + side*.07*width
            cy = (p[top][1]+p[bottom][1])*.5 + .09*width
            u, v = x-cx, y-cy
            weight = falloff(u/(.45*width), v/(.38*width))
            gain *= 1-.34*low_detail
            dx += gain*.188*foreshortening*u*weight
            dy += gain*.162*foreshortening*v*weight
        if link:
            # Start below the iris. The cheek has wider support than the lower lid.
            # Distribute a strong smile below the iris. A very narrow eyelid
            # ramp otherwise consumes the gradient budget of the whole jaw.
            effort = controls.get("smile_blend", 0.)*controls["expression_link"]
            transition = max((.12+.245*effort)*width, p[bottom][1]-p[iris][1])
            rise = np.clip((y-p[iris][1]) / transition, 0., 1.)
            gate = rise*rise*(3-2*rise)
            lid = falloff((x-p[bottom][0])/(.39*width), (y-p[bottom][1])/(.20*width))
            cheek = falloff((x-p[bottom][0]-side*.085)/.225, (y-p[bottom][1]-.24)/.20)
            tension = controls.get(name+"_tension", 0.)
            dy -= link*foreshortening*gate*(.019*(1.-.8*tension)*lid+
                    .035*(1.-.35*smile_base)*cheek)*(1-.20*effort)

    protection = controls.get("lip_protection", 0.)
    lip_zone = _lip_zone(np, x, y, p, protection, perspective) if controls["jaw_width"] else 0.
    if controls["smile"]:
        width = p[291][0]-p[61][0]
        strong = controls.get("smile_blend", 0.)
        # A projected short half otherwise uses an abrupt taper that
        # consumes the gradient budget of the entire face.
        centre = p[13][0]+.43*turn*(.5*(p[61][0]+p[291][0])-p[13][0])
        contraction = max(0., -controls["jaw_width"])*max(0., controls["smile"])
        interaction = contraction*(1.-protection)*lip_zone if contraction else 0.
        for side, k in ((-1, 61), (1, 291)):
            u, v = x-p[k][0], y-p[k][1]
            # Lift and widen through the cheek. Ease the force out before
            # the middle of the closure line, including on a tilted face.
            reach = side*(p[k][0]-centre)
            # Broaden the shoulder of the longer half. Do not let the short
            # half produce the same tight turn next to the centre.
            ratio = float(np.clip(2*reach/width-1., -.22, .22))
            sigma = .215+strong*(.16*ratio+.045*low_detail)-.016*interaction*(1.-low_detail)
            spread = falloff((u-side*.026*width)/(sigma*width), (v+.025*width)/(.227*width))
            gate = np.clip(side*(x-centre)/(.248*width), 0, 1)
            gain = _response(controls["smile"])
            # Below the last fifth of travel this remains linear. Reduce
            # the slope smoothly at the top to avoid creasing the seam.
            if gain > .78:
                gain = .78+.13*math.tanh((gain-.78)/.13)
            # Foreshortened half of the mouth gets a smaller vertical lift.
            balance = float(np.clip(1+.4*(2*reach/width-1), .92, 1.08))
            # Use a cubic transition at the seam so the slope eases to zero.
            smooth = np.clip(side*(x-centre)/(.21*width), 0., 1.)
            taper = (1.-strong)*gate*(2-gate)+strong*smooth*smooth*(3-2*smooth)
            amount = gain*width*spread*taper
            if gain > 0:
                amount *= 1.-.25*smile_base**3
                balance *= 1.-.32*side*pose*turn
                balance *= 1.-crowding*(.28 if side*pose > 0. else .08)
                if "smile_base" in controls:
                    # The smile pulls the lower cheek along a broad diagonal.
                    # Leave eyelids to the explicit expression-link control.
                    cheek = falloff((u-side*.28*width)/(.24*width),
                                    (v+.46*width*(1.-.30*pitch))/(.245*width))
                    pull = gain*width*cheek*(1.-.75*smile_base)*(1.-side*pose)
                    dx += side*.003*pull
                    dy -= .010*pull
            balance *= 1.-.45*side*pose*perspective*interaction
            dx += side*.033*amount*(1-side*pose*.28)
            dy -= .086*amount*balance*(1-.30*low_detail+strong*(.045+.28*low_detail))
        if gain > 0 and foreshortened:
            # As the corners spread on a turned face, the projected lip
            # centre travels a short distance towards the longer half.
            # Ease off over the corners and on a widely opened mouth.
            mid = .5*(p[61][0]+p[291][0])
            height = .5*(p[13][1]+p[14][1])
            sweep = falloff((x-mid)/(.32*width), (y-height)/(.24*width))
            dx -= .087*gain*width*pose*foreshortened*(1.-2.5*opening)*sweep
        if contraction and low_detail:
            # Carry a small share through the centre instead of letting a
            # subpixel corner lift leave a hard V in a low-resolution smile.
            bridge = falloff((x-p[13][0])/(.34*width), (y-p[13][1])/(.26*width))
            dy -= .017*interaction*low_detail*width*bridge

    if controls["jaw_width"] or controls["chin_lift"]:
        # Following both sides independently accommodates a modest three-quarter view.
        tip_x, tip_y = p[152]
        mid_x = tip_x*.36
        h = tip_y/1.6
        lift = _response(controls["chin_lift"])
        jaw = controls["jaw_width"]
        depth = controls.get("chin_depth", .069*h)
        # Distribute the additional lift over the arc, not just the chin tip.
        extra = min(1., max(0., (depth/h-.069)/.05))
        contour_mix = extra + (1.-extra)*controls.get("chin_lift_blend", 0.)*.30
        jaw_mix = controls.get("jaw_width_blend", 0.)
        for side, k in ((-1, 172), (1, 397)):
            span = (p[k][0]-mid_x)*side
            z = (y-p[k][1])/h
            along = side*(x-mid_x)
            # Move the lower contour and adjacent cheek together. The two
            # halves decay independently before crossing the central axis.
            center = span*(.84-.49*np.clip(z, -.45, .65))
            center += jaw_mix*span*.08*np.clip(z, 0., .65)**2
            weight = falloff((along-center)/(.49*span), z/.47)
            gate = np.clip(along/(.64*span), 0, 1)
            weight *= gate*(2-gate)
            # Long native spans already account for the near contour. On the
            # compressed side, reduce spill into the shorter half of the mouth.
            near = max(0., -side*pose)*perspective
            contour = (1+side*pose*.60+near*1.65)*(1+.36*low_detail)
            near_lip = 1.-side*pose*1.32
            jaw_move = jaw*span*weight*(contour+(near_lip-contour)*lip_zone)
            jaw_move *= (1.-lip_zone)*(1.-protection*lip_zone)
            jaw_move *= 1.+jaw_mix*(.30*low_detail-.28*side*pose)
            if side*pose < 0.:
                jaw_move *= 1.-.32*crowding
            dx += side*.056*jaw_move
            dy += (.006+.05*near)*jaw_move
            rim = np.clip((along-.30*span)/(.52*span), 0, 1)
            lip = p[61 if side < 0 else 291]
            isolate = 1-.76*falloff((x-lip[0])/.17, (y-lip[1])/.16)
            dy -= (1-contour_mix)*lift*.61*depth*weight*rim*rim*(3-2*rim)*isolate*(1+side*pose*.60)
        if jaw:
            centre = .5*(p[61][0]+p[291][0])
            # Project both sides about a single centre. The lower face
            # can contract without pulling each corner vertically.
            centre += (.40 if jaw > 0 else .80)*perspective*(p[13][0]-centre)
            force = jaw*lip_zone*(1.-protection)
            compression = .076+.024*low_detail*max(0., controls["smile"])*abs(jaw)
            dx += (.072 if jaw > 0 else compression)*force*(x-centre)
            if jaw < 0:
                dy += (.0015+.14*opening+.011*low_detail)*(p[291][0]-p[61][0])*force
        # Change chin length principally below the lower lip.
        u = (x-tip_x)/.50
        v = (y-tip_y+.062*h)/(.28*h)
        rise = np.clip((y-p[17][1]+.12*h)/(.39*h), 0, 1)
        dy -= (1-contour_mix)*lift*.97*depth*falloff(u, v)*rise*rise*(3-2*rise)
        if contour_mix:
            dy -= contour_mix*lift*depth*_contour(np, x, y, p, h, pose, perspective)
    if controls.get("teeth_protection", 0.) and (controls["smile"] or controls["jaw_width"] or controls["chin_lift"]):
        guard_opening(np, x, y, p, controls["teeth_protection"], dx, dy)
    if controls.get("upper_lip") or controls.get("lower_lip"):
        dy += _lip_edges(np, x, y, p, controls)
    return dx, dy

def render_face(base, points, parameters, mask=None, *, face_model=None):
    """Compose one inverse map and sample the original colour once."""
    try:
        import cv2
        import numpy as np
        from PIL import Image
    except ImportError as exc:
        raise WorkflowError("missing_dependency", "需要 NumPy 与 OpenCV。") from exc
    _opaque(base)
    if mask is not None and (mask.size != base.size or mask.mode != "L"):
        raise WorkflowError("invalid_mask", "蒙版须与输入同尺寸且为灰度。")
    requested = parse_controls(parameters)
    origin, scale, axes, p = _frame(np, points, base.size)
    eyes = inspect_eyes(np, base, mask, points, requested)
    controls, policy = resolve(np, requested, eyes, scale, p)
    prepare_motion(np, face_model, axes, p, controls, requested, scale, policy)
    # Include a zero border so sampling and protection are local even on large files.
    features = np.array([points[k] for k in GUIDES])
    margin = math.ceil(1.55*scale)+5
    x0, y0 = np.maximum(0, np.floor(features.min(axis=0)).astype(int)-margin).tolist()
    x1, y1 = np.minimum(base.size, np.ceil(features.max(axis=0)).astype(int)+margin+1).tolist()
    rect = [x0, y0, x1, y1]
    w, h = x1-x0, y1-y0
    _require(w*h <= 5_000_000, "人脸工作区过大，请提供更紧的局部输入。")
    gy, gx = np.indices((h, w), dtype=np.float32)
    u = (gx+float(x0-origin[0]))/scale
    v = (gy+float(y0-origin[1]))/scale
    a, b = axes[0].tolist()
    x, y = u*a+v*b, v*a-u*b
    du, dv = _field(np, x, y, p, controls)
    dx = ((du*a-dv*b)*scale).astype(np.float32)
    dy = ((dv*a+du*b)*scale).astype(np.float32)
    del u, v, du, dv
    peak = float(np.hypot(dx, dy).max())
    if mask is not None:
        matte = np.array(mask.crop(rect))
    else:
        matte = np.full((h, w), 255, np.uint8)
    for side, (l, r, top, bottom, iris) in zip(SIDES, EYES):
        if eyes[side]["hidden"]:
            # Freeze the eye region against every control, including cheek and jaw motion.
            radius = max(.36, (p[r][0]-p[l][0])*.92)
            matte[((x-p[iris][0])/radius)**2 + ((y-p[iris][1])/.30)**2 <= 1] = 0
    del x, y
    distance = cv2.distanceTransform(np.pad((matte > 0).astype(np.uint8), 1),
                                     cv2.DIST_L2, cv2.DIST_MASK_PRECISE)[1:-1,1:-1]
    ramp = np.clip((distance-peak-3.1)/max(4, .14*scale), 0, 1)
    ramp = ramp*ramp*(3-2*ramp)*(matte.astype(np.float32)/255)
    dx *= ramp
    dy *= ramp
    if peak and not np.any((dx != 0) | (dy != 0)):
        raise WorkflowError("empty_mask", "保护区覆盖了全部拟改动位置。")
    # Each partial derivative of the bilinear field interpolates two
    # neighbouring finite differences. Their maxima bound the cell norm.
    def square_bound(axis):
        sq = np.diff(dx, axis=axis)**2 + np.diff(dy, axis=axis)**2
        return np.maximum(sq[1:], sq[:-1]) if axis else np.maximum(sq[:, 1:], sq[:, :-1])
    bound = float(np.sqrt(np.max(square_bound(0)+square_bound(1))))
    # Apply one common scale to preserve the relative directions of the joint field.
    factor = 1.
    if math.isfinite(bound) and bound > .35:
        factor = .345/bound
        dx *= factor
        dy *= factor
        bound = float(np.sqrt(np.max(square_bound(0)+square_bound(1))))
    policy["field_scale"] = round(factor, 6)
    if not math.isfinite(bound) or bound > .35:
        raise WorkflowError("unsafe_geometry", "局部变形过强或蒙版变化过陡，请降低力度并检查边界。")
    mx, my = gx.copy(), gy.copy()
    for _ in range(9):
        nx = gx-cv2.remap(dx, mx, my, cv2.INTER_LINEAR)
        ny = gy-cv2.remap(dy, mx, my, cv2.INTER_LINEAR)
        step = float(np.hypot(nx-mx, ny-my).max())
        mx, my = nx, ny
        if step < .01:
            break
    if step > .035:
        raise WorkflowError("unsafe_geometry", "逆向采样不稳定，请降低力度。")
    changed = (np.abs(mx-gx) >= 1/64) | (np.abs(my-gy) >= 1/64)
    # Keep an extra buffer beyond the bilinear donor footprint.
    if np.any(changed & (distance <= np.hypot(mx-gx, my-gy)+3)):
        raise WorkflowError("protection_failed", "采样接近冻结区域，请扩大可调整区。")
    source = np.asarray(base.crop(rect))
    result = cv2.remap(source, mx, my, cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)
    result[~changed] = source[~changed]
    output = base.copy()
    output.paste(Image.fromarray(result), (x0, y0))
    return output, dict(parameters=requested, policy=policy, rect=rect, eye_spacing_px=round(scale, 3),
                        roll_deg=round(math.degrees(math.atan2(b, a)), 3),
                        peak_px=round(float(np.hypot(dx,dy).max()), 4), gradient_bound=round(bound, 6),
                        inverse_last_step_px=round(step, 6), color_sampling_passes=1,
                        low_resolution_warning=scale < 38 or policy["lip_width_px"] < 26,
                        automatic_adoption=False)


def face_liquify_preview(source, guides, parameters, job, mask=None):
    dest = _folder(job, new=True)
    path, guide_sha = checked_file(guides)
    row = _read_json(path)
    _require(isinstance(row.get("source_sha256"), str), "人脸标记缺少母图校验。")
    base, sha = checked_image(source, row["source_sha256"])
    _require(row.get("size") == list(base.size), "当前画布与人脸标记不一致。")
    matte, mask_sha = checked_mask(mask, base.size) if mask is not None else (None, None)
    result, report = render_face(base, row.get("points"), parameters, matte,
                                 face_model=row.get("face_model"))
    checked_file(path, guide_sha)
    checked_file(source, sha)
    if mask is not None:
        checked_file(mask, mask_sha)
    dest.mkdir()
    output = dest/"preview.png"
    save_new_png(result, output)
    image, digest = checked_image(output)
    diff = difference_report(base, image, matte)
    if diff["alpha_changed"] or not diff["icc_exact"] or not diff.get("outside_exact", True):
        raise WorkflowError("protection_failed", "预览未通过保护校验。")
    report.update(algorithm="face_warp_v6", source_sha256=sha, guides_sha256=guide_sha,
                  mask_sha256=mask_sha, preview=str(output), sha256=digest, difference=diff)
    _write(dest/"face-preview.json", report)
    return report
