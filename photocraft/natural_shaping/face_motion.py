"""Optional camera orientation, expression cues and a coherent inner-mouth region."""

import math

from .errors import WorkflowError

RIM_TOP = (61, 80, 82, 13, 312, 310, 291)
RIM_BOTTOM = (61, 88, 87, 14, 317, 318, 291)


def _smooth(value):
    t = min(1., max(0., float(value)))
    return t*t*(3.-2.*t)


def _scalar(value):
    return type(value) in (int, float) and -2. <= value <= 2. and math.isfinite(value)


def _orientation(np, model, axes):
    rotation = model.get("rotation") if isinstance(model, dict) else None
    if not (isinstance(rotation, list) and len(rotation) == 3 and all(
            isinstance(row, list) and len(row) == 3 and all(_scalar(x) for x in row)
            for row in rotation)):
        raise WorkflowError("invalid_face_guides", "人脸旋转矩阵格式错误。")
    r = np.asarray(rotation, dtype=float)
    if (abs(np.linalg.det(r)-1.) > .005 or not np.allclose(r.T @ r, np.eye(3), atol=.005)
            or r[2, 2] <= 0.):
        raise WorkflowError("invalid_face_guides", "人脸朝向矩阵无效，请重新生成标记。")
    # MediaPipe camera +Y points up. Undo the in-plane roll in pixel space.
    x, y = axes @ np.asarray([r[0, 2], -r[1, 2]])
    yaw = math.atan2(x, r[2, 2])
    pitch = math.atan2(y, math.hypot(x, r[2, 2]))
    alignment = float(axes[0] @ np.asarray([r[0, 0], -r[1, 0]]))
    return yaw, pitch, alignment


def prepare_motion(np, model, axes, points, controls, requested, scale, policy):
    """Fall back to the existing 2D solver for older or inconsistent guides."""
    width = float(points[291][0]-points[61][0])
    gap = float(points[14][1]-points[13][1])
    policy["orientation"] = {"source": "landmarks_2d"}
    if model is not None:
        yaw, pitch, alignment = _orientation(np, model, axes)
        expressions = model.get("expression", {})
        if not isinstance(expressions, dict) or not all(
                _scalar(n) and 0. <= n <= 1. for n in expressions.values()):
            raise WorkflowError("invalid_face_guides", "表情系数须在 0 到 1 之间。")
        turn = math.sin(yaw)
        pose = controls["pose"]
        agree = (alignment > .55 and abs(yaw) < 1.1 and abs(pitch) < .9
                 and not (abs(pose) > .07 and pose*turn < -.015))
        policy["orientation"] = dict(source="matrix" if agree else "inconsistent",
                                     yaw_deg=round(math.degrees(yaw), 3),
                                     pitch_deg=round(math.degrees(pitch), 3))
        if agree:
            # Blend geometric evidence with the projected face normal. Tilt
            # alone must not create a near/far preference.
            weight = requested.get("pose_balance", 1.)
            facing = _smooth((abs(turn)-.08)/.22)*weight
            controls["turn"] = facing
            controls["pitch"] = math.sin(pitch)*weight
            # For a long projected lower face the fixed inter-eye cap clips
            # chin travel early. Retain the lip-to-chin clearance bound.
            height = float(points[152][1])
            clearance = float(height-points[17][1])
            room = max(0., min(.31*clearance, .18)-controls["chin_depth"])
            controls["chin_depth"] += (room*weight*_smooth((height-1.80)/.24)
                                       * _smooth((controls["chin_depth"]-.09)/.05))
            controls["pose"] = .70*pose+.30*max(-.24, min(.24, turn))*weight
            controls["perspective"] = .70*controls["perspective"]+.30*facing
            controls["smile_base"] = .5*sum(expressions.get("mouthSmile"+side, 0.)
                                            for side in ("Left", "Right"))
            # Slider names follow image coordinates. The model uses the
            # subject's left/right, so a wink only dampens the matching lid.
            for side, anatomical in (("left", "Right"), ("right", "Left")):
                controls[side+"_tension"] = max(expressions.get(name+anatomical, 0.)
                                                for name in ("eyeBlink", "eyeSquint", "cheekSquint"))
    # Protect the opening, not a bright-colour threshold. This also covers
    # shaded teeth, braces and dark gaps. Do not infer teeth on a closed seam.
    reliable = (points[61][0] < points[14][0] < points[291][0]
                and 0. <= gap <= .60*width and points[14][1] < points[17][1]
                and all(all(points[b][0]-points[a][0] > .015*width
                            for a, b in zip(ids, ids[1:])) for ids in (RIM_TOP, RIM_BOTTOM)))
    visible = _smooth((gap/width-.035)/.055)*_smooth((gap*scale-1.)/2.)
    if not reliable:
        visible = 0.
    # Broad existing smiles benefit most. In a speaking mouth with a large
    # gap allow the upper and lower rows to move more independently.
    grin = _smooth((controls.get("smile_base", 0.)-.65)/.27)
    strength = .42+.45*grin*(1.-_smooth((gap/width-.21)/.12))
    # For a smile alone the visible tooth row moves with the lip aperture.
    # Strong jaw compression calls for a more coherent centre. User input
    # overrides this response but never overrides the geometry checks.
    load = max(abs(controls["jaw_width"]), .5*abs(controls["chin_lift"]))
    auto = .12+.53*_smooth(load/.75)
    active = bool(load or controls["smile"])
    controls["teeth_protection"] = requested.get("teeth_protection", auto)*visible*strength if active else 0.
    policy["oral_region"] = dict(aperture_px=round(max(0., gap*scale), 3),
                                  automatic="teeth_protection" not in requested,
                                  reliable=reliable, weight=round(controls["teeth_protection"], 4))


def guard_opening(np, x, y, p, amount, dx, dy):
    """Blend mouth motion towards one translation, keeping the lip edges free."""
    width = p[291][0]-p[61][0]
    cx = (p[13][0]+p[14][0])*.5
    # Work in the eye-aligned frame. Interpolate both curves so a tilted
    # upper row of teeth never turns into a horizontal rectangular mask.
    def rim(ids):
        u,v = np.asarray([p[i] for i in ids]).T
        return np.interp(x, u, v)
    top, bottom = rim(RIM_TOP), rim(RIM_BOTTOM)
    reach = np.where(x < cx, cx-p[61][0], p[291][0]-cx)
    horizontal = np.abs(x-cx)/reach
    outside = np.maximum(top-y, y-bottom)
    def ease(z):
        u = np.clip(z, 0., 1.)
        return 1.-u*u*(3.-2.*u)
    # A narrow hard plateau doubles the local smile gradient and forces the
    # entire jaw through the safety limiter. Give the corners room to move.
    weight = amount*ease((horizontal-.14)/.86)*ease(outside/(.36*width))
    # A central mean avoids locking the mouth to the photo
    # while the face moves. Only the displacement map is read, never colour.
    core = (horizontal < .26) & (outside <= 0.)
    if not np.any(core):
        return
    dx += weight*(float(np.mean(dx[core]))-dx)
    dy += weight*(float(np.mean(dy[core]))-dy)
