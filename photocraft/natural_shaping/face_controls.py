"""Resolve user-facing sliders in the native face frame. No detector at render time."""
import math

from .errors import WorkflowError
from .images import number

FEATURES = ("eye_size", "smile", "jaw_width", "chin_lift", "upper_lip", "lower_lip")
SIDES = ("left", "right")
EYES = ((33, 133, 159, 145, 468), (362, 263, 386, 374, 473))
VISIBILITY = ("auto", "visible", "hidden")
MIXES = ("lip_protection", "expression_link", "pose_balance", "teeth_protection")


def parse_controls(parameters):
    names = set(FEATURES + MIXES)
    for side in SIDES:
        names.update((side + "_eye_size", side + "_eye_visibility"))
    if not isinstance(parameters, dict) or not set(parameters) <= names:
        raise WorkflowError("invalid_argument", "人脸参数名无效。")
    controls = {k: number(parameters.get(k, 0), k, -1, 1) for k in FEATURES}
    for k in MIXES:
        if k in parameters:
            controls[k] = number(parameters[k], k, 0, 1)
    for side in SIDES:
        k = side + "_eye_size"
        if k in parameters:
            controls[k] = number(parameters[k], k, -1, 1)
        k = side + "_eye_visibility"
        value = parameters.get(k, "auto")
        if value not in VISIBILITY:
            raise WorkflowError("invalid_argument", "眼睛可见性须为 auto、visible 或 hidden。")
        controls[k] = value
    return controls


def _eye_patch(np, base, mask, points, ids):
    a, b, _, _, iris = ids
    x, y = points[iris]
    radius = .44 * math.dist(points[a], points[b])
    box = (max(0, math.floor(x-radius)), max(0, math.floor(y-radius)),
           min(base.width, math.ceil(x+radius)+1), min(base.height, math.ceil(y+radius)+1))
    xx = np.arange(box[0], box[2])-x
    yy = np.arange(box[1], box[3])-y
    inside = xx[None, :]**2 + yy[:, None]**2 <= radius**2
    allowed = inside if mask is None else inside & (np.asarray(mask.crop(box)) > 0)
    coverage = float(allowed.sum()) / max(1, int(inside.sum()))
    # Never let frozen colours affect decisions in the visible half.
    if coverage < .5 or allowed.sum() < 5:
        return dict(coverage=round(coverage, 4), median=None, contrast=None)
    values = np.asarray(base.crop(box).convert("L"))[allowed]
    lo, mid, hi = np.percentile(values, (10, 50, 90))
    return dict(coverage=round(coverage, 4), median=float(mid), contrast=round(float(hi-lo), 3))


def inspect_eyes(np, base, mask, points, controls):
    patches = [_eye_patch(np, base, mask, points, ids) for ids in EYES]
    eyes = {}
    for i, side in enumerate(SIDES):
        patch, other = patches[i], patches[1-i]
        manual = controls[side+"_eye_visibility"]
        # A dark iris alone, or two low-contrast eyes, do not imply occlusion.
        if manual == "hidden":
            reason = "manual_hidden"
        elif patch["coverage"] < .5:
            reason = "masked"
        elif manual == "visible":
            reason = "manual_visible"
        elif patch["contrast"] is None or other["contrast"] is None:
            reason = "uncertain"
        elif (patch["coverage"] >= .85 and other["coverage"] >= .85
              and other["contrast"] >= 45
              and patch["contrast"] < .38 * other["contrast"]
              and (abs(patch["median"]-other["median"]) > 42 or patch["contrast"] < 9)):
            reason = "possible_occlusion"
        else:
            reason = "unconfirmed" if patch["contrast"] < 18 else "normal"
        eyes[side] = dict(patch, reason=reason, requested=manual,
                          hidden=reason in ("manual_hidden", "masked", "possible_occlusion"))
    return eyes


def resolve(np, controls, eyes, scale, p):
    """The sign is positive when left-side spans are longer. This is not yaw in degrees."""
    left, right = p[13][0]-p[61][0], p[291][0]-p[13][0]
    jaw_left, jaw_right = -p[172][0]+p[152][0]*.36, p[397][0]-p[152][0]*.36
    mouth = (left-right)/(left+right)
    jaw = (jaw_left-jaw_right)/(jaw_left+jaw_right)
    eye_l, eye_r = p[133][0]-p[33][0], p[263][0]-p[362][0]
    eye = (eye_l-eye_r)/(eye_l+eye_r)
    # Ignore inferred eye-width asymmetry when one eye is obstructed.
    evidence = [mouth, jaw] if any(e["hidden"] for e in eyes.values()) else [mouth, jaw, eye]
    pose = float(np.clip(np.median(evidence), -.24, .24)) * controls.get("pose_balance", 1.)
    lip_px = float((left+right)*scale)
    native = min(scale, lip_px/.68)
    t = float(np.clip((native-18)/24, 0, 1))
    t = t*t*(3-2*t)
    limits = dict(eye_size=.43+.57*t, smile=.49+.51*t,
                  jaw_width=.41+.59*t, chin_lift=.90+.10*t,
                  upper_lip=.75+.25*t, lower_lip=.75+.25*t)
    clamped = []

    def limit(k, value, name):
        ceiling = limits[k]
        if abs(value) > ceiling:
            clamped.append(name)
            return math.copysign(ceiling, value)
        return value

    out = {k: limit(k, controls.get(k, 0.), k)
           for k in ("smile", "jaw_width", "upper_lip", "lower_lip")}
    for side in SIDES:
        key = side+"_eye_size"
        requested = controls.get(key, controls["eye_size"])
        out[key] = 0. if eyes[side]["hidden"] else limit("eye_size", requested, key)
    # A short chin and a small raster are different constraints. Keep the
    # entire slider responsive, even above the native resolution ceiling.
    out["chin_lift"] = controls["chin_lift"] * limits["chin_lift"]
    if out["chin_lift"] != controls["chin_lift"]:
        clamped.append("chin_lift")
    gap = float(p[152][1]-p[17][1])
    height = float(p[152][1])
    # A foreshortened cheek makes apparent face length unreliable. Ease
    # back to the ordinary depth when a jaw anchor crowds the commissure.
    clearance = min(math.dist(p[61], p[172]), math.dist(p[291], p[397])) / (left+right)
    trust = min(1., max(0., (clearance-.16)/.10))
    elongation = min(1., max(0., (height-1.64)/.09))
    adjustment = .24*(gap-.42) + .065*elongation**2*(3.-2.*elongation)
    nominal = .069 + .35*min(height-1.59, 0.) + trust**2*(3.-2.*trust)*adjustment
    # Depth in inter-eye units. Bound the lift by both the actual gap and
    # a global maximum even on an unusually long face.
    out["chin_depth"] = min(.31*gap, .14, max(.035, nominal))
    # Only use a perspective correction where mouth and jaw spans agree.
    # Roll is already removed. This measures foreshortening, not an angle.
    strength = min(1., max(0., (min(abs(mouth), abs(jaw))-.10)/.17)) if mouth*jaw > 0 else 0.
    out["perspective"] = float(strength*strength*(3.-2.*strength)*controls.get("pose_balance", 1.))
    opening = float(p[14][1]-p[13][1])
    out["opening"] = min(.20, max(0., opening/(left+right)))
    # Protect more of a small lip seam as smiling and narrowing compete.
    opposed = out["smile"]*out["jaw_width"] < 0
    default_lip = (.10+.14*(1-t)) if opposed else .06
    out.update(pose=pose, low_detail=1.-t, expression_link=controls.get("expression_link", 0.),
               lip_protection=controls.get("lip_protection", default_lip))
    for side in SIDES:
        out[side+"_hidden"] = eyes[side]["hidden"]
    # Preserve the ordinary slider response. At high input keep distributing
    # motion across the surrounding tissue even when a tiny face hits its cap.
    for key in ("chin_lift", "jaw_width", "smile"):
        u = min(1., max(0., (abs(controls[key])-.55)/.45))
        out[key+"_blend"] = u*u*(3-2*u)
    return out, dict(eyes=eyes, pose_asymmetry=round(pose, 5), lip_width_px=round(lip_px, 3),
                     inner_lip_gap_px=round(max(0., opening*scale), 3),
                     native_limits={k: round(v, 5) for k, v in limits.items()},
                     limited=clamped, effective=out)
